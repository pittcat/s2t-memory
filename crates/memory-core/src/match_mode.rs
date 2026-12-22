use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

pub const MAX_HORIZONTAL_WHITESPACE: usize = 4;
pub const MAX_HYPHEN_WHITESPACE: usize = 1;

/// Rule-level matching mode. Names are stable wire/DB values.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[default]
    Exact,
    CaseInsensitive,
    Normalized,
}

impl MatchMode {
    pub const ALL: [MatchMode; 3] = [
        MatchMode::Exact,
        MatchMode::CaseInsensitive,
        MatchMode::Normalized,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            MatchMode::Exact => "exact",
            MatchMode::CaseInsensitive => "case_insensitive",
            MatchMode::Normalized => "normalized",
        }
    }

    pub const fn layer(self) -> u8 {
        match self {
            MatchMode::Exact => 0,
            MatchMode::CaseInsensitive => 1,
            MatchMode::Normalized => 2,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "exact" => Some(MatchMode::Exact),
            "case_insensitive" => Some(MatchMode::CaseInsensitive),
            "normalized" => Some(MatchMode::Normalized),
            _ => None,
        }
    }
}

impl fmt::Display for MatchMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MatchMode {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        MatchMode::parse(s).ok_or("unknown_match_mode")
    }
}

/// True for horizontal whitespace allowed in normalized connectors.
pub fn is_horizontal_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{3000}')
}

/// True for the single hyphen form allowed in normalized connectors.
pub fn is_connector_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{FF0D}')
}

/// Whitelisted single-character width conversion. Only fullwidth ASCII
/// alphanumerics, the fullwidth space, and the fullwidth hyphen are converted
/// (each via NFKC, which maps exactly one char to one ASCII char). Full-text
/// NFKC is never applied.
pub fn width_convert_char(c: char) -> Option<char> {
    if c == '\u{3000}' {
        return Some(' ');
    }
    if !('\u{FF01}'..='\u{FF5E}').contains(&c) {
        return None;
    }
    let text = c.to_string();
    let mut iter = text.nfkc();
    let converted = iter.next()?;
    if iter.next().is_some() {
        return None;
    }
    if converted.is_ascii_alphanumeric() || converted == '-' {
        Some(converted)
    } else {
        None
    }
}

/// True when a character is a fullwidth ASCII alphanumeric (used to reject
/// relaxed matches adjacent to fullwidth identifiers).
pub fn is_fullwidth_alnum(c: char) -> bool {
    ('\u{FF10}'..='\u{FF19}').contains(&c)
        || ('\u{FF21}'..='\u{FF3A}').contains(&c)
        || ('\u{FF41}'..='\u{FF5A}').contains(&c)
}

/// Validate a rule source for a match mode. Returns a stable reason code on
/// failure.
pub fn validate_match_mode_source(
    source: &str,
    target: &str,
    mode: MatchMode,
) -> Result<(), &'static str> {
    if source.trim().is_empty() {
        return Err("empty_text");
    }
    if target.trim().is_empty() {
        return Err("empty_text");
    }
    if source == target {
        return Err("identity");
    }
    match mode {
        MatchMode::Exact | MatchMode::CaseInsensitive => Ok(()),
        MatchMode::Normalized => {
            parse_normalized_source(source).map(|_| ())?;
            Ok(())
        }
    }
}

/// Parsed normalized source: ASCII alphanumeric segments separated by source
/// connectors. At least one separator character is required between segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedSource {
    pub segments: Vec<String>,
}

/// Width-normalize a normalized source into ASCII (returning an error on any
/// unsupported character).
fn normalized_source_chars(source: &str) -> Result<Vec<char>, &'static str> {
    let mut out = Vec::with_capacity(source.len());
    for c in source.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, ' ' | '\t' | '-') {
            out.push(c);
        } else if let Some(converted) = width_convert_char(c) {
            out.push(converted);
        } else {
            return Err("unsupported_source");
        }
    }
    Ok(out)
}

