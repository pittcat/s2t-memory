use serde::Serialize;

use crate::learning::is_protected_reason;
use crate::model::{reasons, Decision, DecisionKind, DecisionRange};

/// 附录 B 的共用编辑归因分类。原始分析结果保持不变，调用方按此分类决定是否
/// 允许学习、是否只生成本次提示，以及返回哪些诊断原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardClass {
    Revert,
    ReliableTerm,
    Numeric,
    Negation,
    FormatOnly,
    Rewrite,
    Protected,
    UnknownTerm,
    ThirdTerm,
}

impl GuardClass {
    pub fn as_str(self) -> &'static str {
        match self {
            GuardClass::Revert => "revert",
            GuardClass::ReliableTerm => "reliable_term",
            GuardClass::Numeric => "numeric",
            GuardClass::Negation => "negation",
            GuardClass::FormatOnly => "format_only",
            GuardClass::Rewrite => "rewrite",
            GuardClass::Protected => "protected",
            GuardClass::UnknownTerm => "unknown_term",
            GuardClass::ThirdTerm => "third_term",
        }
    }

    pub fn allows_learning(self) -> bool {
        matches!(self, GuardClass::Revert | GuardClass::ReliableTerm)
    }

    pub fn prompt_only(self) -> bool {
        matches!(self, GuardClass::FormatOnly | GuardClass::UnknownTerm)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuardDecision {
    pub class: GuardClass,
    pub allows_learning: bool,
    pub prompt_only: bool,
    pub reason: String,
}

/// 对一处已归因的变化给出单一分类与允许用途。仅依据已有分析原因与保护状态，
/// 不重新拆句、不引入新的持久化字段。
pub fn classify_decision(decision: &Decision, range: &DecisionRange) -> GuardDecision {
    let reason = decision.reason.clone();
    let class = if decision.kind == DecisionKind::Reverted {
        GuardClass::Revert
    } else if range.protected || is_protected_reason(&reason) {
        match reason.as_str() {
            reasons::PROTECTED_NUMBER => GuardClass::Numeric,
            reasons::PROTECTED_NEGATION => GuardClass::Negation,
            _ => GuardClass::Protected,
        }
    } else {
        match reason.as_str() {
            reasons::CASE_NORMALIZATION
            | reasons::SEPARATOR_NORMALIZATION
            | reasons::WHITESPACE_ONLY => GuardClass::FormatOnly,
            reasons::PROTECTED_NUMBER => GuardClass::Numeric,
            reasons::PROTECTED_NEGATION => GuardClass::Negation,
            reasons::LONG_REWRITE
            | reasons::PURE_INSERT
            | reasons::PURE_DELETE
            | reasons::ENGLISH_TO_ENGLISH
            | reasons::NON_TERM_REPLACEMENT => GuardClass::Rewrite,
            reasons::TERM_LIKE | reasons::TERM_PHRASE => GuardClass::ReliableTerm,
            reasons::REVERT_UNCERTAIN => GuardClass::ThirdTerm,
            _ => match decision.kind {
                DecisionKind::Candidate => GuardClass::ReliableTerm,
                DecisionKind::Skip => GuardClass::Rewrite,
                DecisionKind::Uncertain | DecisionKind::Ambiguous => GuardClass::UnknownTerm,
                DecisionKind::Reverted => GuardClass::Revert,
            },
        }
    };
    GuardDecision {
        class,
        allows_learning: class.allows_learning(),
        prompt_only: class.prompt_only(),
        reason,
    }
}

/// 供 learn/analyze 诊断使用的稳定原因名。
pub fn guard_reason(class: GuardClass) -> &'static str {
    match class {
        GuardClass::Revert => "guard_revert",
        GuardClass::ReliableTerm => "guard_reliable_term",
        GuardClass::Numeric => "guard_numeric",
        GuardClass::Negation => "guard_negation",
        GuardClass::FormatOnly => "guard_format_only",
        GuardClass::Rewrite => "guard_rewrite",
        GuardClass::Protected => "guard_protected",
        GuardClass::UnknownTerm => "guard_unknown_term",
        GuardClass::ThirdTerm => "guard_third_term",
    }
}

