#![allow(clippy::needless_range_loop)]
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BTreeMap;

use memory_core::{correct, find_protected_spans, ByteRange, ProtectedSpan};
use serde::Serialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::nlp::config::SuggestionConfig;
use crate::nlp::confusion::{normalized_pair, ConfusionModel, SubstitutionPair};
use crate::nlp::context::{
    assess_context, complete_ascii_edges, ContextAssessment, ContextSupport,
};
use crate::nlp::personal::{FormKind, OriginKind, PersonalLexicon};
use memory_storage::STATE_ACTIVE;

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
    pub origin: OriginKind,
    pub related_rules: Vec<RelatedRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelatedRule {
    pub id: String,
    pub revision: u64,
}

impl Candidate {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_known(
        start: usize,
        end: usize,
        surface: String,
        known: &crate::nlp::personal::KnownForm,
        unit_distance: usize,
        weighted_cost: f64,
        substitutions: Vec<SubstitutionPair>,
        confusion_pairs: Vec<SubstitutionPair>,
        support: ContextSupport,
        reasons: Vec<String>,
        score: f64,
    ) -> Self {
        let mut related_rules = Vec::new();
        if let (Some(id), Some(revision)) = (&known.rule_id, known.revision) {
            related_rules.push(RelatedRule {
                id: id.clone(),
                revision,
            });
        }
        Self {
            start,
            end,
            surface,
            target: known.target.clone(),
            matched_form: known.form.clone(),
            matched_kind: known.kind,
            source_alias: known.source_alias.clone(),
            unit_distance,
            weighted_cost,
            substitutions,
            confusion_pairs,
            support,
            reasons,
            score,
            origin: known.origin,
            related_rules,
        }
    }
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related_rules: Vec<RelatedRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_kind: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SuggestionOutcome {
    pub suggestions: Vec<Suggestion>,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct GraphemeSpan<'a> {
    pub(crate) byte_start: usize,
    pub(crate) byte_end: usize,
    pub(crate) text: &'a str,
}

pub(crate) fn grapheme_spans(text: &str) -> Vec<GraphemeSpan<'_>> {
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

pub(crate) fn grapheme_slice<'s, 'a>(
    spans: &'s [GraphemeSpan<'a>],
    start: usize,
    end: usize,
) -> &'s [GraphemeSpan<'a>] {
    &spans[start..end]
}