/// Parse a normalized rule source. Grammar: ASCII alphanumeric segments and
/// connectors; connectors are 1..=4 horizontal whitespace or one hyphen with
/// 0..=1 horizontal whitespace on each side. Leading/trailing separators,
/// empty segments, double hyphens, and unsupported characters are rejected.
pub fn parse_normalized_source(source: &str) -> Result<NormalizedSource, &'static str> {
    if source.trim().is_empty() {
        return Err("empty_text");
    }
    let chars = normalized_source_chars(source)?;
    let mut segments = Vec::new();
    let mut i = 0usize;
    if i >= chars.len() {
        return Err("empty_text");
    }
    loop {
        let start = i;
        while i < chars.len() && chars[i].is_ascii_alphanumeric() {
            i += 1;
        }
        if i == start {
            if segments.is_empty() {
                return Err("leading_separator");
            }
            return Err("empty_segment");
        }
        segments.push(chars[start..i].iter().collect::<String>());
        if i >= chars.len() {
            break;
        }
        // Consume source connector (at least one character).
        let connector_start = i;
        let mut consumed_hyphen = false;
        // Try hyphen form with up to one leading/trailing horizontal whitespace.
        let mut j = i;
        let mut lead = 0usize;
        while j < chars.len() && is_ws_char(chars[j]) {
            lead += 1;
            j += 1;
            if lead > MAX_HYPHEN_WHITESPACE {
                break;
            }
        }
        if lead <= MAX_HYPHEN_WHITESPACE && j < chars.len() && chars[j] == '-' {
            j += 1;
            let mut trail = 0usize;
            while j < chars.len() && is_ws_char(chars[j]) {
                trail += 1;
                j += 1;
                if trail > MAX_HYPHEN_WHITESPACE {
                    break;
                }
            }
            if trail <= MAX_HYPHEN_WHITESPACE {
                i = j;
                consumed_hyphen = true;
            }
        }
        if !consumed_hyphen {
            if is_ws_char(chars[connector_start]) {
                let mut j = connector_start;
                let mut run = 0usize;
                while j < chars.len() && is_ws_char(chars[j]) {
                    run += 1;
                    j += 1;
                }
                if run > MAX_HORIZONTAL_WHITESPACE {
                    return Err("invalid_connector");
                }
                i = j;
            } else {
                // A non-whitespace, non-hyphen char (already filtered above) or
                // a malformed hyphen sequence.
                return Err("invalid_connector");
            }
        }
        if i >= chars.len() {
            return Err("trailing_separator");
        }
        if !chars[i].is_ascii_alphanumeric() {
            return Err("invalid_connector");
        }
    }
    Ok(NormalizedSource { segments })
}

fn is_ws_char(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

/// Canonical per-rule split expansion source: first ASCII letter, one ordinary
/// space, and the remaining >=2 ASCII letters (e.g. `Cmax` -> `C max`).
pub fn proposed_split_source(source: &str) -> Option<String> {
    if !source.is_ascii() {
        return None;
    }
    let mut chars = source.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let rest = chars.as_str();
    if rest.chars().count() < 2 || !rest.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some(format!("{first} {rest}"))
}

/// True when a source is a pure ASCII alphabetic word of two characters or
/// fewer. Such rules default to exact matching and expose risk warnings.
pub fn is_short_ascii_word(source: &str) -> bool {
    let mut count = 0usize;
    for c in source.chars() {
        if !c.is_ascii_alphabetic() {
            return false;
        }
        count += 1;
        if count > 2 {
            return false;
        }
    }
    count > 0
}

/// Recommendation for a rule's match mode. Recommendations are display-only
/// and never change an existing rule automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MatchRecommendation {
    pub mode: MatchMode,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    pub coverage_examples: Vec<String>,
    pub not_covered_examples: Vec<String>,
}

