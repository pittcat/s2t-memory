use std::collections::{BTreeMap, BTreeSet};

use memory_core::boundary::is_identifier_char;

use crate::nlp::config::SuggestionConfig;
use crate::nlp::context::{complete_ascii_edges, ContextSupport};
use crate::nlp::personal::KnownForm;
use crate::nlp::ranking::{base_score, form_graphemes, support_bonus, Candidate, RequestContext};

/// Fold only fullwidth ASCII letters and digits. Fullwidth punctuation, spaces,
/// circled digits and compatibility ligatures are deliberately left untouched.
pub fn width_fold_char(c: char) -> char {
    let code = c as u32;
    match code {
        0xFF10..=0xFF19 | 0xFF21..=0xFF3A | 0xFF41..=0xFF5A => {
            char::from_u32(code - 0xFEE0).unwrap_or(c)
        }
        _ => c,
    }
}

#[cfg(feature = "unicode")]
pub fn comparison_key(text: &str, fold_width: bool) -> String {
    use unicode_normalization::UnicodeNormalization;
    let nfc: String = text.nfc().collect();
    if fold_width {
        nfc.chars().map(width_fold_char).collect()
    } else {
        nfc
    }
}

#[cfg(not(feature = "unicode"))]
pub fn comparison_key(text: &str, _fold_width: bool) -> String {
    text.to_string()
}

#[cfg(feature = "unicode")]
fn nfc_string(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.nfc().collect()
}

#[cfg(not(feature = "unicode"))]
fn nfc_string(text: &str) -> String {
    text.to_string()
}

fn normalized_neighbor_is_identifier(grapheme: &str, fold_width: bool, from_end: bool) -> bool {
    let key = comparison_key(grapheme, fold_width);
    let neighbor = if from_end {
        key.chars().next_back()
    } else {
        key.chars().next()
    };
    neighbor.map(is_identifier_char).unwrap_or(false)
}

fn normalized_edges_ok(
    ctx: &RequestContext<'_>,
    start_idx: usize,
    end_idx: usize,
    byte_start: usize,
    byte_end: usize,
    surface: &str,
    key: &str,
) -> bool {
    if !complete_ascii_edges(ctx.text, byte_start, byte_end, surface) {
        return false;
    }
    let fold_width = ctx.cfg.unicode_width_fold;
    let first_identifier = key.chars().next().map(is_identifier_char).unwrap_or(false);
    let last_identifier = key
        .chars()
        .next_back()
        .map(is_identifier_char)
        .unwrap_or(false);
    if first_identifier && start_idx > 0 {
        let prev = ctx.spans[start_idx - 1].text;
        if normalized_neighbor_is_identifier(prev, fold_width, false) {
            return false;
        }
    }
    if last_identifier && end_idx < ctx.spans.len() {
        let next = ctx.spans[end_idx].text;
        if normalized_neighbor_is_identifier(next, fold_width, true) {
            return false;
        }
    }
    true
}

fn context_reason(support: ContextSupport) -> Option<&'static str> {
    match support {
        ContextSupport::None => None,
        ContextSupport::Technical => Some("context_technical_template"),
        ContextSupport::StrongTarget => Some("context_strong_target"),
    }
}

/// Compare normalized grapheme windows against normalized known forms.
///
/// Windows are always enumerated on the original grapheme table and mapped back
/// to the full original byte range, so the source slice is exactly the original
/// text and cannot split an extended grapheme cluster. Keys are used only for
/// this in-request comparison and are never written back or persisted.
pub(crate) fn generate_candidates(ctx: &RequestContext<'_>) -> Vec<Candidate> {
    if !ctx.cfg.enhancements.unicode || !cfg!(feature = "unicode") {
        return Vec::new();
    }
    let fold_width = ctx.cfg.unicode_width_fold;
    let mut by_key: BTreeMap<String, Vec<&KnownForm>> = BTreeMap::new();
    let mut lengths: BTreeSet<usize> = BTreeSet::new();
    for known in ctx.lexicon.all_known_forms() {
        if known.form.is_empty() {
            continue;
        }
        let grapheme_len = form_graphemes(&known.form).len();
        if grapheme_len < 2 {
            continue;
        }
        let key = comparison_key(&known.form, fold_width);
        if key.is_empty() {
            continue;
        }
        lengths.insert(grapheme_len);
        by_key.entry(key).or_default().push(known);
    }
    if by_key.is_empty() {
        return Vec::new();
    }
    let total = ctx.total_graphemes();
    let mut candidates = Vec::new();
    for window_len in lengths {
        if window_len > total {
            continue;
        }
        for start in 0..=(total - window_len) {
            let end = start + window_len;
            let span_range = ctx.span_range(start, end);
            if ctx.overlaps_zone(span_range) {
                continue;
            }
            // Map the whole normalized window back to its complete original
            // grapheme slice. A normalized key is never used to produce a
            // partial or non-unique write-back range.
            let surface = ctx.surface(start, end);
            let key = comparison_key(surface, fold_width);
            let Some(forms) = by_key.get(&key) else {
                continue;
            };
            for known in forms {
                if surface == known.form || surface == known.target {
                    continue;
                }
                if !normalized_edges_ok(
                    ctx,
                    start,
                    end,
                    span_range.start,
                    span_range.end,
                    surface,
                    &key,
                ) {
                    continue;
                }
                let form_key = comparison_key(&known.form, fold_width);
                let source_alias = known.source_alias.as_deref();
                let normalized_alias = source_alias.map(|alias| comparison_key(alias, fold_width));
                if ctx.lexicon.is_suppressed_normalized(
                    surface,
                    &key,
                    &known.target,
                    source_alias,
                    normalized_alias.as_deref(),
                ) {
                    continue;
                }
                let assessment = ctx.assess(span_range, &known.target);
                if ctx.cfg.context_enabled {
                    if assessment.negative.is_some() {
                        continue;
                    }
                    if ctx.cfg.require_context_support && assessment.support == ContextSupport::None
                    {
                        continue;
                    }
                }
                let mut reasons = Vec::new();
                let surface_nfc = nfc_string(surface);
                let form_nfc = nfc_string(&known.form);
                if surface_nfc != surface || form_nfc != known.form {
                    reasons.push("unicode_nfc_equivalent".to_string());
                }
                if key != surface_nfc || form_key != form_nfc {
                    reasons.push("unicode_width_fold_equivalent".to_string());
                }
                if reasons.is_empty() {
                    reasons.push("unicode_equivalent".to_string());
                }
                if let Some(reason) = context_reason(assessment.support) {
                    reasons.push(reason.to_string());
                }
                let score = base_score(ctx.cfg, 0.0) + support_bonus(ctx.cfg, assessment.support);
                candidates.push(Candidate {
                    start: span_range.start,
                    end: span_range.end,
                    surface: surface.to_string(),
                    target: known.target.clone(),
                    matched_form: known.form.clone(),
                    matched_kind: known.kind,
                    source_alias: known.source_alias.clone(),
                    unit_distance: 0,
                    weighted_cost: 0.0,
                    substitutions: Vec::new(),
                    confusion_pairs: Vec::new(),
                    support: assessment.support,
                    reasons,
                    score,
                });
            }
        }
    }
    candidates
}

/// Helper used by tests and replay experiments to build a config with the
/// normalization channel enabled.
pub fn unicode_config(fold_width: bool) -> SuggestionConfig {
    let mut cfg = SuggestionConfig::default();
    cfg.enhancements.unicode = cfg!(feature = "unicode");
    cfg.unicode_width_fold = fold_width;
    cfg
}