pub(crate) fn form_graphemes(form: &str) -> Vec<&str> {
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

fn unit_distance_bounded_spans(a: &[&str], b: &[GraphemeSpan<'_>], max: usize) -> Option<usize> {
    let n = a.len();
    let m = b.len();
    if n.abs_diff(m) > max {
        return None;
    }
    let eq = |i: usize, j: usize| a[i] == b[j].text;
    if n == m {
        let mut diff = 0usize;
        for i in 0..n {
            if !eq(i, i) {
                diff += 1;
                if diff > max {
                    return None;
                }
            }
        }
        return Some(diff);
    }
    if n + 1 == m {
        let mut i = 0usize;
        let mut j = 0usize;
        let mut skipped = false;
        while i < n && j < m {
            if eq(i, j) {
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
            if eq(i, j) {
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
            let sub = dp[i - 1][j - 1] + usize::from(!eq(i - 1, j - 1));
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

pub(crate) fn build_exclusion_zones(
    text: &str,
    lexicon: &PersonalLexicon,
    protected: &[ProtectedSpan],
    mode: crate::nlp::known_index::ScannerMode,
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
    zones.extend(crate::nlp::known_index::known_form_zones(
        text, lexicon, mode,
    ));
    zones.sort();
    zones.dedup();
    zones
}

pub(crate) fn support_bonus(cfg: &SuggestionConfig, support: ContextSupport) -> f64 {
    match support {
        ContextSupport::None => 0.0,
        ContextSupport::Technical => cfg.technical_support_bonus,
        ContextSupport::StrongTarget => cfg.target_support_bonus,
    }
}

pub(crate) fn base_score(cfg: &SuggestionConfig, cost: f64) -> f64 {
    1.0 / (1.0 + cfg.base_cost_weight * cost.max(0.0))
}

/// Per-request shared state: one grapheme table, one exclusion-zone set and
/// one context cache reused by the legacy matcher and every enhancement
/// channel. Nothing in this structure is persisted.
pub(crate) struct RequestContext<'a> {
    pub(crate) text: &'a str,
    pub(crate) lexicon: &'a PersonalLexicon,
    pub(crate) confusion: &'a ConfusionModel,
    pub(crate) protected: &'a [ProtectedSpan],
    pub(crate) cfg: &'a SuggestionConfig,
    pub(crate) spans: Vec<GraphemeSpan<'a>>,
    pub(crate) zones: Vec<ByteRange>,
    recognized_spans: Vec<ByteRange>,
    context_cache: RefCell<BTreeMap<(usize, usize, String), ContextAssessment>>,
}

impl<'a> RequestContext<'a> {
    pub(crate) fn new(
        text: &'a str,
        lexicon: &'a PersonalLexicon,
        confusion: &'a ConfusionModel,
        protected: &'a [ProtectedSpan],
        cfg: &'a SuggestionConfig,
    ) -> Self {
        let scanner_mode = if cfg.enhancements.index && cfg.index_enabled {
            crate::nlp::known_index::ScannerMode::Auto
        } else {
            crate::nlp::known_index::ScannerMode::Legacy
        };
        let zones = build_exclusion_zones(text, lexicon, protected, scanner_mode);
        let spans = grapheme_spans(text);
        let mut recognized_spans = Vec::new();
        let mut recognized_forms: Vec<&str> = Vec::new();
        for known in lexicon.all_known_forms() {
            if !known.form.is_empty() {
                recognized_forms.push(known.form.as_str());
            }
        }
        // 用户拒绝/暂停/禁用的完整词形同样视为已识别完整词，短窗不得截断绕过抑制。
        // 已确认的 active 规则源词与目标词已在 known_forms 中，跳过重复构造以保持
        // 大词表下的时延与峰值内存接近基线。
        for rule in &lexicon.rules {
            if rule.state == STATE_ACTIVE
                && rule.is_confirmed_at_current_revision()
                && !rule.is_auto_at_current_revision()
            {
                continue;
            }
            if !rule.source.is_empty() {
                recognized_forms.push(rule.source.as_str());
            }
            if !rule.target.is_empty() {
                recognized_forms.push(rule.target.as_str());
            }
        }
        for (source, target) in lexicon.project_suppressed_pairs() {
            if !source.is_empty() {
                recognized_forms.push(source.as_str());
            }
            if !target.is_empty() {
                recognized_forms.push(target.as_str());
            }
        }
        recognized_forms.sort_unstable();
        recognized_forms.dedup();
        for form in &recognized_forms {
            for (offset, _) in text.match_indices(*form) {
                let end = offset + form.len();
                if complete_ascii_edges(text, offset, end, form) {
                    recognized_spans.push(ByteRange::new(offset, end));
                }
            }
        }
        recognized_spans.sort();
        recognized_spans.dedup();
        Self {
            text,
            lexicon,
            confusion,
            protected,
            cfg,
            spans,
            zones,
            recognized_spans,
            context_cache: RefCell::new(BTreeMap::new()),
        }
    }

    pub(crate) fn span_truncates_recognized(&self, span: ByteRange) -> bool {
        self.recognized_spans.iter().any(|recognized| {
            *recognized != span
                && recognized.overlaps(span)
                && (recognized.contains_range(span) || span.contains_range(*recognized))
        })
    }

    pub(crate) fn weak_context_penalty(&self, assessment: &ContextAssessment) -> f64 {
        if assessment
            .reasons
            .iter()
            .any(|reason| reason.starts_with("context_v2_weak_negative:"))
        {
            0.03
        } else {
            0.0
        }
    }

    pub(crate) fn alias_related_rules(&self, candidate: &Candidate) -> Vec<RelatedRule> {
        let mut out = candidate.related_rules.clone();
        if self.cfg.aliases_v2 {
            for form in self.lexicon.forms_for_target(&candidate.target) {
                if form.kind != FormKind::Alias || form.form == candidate.matched_form {
                    continue;
                }
                if !self.text.contains(&form.form) {
                    continue;
                }
                if let (Some(id), Some(revision)) = (&form.rule_id, form.revision) {
                    if !out
                        .iter()
                        .any(|rule| rule.id == *id && rule.revision == revision)
                    {
                        out.push(RelatedRule {
                            id: id.clone(),
                            revision,
                        });
                    }
                }
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.revision.cmp(&b.revision)));
        out.dedup();
        out
    }

    pub(crate) fn adjust_candidate(
        &self,
        candidate: &mut Candidate,
        assessment: &ContextAssessment,
    ) {
        candidate.score -= self.weak_context_penalty(assessment);
        if self.cfg.new_scoring_enabled() && candidate.score < 0.0 {
            candidate.score = 0.0;
        }
        let alias_bonus = self.alias_support_bonus(candidate);
        candidate.score += alias_bonus;
        if self.cfg.new_scoring_enabled() && candidate.score > 1.0 {
            candidate.score = 1.0;
        }
        if alias_bonus > 0.0 {
            candidate
                .reasons
                .push("alias_support_independent".to_string());
        }
        candidate.related_rules = self.alias_related_rules(candidate);
    }

    pub(crate) fn alias_support_bonus(&self, candidate: &Candidate) -> f64 {
        if !self.cfg.aliases_v2 {
            return 0.0;
        }
        let mut ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for form in self.lexicon.forms_for_target(&candidate.target) {
            if form.kind != FormKind::Alias || form.form == candidate.matched_form {
                continue;
            }
            if !self.text.contains(&form.form) {
                continue;
            }
            let key = form.rule_id.clone().unwrap_or_else(|| form.form.clone());
            if ids.len() < 2 {
                ids.insert(key);
            }
        }
        (ids.len() as f64 * 0.03).min(0.06)
    }

    pub(crate) fn overlaps_zone(&self, span: ByteRange) -> bool {
        overlaps_any(span, &self.zones)
    }

    pub(crate) fn span_range(&self, start: usize, end: usize) -> ByteRange {
        ByteRange::new(self.spans[start].byte_start, self.spans[end - 1].byte_end)
    }

    pub(crate) fn surface(&self, start: usize, end: usize) -> &'a str {
        let range = self.span_range(start, end);
        &self.text[range.start..range.end]
    }

    pub(crate) fn window_words(&self, start: usize, end: usize) -> Vec<&'a str> {
        self.spans[start..end].iter().map(|g| g.text).collect()
    }

    pub(crate) fn total_graphemes(&self) -> usize {
        self.spans.len()
    }

    pub(crate) fn assess(&self, span: ByteRange, target: &str) -> ContextAssessment {
        if !self.cfg.context_enabled {
            return ContextAssessment {
                support: ContextSupport::None,
                reasons: Vec::new(),
                negative: None,
            };
        }
        let key = (span.start, span.end, target.to_string());
        if let Some(existing) = self.context_cache.borrow().get(&key) {
            return existing.clone();
        }
        let assessment = if self.cfg.context_v2 {
            crate::nlp::context::assess_context_v2(
                self.text,
                span,
                target,
                self.lexicon,
                self.protected,
            )
        } else {
            assess_context(self.text, span, target, self.lexicon, self.protected)
        };
        self.context_cache
            .borrow_mut()
            .insert(key, assessment.clone());
        assessment
    }

    fn legacy_candidates(&self) -> Vec<Candidate> {
        let total_graphemes = self.total_graphemes();
        let mut candidates = Vec::new();
        for known in self.lexicon.all_known_forms() {
            let form_chars = form_graphemes(&known.form);
            let form_len = form_chars.len();
            if form_len < 2 {
                continue;
            }
            let max_len_diff = if self.cfg.extended_candidates {
                self.cfg.extended_max_len_diff
            } else {
                self.cfg.common_max_len_diff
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
                    let span_range = self.span_range(start, end);
                    if self.overlaps_zone(span_range) || self.span_truncates_recognized(span_range)
                    {
                        continue;
                    }
                    let window_slice = &self.spans[start..end];
                    let unit_distance = if self.cfg.extended_candidates {
                        let window_words = self.window_words(start, end);
                        lehmer_unit_distance(&form_chars, &window_words)
                    } else {
                        match unit_distance_bounded_spans(
                            &form_chars,
                            window_slice,
                            self.cfg.common_max_distance,
                        ) {
                            Some(d) => d,
                            None => continue,
                        }
                    };
                    if unit_distance == 0 {
                        continue;
                    }
                    let window_words = if self.cfg.extended_candidates {
                        self.window_words(start, end)
                    } else {
                        window_slice.iter().map(|g| g.text).collect()
                    };
                    let (weighted_cost, substitutions) = weighted_alignment(
                        &form_chars,
                        &window_words,
                        &known.target,
                        self.confusion,
                        self.cfg,
                    );
                    if self.cfg.extended_candidates {
                        if weighted_cost > self.cfg.extended_max_cost {
                            continue;
                        }
                    } else if unit_distance > self.cfg.common_max_distance {
                        continue;
                    }
                    let surface = self.surface(start, end).to_string();
                    let byte_start = span_range.start;
                    let byte_end = span_range.end;
                    if surface == known.form || surface == known.target {
                        continue;
                    }
                    // 个人/higher origin 的已知完整形式不产生模糊候选；项目/文档/
                    // 会话形式由显式候选通道生成且仍需完整边界与语境。
                    if known.origin == OriginKind::Personal {
                        // keep legacy behavior below
                    }
                    if !complete_ascii_edges(self.text, byte_start, byte_end, &surface) {
                        continue;
                    }
                    if self.lexicon.is_suppressed(
                        &surface,
                        &known.target,
                        known.source_alias.as_deref(),
                    ) {
                        continue;
                    }
                    let confusion_pairs: Vec<SubstitutionPair> = if self.cfg.confusion_enabled {
                        substitutions
                            .iter()
                            .filter(|pair| self.confusion.is_observed(&known.target, **pair))
                            .copied()
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let assessment = self.assess(span_range, &known.target);
                    if self.cfg.context_enabled {
                        if !self.cfg.context_v2 && assessment.negative.is_some() {
                            continue;
                        }
                        if self.cfg.require_context_support
                            && assessment.support == ContextSupport::None
                        {
                            continue;
                        }
                    }
                    let mut reasons = Vec::new();
                    reasons.push(match known.kind {
                        FormKind::Alias => format!("personal_alias_edit_distance_{unit_distance}"),
                        FormKind::Target => {
                            format!("personal_target_edit_distance_{unit_distance}")
                        }
                    });
                    for pair in &confusion_pairs {
                        reasons.push(format!("confusion_observed:{}{}", pair.0, pair.1));
                    }
                    reasons.extend(assessment.reasons.clone());
                    let mut score = base_score(self.cfg, weighted_cost)
                        + support_bonus(self.cfg, assessment.support)
                        - self.weak_context_penalty(&assessment);
                    if self.cfg.new_scoring_enabled() && score < 0.0 {
                        score = 0.0;
                    }
                    let mut candidate = Candidate::from_known(
                        byte_start,
                        byte_end,
                        surface,
                        known,
                        unit_distance,
                        weighted_cost,
                        substitutions,
                        confusion_pairs,
                        assessment.support,
                        reasons,
                        score,
                    );
                    let alias_bonus = self.alias_support_bonus(&candidate);
                    candidate.score += alias_bonus;
                    if self.cfg.new_scoring_enabled() && candidate.score > 1.0 {
                        candidate.score = 1.0;
                    }
                    if alias_bonus > 0.0 {
                        candidate
                            .reasons
                            .push("alias_support_independent".to_string());
                    }
                    candidate.related_rules = self.alias_related_rules(&candidate);
                    candidates.push(candidate);
                }
            }
        }
        candidates
    }
}

/// Generate and score all candidates for one text without selecting them.
pub fn generate_candidates(
    text: &str,
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    protected: &[ProtectedSpan],
    cfg: &SuggestionConfig,
) -> Vec<Candidate> {
    generate_candidates_with_technical_dictionary(text, lexicon, confusion, protected, cfg, None)
}

pub(crate) fn generate_candidates_with_technical_dictionary(
    text: &str,
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    protected: &[ProtectedSpan],
    cfg: &SuggestionConfig,
    technical: Option<&crate::nlp::technical::TechnicalDictionary>,
) -> Vec<Candidate> {
    if !cfg.personal_enabled {
        return Vec::new();
    }
    let ctx = RequestContext::new(text, lexicon, confusion, protected, cfg);
    let mut candidates = ctx.legacy_candidates();
    candidates.extend(crate::nlp::normalization::generate_candidates(&ctx));
    candidates.extend(crate::nlp::phonetic::generate_candidates(&ctx));
    candidates.extend(crate::nlp::spelling::generate_candidates(&ctx));
    candidates.extend(crate::nlp::experience::generate_candidates(&ctx));
    if ctx.cfg.technical_enabled {
        match technical {
            Some(dictionary) => candidates.extend(
                crate::nlp::technical::generate_candidates_with_dictionary(&ctx, dictionary),
            ),
            None => candidates.extend(crate::nlp::technical::generate_candidates(&ctx)),
        }
    }
    candidates
}

pub(crate) fn cmp_score_desc(a: &Candidate, b: &Candidate) -> Ordering {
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
    // 若存在严格更长的完整候选区间，丢弃被截断的短窗（包括长度 ±1
    // 滑窗造成的截断），避免短窗绕过抑制、吞入相邻文字或在完整词并列
    // 弃答时泄漏一个第三目标的截断建议。
    let mut filtered: Vec<&Candidate> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let contained = candidates.iter().any(|other| {
            (other.start, other.end) != (candidate.start, candidate.end)
                && other.start <= candidate.start
                && other.end >= candidate.end
                && (other.start < candidate.start || other.end > candidate.end)
        });
        if !contained {
            filtered.push(candidate);
        }
    }
    // Dedupe same span+target, keeping the best-scored form deterministically.
    let mut by_span_target: BTreeMap<(usize, usize, String), Candidate> = BTreeMap::new();
    for candidate in filtered {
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
    if cfg.new_scoring_enabled() {
        accepted.sort_by(|a, b| {
            a.start
                .cmp(&b.start)
                .then_with(|| a.end.cmp(&b.end))
                .then_with(|| a.target.cmp(&b.target))
        });
    } else {
        accepted.sort_by(cmp_score_desc);
    }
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
            related_rules: if cfg.aliases_v2 || candidate.origin != OriginKind::Personal {
                candidate.related_rules
            } else {
                Vec::new()
            },
            origin_kind: if cfg.aliases_v2
                || candidate.origin != OriginKind::Personal
                || cfg.context_v2
                || cfg.technical_enabled
            {
                Some(candidate.origin.as_str().to_string())
            } else {
                None
            },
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
    suggest_with_protected_and_technical(text, lexicon, confusion, protected, cfg, None)
}

pub fn suggest_with_protected_and_technical(
    text: &str,
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    protected: &[ProtectedSpan],
    cfg: &SuggestionConfig,
    technical: Option<&crate::nlp::technical::TechnicalDictionary>,
) -> SuggestionOutcome {
    let candidates = generate_candidates_with_technical_dictionary(
        text, lexicon, confusion, protected, cfg, technical,
    );
    let suggestions = select_suggestions(&candidates, cfg);
    SuggestionOutcome {
        suggestions,
        candidates,
    }
}

pub fn suggest_with_technical(
    text: &str,
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    cfg: &SuggestionConfig,
    technical: Option<&crate::nlp::technical::TechnicalDictionary>,
) -> SuggestionOutcome {
    let protected = find_protected_spans(text);
    suggest_with_protected_and_technical(text, lexicon, confusion, &protected, cfg, technical)
}