fn sample_case_variant(source: &str) -> String {
    let upper = source.to_ascii_uppercase();
    if upper != source {
        upper
    } else {
        source.to_ascii_lowercase()
    }
}

fn separator_sample(source: &str) -> Option<String> {
    let parsed = parse_normalized_source(source).ok()?;
    if parsed.segments.len() < 2 {
        return None;
    }
    Some(parsed.segments.join("-"))
}

fn fullwidth_sample(source: &str) -> Option<String> {
    let mut out = String::new();
    let mut changed = false;
    for c in source.chars() {
        if c.is_ascii_alphanumeric() {
            let fw = char::from_u32(c as u32 + 0xFEE0)?;
            out.push(fw);
            changed = true;
        } else if c == ' ' {
            out.push('\u{3000}');
            changed = true;
        } else if c == '-' {
            out.push('\u{FF0D}');
            changed = true;
        } else {
            out.push(c);
        }
    }
    changed.then_some(out)
}

pub fn recommend_match_mode(source: &str, target: &str) -> MatchRecommendation {
    if is_short_ascii_word(source) {
        return MatchRecommendation {
            mode: MatchMode::Exact,
            reason: "short_ascii_word".to_string(),
            risk: Some(
                "short_ascii_word_may_change_natural_language: preview and confirm before relaxing"
                    .to_string(),
            ),
            coverage_examples: vec![source.to_string()],
            not_covered_examples: vec![sample_case_variant(source)],
        };
    }
    if let Ok(parsed) = parse_normalized_source(source) {
        let has_letters = source.chars().any(|c| c.is_ascii_alphabetic());
        if !has_letters && !source.chars().any(|c| !c.is_ascii_alphanumeric()) {
            return MatchRecommendation {
                mode: MatchMode::Exact,
                reason: "numeric_only".to_string(),
                risk: None,
                coverage_examples: vec![source.to_string()],
                not_covered_examples: Vec::new(),
            };
        }
        if parsed.segments.len() > 1 || !source.is_ascii() {
            let mut coverage = vec![source.to_ascii_uppercase(), source.to_ascii_lowercase()];
            if let Some(separator) = separator_sample(source) {
                coverage.push(separator);
            }
            if parsed.segments.len() > 1 {
                coverage.push(parsed.segments.concat());
            }
            if let Some(fw) = fullwidth_sample(source) {
                coverage.push(fw);
            }
            coverage.sort();
            coverage.dedup();
            let reason = if parsed.segments.len() > 1 {
                "explicit_multi_word_boundary"
            } else {
                "width_normalization"
            };
            let mut not_covered = Vec::new();
            if parsed.segments.len() <= 1 {
                not_covered.push("single_segment_does_not_infer_word_split".to_string());
            }
            not_covered
                .push("protected_spans_and_identifier_boundaries_stay_untouched".to_string());
            return MatchRecommendation {
                mode: MatchMode::Normalized,
                reason: reason.to_string(),
                risk: None,
                coverage_examples: coverage,
                not_covered_examples: not_covered,
            };
        }
        if source != target && source.eq_ignore_ascii_case(target) {
            let mut coverage = vec![source.to_string(), sample_case_variant(source)];
            coverage.sort();
            coverage.dedup();
            return MatchRecommendation {
                mode: MatchMode::CaseInsensitive,
                reason: "case_normalization".to_string(),
                risk: None,
                coverage_examples: coverage,
                not_covered_examples: vec!["separator_and_width_variants_not_covered".to_string()],
            };
        }
        return MatchRecommendation {
            mode: MatchMode::Exact,
            reason: "canonical_literal".to_string(),
            risk: None,
            coverage_examples: vec![source.to_string()],
            not_covered_examples: vec![sample_case_variant(source)],
        };
    }
    // Unsupported normalized source (symbols, non-ASCII, malformed connectors).
    if source.chars().any(|c| c.is_ascii_alphabetic()) {
        if source != target && source.eq_ignore_ascii_case(target) {
            return MatchRecommendation {
                mode: MatchMode::CaseInsensitive,
                reason: "case_normalization".to_string(),
                risk: None,
                coverage_examples: vec![source.to_string(), sample_case_variant(source)],
                not_covered_examples: vec!["separator_and_width_variants_not_covered".to_string()],
            };
        }
        return MatchRecommendation {
            mode: MatchMode::Exact,
            reason: "symbol_source_requires_explicit_mode".to_string(),
            risk: Some("source_contains_symbols_or_non_ascii".to_string()),
            coverage_examples: vec![source.to_string()],
            not_covered_examples: vec![sample_case_variant(source)],
        };
    }
    MatchRecommendation {
        mode: MatchMode::Exact,
        reason: "non_ascii_source".to_string(),
        risk: None,
        coverage_examples: vec![source.to_string()],
        not_covered_examples: Vec::new(),
    }
}

