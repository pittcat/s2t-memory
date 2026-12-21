use memory_core::boundary::{
    contains_cjk, contains_negation, contains_numeric, grapheme_count, has_camel_boundary,
    is_ascii_term_char, is_cjk, is_latin_term, is_whitespace_only, looks_like_command,
    looks_like_parameter, looks_like_path, looks_like_secret, looks_like_url, token_at,
};
use memory_core::diff::{diff_raw, validate_side, verify_reconstruction};
use memory_core::model::DecisionKind;
use memory_core::protection::protected_reason_for_ranges;
use memory_core::{
    find_protected_spans, ByteRange, CoreError, DecisionRange, ProtectedSpan, RawChange,
};

use crate::segment::{grapheme_boundaries, validate_tokens, SegmentToken, Segmenter};
use crate::Lexicon;

pub const MAX_EXPANSION_GRAPHEMES_PER_SIDE: usize = 16;
pub const MAX_SCHEMES_PER_CHANGE: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    A,
    B,
    C,
    D,
    E,
}

impl Variant {
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "a" => Some(Self::A),
            "b" => Some(Self::B),
            "c" => Some(Self::C),
            "d" => Some(Self::D),
            "e" => Some(Self::E),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
        }
    }

    pub fn needs_segmenter(self) -> bool {
        matches!(self, Self::C | Self::D | Self::E)
    }

    pub fn uses_lexicon_confirmation(self) -> bool {
        matches!(self, Self::C | Self::D | Self::E)
    }
}

#[derive(Debug, Clone)]
pub struct AlignedDecision {
    pub change_ids: Vec<usize>,
    pub kind: DecisionKind,
    pub from: Option<String>,
    pub to: Option<String>,
    pub reason: String,
    pub before_range: ByteRange,
    pub after_range: ByteRange,
    pub protected: bool,
    pub boundary_confirmed: bool,
}

#[derive(Debug, Clone)]
pub struct VariantAnalysis {
    pub raw_changes: Vec<RawChange>,
    pub decisions: Vec<AlignedDecision>,
}

#[derive(Debug, Clone)]
struct CandidatePair {
    before: ByteRange,
    after: ByteRange,
    score: i32,
    boundary_confirmed: bool,
}

fn range_conflicts(a: ByteRange, b: ByteRange) -> bool {
    if a.is_empty() && b.is_empty() {
        a.start == b.start
    } else if a.is_empty() {
        b.start <= a.start && a.start <= b.end
    } else if b.is_empty() {
        a.start <= b.start && b.start <= a.end
    } else {
        a.overlaps(b)
    }
}

fn conflicts_other_changes(
    raw: &[RawChange],
    idx: usize,
    before: ByteRange,
    after: ByteRange,
) -> bool {
    raw.iter().enumerate().any(|(other_idx, change)| {
        other_idx != idx
            && (range_conflicts(before, change.before_bytes)
                || range_conflicts(after, change.after_bytes))
    })
}

fn overlaps_protected(range: ByteRange, spans: &[ProtectedSpan]) -> bool {
    spans.iter().any(|span| span.range.overlaps(range))
}

fn slice(text: &str, range: ByteRange) -> Option<&str> {
    if range.start > range.end || range.end > text.len() {
        return None;
    }
    if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return None;
    }
    text.get(range.as_range())
}

fn is_valid_range(
    text: &str,
    range: ByteRange,
    boundaries: &std::collections::BTreeSet<usize>,
) -> bool {
    range.start <= range.end
        && range.end <= text.len()
        && text.is_char_boundary(range.start)
        && text.is_char_boundary(range.end)
        && boundaries.contains(&range.start)
        && boundaries.contains(&range.end)
}

#[allow(clippy::too_many_arguments)]
fn valid_expansion(
    before: &str,
    after: &str,
    raw: &RawChange,
    idx: usize,
    raw_changes: &[RawChange],
    cand_before: ByteRange,
    cand_after: ByteRange,
    before_spans: &[ProtectedSpan],
    after_spans: &[ProtectedSpan],
    before_boundaries: &std::collections::BTreeSet<usize>,
    after_boundaries: &std::collections::BTreeSet<usize>,
) -> bool {
    if cand_before.start > raw.before_bytes.start
        || cand_before.end < raw.before_bytes.end
        || cand_after.start > raw.after_bytes.start
        || cand_after.end < raw.after_bytes.end
    {
        return false;
    }
    if !is_valid_range(before, cand_before, before_boundaries)
        || !is_valid_range(after, cand_after, after_boundaries)
    {
        return false;
    }
    let expanded = cand_before != raw.before_bytes || cand_after != raw.after_bytes;
    if expanded {
        // Crossing a protected region rejects the expansion scheme; the raw
        // boundary remains available and protection classification still runs.
        if overlaps_protected(cand_before, before_spans)
            || overlaps_protected(cand_after, after_spans)
        {
            return false;
        }
    }
    if conflicts_other_changes(raw_changes, idx, cand_before, cand_after) {
        return false;
    }
    let Some(prefix_b) = slice(
        before,
        ByteRange::new(cand_before.start, raw.before_bytes.start),
    ) else {
        return false;
    };
    let Some(prefix_a) = slice(
        after,
        ByteRange::new(cand_after.start, raw.after_bytes.start),
    ) else {
        return false;
    };
    let Some(suffix_b) = slice(
        before,
        ByteRange::new(raw.before_bytes.end, cand_before.end),
    ) else {
        return false;
    };
    let Some(suffix_a) = slice(after, ByteRange::new(raw.after_bytes.end, cand_after.end)) else {
        return false;
    };
    if prefix_b != prefix_a || suffix_b != suffix_a {
        return false;
    }
    if grapheme_count(prefix_b) > MAX_EXPANSION_GRAPHEMES_PER_SIDE
        || grapheme_count(suffix_b) > MAX_EXPANSION_GRAPHEMES_PER_SIDE
    {
        return false;
    }
    true
}