/// 纯格式偏好只可作本次提示，不能进入 enhanced_candidates 或任何票表。
pub fn format_preference_hint(decision: &Decision, guard: &GuardDecision) -> Option<String> {
    if guard.class != GuardClass::FormatOnly {
        return None;
    }
    let from = decision.from.as_deref().unwrap_or("");
    let to = decision.to.as_deref().unwrap_or("");
    if from.is_empty() || to.is_empty() || from == to {
        return None;
    }
    Some(format!("format_preference:{from}->{to}"))
}

// ---------------------------------------------------------------------------
// Rule suggestions recovered from manual ASR edits (match modes).
// ---------------------------------------------------------------------------

use crate::match_mode::{
    recommend_match_mode, rule_matches_completely, validate_match_mode_source, width_convert_char,
    MatchMode,
};
use crate::model::{ByteRange, DetailedAnalysis};
use crate::protection::{find_protected_spans, ProtectedSpan};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleSuggestion {
    pub source: String,
    pub target: String,
    pub recommended_match_mode: MatchMode,
    pub matched_match_mode: MatchMode,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    pub before_bytes: ByteRange,
    pub after_bytes: ByteRange,
}

const MAX_TERM_WORD_EXTRA: usize = 4;

fn is_term_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || width_convert_char(c).is_some()
        || matches!(c, ' ' | '\t' | '-' | '\u{3000}' | '\u{FF0D}')
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || crate::match_mode::is_fullwidth_alnum(c)
}

struct WordSpan {
    start: usize,
    end: usize,
}

fn term_words(text: &str, range: ByteRange) -> Option<Vec<WordSpan>> {
    if range.start > range.end || range.end > text.len() {
        return None;
    }
    if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return None;
    }
    // Expand to the surrounding maximal run of allowed term characters.
    let mut chunk_start = range.start;
    while let Some((idx, c)) = text[..chunk_start].char_indices().next_back() {
        if is_term_char(c) {
            chunk_start = idx;
        } else {
            break;
        }
    }
    let mut chunk_end = range.end;
    while let Some(c) = text[chunk_end..].chars().next() {
        if is_term_char(c) {
            chunk_end += c.len_utf8();
        } else {
            break;
        }
    }
    if chunk_start >= chunk_end {
        return None;
    }
    // Collect alphanumeric word runs inside the chunk.
    let mut words = Vec::new();
    let mut cursor = chunk_start;
    while cursor < chunk_end {
        let c = text[cursor..].chars().next()?;
        if is_word_char(c) {
            let start = cursor;
            cursor += c.len_utf8();
            while cursor < chunk_end {
                let Some(next) = text[cursor..].chars().next() else {
                    break;
                };
                if is_word_char(next) {
                    cursor += next.len_utf8();
                } else {
                    break;
                }
            }
            words.push(WordSpan { start, end: cursor });
        } else {
            cursor += c.len_utf8();
        }
    }
    if words.is_empty() {
        None
    } else {
        Some(words)
    }
}

fn window_contains(span: ByteRange, change: ByteRange) -> bool {
    if change.is_empty() {
        span.start <= change.start && change.start <= span.end
    } else {
        span.start <= change.start && change.end <= span.end
    }
}

fn base_word_window(words: &[WordSpan], change: ByteRange) -> Option<(usize, usize)> {
    let mut first: Option<usize> = None;
    let mut last: Option<usize> = None;
    for (idx, word) in words.iter().enumerate() {
        let span = ByteRange::new(word.start, word.end);
        let intersects = if change.is_empty() {
            span.start <= change.start && change.start <= span.end
        } else {
            !(change.end <= span.start || span.end <= change.start)
        };
        if intersects {
            if first.is_none() {
                first = Some(idx);
            }
            last = Some(idx);
        }
    }
    match (first, last) {
        (Some(f), Some(l)) => Some((f, l)),
        _ => {
            // Change sits entirely in a connector or at a chunk edge; attach the
            // adjacent complete word(s).
            if change.is_empty() {
                for (idx, word) in words.iter().enumerate() {
                    if word.start <= change.start && change.start <= word.end {
                        return Some((idx, idx));
                    }
                }
            }
            for (idx, word) in words.iter().enumerate() {
                if word.end == change.start && idx + 1 < words.len() {
                    return Some((idx, idx + 1));
                }
                if word.start == change.end {
                    if idx > 0 {
                        return Some((idx - 1, idx));
                    }
                    return Some((idx, idx));
                }
            }
            None
        }
    }
}

