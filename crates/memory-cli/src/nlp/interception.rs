use memory_core::boundary::grapheme_count;
use memory_core::{correct, AppliedRef, ByteRange};
use serde::Serialize;

use crate::nlp::personal::PersonalLexicon;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RuleRisk {
    pub rule_id: String,
    pub revision: u64,
    pub source_bytes: ByteRange,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CorrectionOutcome {
    pub text: String,
    pub applied: Vec<AppliedRef>,
    pub warnings: Vec<RuleRisk>,
    pub interceptions: Vec<RuleRisk>,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// High-risk short-rule hit: a two-grapheme rule occurrence with an adjacent
/// word character on either side (e.g. 麦克 inside 麦克风). Longer rules and
/// standalone occurrences are left alone.
fn short_hit_risk(text: &str, source: &str, range: ByteRange) -> Option<&'static str> {
    if grapheme_count(source) > 2 {
        return None;
    }
    if range.start > range.end
        || range.end > text.len()
        || !text.is_char_boundary(range.start)
        || !text.is_char_boundary(range.end)
    {
        return None;
    }
    let before_word = text[..range.start]
        .chars()
        .next_back()
        .map(is_word_char)
        .unwrap_or(false);
    let after_word = text[range.end..]
        .chars()
        .next()
        .map(is_word_char)
        .unwrap_or(false);
    if before_word || after_word {
        Some("short_rule_inside_longer_word")
    } else {
        None
    }
}

/// Apply active rules with two simulation layers:
/// - manually confirmed / unknown-origin active rules keep exact behavior; risky
///   short hits add a warning only;
/// - auto-active rules at their current revision have risky short hits
///   intercepted before output and `applied` are rebuilt, with display offsets
///   recomputed for the remaining applied rules.
pub fn apply_with_interception(text: &str, lexicon: &PersonalLexicon) -> CorrectionOutcome {
    let corrected = correct(text, &lexicon.active_rules);
    let mut warnings = Vec::new();
    let mut interceptions = Vec::new();
    let mut kept: Vec<AppliedRef> = Vec::new();
    for applied in corrected.applied {
        let rule = lexicon
            .rules
            .iter()
            .find(|rule| rule.id == applied.rule_id && rule.revision == applied.revision);
        let is_auto = rule
            .map(|rule| rule.is_auto_at_current_revision())
            .unwrap_or(false);
        let risk = short_hit_risk(text, &applied.from, applied.source_bytes);
        match (is_auto, risk) {
            (true, Some(reason)) => {
                interceptions.push(RuleRisk {
                    rule_id: applied.rule_id.clone(),
                    revision: applied.revision,
                    source_bytes: applied.source_bytes,
                    reason: reason.to_string(),
                });
            }
            (false, Some(reason)) => {
                warnings.push(RuleRisk {
                    rule_id: applied.rule_id.clone(),
                    revision: applied.revision,
                    source_bytes: applied.source_bytes,
                    reason: reason.to_string(),
                });
                kept.push(applied);
            }
            (_, None) => kept.push(applied),
        }
    }
    // Rebuild output and display offsets from the kept original-text ranges.
    kept.sort_by(|a, b| {
        a.source_bytes
            .start
            .cmp(&b.source_bytes.start)
            .then_with(|| b.source_bytes.end.cmp(&a.source_bytes.end))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
            .then_with(|| a.revision.cmp(&b.revision))
    });
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut rebuilt = Vec::with_capacity(kept.len());
    for mut applied in kept {
        let start = applied.source_bytes.start;
        let end = applied.source_bytes.end;
        if start < cursor || end > text.len() {
            continue;
        }
        out.push_str(&text[cursor..start]);
        let display_start = out.len();
        out.push_str(&applied.to);
        let display_end = out.len();
        applied.display_bytes = ByteRange::new(display_start, display_end);
        cursor = end;
        rebuilt.push(applied);
    }
    out.push_str(&text[cursor..]);
    CorrectionOutcome {
        text: out,
        applied: rebuilt,
        warnings,
        interceptions,
    }
}