fn technical_ascii_token(extension: &str) -> bool {
    let trimmed = extension.trim_matches([' ', '\t']);
    if trimmed.is_empty() {
        return false;
    }
    // Require the token to be ASCII term characters and start with an
    // uppercase letter (VS, Google, Sublime, OBS, OS). This avoids swallowing
    // ordinary lowercase English words such as "use" as term context.
    trimmed.chars().all(is_ascii_term_char)
        && trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
}

/// B: enhanced alignment with shared ASCII token/space context only. No
/// tokenizer or dictionary is used.
fn enhanced_expansion(
    before: &str,
    after: &str,
    raw: &RawChange,
    idx: usize,
    raw_changes: &[RawChange],
    before_spans: &[ProtectedSpan],
    after_spans: &[ProtectedSpan],
) -> (ByteRange, ByteRange, bool) {
    let raw_b = raw.before_bytes;
    let raw_a = raw.after_bytes;
    let before_boundaries = grapheme_boundaries(before);
    let after_boundaries = grapheme_boundaries(after);
    if !valid_expansion(
        before,
        after,
        raw,
        idx,
        raw_changes,
        raw_b,
        raw_a,
        before_spans,
        after_spans,
        &before_boundaries,
        &after_boundaries,
    ) {
        return (raw_b, raw_a, false);
    }
    let mut b = raw_b;
    let mut a = raw_a;
    // Extend backward over horizontal separator spaces and one shared ASCII
    // token immediately before the change (e.g. `VS 科德` -> `VS Code`).
    let mut nb = b.start;
    let mut na = a.start;
    let mut consumed_space = false;
    let mut consumed = 0usize;
    loop {
        if nb == 0 || na == 0 {
            break;
        }
        let Some(bc) = before[..nb].chars().next_back() else {
            break;
        };
        let Some(ac) = after[..na].chars().next_back() else {
            break;
        };
        if bc != ac {
            break;
        }
        if !consumed_space {
            if bc == ' ' || bc == '\t' {
                if consumed + grapheme_count(bc.encode_utf8(&mut [0; 4]))
                    > MAX_EXPANSION_GRAPHEMES_PER_SIDE
                {
                    break;
                }
                nb -= bc.len_utf8();
                na -= ac.len_utf8();
                consumed_space = true;
                consumed += 1;
                continue;
            }
            if is_ascii_term_char(bc) {
                consumed_space = true;
                consumed += 1;
                nb -= bc.len_utf8();
                na -= ac.len_utf8();
                continue;
            }
            break;
        } else {
            if is_ascii_term_char(bc) {
                if consumed + 1 > MAX_EXPANSION_GRAPHEMES_PER_SIDE {
                    break;
                }
                consumed += 1;
                nb -= bc.len_utf8();
                na -= ac.len_utf8();
                continue;
            }
            // Stop once we walked back across one token.
            break;
        }
    }
    if nb < b.start {
        let ext = &before[nb..b.start];
        if technical_ascii_token(ext) {
            let cand_b = ByteRange::new(nb, b.end);
            let cand_a = ByteRange::new(na, a.end);
            if valid_expansion(
                before,
                after,
                raw,
                idx,
                raw_changes,
                cand_b,
                cand_a,
                before_spans,
                after_spans,
                &before_boundaries,
                &after_boundaries,
            ) {
                b = cand_b;
                a = cand_a;
            }
        }
    }
    // Extend forward over horizontal spaces and one shared ASCII token.
    let mut eb = b.end;
    let mut ea = a.end;
    let mut consumed_space = false;
    let mut consumed = 0usize;
    loop {
        if eb >= before.len() || ea >= after.len() {
            break;
        }
        let Some(bc) = before[eb..].chars().next() else {
            break;
        };
        let Some(ac) = after[ea..].chars().next() else {
            break;
        };
        if bc != ac {
            break;
        }
        if !consumed_space {
            if bc == ' ' || bc == '\t' {
                if consumed + 1 > MAX_EXPANSION_GRAPHEMES_PER_SIDE {
                    break;
                }
                eb += bc.len_utf8();
                ea += ac.len_utf8();
                consumed_space = true;
                consumed += 1;
                continue;
            }
            if is_ascii_term_char(bc) {
                consumed_space = true;
                consumed += 1;
                eb += bc.len_utf8();
                ea += ac.len_utf8();
                continue;
            }
            break;
        } else if is_ascii_term_char(bc) {
            if consumed + 1 > MAX_EXPANSION_GRAPHEMES_PER_SIDE {
                break;
            }
            consumed += 1;
            eb += bc.len_utf8();
            ea += ac.len_utf8();
            continue;
        } else {
            break;
        }
    }
    if eb > b.end {
        let ext = &before[b.end..eb];
        if technical_ascii_token(ext) {
            let cand_b = ByteRange::new(b.start, eb);
            let cand_a = ByteRange::new(a.start, ea);
            if valid_expansion(
                before,
                after,
                raw,
                idx,
                raw_changes,
                cand_b,
                cand_a,
                before_spans,
                after_spans,
                &before_boundaries,
                &after_boundaries,
            ) {
                b = cand_b;
                a = cand_a;
            }
        }
    }
    (b, a, false)
}

fn covering_token(tokens: &[SegmentToken], range: ByteRange) -> Option<SegmentToken> {
    if range.is_empty() {
        return None;
    }
    let mut start: Option<usize> = None;
    let mut end: Option<usize> = None;
    for token in tokens {
        if token.byte_end > range.start && token.byte_start < range.end {
            start = Some(
                start
                    .map(|s| s.min(token.byte_start))
                    .unwrap_or(token.byte_start),
            );
            end = Some(end.map(|e| e.max(token.byte_end)).unwrap_or(token.byte_end));
        }
    }
    match (start, end) {
        (Some(s), Some(e)) => Some(SegmentToken {
            byte_start: s,
            byte_end: e,
        }),
        _ => None,
    }
}

