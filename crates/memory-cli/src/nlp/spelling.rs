#![allow(clippy::needless_range_loop)]
use std::collections::BTreeMap;

use crate::nlp::config::SuggestionConfig;
use crate::nlp::context::{complete_ascii_edges, ContextSupport};
use crate::nlp::personal::KnownForm;
use crate::nlp::ranking::{base_score, support_bonus, Candidate, RequestContext};

pub const SPELLING_MIN_LEN: usize = 5;

/// Eligible spelling identifier: complete ASCII technical word (letters,
/// digits and common identifier punctuation), at least five characters and at
/// least one ASCII letter. Chinese, combining graphemes and mixed strings are
/// deliberately outside this channel.
pub fn is_spelling_word(text: &str) -> bool {
    if text.len() < SPELLING_MIN_LEN || !text.is_ascii() {
        return false;
    }
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'))
        && text.chars().any(|c| c.is_ascii_alphabetic())
}

pub fn normalized_similarity(distance: usize, a_len: usize, b_len: usize) -> f64 {
    let max_len = a_len.max(b_len);
    if max_len == 0 {
        return 0.0;
    }
    1.0 - distance as f64 / max_len as f64
}

#[cfg(feature = "spelling")]
pub fn levenshtein_distance(a: &str, b: &str) -> usize {
    rapidfuzz::distance::levenshtein::distance(a.chars(), b.chars())
}

#[cfg(not(feature = "spelling"))]
pub fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        dp[i][0] = i;
    }
    for j in 0..=b.len() {
        dp[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let sub = dp[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            dp[i][j] = sub.min(dp[i - 1][j] + 1).min(dp[i][j - 1] + 1);
        }
    }
    dp[a.len()][b.len()]
}

fn context_reason(support: ContextSupport) -> Option<&'static str> {
    match support {
        ContextSupport::None => None,
        ContextSupport::Technical => Some("context_technical_template"),
        ContextSupport::StrongTarget => Some("context_strong_target"),
    }
}

fn spelling_cost(distance: usize, a_len: usize, b_len: usize, cfg: &SuggestionConfig) -> f64 {
    if cfg.spelling_similarity_cost {
        let similarity = normalized_similarity(distance, a_len, b_len);
        (1.0 - similarity) * 2.0
    } else {
        1.0
    }
}

/// Independent spelling recall channel. Existing weighted alignment and
/// confusion evidence remain in the legacy path; this channel only compares a
/// complete ASCII identifier window against known Latin forms.
pub(crate) fn generate_candidates(ctx: &RequestContext<'_>) -> Vec<Candidate> {
    if !ctx.cfg.enhancements.spelling || !cfg!(feature = "spelling") {
        return Vec::new();
    }
    let max_distance = ctx.cfg.spelling_max_distance.min(2);
    let mut buckets: BTreeMap<usize, Vec<&KnownForm>> = BTreeMap::new();
    for known in ctx.lexicon.all_known_forms() {
        if !is_spelling_word(&known.form) {
            continue;
        }
        let form_len = known.form.chars().count();
        buckets.entry(form_len).or_default().push(known);
    }
    if buckets.is_empty() {
        return Vec::new();
    }
    let total = ctx.total_graphemes();
    let mut candidates = Vec::new();
    for (form_len, forms) in buckets {
        let min_window = form_len.saturating_sub(max_distance).max(SPELLING_MIN_LEN);
        let max_window = (form_len + max_distance).min(total);
        if min_window > max_window {
            continue;
        }
        for window_len in min_window..=max_window {
            if window_len > total {
                continue;
            }
            for start in 0..=(total - window_len) {
                let end = start + window_len;
                let span_range = ctx.span_range(start, end);
                if ctx.overlaps_zone(span_range) {
                    continue;
                }
                let surface = ctx.surface(start, end);
                if !is_spelling_word(surface) {
                    continue;
                }
                if !complete_ascii_edges(ctx.text, span_range.start, span_range.end, surface) {
                    continue;
                }
                for known in &forms {
                    if surface == known.form || surface == known.target {
                        continue;
                    }
                    // A known word embedded in a longer identifier is nested,
                    // not a typo; reject it before computing a distance.
                    if surface.contains(&known.form) {
                        continue;
                    }
                    let distance = levenshtein_distance(&known.form, surface);
                    if distance == 0 || distance > max_distance {
                        continue;
                    }
                    let similarity =
                        normalized_similarity(distance, known.form.chars().count(), window_len);
                    if similarity < ctx.cfg.spelling_min_similarity {
                        continue;
                    }
                    if ctx.lexicon.is_suppressed(
                        surface,
                        &known.target,
                        known.source_alias.as_deref(),
                    ) {
                        continue;
                    }
                    let assessment = ctx.assess(span_range, &known.target);
                    if ctx.cfg.context_enabled {
                        if assessment.negative.is_some() {
                            continue;
                        }
                        if ctx.cfg.require_context_support
                            && assessment.support == ContextSupport::None
                        {
                            continue;
                        }
                    }
                    let mut reasons = vec![format!("spelling_levenshtein_{distance}")];
                    if let Some(reason) = context_reason(assessment.support) {
                        reasons.push(reason.to_string());
                    }
                    let cost =
                        spelling_cost(distance, known.form.chars().count(), window_len, ctx.cfg);
                    let score =
                        base_score(ctx.cfg, cost) + support_bonus(ctx.cfg, assessment.support);
                    candidates.push(Candidate {
                        start: span_range.start,
                        end: span_range.end,
                        surface: surface.to_string(),
                        target: known.target.clone(),
                        matched_form: known.form.clone(),
                        matched_kind: known.kind,
                        source_alias: known.source_alias.clone(),
                        unit_distance: distance,
                        weighted_cost: cost,
                        substitutions: Vec::new(),
                        confusion_pairs: Vec::new(),
                        support: assessment.support,
                        reasons,
                        score,
                    });
                }
            }
        }
    }
    candidates
}

pub fn spelling_config() -> SuggestionConfig {
    let mut cfg = SuggestionConfig::default();
    cfg.enhancements.spelling = cfg!(feature = "spelling");
    cfg
}
