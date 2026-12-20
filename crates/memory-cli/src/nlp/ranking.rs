#![allow(clippy::needless_range_loop)]
use std::cmp::Ordering;
use std::collections::BTreeMap;

use memory_core::{correct, find_protected_spans, ByteRange, ProtectedSpan};
use serde::Serialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::nlp::config::SuggestionConfig;
use crate::nlp::confusion::{normalized_pair, ConfusionModel, SubstitutionPair};
use crate::nlp::context::{assess_context, complete_ascii_edges, ContextSupport};
use crate::nlp::personal::{FormKind, PersonalLexicon};

#[derive(Debug, Clone)]
pub struct Candidate {
    pub start: usize,
    pub end: usize,
    pub surface: String,
    pub target: String,
    pub matched_form: String,
    pub matched_kind: FormKind,
    pub source_alias: Option<String>,
    pub unit_distance: usize,
    pub weighted_cost: f64,
    pub substitutions: Vec<SubstitutionPair>,
    pub confusion_pairs: Vec<SubstitutionPair>,
    pub support: ContextSupport,
    pub reasons: Vec<String>,
    pub score: f64,
}

impl Candidate {
    pub fn range(&self) -> ByteRange {
        ByteRange::new(self.start, self.end)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub start: usize,
    pub end: usize,
    pub source: String,
    pub target: String,
    pub matched_form: String,
    pub matched_kind: String,
    pub support: String,
    pub reasons: Vec<String>,
    pub score: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SuggestionOutcome {
    pub suggestions: Vec<Suggestion>,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone)]
struct GraphemeSpan<'a> {
    byte_start: usize,
    byte_end: usize,
    text: &'a str,
}

fn grapheme_spans(text: &str) -> Vec<GraphemeSpan<'_>> {
    let items: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
    let mut out = Vec::with_capacity(items.len());
    for (idx, (start, grapheme)) in items.iter().enumerate() {
        let end = items
            .get(idx + 1)
            .map(|(next, _)| *next)
            .unwrap_or(text.len());
        out.push(GraphemeSpan {
            byte_start: *start,
            byte_end: end,
            text: grapheme,
        });
    }
    out
}

fn grapheme_slice<'a>(
    spans: &'a [GraphemeSpan<'a>],
    start: usize,
    end: usize,
) -> &'a [GraphemeSpan<'a>] {
    &spans[start..end]
}

fn form_graphemes(form: &str) -> Vec<&str> {
    form.graphemes(true).collect()
}