fn map_own_token(
    own_text: &str,
    other_text: &str,
    own_token: SegmentToken,
    own_raw: ByteRange,
    other_raw: ByteRange,
) -> Option<(ByteRange, ByteRange)> {
    if own_token.byte_start > own_raw.start || own_token.byte_end < own_raw.end {
        return None;
    }
    let pre = own_raw.start - own_token.byte_start;
    let post = own_token.byte_end - own_raw.end;
    if other_raw.start < pre || other_raw.end + post > other_text.len() {
        return None;
    }
    let own_prefix = own_text.get(own_token.byte_start..own_raw.start)?;
    let other_prefix = other_text.get(other_raw.start - pre..other_raw.start)?;
    let own_suffix = own_text.get(own_raw.end..own_token.byte_end)?;
    let other_suffix = other_text.get(other_raw.end..other_raw.end + post)?;
    if own_prefix != other_prefix || own_suffix != other_suffix {
        return None;
    }
    Some((
        ByteRange::new(other_raw.start - pre, other_raw.end + post),
        ByteRange::new(own_token.byte_start, own_token.byte_end),
    ))
}

#[allow(clippy::too_many_arguments)]
fn token_expansion(
    before: &str,
    after: &str,
    raw: &RawChange,
    idx: usize,
    raw_changes: &[RawChange],
    before_spans: &[ProtectedSpan],
    after_spans: &[ProtectedSpan],
    segmenter: &dyn Segmenter,
    lexicon: &Lexicon,
) -> Option<(ByteRange, ByteRange, bool)> {
    let tokens_before = segmenter.tokenize(before);
    let tokens_after = segmenter.tokenize(after);
    if validate_tokens(before, &tokens_before).is_err()
        || validate_tokens(after, &tokens_after).is_err()
    {
        return None;
    }
    // Validate every token slice carefully; a mis-split dictionary that
    // returns invalid offsets falls back to B.
    for token in &tokens_before {
        let slice = before.get(token.byte_start..token.byte_end)?;
        if slice.is_empty() {
            return None;
        }
    }
    for token in &tokens_after {
        let slice = after.get(token.byte_start..token.byte_end)?;
        if slice.is_empty() {
            return None;
        }
    }
    let before_boundaries = grapheme_boundaries(before);
    let after_boundaries = grapheme_boundaries(after);
    let raw_b = raw.before_bytes;
    let raw_a = raw.after_bytes;
    let mut candidates: Vec<CandidatePair> = Vec::new();
    let mut push = |cand: Option<(ByteRange, ByteRange)>| {
        if let Some((cand_b, cand_a)) = cand {
            if valid_expansion(
                before,
                after,
                raw,
                idx,
                raw_changes,
                cand_b,
                cand_a,
                before_spans,
                after_spans,
                &before_boundaries,
                &after_boundaries,
            ) {
                candidates.push(CandidatePair {
                    before: cand_b,
                    after: cand_a,
                    score: 0,
                    boundary_confirmed: false,
                });
            }
        }
    };
    push(Some((raw_b, raw_a)));
    let before_token = covering_token(&tokens_before, raw_b);
    let after_token = covering_token(&tokens_after, raw_a);
    let before_mapped = before_token.and_then(|token| {
        map_own_token(before, after, token, raw_b, raw_a).map(|(other, own)| (own, other))
    });
    let after_mapped =
        after_token.and_then(|token| map_own_token(after, before, token, raw_a, raw_b));
    push(before_mapped);
    push(after_mapped);
    if let (Some((b1, a1)), Some((b2, a2))) = (before_mapped, after_mapped) {
        let union_b = ByteRange::new(b1.start.min(b2.start), b1.end.max(b2.end));
        let union_a = ByteRange::new(a1.start.min(a2.start), a1.end.max(a2.end));
        push(Some((union_b, union_a)));
    }
    if candidates.len() > MAX_SCHEMES_PER_CHANGE {
        candidates.truncate(MAX_SCHEMES_PER_CHANGE);
    }
    // Score each valid scheme by dictionary token evidence and whether a
    // complete dictionary token exactly matches the expanded boundary.
    for candidate in &mut candidates {
        let before_slice = slice(before, candidate.before).unwrap_or("");
        let after_slice = slice(after, candidate.after).unwrap_or("");
        let before_dictionary = lexicon.entries.iter().any(|(word, _)| word == before_slice);
        let after_dictionary = lexicon.entries.iter().any(|(word, _)| word == after_slice);
        let before_tokens_contained = tokens_before
            .iter()
            .filter(|token| {
                token.byte_start >= candidate.before.start
                    && token.byte_end <= candidate.before.end
                    && slice(before, ByteRange::new(token.byte_start, token.byte_end))
                        .map(|text| lexicon.entries.iter().any(|(word, _)| word == text))
                        .unwrap_or(false)
            })
            .count() as i32;
        let after_tokens_contained = tokens_after
            .iter()
            .filter(|token| {
                token.byte_start >= candidate.after.start
                    && token.byte_end <= candidate.after.end
                    && slice(after, ByteRange::new(token.byte_start, token.byte_end))
                        .map(|text| lexicon.entries.iter().any(|(word, _)| word == text))
                        .unwrap_or(false)
            })
            .count() as i32;
        candidate.score = before_tokens_contained
            + after_tokens_contained
            + i32::from(before_dictionary)
            + i32::from(after_dictionary);
        candidate.boundary_confirmed = before_dictionary || after_dictionary;
    }
    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                let a_len = (a.before.len() + a.after.len()) as i64;
                let b_len = (b.before.len() + b.after.len()) as i64;
                a_len.cmp(&b_len)
            })
            .then_with(|| a.before.start.cmp(&b.before.start))
            .then_with(|| a.after.start.cmp(&b.after.start))
            .then_with(|| a.before.end.cmp(&b.before.end))
            .then_with(|| a.after.end.cmp(&b.after.end))
    });
    let best = candidates.first()?.clone();
    // Equal-score, different-boundary schemes are ambiguous; fall back to the
    // original raw boundary and let classification decide (usually skip).
    let ambiguous = candidates.iter().skip(1).any(|other| {
        other.score == best.score
            && (other.before != best.before || other.after != best.after)
            && (other.before != raw_b || other.after != raw_a)
    });
    if ambiguous {
        return Some((raw_b, raw_a, false));
    }
    Some((best.before, best.after, best.boundary_confirmed))
}

