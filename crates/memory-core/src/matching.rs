use serde::{Deserialize, Serialize};

use crate::boundary::{
    grapheme_count, is_identifier_char, line_at, looks_like_command, looks_like_parameter,
    looks_like_path, looks_like_secret, looks_like_url, token_at,
};
use crate::model::{AppliedRef, ByteRange};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveRule {
    pub rule_id: String,
    pub revision: u64,
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corrected {
    pub text: String,
    pub applied: Vec<AppliedRef>,
}

struct Candidate<'a> {
    start: usize,
    end: usize,
    rule: &'a ActiveRule,
}

/// Apply active rules once, over the original text only.
///
/// - All exact matches on the original text are collected first.
/// - English/ASCII identifier edges require complete identifier boundaries.
/// - At the same start the longest match wins; overlapping matches that start
///   later are skipped.
/// - Replacements are assembled in one pass from original byte positions, so
///   replacement output is never matched recursively.
pub fn correct(text: &str, rules: &[ActiveRule]) -> Corrected {
    let mut candidates: Vec<Candidate<'_>> = Vec::new();
    for rule in rules {
        if rule.source.is_empty() || rule.source == rule.target {
            continue;
        }
        // Single graphemes (including 狗/Go-style ambiguous mappings) may be
        // reviewed but never become a global automatic replacement.
        if grapheme_count(&rule.source) <= 1 {
            continue;
        }
        for (start, _) in text.match_indices(&rule.source) {
            let end = start + rule.source.len();
            if !has_complete_boundary(text, start, end, &rule.source) {
                continue;
            }
            if is_protected_occurrence(text, start, end) {
                continue;
            }
            candidates.push(Candidate { start, end, rule });
        }
    }

    candidates.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| b.end.cmp(&a.end))
            .then_with(|| a.rule.rule_id.cmp(&b.rule.rule_id))
            .then_with(|| a.rule.revision.cmp(&b.rule.revision))
    });

    let mut selected: Vec<Candidate<'_>> = Vec::new();
    let mut last_end = 0usize;
    for candidate in candidates {
        // Crossing conflicts are skipped deterministically: the earlier start
        // (or longer match at the same start) wins.
        if candidate.start < last_end {
            continue;
        }
        last_end = candidate.end;
        selected.push(candidate);
    }

    let mut out = String::with_capacity(text.len());
    let mut applied = Vec::with_capacity(selected.len());
    let mut cursor = 0usize;
    for candidate in selected {
        out.push_str(&text[cursor..candidate.start]);
        let display_start = out.len();
        out.push_str(&candidate.rule.target);
        let display_end = out.len();
        applied.push(AppliedRef {
            occurrence_id: format!(
                "occ-{}-{}-{}",
                candidate.rule.rule_id, candidate.start, candidate.end
            ),
            rule_id: candidate.rule.rule_id.clone(),
            revision: candidate.rule.revision,
            from: candidate.rule.source.clone(),
            to: candidate.rule.target.clone(),
            source_bytes: ByteRange::new(candidate.start, candidate.end),
            display_bytes: ByteRange::new(display_start, display_end),
        });
        cursor = candidate.end;
    }
    out.push_str(&text[cursor..]);

    Corrected { text: out, applied }
}

fn is_protected_occurrence(text: &str, start: usize, end: usize) -> bool {
    let range = ByteRange::new(start, end);
    let token = token_at(text, range);
    let line = line_at(text, range);
    looks_like_path(token)
        || looks_like_url(token)
        || looks_like_secret(token)
        || looks_like_parameter(token)
        || looks_like_parameter(line)
        || looks_like_command(line)
        || looks_like_secret(line)
}

fn has_complete_boundary(text: &str, start: usize, end: usize, source: &str) -> bool {
    let starts_ident = source
        .chars()
        .next()
        .map(is_identifier_char)
        .unwrap_or(false);
    let ends_ident = source
        .chars()
        .next_back()
        .map(is_identifier_char)
        .unwrap_or(false);
    if starts_ident {
        if let Some(prev) = text[..start].chars().next_back() {
            if is_identifier_char(prev) {
                return false;
            }
        }
    }
    if ends_ident {
        if let Some(next) = text[end..].chars().next() {
            if is_identifier_char(next) {
                return false;
            }
        }
    }
    true
}