fn spans_overlap_protected(spans: &[ProtectedSpan], range: ByteRange) -> bool {
    spans.iter().any(|span| span.range.overlaps(range))
}

fn classify_term_conversion(source: &str, target: &str) -> Option<MatchMode> {
    if source.is_empty() || target.is_empty() || source == target {
        return None;
    }
    if source.eq_ignore_ascii_case(target) {
        return Some(MatchMode::CaseInsensitive);
    }
    if validate_match_mode_source(source, target, MatchMode::Normalized).is_ok()
        && rule_matches_completely(source, MatchMode::Normalized, target)
    {
        return Some(MatchMode::Normalized);
    }
    None
}

/// Recover minimal complete English term suggestions around raw changes in a
/// detailed analysis. Pure function: no I/O, no persistence, never creates or
/// activates rules. Only edits whose two sides are equivalent under allowed
/// ASCII case, width, and connector conversions are returned. Reverts, polish
/// decisions, protected spans, and newline-crossing edits are skipped.
pub fn suggest_rules_from_analysis(
    before: &str,
    after: &str,
    detailed: &DetailedAnalysis,
) -> Vec<RuleSuggestion> {
    let before_spans = find_protected_spans(before);
    let after_spans = find_protected_spans(after);
    let mut suggestions: Vec<RuleSuggestion> = Vec::new();
    let mut seen_ranges: Vec<(ByteRange, ByteRange)> = Vec::new();

    for (idx, decision) in detailed.analysis.decisions.iter().enumerate() {
        if decision.kind == DecisionKind::Reverted || decision.reason == reasons::REVERTED {
            continue;
        }
        if is_protected_reason(&decision.reason) {
            continue;
        }
        let Some(range) = detailed.ranges.get(idx).copied() else {
            continue;
        };
        if range.protected {
            continue;
        }
        let before_change = range.before;
        let after_change = range.after;
        if before_change.is_empty() && after_change.is_empty() {
            continue;
        }
        let Some(before_words) = term_words(before, before_change) else {
            continue;
        };
        let Some(after_words) = term_words(after, after_change) else {
            continue;
        };
        let Some((bl, br)) = base_word_window(&before_words, before_change) else {
            continue;
        };
        let Some((al, ar)) = base_word_window(&after_words, after_change) else {
            continue;
        };

        let mut best: Option<(usize, ByteRange, ByteRange, String, String, MatchMode)> = None;
        let mut ambiguous = false;
        let l_min = bl.saturating_sub(MAX_TERM_WORD_EXTRA);
        let r_max = (br + MAX_TERM_WORD_EXTRA).min(before_words.len() - 1);
        let al_min = al.saturating_sub(MAX_TERM_WORD_EXTRA);
        let ar_max = (ar + MAX_TERM_WORD_EXTRA).min(after_words.len() - 1);
        'outer: for bl2 in (l_min..=bl).rev() {
            for br2 in br..=r_max {
                let bspan = ByteRange::new(before_words[bl2].start, before_words[br2].end);
                if !window_contains(bspan, before_change)
                    || spans_overlap_protected(&before_spans, bspan)
                {
                    continue;
                }
                if before[bspan.as_range()].contains('\n') {
                    continue;
                }
                for al2 in (al_min..=al).rev() {
                    for ar2 in ar..=ar_max {
                        let aspan = ByteRange::new(after_words[al2].start, after_words[ar2].end);
                        if !window_contains(aspan, after_change)
                            || spans_overlap_protected(&after_spans, aspan)
                        {
                            continue;
                        }
                        let source = &before[bspan.as_range()];
                        let target = &after[aspan.as_range()];
                        if target.contains('\n') {
                            continue;
                        }
                        let Some(matched_mode) = classify_term_conversion(source, target) else {
                            continue;
                        };
                        // Word-internal splits are not recovered as whole terms.
                        let size = bspan.len() + aspan.len();
                        let replace = match &best {
                            None => true,
                            Some((best_size, best_b, best_a, best_s, best_t, _)) => {
                                if size < *best_size {
                                    true
                                } else if size == *best_size {
                                    if (bspan, aspan) != (*best_b, *best_a)
                                        || source != best_s
                                        || target != best_t
                                    {
                                        ambiguous = true;
                                    }
                                    false
                                } else {
                                    false
                                }
                            }
                        };
                        if replace {
                            best = Some((
                                size,
                                bspan,
                                aspan,
                                source.to_string(),
                                target.to_string(),
                                matched_mode,
                            ));
                            ambiguous = false;
                            if size <= 2 {
                                // Cannot shrink below this size for the change.
                                break 'outer;
                            }
                        }
                    }
                }
            }
        }
        if ambiguous {
            continue;
        }
        let Some((_, bspan, aspan, source, target, matched_mode)) = best else {
            continue;
        };
        let key = (bspan, aspan);
        if seen_ranges.contains(&key) {
            continue;
        }
        seen_ranges.push(key);
        let rec = recommend_match_mode(&source, &target);
        suggestions.push(RuleSuggestion {
            source,
            target,
            recommended_match_mode: rec.mode,
            matched_match_mode: matched_mode,
            reason: rec.reason,
            risk: rec.risk,
            before_bytes: bspan,
            after_bytes: aspan,
        });
    }
    suggestions.sort_by(|a, b| {
        (a.before_bytes, a.after_bytes)
            .cmp(&(b.before_bytes, b.after_bytes))
            .then_with(|| a.source.cmp(&b.source))
            .then_with(|| a.target.cmp(&b.target))
    });
    suggestions
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SplitTermEdit {
    pub source: String,
    pub target: String,
    pub joined_source: String,
    pub proposed_source: String,
    pub reason: String,
    pub before_bytes: ByteRange,
    pub after_bytes: ByteRange,
    pub decision_index: usize,
}