fn latin_normalization_reason(from: &str, to: &str) -> Option<&'static str> {
    if from == to || !is_latin_term(from) || !is_latin_term(to) {
        return None;
    }
    if from.eq_ignore_ascii_case(to) {
        return Some(memory_core::reasons::CASE_NORMALIZATION);
    }
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| !matches!(c, ' ' | '.' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect()
    };
    if norm(from) == norm(to) {
        return Some(memory_core::reasons::SEPARATOR_NORMALIZATION);
    }
    None
}

fn has_aligned_ascii_affix(from: &str, to: &str) -> bool {
    let shared_prefix = from
        .chars()
        .zip(to.chars())
        .take_while(|(a, b)| a == b && a.is_ascii() && is_ascii_term_char(*a))
        .count();
    if shared_prefix > 0 {
        return true;
    }
    let shared_suffix = from
        .chars()
        .rev()
        .zip(to.chars().rev())
        .take_while(|(a, b)| a == b && a.is_ascii() && is_ascii_term_char(*a))
        .count();
    shared_suffix > 0
}

fn valid_phrase_side(text: &str) -> bool {
    if text.is_empty() || text.trim() != text || text.contains('\n') || text.contains('\t') {
        return false;
    }
    if text.contains("  ") {
        return false;
    }
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || is_ascii_term_char(c) || c.is_alphanumeric())
}

fn is_safe_phrase(from: &str, to: &str) -> bool {
    let from_cjk = contains_cjk(from);
    let to_cjk = contains_cjk(to);
    let from_ascii = from.chars().any(|c| c.is_ascii());
    let to_ascii = to.chars().any(|c| c.is_ascii());
    let mixed = (from_cjk && from_ascii) || (to_cjk && to_ascii) || (from_cjk != to_cjk);
    let spaced = (from_cjk || to_cjk) && (from.contains(' ') || to.contains(' '));
    (mixed || spaced) && valid_phrase_side(from) && valid_phrase_side(to)
}