/// A width-normalized view of the original text. Every view char maps 1:1 to
/// an original char; no characters are inserted or deleted.
#[derive(Debug)]
struct WidthView {
    view: String,
    char_starts: Vec<usize>,
    orig_ranges: Vec<(usize, usize)>,
}

impl WidthView {
    fn new(text: &str) -> Self {
        let char_count = text.chars().count();
        let mut view = String::with_capacity(text.len());
        let mut char_starts = Vec::with_capacity(char_count + 1);
        let mut orig_ranges = Vec::with_capacity(char_count);
        for (start, c) in text.char_indices() {
            char_starts.push(view.len());
            let mapped = width_convert_char(c).unwrap_or(c);
            view.push(mapped);
            orig_ranges.push((start, start + c.len_utf8()));
        }
        char_starts.push(view.len());
        Self {
            view,
            char_starts,
            orig_ranges,
        }
    }

    /// Map a view byte range aligned to char boundaries back to original bytes.
    fn to_original(&self, start: usize, end: usize) -> Option<(usize, usize)> {
        if start > end || end > self.view.len() {
            return None;
        }
        let start_idx = self.char_starts.binary_search(&start).ok()?;
        let end_idx = self.char_starts.binary_search(&end).ok()?;
        if start_idx >= end_idx || end_idx > self.orig_ranges.len() {
            return None;
        }
        let orig_start = self.orig_ranges[start_idx].0;
        let orig_end = self.orig_ranges[end_idx - 1].1;
        Some((orig_start, orig_end))
    }
}

/// Parse a connector in a width view starting at `pos`. Returns the new byte
/// position after the connector. When `require_one` is false a zero-length
/// connector is allowed (used by rule matching); source parsing requires at
/// least one character.
fn consume_view_connector(view: &str, pos: usize, require_one: bool) -> Option<usize> {
    let mut j = pos;
    // Hyphen form: optional one whitespace, '-', optional one whitespace.
    let mut lead = 0usize;
    while let Some(c) = view[j..].chars().next() {
        if c == ' ' || c == '\t' {
            lead += 1;
            j += c.len_utf8();
            if lead > MAX_HYPHEN_WHITESPACE {
                break;
            }
        } else {
            break;
        }
    }
    if lead <= MAX_HYPHEN_WHITESPACE && view[j..].starts_with('-') {
        j += 1;
        let mut trail = 0usize;
        while let Some(c) = view[j..].chars().next() {
            if c == ' ' || c == '\t' {
                trail += 1;
                j += c.len_utf8();
                if trail > MAX_HYPHEN_WHITESPACE {
                    break;
                }
            } else {
                break;
            }
        }
        if trail <= MAX_HYPHEN_WHITESPACE {
            return Some(j);
        }
    }
    // Whitespace form: 0..=4 horizontal whitespace (or 1..=4 when required).
    let mut j = pos;
    let mut run = 0usize;
    while let Some(c) = view[j..].chars().next() {
        if c == ' ' || c == '\t' {
            run += 1;
            j += c.len_utf8();
        } else {
            break;
        }
    }
    if run > MAX_HORIZONTAL_WHITESPACE {
        return None;
    }
    if require_one && run == 0 {
        return None;
    }
    Some(j)
}