fn is_outer_identifier_char(c: char) -> bool {
    crate::boundary::is_identifier_char(c) || crate::match_mode::is_fullwidth_alnum(c)
}

fn outer_boundaries_clear(text: &str, span: ByteRange) -> bool {
    if let Some(prev) = text[..span.start].chars().next_back() {
        if is_outer_identifier_char(prev) {
            return false;
        }
    }
    if let Some(next) = text[span.end..].chars().next() {
        if is_outer_identifier_char(next) {
            return false;
        }
    }
    true
}

fn is_clean_isolated_edit(detailed: &DetailedAnalysis, bspan: ByteRange, aspan: ByteRange) -> bool {
    detailed.analysis.raw_changes.iter().all(|change| {
        let touches_before = change.before_bytes.overlaps(bspan)
            || (change.before_bytes.is_empty()
                && change.before_bytes.start >= bspan.start
                && change.before_bytes.start <= bspan.end);
        let touches_after = change.after_bytes.overlaps(aspan)
            || (change.after_bytes.is_empty()
                && change.after_bytes.start >= aspan.start
                && change.after_bytes.start <= aspan.end);
        if !touches_before && !touches_after {
            return true;
        }
        bspan.contains_range(change.before_bytes) && aspan.contains_range(change.after_bytes)
    })
}