fn classify_aligned(
    before: &str,
    after: &str,
    from: &str,
    to: &str,
    before_range: ByteRange,
    after_range: ByteRange,
    boundary_confirmed: bool,
) -> (DecisionKind, String) {
    classify_aligned_with_policy(
        before,
        after,
        from,
        to,
        before_range,
        after_range,
        boundary_confirmed,
        &ReevalPolicy::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn classify_aligned_with_policy(
    before: &str,
    after: &str,
    from: &str,
    to: &str,
    before_range: ByteRange,
    after_range: ByteRange,
    boundary_confirmed: bool,
    policy: &ReevalPolicy,
) -> (DecisionKind, String) {
    let boundary_confirmed = boundary_confirmed || !policy.enforce_lexicon_confirmation;
    if (from.trim().is_empty() && to.trim().is_empty())
        || (is_whitespace_only(from) && is_whitespace_only(to))
    {
        return (
            DecisionKind::Skip,
            memory_core::reasons::WHITESPACE_ONLY.to_string(),
        );
    }
    let combined_changed = format!("{from}\n{to}");
    let token_context = format!(
        "{}\n{}",
        token_at(before, before_range),
        token_at(after, after_range)
    );
    let with_token = format!("{combined_changed}\n{token_context}");
    if looks_like_secret(&with_token) {
        return (
            DecisionKind::Skip,
            memory_core::reasons::PROTECTED_SECRET.to_string(),
        );
    }
    if looks_like_url(&with_token) {
        return (
            DecisionKind::Skip,
            memory_core::reasons::PROTECTED_URL.to_string(),
        );
    }
    if looks_like_path(&with_token) {
        return (
            DecisionKind::Skip,
            memory_core::reasons::PROTECTED_PATH.to_string(),
        );
    }
    if looks_like_command(&combined_changed) {
        return (
            DecisionKind::Skip,
            memory_core::reasons::PROTECTED_COMMAND.to_string(),
        );
    }
    if looks_like_parameter(&combined_changed) {
        return (
            DecisionKind::Skip,
            memory_core::reasons::PROTECTED_PARAMETER.to_string(),
        );
    }
    if contains_numeric(from) || contains_numeric(to) {
        return (
            DecisionKind::Skip,
            memory_core::reasons::PROTECTED_NUMBER.to_string(),
        );
    }
    if contains_negation(from) || contains_negation(to) {
        return (
            DecisionKind::Skip,
            memory_core::reasons::PROTECTED_NEGATION.to_string(),
        );
    }
    let max_graphemes = grapheme_count(from).max(grapheme_count(to));
    let max_bytes = from.len().max(to.len());
    if max_graphemes > 24 || max_bytes > 80 {
        return (
            DecisionKind::Skip,
            memory_core::reasons::LONG_REWRITE.to_string(),
        );
    }
    if before_range.is_empty() && !after_range.is_empty() {
        if after.match_indices(to).count() > 1 {
            return (
                DecisionKind::Ambiguous,
                memory_core::reasons::AMBIGUOUS_ALIGNMENT.to_string(),
            );
        }
        return (
            DecisionKind::Skip,
            memory_core::reasons::PURE_INSERT.to_string(),
        );
    }
    if !before_range.is_empty() && after_range.is_empty() {
        if before.match_indices(from).count() > 1 {
            return (
                DecisionKind::Ambiguous,
                memory_core::reasons::AMBIGUOUS_ALIGNMENT.to_string(),
            );
        }
        return (
            DecisionKind::Skip,
            memory_core::reasons::PURE_DELETE.to_string(),
        );
    }
    if grapheme_count(from) <= 1 || grapheme_count(to) <= 1 {
        return (
            DecisionKind::Skip,
            memory_core::reasons::SINGLE_GRAPHEME.to_string(),
        );
    }
    if contains_cjk(from)
        && is_latin_term(to)
        && !to.contains(' ')
        && has_camel_boundary(to)
        && grapheme_count(from) >= 4
        && !has_aligned_ascii_affix(from, to)
        && !boundary_confirmed
    {
        return (
            DecisionKind::Ambiguous,
            memory_core::reasons::AMBIGUOUS_SPLIT.to_string(),
        );
    }
    if is_latin_term(from) && is_latin_term(to) {
        if let Some(reason) = latin_normalization_reason(from, to) {
            return (DecisionKind::Candidate, reason.to_string());
        }
        if policy.allow_latin_typos {
            return (DecisionKind::Candidate, "latin_typo_term".to_string());
        }
        return (
            DecisionKind::Skip,
            memory_core::reasons::ENGLISH_TO_ENGLISH.to_string(),
        );
    }
    if contains_cjk(from) && is_latin_term(to) {
        return (
            DecisionKind::Candidate,
            memory_core::reasons::TERM_LIKE.to_string(),
        );
    }
    if policy.allow_cjk_terms && is_pure_cjk_term(from) && is_pure_cjk_term(to) {
        return (
            DecisionKind::Candidate,
            memory_core::reasons::TERM_LIKE.to_string(),
        );
    }
    if is_safe_phrase(from, to) {
        return (
            DecisionKind::Candidate,
            memory_core::reasons::TERM_PHRASE.to_string(),
        );
    }
    (
        DecisionKind::Skip,
        memory_core::reasons::NON_TERM_REPLACEMENT.to_string(),
    )
}

fn analyze_a(before: &str, after: &str) -> Result<VariantAnalysis, CoreError> {
    let detailed = memory_core::analyze_detailed(before, after, &[])?;
    let mut decisions = Vec::with_capacity(detailed.analysis.decisions.len());
    for (idx, decision) in detailed.analysis.decisions.into_iter().enumerate() {
        let range = detailed.ranges.get(idx).copied().unwrap_or(DecisionRange {
            before: ByteRange::default(),
            after: ByteRange::default(),
            protected: false,
        });
        decisions.push(AlignedDecision {
            change_ids: decision.change_ids,
            kind: decision.kind,
            from: decision.from,
            to: decision.to,
            reason: decision.reason,
            before_range: range.before,
            after_range: range.after,
            protected: range.protected,
            boundary_confirmed: false,
        });
    }
    Ok(VariantAnalysis {
        raw_changes: detailed.analysis.raw_changes,
        decisions,
    })
}

pub fn analyze_variant(
    before: &str,
    after: &str,
    variant: Variant,
    segmenter: Option<&dyn Segmenter>,
    lexicon: Option<&Lexicon>,
) -> Result<VariantAnalysis, CoreError> {
    validate_side(before, "before")?;
    validate_side(after, "after")?;
    if before == after {
        return Ok(VariantAnalysis {
            raw_changes: Vec::new(),
            decisions: Vec::new(),
        });
    }
    if variant == Variant::A {
        return analyze_a(before, after);
    }
    let raw = diff_raw(before, after)?;
    verify_reconstruction(before, after, &raw)?;
    let before_spans = find_protected_spans(before);
    let after_spans = find_protected_spans(after);
    let raw_changes = raw.clone();
    let mut decisions = Vec::with_capacity(raw.len());
    for (idx, change) in raw.iter().enumerate() {
        let (before_range, after_range, boundary_confirmed) = match variant {
            Variant::B => {
                let (b, a, confirmed) = enhanced_expansion(
                    before,
                    after,
                    change,
                    idx,
                    &raw_changes,
                    &before_spans,
                    &after_spans,
                );
                (b, a, confirmed)
            }
            Variant::C | Variant::D | Variant::E => {
                let expanded = match (segmenter, lexicon) {
                    (Some(seg), Some(lex)) => token_expansion(
                        before,
                        after,
                        change,
                        idx,
                        &raw_changes,
                        &before_spans,
                        &after_spans,
                        seg,
                        lex,
                    ),
                    _ => None,
                };
                expanded.unwrap_or_else(|| {
                    let (b, a, confirmed) = enhanced_expansion(
                        before,
                        after,
                        change,
                        idx,
                        &raw_changes,
                        &before_spans,
                        &after_spans,
                    );
                    (b, a, confirmed)
                })
            }
            Variant::A => unreachable!(),
        };
        let from = slice(before, before_range)
            .ok_or(CoreError::InvalidRange)?
            .to_string();
        let to = slice(after, after_range)
            .ok_or(CoreError::InvalidRange)?
            .to_string();
        let protected_reason =
            protected_reason_for_ranges(&before_spans, &after_spans, before_range, after_range);
        let (kind, reason, protected) = if let Some(reason) = protected_reason {
            (DecisionKind::Skip, reason.to_string(), true)
        } else {
            let (kind, reason) = classify_aligned(
                before,
                after,
                &from,
                &to,
                before_range,
                after_range,
                boundary_confirmed,
            );
            let protected = matches!(
                reason.as_str(),
                memory_core::reasons::PROTECTED_NUMBER
                    | memory_core::reasons::PROTECTED_NEGATION
                    | memory_core::reasons::PROTECTED_PARAMETER
                    | memory_core::reasons::PROTECTED_PATH
                    | memory_core::reasons::PROTECTED_URL
                    | memory_core::reasons::PROTECTED_COMMAND
                    | memory_core::reasons::PROTECTED_SECRET
                    | memory_core::reasons::PROTECTED_CODE
                    | memory_core::reasons::PROTECTED_EMAIL
            );
            (kind, reason, protected)
        };
        decisions.push(AlignedDecision {
            change_ids: vec![idx],
            kind,
            from: Some(from),
            to: Some(to),
            reason,
            before_range,
            after_range,
            protected,
            boundary_confirmed,
        });
    }
    Ok(VariantAnalysis {
        raw_changes,
        decisions,
    })
}

// ---------------------------------------------------------------------------
// Re-evaluation alignment (isolated experiment API; production behavior above
// is unchanged and continues to use the default policy).
// ---------------------------------------------------------------------------

/// Experimental policy knobs used only by the Jieba Chinese re-evaluation.
/// Production `analyze_variant` keeps `ReevalPolicy::default()`.
#[derive(Debug, Clone, Copy)]
pub struct ReevalPolicy {
    pub allow_cjk_terms: bool,
    pub allow_latin_typos: bool,
    pub enforce_lexicon_confirmation: bool,
}

impl Default for ReevalPolicy {
    fn default() -> Self {
        Self {
            allow_cjk_terms: false,
            allow_latin_typos: false,
            enforce_lexicon_confirmation: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReevalVariant {
    A,
    B,
    C,
    D,
    E,
    F,
}

impl ReevalVariant {
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "a" => Some(Self::A),
            "b" => Some(Self::B),
            "c" => Some(Self::C),
            "d" => Some(Self::D),
            "e" => Some(Self::E),
            "f" | "f-cd" | "f-ce" => Some(Self::F),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct ReevalSegmenters<'a> {
    pub primary: Option<&'a dyn Segmenter>,
    pub secondary: Option<&'a dyn Segmenter>,
}

#[derive(Debug, Clone)]
pub struct ReevalScheme {
    pub before: ByteRange,
    pub after: ByteRange,
    pub score: i32,
    pub boundary_confirmed: bool,
}

#[derive(Debug, Clone)]
pub struct ReevalTrace {
    pub raw_before: ByteRange,
    pub raw_after: ByteRange,
    pub raw_scheme_count: usize,
    pub proposed: Vec<ReevalScheme>,
    pub budget_exceeded: bool,
    pub ambiguous_fallback: bool,
    pub fallback_b: bool,
    pub selected: ReevalScheme,
}

#[derive(Debug, Clone)]
pub struct ReevalDecision {
    pub change_ids: Vec<usize>,
    pub kind: DecisionKind,
    pub from: Option<String>,
    pub to: Option<String>,
    pub reason: String,
    pub before_range: ByteRange,
    pub after_range: ByteRange,
    pub protected: bool,
    pub boundary_confirmed: bool,
    pub trace: ReevalTrace,
}

#[derive(Debug, Clone)]
pub struct ReevalAnalysis {
    pub raw_changes: Vec<RawChange>,
    pub decisions: Vec<ReevalDecision>,
}

fn is_pure_cjk_term(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_cjk) && !contains_negation(text)
}

struct TokenExpansionOutcome {
    raw_scheme_count: usize,
    proposed: Vec<CandidatePair>,
    selected: Option<CandidatePair>,
    ambiguous: bool,
    budget_exceeded: bool,
}

#[allow(clippy::too_many_arguments)]
fn token_expansion_detailed(
    before: &str,
    after: &str,
    raw: &RawChange,
    idx: usize,
    raw_changes: &[RawChange],
    before_spans: &[ProtectedSpan],
    after_spans: &[ProtectedSpan],
    segmenter: &dyn Segmenter,
    lexicon: &Lexicon,
) -> Option<TokenExpansionOutcome> {
    let tokens_before = segmenter.tokenize(before);
    let tokens_after = segmenter.tokenize(after);
    if validate_tokens(before, &tokens_before).is_err()
        || validate_tokens(after, &tokens_after).is_err()
    {
        return None;
    }
    for token in &tokens_before {
        let slice = before.get(token.byte_start..token.byte_end)?;
        if slice.is_empty() {
            return None;
        }
    }
    for token in &tokens_after {
        let slice = after.get(token.byte_start..token.byte_end)?;
        if slice.is_empty() {
            return None;
        }
    }
    let before_boundaries = grapheme_boundaries(before);
    let after_boundaries = grapheme_boundaries(after);
    let raw_b = raw.before_bytes;
    let raw_a = raw.after_bytes;
    let mut candidates: Vec<CandidatePair> = Vec::new();
    let mut push = |cand: Option<(ByteRange, ByteRange)>| {
        if let Some((cand_b, cand_a)) = cand {
            if valid_expansion(
                before,
                after,
                raw,
                idx,
                raw_changes,
                cand_b,
                cand_a,
                before_spans,
                after_spans,
                &before_boundaries,
                &after_boundaries,
            ) {
                candidates.push(CandidatePair {
                    before: cand_b,
                    after: cand_a,
                    score: 0,
                    boundary_confirmed: false,
                });
            }
        }
    };
    push(Some((raw_b, raw_a)));
    let before_token = covering_token(&tokens_before, raw_b);
    let after_token = covering_token(&tokens_after, raw_a);
    let before_mapped = before_token.and_then(|token| {
        map_own_token(before, after, token, raw_b, raw_a).map(|(other, own)| (own, other))
    });
    let after_mapped =
        after_token.and_then(|token| map_own_token(after, before, token, raw_a, raw_b));
    push(before_mapped);
    push(after_mapped);
    if let (Some((b1, a1)), Some((b2, a2))) = (before_mapped, after_mapped) {
        let union_b = ByteRange::new(b1.start.min(b2.start), b1.end.max(b2.end));
        let union_a = ByteRange::new(a1.start.min(a2.start), a1.end.max(a2.end));
        push(Some((union_b, union_a)));
    }
    let raw_scheme_count = candidates.len();
    let budget_exceeded = raw_scheme_count > MAX_SCHEMES_PER_CHANGE;
    if budget_exceeded {
        candidates.truncate(MAX_SCHEMES_PER_CHANGE);
    }
    for candidate in &mut candidates {
        let before_slice = slice(before, candidate.before).unwrap_or("");
        let after_slice = slice(after, candidate.after).unwrap_or("");
        let before_dictionary = lexicon.entries.iter().any(|(word, _)| word == before_slice);
        let after_dictionary = lexicon.entries.iter().any(|(word, _)| word == after_slice);
        let before_tokens_contained = tokens_before
            .iter()
            .filter(|token| {
                token.byte_start >= candidate.before.start
                    && token.byte_end <= candidate.before.end
                    && slice(before, ByteRange::new(token.byte_start, token.byte_end))
                        .map(|text| lexicon.entries.iter().any(|(word, _)| word == text))
                        .unwrap_or(false)
            })
            .count() as i32;
        let after_tokens_contained = tokens_after
            .iter()
            .filter(|token| {
                token.byte_start >= candidate.after.start
                    && token.byte_end <= candidate.after.end
                    && slice(after, ByteRange::new(token.byte_start, token.byte_end))
                        .map(|text| lexicon.entries.iter().any(|(word, _)| word == text))
                        .unwrap_or(false)
            })
            .count() as i32;
        candidate.score = before_tokens_contained
            + after_tokens_contained
            + i32::from(before_dictionary)
            + i32::from(after_dictionary);
        candidate.boundary_confirmed = before_dictionary || after_dictionary;
    }
    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                let a_len = (a.before.len() + a.after.len()) as i64;
                let b_len = (b.before.len() + b.after.len()) as i64;
                a_len.cmp(&b_len)
            })
            .then_with(|| a.before.start.cmp(&b.before.start))
            .then_with(|| a.after.start.cmp(&b.after.start))
            .then_with(|| a.before.end.cmp(&b.before.end))
            .then_with(|| a.after.end.cmp(&b.after.end))
    });
    let best = candidates.first().cloned();
    let ambiguous = match &best {
        Some(best) => candidates.iter().skip(1).any(|other| {
            other.score == best.score
                && (other.before != best.before || other.after != best.after)
                && (other.before != raw_b || other.after != raw_a)
        }),
        None => false,
    };
    let selected = if ambiguous {
        Some(CandidatePair {
            before: raw_b,
            after: raw_a,
            score: 0,
            boundary_confirmed: false,
        })
    } else {
        best
    };
    Some(TokenExpansionOutcome {
        raw_scheme_count,
        proposed: candidates,
        selected,
        ambiguous,
        budget_exceeded,
    })
}