fn view_slice_starts_with_ignore_ascii_case(view: &str, pos: usize, segment: &str) -> bool {
    let Some(slice) = view.get(pos..pos + segment.len()) else {
        return false;
    };
    slice.eq_ignore_ascii_case(segment)
}

/// Match a parsed normalized source against the entire `text` (whole-string
/// check used for revert and feedback validation). The returned match must
/// consume the complete text.
pub fn normalized_matches_completely(source: &str, text: &str) -> bool {
    let Ok(parsed) = parse_normalized_source(source) else {
        return false;
    };
    let view = WidthView::new(text);
    normalized_match_full(&view.view, &parsed)
}

fn normalized_match_full(view: &str, parsed: &NormalizedSource) -> bool {
    let Some(first) = parsed.segments.first() else {
        return false;
    };
    if !view_slice_starts_with_ignore_ascii_case(view, 0, first) {
        return false;
    }
    let mut pos = first.len();
    for segment in parsed.segments.iter().skip(1) {
        let Some(after_connector) = consume_view_connector(view, pos, false) else {
            return false;
        };
        pos = after_connector;
        if !view_slice_starts_with_ignore_ascii_case(view, pos, segment) {
            return false;
        }
        pos += segment.len();
    }
    pos == view.len()
}

/// Validate that `text` is an entire match of a rule source under `mode`.
/// Used by revert and feedback validation where the rule source is canonical
/// but the original text may be an allowed variant.
pub fn rule_matches_completely(rule_source: &str, mode: MatchMode, text: &str) -> bool {
    if rule_source.is_empty() || text.is_empty() {
        return false;
    }
    match mode {
        MatchMode::Exact => rule_source == text,
        MatchMode::CaseInsensitive => rule_source.eq_ignore_ascii_case(text),
        MatchMode::Normalized => normalized_matches_completely(rule_source, text),
    }
}

/// Width-view matching of a normalized rule starting exactly at view byte
/// `start`. Returns the end byte position in the view when every segment and
/// connector is consumed. The first segment must already match at `start`.
fn match_normalized_at(view: &str, start: usize, parsed: &NormalizedSource) -> Option<usize> {
    let first = parsed.segments.first()?;
    if !view_slice_starts_with_ignore_ascii_case(view, start, first) {
        return None;
    }
    let mut pos = start + first.len();
    for segment in parsed.segments.iter().skip(1) {
        let after_connector = consume_view_connector(view, pos, false)?;
        pos = after_connector;
        if !view_slice_starts_with_ignore_ascii_case(view, pos, segment) {
            return None;
        }
        pos += segment.len();
    }
    Some(pos)
}

// Re-exported helper for matching.rs to avoid duplicating view logic.
pub(crate) struct NormalizedView {
    view: WidthView,
}

impl NormalizedView {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            view: WidthView::new(text),
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.view.view
    }

    pub(crate) fn to_original(&self, start: usize, end: usize) -> Option<(usize, usize)> {
        self.view.to_original(start, end)
    }
}

pub(crate) fn match_normalized_view_at(view: &str, start: usize, source: &str) -> Option<usize> {
    let parsed = parse_normalized_source(source).ok()?;
    match_normalized_at(view, start, &parsed)
}