fn unit_distance_bounded(a: &[&str], b: &[&str], max: usize) -> Option<usize> {
    let n = a.len();
    let m = b.len();
    if n.abs_diff(m) > max {
        return None;
    }
    if n == m {
        let mut diff = 0usize;
        for (x, y) in a.iter().zip(b.iter()) {
            if x != y {
                diff += 1;
                if diff > max {
                    return None;
                }
            }
        }
        return Some(diff);
    }
    if n + 1 == m {
        // One insertion into a -> b.
        let mut i = 0usize;
        let mut j = 0usize;
        let mut skipped = false;
        while i < n && j < m {
            if a[i] == b[j] {
                i += 1;
                j += 1;
            } else if !skipped {
                skipped = true;
                j += 1;
            } else {
                return None;
            }
        }
        return Some(1);
    }
    if m + 1 == n {
        let mut i = 0usize;
        let mut j = 0usize;
        let mut skipped = false;
        while i < n && j < m {
            if a[i] == b[j] {
                i += 1;
                j += 1;
            } else if !skipped {
                skipped = true;
                i += 1;
            } else {
                return None;
            }
        }
        return Some(1);
    }
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in 0..=n {
        dp[i][0] = i;
    }
    for j in 0..=m {
        dp[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = dp[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            dp[i][j] = sub.min(dp[i - 1][j] + 1).min(dp[i][j - 1] + 1);
        }
    }
    (dp[n][m] <= max).then_some(dp[n][m])
}

fn lehmer_unit_distance(a: &[&str], b: &[&str]) -> usize {
    let n = a.len();
    let m = b.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in 0..=n {
        dp[i][0] = i;
    }
    for j in 0..=m {
        dp[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = dp[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            dp[i][j] = sub.min(dp[i - 1][j] + 1).min(dp[i][j - 1] + 1);
        }
    }
    dp[n][m]
}

/// Weighted grapheme edit distance. Confusion pairs observed for `target`
/// (or supported by at least two independent targets) lower only the cost of
/// an existing substitution; they never create candidates by themselves.
fn weighted_alignment(
    form: &[&str],
    window: &[&str],
    target: &str,
    confusion: &ConfusionModel,
    cfg: &SuggestionConfig,
) -> (f64, Vec<SubstitutionPair>) {
    let n = form.len();
    let m = window.len();
    let mut dp = vec![vec![0.0f64; m + 1]; n + 1];
    let mut choice = vec![vec![0u8; m + 1]; n + 1];
    for i in 0..=n {
        dp[i][0] = i as f64;
        choice[i][0] = 1; // delete
    }
    for j in 0..=m {
        dp[0][j] = j as f64;
        choice[0][j] = 2; // insert
    }
    for i in 1..=n {
        for j in 1..=m {
            let same = form[i - 1] == window[j - 1];
            let mut sub_cost = if same { 0.0 } else { 1.0 };
            if !same && cfg.confusion_enabled {
                if let (Some(a), Some(b)) = (
                    form[i - 1]
                        .chars()
                        .next()
                        .filter(|_| form[i - 1].chars().count() == 1),
                    window[j - 1]
                        .chars()
                        .next()
                        .filter(|_| window[j - 1].chars().count() == 1),
                ) {
                    if confusion.is_observed(target, normalized_pair(a, b)) {
                        sub_cost = 1.0 - cfg.confusion_reduction;
                    }
                }
            }
            let diag = dp[i - 1][j - 1] + sub_cost;
            let del = dp[i - 1][j] + 1.0;
            let ins = dp[i][j - 1] + 1.0;
            let (best, op) = if diag <= del && diag <= ins {
                (diag, 0u8)
            } else if del <= ins {
                (del, 1u8)
            } else {
                (ins, 2u8)
            };
            dp[i][j] = best;
            choice[i][j] = op;
        }
    }
    let mut i = n;
    let mut j = m;
    let mut pairs = Vec::new();
    while i > 0 || j > 0 {
        match choice[i][j] {
            0 => {
                if form[i - 1] != window[j - 1]
                    && form[i - 1].chars().count() == 1
                    && window[j - 1].chars().count() == 1
                {
                    pairs.push(normalized_pair(
                        form[i - 1].chars().next().unwrap(),
                        window[j - 1].chars().next().unwrap(),
                    ));
                }
                i -= 1;
                j -= 1;
            }
            1 => i -= 1,
            _ => j -= 1,
        }
    }
    pairs.reverse();
    (dp[n][m], pairs)
}

fn overlaps_any(span: ByteRange, zones: &[ByteRange]) -> bool {
    zones.iter().any(|zone| zone.overlaps(span))
}

fn build_exclusion_zones(
    text: &str,
    lexicon: &PersonalLexicon,
    protected: &[ProtectedSpan],
) -> Vec<ByteRange> {
    let mut zones: Vec<ByteRange> = protected.iter().map(|p| p.range).collect();
    // Existing exact active hits are reserved for the exact matcher and must
    // never become fuzzy suggestions.
    let corrected = correct(text, &lexicon.active_rules);
    for applied in &corrected.applied {
        zones.push(applied.source_bytes);
    }
    // Confirmed reliable words (targets and alias forms) are anchors, not
    // candidate spans. This excludes Google Cloud-style mentions and exact
    // alias hits before fuzzy matching.
    for form in lexicon.all_known_forms() {
        if form.form.is_empty() {
            continue;
        }
        for (start, _) in text.match_indices(&form.form) {
            let end = start + form.form.len();
            if complete_ascii_edges(text, start, end, &form.form) {
                zones.push(ByteRange::new(start, end));
            }
        }
    }
    zones.sort();
    zones.dedup();
    zones
}

fn support_bonus(cfg: &SuggestionConfig, support: ContextSupport) -> f64 {
    match support {
        ContextSupport::None => 0.0,
        ContextSupport::Technical => cfg.technical_support_bonus,
        ContextSupport::StrongTarget => cfg.target_support_bonus,
    }
}

fn base_score(cfg: &SuggestionConfig, cost: f64) -> f64 {
    1.0 / (1.0 + cfg.base_cost_weight * cost.max(0.0))
}

/// Generate and score all candidates for one text without selecting them.
pub fn generate_candidates(
    text: &str,
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    protected: &[ProtectedSpan],
    cfg: &SuggestionConfig,
) -> Vec<Candidate> {
    if !cfg.personal_enabled {
        return Vec::new();
    }
    let zones = build_exclusion_zones(text, lexicon, protected);
    let spans = grapheme_spans(text);
    let total_graphemes = spans.len();
    let mut candidates = Vec::new();
    let mut context_cache: BTreeMap<
        (usize, usize, String),
        crate::nlp::context::ContextAssessment,
    > = BTreeMap::new();

    for known in lexicon.all_known_forms() {
        let form_chars = form_graphemes(&known.form);
        let form_len = form_chars.len();
        if form_len < 2 {
            continue;
        }
        let max_len_diff = if cfg.extended_candidates {
            cfg.extended_max_len_diff
        } else {
            cfg.common_max_len_diff
        };
        if form_len <= max_len_diff && total_graphemes < 2 {
            continue;
        }
        let min_window_len = form_len.saturating_sub(max_len_diff).max(2);
        let max_window_len = (form_len + max_len_diff).min(total_graphemes);
        if min_window_len > max_window_len {
            continue;
        }
        for window_len in min_window_len..=max_window_len {
            if window_len > total_graphemes {
                continue;
            }
            for start in 0..=(total_graphemes - window_len) {
                let end = start + window_len;
                let byte_start = spans[start].byte_start;
                let byte_end = spans[end - 1].byte_end;
                let span_range = ByteRange::new(byte_start, byte_end);
                if overlaps_any(span_range, &zones) {
                    continue;
                }
                let window_slice = grapheme_slice(&spans, start, end);
                let window_words: Vec<&str> = window_slice.iter().map(|g| g.text).collect();
                let unit_distance = if cfg.extended_candidates {
                    lehmer_unit_distance(&form_chars, &window_words)
                } else {
                    match unit_distance_bounded(&form_chars, &window_words, cfg.common_max_distance)
                    {
                        Some(d) => d,
                        None => continue,
                    }
                };
                if unit_distance == 0 {
                    continue;
                }
                let (weighted_cost, substitutions) =
                    weighted_alignment(&form_chars, &window_words, &known.target, confusion, cfg);
                if cfg.extended_candidates {
                    if weighted_cost > cfg.extended_max_cost {
                        continue;
                    }
                } else if unit_distance > cfg.common_max_distance {
                    continue;
                }
                let surface = text[byte_start..byte_end].to_string();
                if surface == known.form || surface == known.target {
                    continue;
                }
                if !complete_ascii_edges(text, byte_start, byte_end, &surface) {
                    continue;
                }
                if lexicon.is_suppressed(&surface, &known.target, known.source_alias.as_deref()) {
                    continue;
                }
                let confusion_pairs: Vec<SubstitutionPair> = if cfg.confusion_enabled {
                    substitutions
                        .iter()
                        .filter(|pair| confusion.is_observed(&known.target, **pair))
                        .copied()
                        .collect()
                } else {
                    Vec::new()
                };
                let context_key = (byte_start, byte_end, known.target.clone());
                let assessment = if cfg.context_enabled {
                    context_cache
                        .entry(context_key)
                        .or_insert_with(|| {
                            assess_context(text, span_range, &known.target, lexicon, protected)
                        })
                        .clone()
                } else {
                    crate::nlp::context::ContextAssessment {
                        support: ContextSupport::None,
                        reasons: Vec::new(),
                        negative: None,
                    }
                };
                if cfg.context_enabled {
                    if assessment.negative.is_some() {
                        continue;
                    }
                    if cfg.require_context_support && assessment.support == ContextSupport::None {
                        continue;
                    }
                }
                let mut reasons = Vec::new();
                reasons.push(match known.kind {
                    FormKind::Alias => format!("personal_alias_edit_distance_{unit_distance}"),
                    FormKind::Target => format!("personal_target_edit_distance_{unit_distance}"),
                });
                for pair in &confusion_pairs {
                    reasons.push(format!("confusion_observed:{}{}", pair.0, pair.1));
                }
                reasons.extend(assessment.reasons.clone());
                let score = base_score(cfg, weighted_cost) + support_bonus(cfg, assessment.support);
                candidates.push(Candidate {
                    start: byte_start,
                    end: byte_end,
                    surface,
                    target: known.target.clone(),
                    matched_form: known.form.clone(),
                    matched_kind: known.kind,
                    source_alias: known.source_alias.clone(),
                    unit_distance,
                    weighted_cost,
                    substitutions,
                    confusion_pairs,
                    support: assessment.support,
                    reasons,
                    score,
                });
            }
        }
    }
    candidates
}

fn cmp_score_desc(a: &Candidate, b: &Candidate) -> Ordering {
    b.score
        .partial_cmp(&a.score)
        .unwrap_or(Ordering::Equal)
        .then_with(|| {
            let a_len = a.end.saturating_sub(a.start);
            let b_len = b.end.saturating_sub(b.start);
            b_len.cmp(&a_len)
        })
        .then_with(|| a.start.cmp(&b.start))
        .then_with(|| a.end.cmp(&b.end))
        .then_with(|| a.target.cmp(&b.target))
        .then_with(|| a.matched_form.cmp(&b.matched_form))
        .then_with(|| a.surface.cmp(&b.surface))
}

/// Select at most `cfg.max_suggestions` non-overlapping suggestions. Ties at
/// one span across different targets abstain; scores below the frozen
/// threshold also abstain.
pub fn select_suggestions(candidates: &[Candidate], cfg: &SuggestionConfig) -> Vec<Suggestion> {
    // Dedupe same span+target, keeping the best-scored form deterministically.
    let mut by_span_target: BTreeMap<(usize, usize, String), Candidate> = BTreeMap::new();
    for candidate in candidates {
        let key = (candidate.start, candidate.end, candidate.target.clone());
        match by_span_target.get(&key) {
            Some(existing) if cmp_score_desc(existing, candidate) != Ordering::Greater => {}
            _ => {
                by_span_target.insert(key, candidate.clone());
            }
        }
    }
    let mut by_span: BTreeMap<(usize, usize), Vec<Candidate>> = BTreeMap::new();
    for candidate in by_span_target.into_values() {
        by_span
            .entry((candidate.start, candidate.end))
            .or_default()
            .push(candidate);
    }
    let mut span_best: Vec<Candidate> = Vec::new();
    for (_, mut list) in by_span {
        list.sort_by(cmp_score_desc);
        if let Some(top) = list.first() {
            if let Some(second) = list.get(1) {
                if second.target != top.target && top.score - second.score < cfg.min_margin {
                    continue;
                }
            }
            if top.score >= cfg.min_score {
                span_best.push(top.clone());
            }
        }
    }
    span_best.sort_by(cmp_score_desc);
    let mut accepted: Vec<Candidate> = Vec::new();
    for candidate in span_best {
        if accepted.len() >= cfg.max_suggestions {
            break;
        }
        if accepted.iter().any(|prev| {
            let prev_range = prev.range();
            let next_range = candidate.range();
            !(prev_range.end <= next_range.start || next_range.end <= prev_range.start)
        }) {
            continue;
        }
        accepted.push(candidate);
    }
    accepted.sort_by(cmp_score_desc);
    accepted
        .into_iter()
        .map(|candidate| Suggestion {
            start: candidate.start,
            end: candidate.end,
            source: candidate.surface,
            target: candidate.target,
            matched_form: candidate.matched_form,
            matched_kind: format!("{:?}", candidate.matched_kind).to_lowercase(),
            support: format!("{:?}", candidate.support).to_lowercase(),
            reasons: candidate.reasons,
            score: (candidate.score * 1_000_000.0).round() / 1_000_000.0,
        })
        .collect()
}

pub fn suggest(
    text: &str,
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    cfg: &SuggestionConfig,
) -> SuggestionOutcome {
    let protected = find_protected_spans(text);
    suggest_with_protected(text, lexicon, confusion, &protected, cfg)
}

pub fn suggest_with_protected(
    text: &str,
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    protected: &[ProtectedSpan],
    cfg: &SuggestionConfig,
) -> SuggestionOutcome {
    let candidates = generate_candidates(text, lexicon, confusion, protected, cfg);
    let suggestions = select_suggestions(&candidates, cfg);
    SuggestionOutcome {
        suggestions,
        candidates,
    }
}