fn merge_token_outcomes(
    raw_b: ByteRange,
    raw_a: ByteRange,
    first: TokenExpansionOutcome,
    second: TokenExpansionOutcome,
) -> TokenExpansionOutcome {
    use std::collections::BTreeMap;
    let mut merged: BTreeMap<(usize, usize, usize, usize), CandidatePair> = BTreeMap::new();
    for candidate in first.proposed.iter().chain(second.proposed.iter()) {
        let key = (
            candidate.before.start,
            candidate.before.end,
            candidate.after.start,
            candidate.after.end,
        );
        match merged.get_mut(&key) {
            Some(existing) => {
                existing.score = existing.score.max(candidate.score);
                existing.boundary_confirmed =
                    existing.boundary_confirmed || candidate.boundary_confirmed;
            }
            None => {
                merged.insert(key, candidate.clone());
            }
        }
    }
    let mut candidates: Vec<CandidatePair> = merged.into_values().collect();
    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                let a_len = (a.before.len() + a.after.len()) as i64;
                let b_len = (b.before.len() + b.after.len()) as i64;
                a_len.cmp(&b_len)
            })
            .then_with(|| a.before.start.cmp(&b.before.start))
            .then_with(|| a.after.start.cmp(&b.after.start))
            .then_with(|| a.before.end.cmp(&b.before.end))
            .then_with(|| a.after.end.cmp(&b.after.end))
    });
    let raw_scheme_count = first.raw_scheme_count.max(second.raw_scheme_count);
    let mut budget_exceeded = first.budget_exceeded || second.budget_exceeded;
    if candidates.len() > MAX_SCHEMES_PER_CHANGE {
        budget_exceeded = true;
        candidates.truncate(MAX_SCHEMES_PER_CHANGE);
    }
    let best = candidates.first().cloned();
    let ambiguous = match &best {
        Some(best) => candidates.iter().skip(1).any(|other| {
            other.score == best.score
                && (other.before != best.before || other.after != best.after)
                && (other.before != raw_b || other.after != raw_a)
        }),
        None => false,
    };
    let selected = if ambiguous {
        Some(CandidatePair {
            before: raw_b,
            after: raw_a,
            score: 0,
            boundary_confirmed: false,
        })
    } else {
        best
    };
    TokenExpansionOutcome {
        raw_scheme_count,
        proposed: candidates,
        selected,
        ambiguous,
        budget_exceeded,
    }
}