pub(crate) fn normalized_first_segment(source: &str) -> Option<String> {
    parse_normalized_source(source)
        .ok()
        .and_then(|parsed| parsed.segments.first().cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_source_validation() {
        assert!(parse_normalized_source("Open Code").is_ok());
        assert!(parse_normalized_source("OpenCode").is_ok());
        assert!(parse_normalized_source("Open\tCode").is_ok());
        assert!(parse_normalized_source("open - code").is_ok());
        assert!(parse_normalized_source("Ｏｐｅｎ－Ｃｏｄｅ").is_ok());
        assert!(parse_normalized_source(" Open Code").is_err());
        assert!(parse_normalized_source("Open Code ").is_err());
        assert!(parse_normalized_source("Open  Code").is_ok());
        assert!(parse_normalized_source("Open     Code").is_err());
        assert!(parse_normalized_source("Open--Code").is_err());
        assert!(parse_normalized_source("Open_Code").is_err());
        assert!(parse_normalized_source("Open.Code").is_err());
        assert!(parse_normalized_source("Open Code!").is_err());
        assert!(parse_normalized_source("Open  - Code").is_err());
        assert!(parse_normalized_source("Open -  Code").is_err());
        assert!(parse_normalized_source("-Open").is_err());
        assert!(parse_normalized_source("Open-").is_err());
    }

    #[test]
    fn width_convert_only_whitelisted_chars() {
        assert_eq!(width_convert_char('Ｏ'), Some('O'));
        assert_eq!(width_convert_char('９'), Some('9'));
        assert_eq!(width_convert_char('\u{3000}'), Some(' '));
        assert_eq!(width_convert_char('\u{FF0D}'), Some('-'));
        assert_eq!(width_convert_char('。'), None);
        assert_eq!(width_convert_char('＿'), None);
    }

    #[test]
    fn complete_rule_match_validation() {
        assert!(rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "OPEN-CODE"
        ));
        assert!(rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "opencode"
        ));
        assert!(rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "Ｏｐｅｎ　Ｃｏｄｅ"
        ));
        assert!(rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "open - code"
        ));
        assert!(rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "open -code"
        ));
        assert!(!rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "open code extra"
        ));
        assert!(!rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "myopencode"
        ));
        assert!(!rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "open     code"
        ));
        assert!(!rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "open_code"
        ));
        assert!(!rule_matches_completely(
            "Open Code",
            MatchMode::Normalized,
            "open\ncode"
        ));
        assert!(rule_matches_completely(
            "OpenCode",
            MatchMode::Normalized,
            "ＯｐｅｎＣｏｄｅ"
        ));
        assert!(rule_matches_completely(
            "chatgpt",
            MatchMode::CaseInsensitive,
            "ChatGPT"
        ));
        assert!(rule_matches_completely(
            "Open Code",
            MatchMode::Exact,
            "Open Code"
        ));
        assert!(!rule_matches_completely(
            "Open Code",
            MatchMode::Exact,
            "OPEN CODE"
        ));
        assert!(is_short_ascii_word("go"));
        assert!(is_short_ascii_word("US"));
        assert!(!is_short_ascii_word("git"));
    }

    #[test]
    fn recommendations() {
        assert_eq!(
            recommend_match_mode("Open Code", "Opencode").mode,
            MatchMode::Normalized
        );
        assert_eq!(
            recommend_match_mode("Neo Vim", "Neovim").mode,
            MatchMode::Normalized
        );
        assert_eq!(
            recommend_match_mode("Git Hub", "GitHub").mode,
            MatchMode::Normalized
        );
        assert_eq!(
            recommend_match_mode("chatgpt", "ChatGPT").mode,
            MatchMode::CaseInsensitive
        );
        assert_eq!(
            recommend_match_mode("OpenCode", "Opencode").mode,
            MatchMode::CaseInsensitive
        );
        assert_eq!(
            recommend_match_mode("OpenCode", "OpenCode").mode,
            MatchMode::Exact
        );
        assert_eq!(recommend_match_mode("go", "Go").mode, MatchMode::Exact);
        assert!(recommend_match_mode("go", "Go").risk.is_some());
        assert_eq!(
            recommend_match_mode("牛维姆", "Neovim").mode,
            MatchMode::Exact
        );
        assert_eq!(
            recommend_match_mode("github", "GitHub").mode,
            MatchMode::CaseInsensitive
        );
        assert_eq!(
            recommend_match_mode("code", "Code").mode,
            MatchMode::CaseInsensitive
        );
    }
}