/// Extract complete source/target term pairs whose source splits its first
/// ASCII letter from at least two ASCII letters by 1..=4 horizontal whitespace
/// characters. Pure word-form extraction after protection/revert filtering; no
/// database access and no rule IDs. Format-only conversions (`C max` -> `Cmax`)
/// are left to [`suggest_rules_from_analysis`].
pub fn detect_split_term_edits(
    before: &str,
    after: &str,
    detailed: &DetailedAnalysis,
) -> Vec<SplitTermEdit> {
    let before_spans = find_protected_spans(before);
    let after_spans = find_protected_spans(after);
    let mut out: Vec<SplitTermEdit> = Vec::new();
    let mut seen: Vec<(ByteRange, ByteRange)> = Vec::new();

    for (idx, decision) in detailed.analysis.decisions.iter().enumerate() {
        if decision.kind == DecisionKind::Reverted || decision.reason == reasons::REVERTED {
            continue;
        }
        if is_protected_reason(&decision.reason) {
            continue;
        }
        let Some(range) = detailed.ranges.get(idx).copied() else {
            continue;
        };
        if range.protected || range.before.is_empty() || range.after.is_empty() {
            continue;
        }
        if spans_overlap_protected(&before_spans, range.before)
            || spans_overlap_protected(&after_spans, range.after)
        {
            continue;
        }
        let Some(before_words) = term_words(before, range.before) else {
            continue;
        };
        let Some(after_words) = term_words(after, range.after) else {
            continue;
        };

        let mut best_b: Option<(ByteRange, String, String)> = None;
        let mut ambiguous_b = false;
        for i in 0..before_words.len().saturating_sub(1) {
            if before_words[i].start > range.before.start {
                break;
            }
            let first = ByteRange::new(before_words[i].start, before_words[i].end);
            let second = ByteRange::new(before_words[i + 1].start, before_words[i + 1].end);
            let bspan = ByteRange::new(first.start, second.end);
            if !window_contains(bspan, range.before) || !outer_boundaries_clear(before, bspan) {
                continue;
            }
            if spans_overlap_protected(&before_spans, bspan) {
                continue;
            }
            let (Some(w1), Some(gap), Some(w2)) = (
                before.get(first.as_range()),
                before.get(first.end..second.start),
                before.get(second.as_range()),
            ) else {
                continue;
            };
            if w1.chars().count() != 1 || !w1.chars().all(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            let gap_chars: Vec<char> = gap.chars().collect();
            if gap_chars.is_empty()
                || gap_chars.len() > crate::match_mode::MAX_HORIZONTAL_WHITESPACE
                || !gap_chars
                    .iter()
                    .all(|c| matches!(c, ' ' | '\t' | '\u{3000}'))
            {
                continue;
            }
            if w2.chars().count() < 2 || !w2.chars().all(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            match &best_b {
                None => {
                    best_b = Some((bspan, w1.to_string(), w2.to_string()));
                    ambiguous_b = false;
                }
                Some((existing, _, _)) if *existing == bspan => {}
                Some((existing, _, _)) if bspan.len() < existing.len() => {
                    best_b = Some((bspan, w1.to_string(), w2.to_string()));
                    ambiguous_b = false;
                }
                Some((existing, _, _)) if bspan.len() == existing.len() => {
                    ambiguous_b = true;
                }
                _ => {}
            }
        }
        if ambiguous_b {
            continue;
        }
        let Some((bspan, w1, w2)) = best_b else {
            continue;
        };

        let mut best_a: Option<ByteRange> = None;
        let mut ambiguous_a = false;
        for a in 0..after_words.len() {
            if after_words[a].start > range.after.start {
                break;
            }
            for b in a..after_words.len() {
                let aspan = ByteRange::new(after_words[a].start, after_words[b].end);
                if aspan.end < range.after.end {
                    continue;
                }
                if !window_contains(aspan, range.after) {
                    continue;
                }
                if spans_overlap_protected(&after_spans, aspan)
                    || before[range.before.as_range()].contains(['\n', '\r'])
                    || after[aspan.as_range()].contains(['\n', '\r'])
                {
                    continue;
                }
                match best_a {
                    None => {
                        best_a = Some(aspan);
                        ambiguous_a = false;
                    }
                    Some(existing) if existing == aspan => {}
                    Some(existing) if aspan.len() < existing.len() => {
                        best_a = Some(aspan);
                        ambiguous_a = false;
                    }
                    Some(existing) if aspan.len() == existing.len() => {
                        ambiguous_a = true;
                    }
                    _ => {}
                }
                if let Some(existing) = best_a {
                    if existing.len() <= aspan.len() {
                        break;
                    }
                }
            }
        }
        if ambiguous_a {
            continue;
        }
        let Some(aspan) = best_a else {
            continue;
        };
        let (Some(source), Some(target)) =
            (before.get(bspan.as_range()), after.get(aspan.as_range()))
        else {
            continue;
        };
        if source == target || classify_term_conversion(source, target).is_some() {
            continue;
        }
        if !is_clean_isolated_edit(detailed, bspan, aspan) {
            continue;
        }
        let proposed_source = format!("{w1} {w2}");
        let joined_source = format!("{w1}{w2}");
        let key = (bspan, aspan);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(SplitTermEdit {
            source: source.to_string(),
            target: target.to_string(),
            joined_source,
            proposed_source,
            reason: "split_first_letter".to_string(),
            before_bytes: bspan,
            after_bytes: aspan,
            decision_index: idx,
        });
    }
    out.sort_by(|a, b| {
        (a.before_bytes, a.after_bytes)
            .cmp(&(b.before_bytes, b.after_bytes))
            .then_with(|| a.source.cmp(&b.source))
            .then_with(|| a.target.cmp(&b.target))
    });
    out
}