fn simple_scheme(before: ByteRange, after: ByteRange, confirmed: bool) -> TokenExpansionOutcome {
    let selected = CandidatePair {
        before,
        after,
        score: 0,
        boundary_confirmed: confirmed,
    };
    TokenExpansionOutcome {
        raw_scheme_count: 1,
        proposed: vec![selected.clone()],
        selected: Some(selected),
        ambiguous: false,
        budget_exceeded: false,
    }
}

pub fn analyze_reeval_variant(
    before: &str,
    after: &str,
    variant: ReevalVariant,
    segmenters: ReevalSegmenters<'_>,
    lexicon: Option<&Lexicon>,
    policy: &ReevalPolicy,
) -> Result<ReevalAnalysis, CoreError> {
    validate_side(before, "before")?;
    validate_side(after, "after")?;
    if before == after {
        return Ok(ReevalAnalysis {
            raw_changes: Vec::new(),
            decisions: Vec::new(),
        });
    }
    let raw = diff_raw(before, after)?;
    verify_reconstruction(before, after, &raw)?;
    let before_spans = find_protected_spans(before);
    let after_spans = find_protected_spans(after);
    let raw_changes = raw.clone();
    let mut decisions = Vec::with_capacity(raw.len());
    for (idx, change) in raw.iter().enumerate() {
        let raw_b = change.before_bytes;
        let raw_a = change.after_bytes;
        let mut fallback_b = false;
        let outcome: TokenExpansionOutcome = match variant {
            ReevalVariant::A => {
                let selected = CandidatePair {
                    before: raw_b,
                    after: raw_a,
                    score: 0,
                    boundary_confirmed: false,
                };
                TokenExpansionOutcome {
                    raw_scheme_count: 1,
                    proposed: vec![selected.clone()],
                    selected: Some(selected),
                    ambiguous: false,
                    budget_exceeded: false,
                }
            }
            ReevalVariant::B => {
                let (b, a, confirmed) = enhanced_expansion(
                    before,
                    after,
                    change,
                    idx,
                    &raw_changes,
                    &before_spans,
                    &after_spans,
                );
                simple_scheme(b, a, confirmed)
            }
            ReevalVariant::C | ReevalVariant::D | ReevalVariant::E => {
                let primary = match (segmenters.primary, lexicon) {
                    (Some(seg), Some(lex)) => token_expansion_detailed(
                        before,
                        after,
                        change,
                        idx,
                        &raw_changes,
                        &before_spans,
                        &after_spans,
                        seg,
                        lex,
                    ),
                    _ => None,
                };
                match primary {
                    Some(result) => result,
                    None => {
                        fallback_b = true;
                        let (b, a, confirmed) = enhanced_expansion(
                            before,
                            after,
                            change,
                            idx,
                            &raw_changes,
                            &before_spans,
                            &after_spans,
                        );
                        simple_scheme(b, a, confirmed)
                    }
                }
            }
            ReevalVariant::F => {
                let first = match (segmenters.primary, lexicon) {
                    (Some(seg), Some(lex)) => token_expansion_detailed(
                        before,
                        after,
                        change,
                        idx,
                        &raw_changes,
                        &before_spans,
                        &after_spans,
                        seg,
                        lex,
                    ),
                    _ => None,
                };
                let second = match (segmenters.secondary, lexicon) {
                    (Some(seg), Some(lex)) => token_expansion_detailed(
                        before,
                        after,
                        change,
                        idx,
                        &raw_changes,
                        &before_spans,
                        &after_spans,
                        seg,
                        lex,
                    ),
                    _ => None,
                };
                match (first, second) {
                    (Some(a), Some(b)) => merge_token_outcomes(raw_b, raw_a, a, b),
                    (Some(only), None) | (None, Some(only)) => only,
                    (None, None) => {
                        fallback_b = true;
                        let (b, a, confirmed) = enhanced_expansion(
                            before,
                            after,
                            change,
                            idx,
                            &raw_changes,
                            &before_spans,
                            &after_spans,
                        );
                        simple_scheme(b, a, confirmed)
                    }
                }
            }
        };
        let selected = outcome.selected.clone().unwrap_or(CandidatePair {
            before: raw_b,
            after: raw_a,
            score: 0,
            boundary_confirmed: false,
        });
        let before_range = selected.before;
        let after_range = selected.after;
        let from = slice(before, before_range)
            .ok_or(CoreError::InvalidRange)?
            .to_string();
        let to = slice(after, after_range)
            .ok_or(CoreError::InvalidRange)?
            .to_string();
        let protected_reason =
            protected_reason_for_ranges(&before_spans, &after_spans, before_range, after_range);
        let (kind, reason, protected) = if let Some(reason) = protected_reason {
            (DecisionKind::Skip, reason.to_string(), true)
        } else {
            let (kind, reason) = classify_aligned_with_policy(
                before,
                after,
                &from,
                &to,
                before_range,
                after_range,
                selected.boundary_confirmed,
                policy,
            );
            let protected = matches!(
                reason.as_str(),
                memory_core::reasons::PROTECTED_NUMBER
                    | memory_core::reasons::PROTECTED_NEGATION
                    | memory_core::reasons::PROTECTED_PARAMETER
                    | memory_core::reasons::PROTECTED_PATH
                    | memory_core::reasons::PROTECTED_URL
                    | memory_core::reasons::PROTECTED_COMMAND
                    | memory_core::reasons::PROTECTED_SECRET
                    | memory_core::reasons::PROTECTED_CODE
                    | memory_core::reasons::PROTECTED_EMAIL
            );
            (kind, reason, protected)
        };
        let trace = ReevalTrace {
            raw_before: raw_b,
            raw_after: raw_a,
            raw_scheme_count: outcome.raw_scheme_count,
            proposed: outcome
                .proposed
                .iter()
                .map(|s| ReevalScheme {
                    before: s.before,
                    after: s.after,
                    score: s.score,
                    boundary_confirmed: s.boundary_confirmed,
                })
                .collect(),
            budget_exceeded: outcome.budget_exceeded,
            ambiguous_fallback: outcome.ambiguous,
            fallback_b,
            selected: ReevalScheme {
                before: selected.before,
                after: selected.after,
                score: selected.score,
                boundary_confirmed: selected.boundary_confirmed,
            },
        };
        decisions.push(ReevalDecision {
            change_ids: vec![idx],
            kind,
            from: Some(from),
            to: Some(to),
            reason,
            before_range,
            after_range,
            protected,
            boundary_confirmed: selected.boundary_confirmed,
            trace,
        });
    }
    Ok(ReevalAnalysis {
        raw_changes,
        decisions,
    })
}
