use crate::boundary::{
    contains_cjk, contains_negation, contains_numeric, expand_identifier_bounds, grapheme_count,
    has_camel_boundary, is_latin_term, is_whitespace_only, looks_like_command,
    looks_like_parameter, looks_like_path, looks_like_secret, looks_like_url,
    shared_term_prefix_extension,
};
use crate::diff::{diff_raw, diff_raw_with, validate_side, verify_reconstruction};
use crate::model::{
    reasons, Analysis, AppliedRef, ByteRange, CoreError, Decision, DecisionKind, DecisionRange,
    DetailedAnalysis, RawChange,
};
use crate::protection::{find_protected_spans, protected_reason_for_ranges};
use similar::Algorithm;

pub fn analyze(before: &str, after: &str, applied: &[AppliedRef]) -> Result<Analysis, CoreError> {
    analyze_with_algorithm(before, after, applied, Algorithm::Myers)
}

/// Detailed analysis retains the expanded byte ranges and protection state for
/// each decision so experiment features can be extracted without changing the
/// protocol v1 `analyze` output.
pub fn analyze_detailed(
    before: &str,
    after: &str,
    applied: &[AppliedRef],
) -> Result<DetailedAnalysis, CoreError> {
    analyze_detailed_with_algorithm(before, after, applied, Algorithm::Myers)
}

/// Diagnostic entry point used by the Myers/Patience baseline comparison.
/// Production learning always calls [`analyze`] (Myers).
pub fn analyze_with_algorithm(
    before: &str,
    after: &str,
    applied: &[AppliedRef],
    algorithm: Algorithm,
) -> Result<Analysis, CoreError> {
    Ok(analyze_detailed_with_algorithm(before, after, applied, algorithm)?.analysis)
}

fn analyze_detailed_with_algorithm(
    before: &str,
    after: &str,
    applied: &[AppliedRef],
    algorithm: Algorithm,
) -> Result<DetailedAnalysis, CoreError> {
    validate_side(before, "before")?;
    validate_side(after, "after")?;
    if before == after {
        return Ok(DetailedAnalysis {
            analysis: Analysis::empty(),
            ranges: Vec::new(),
        });
    }
    let raw = if algorithm == Algorithm::Myers {
        diff_raw(before, after)?
    } else {
        diff_raw_with(before, after, algorithm)?
    };
    verify_reconstruction(before, after, &raw)?;

    // Protection spans are computed once for both snapshots before any
    // candidate branch, including Latin normalization groups.
    let before_spans = find_protected_spans(before);
    let after_spans = find_protected_spans(after);

    let mut decisions = Vec::new();
    let mut ranges = Vec::new();
    let mut consumed = vec![false; raw.len()];

    // 1. Applied rule feedback (revert detection) runs first.
    for app in applied {
        handle_applied(
            app,
            before,
            raw.as_slice(),
            &mut consumed,
            &mut decisions,
            &mut ranges,
        );
    }

    // 2. Latin normalization groups: merge adjacent partial changes within a
    // shared phrase, e.g. `neo vim` -> `Neovim` or `github` -> `GitHub`.
    let mut i = 0usize;
    while i < raw.len() {
        if consumed[i] {
            i += 1;
            continue;
        }
        let mut best: Option<LatinGroupMatch> = None;
        let mut j = i;
        loop {
            let ids: Vec<usize> = (i..=j).filter(|idx| !consumed[*idx]).collect();
            if ids.len() == j - i + 1 {
                if let Some((b_range, a_range)) = combined_expanded_range(before, after, &raw, i, j)
                {
                    if !ranges_overlap_others(&raw, &consumed, &ids, b_range, a_range) {
                        let from = before[b_range.as_range()].to_string();
                        let to = after[a_range.as_range()].to_string();
                        let protected = protected_reason_for_ranges(
                            &before_spans,
                            &after_spans,
                            b_range,
                            a_range,
                        );
                        let reason = if let Some(reason) = protected {
                            Some((reason, true))
                        } else {
                            latin_normalization(&from, &to).map(|reason| (reason, false))
                        };
                        if let Some((reason, protected)) = reason {
                            best = Some((
                                j,
                                ids.clone(),
                                from,
                                to,
                                reason,
                                protected,
                                b_range,
                                a_range,
                            ));
                        }
                    }
                }
            }
            if j + 1 < raw.len()
                && !consumed[j + 1]
                && changes_can_merge(before, after, &raw[j], &raw[j + 1])
            {
                j += 1;
            } else {
                break;
            }
        }
        if let Some((last_j, ids, from, to, reason, protected, b_range, a_range)) = best {
            for id in &ids {
                consumed[*id] = true;
            }
            if protected {
                decisions.push(Decision::skip(ids, from, to, reason));
            } else {
                decisions.push(Decision::candidate(ids, from, to, reason));
            }
            ranges.push(DecisionRange {
                before: b_range,
                after: a_range,
                protected,
            });
            if last_j >= i {
                i = last_j + 1;
                continue;
            }
        }
        i += 1;
    }

    // 3. Remaining raw changes: expand, protect, classify.
    for (idx, change) in raw.iter().enumerate() {
        if consumed[idx] {
            continue;
        }
        let mut before_range = change.before_bytes;
        let mut after_range = change.after_bytes;
        let (wb, wa) = expand_identifier_bounds(before, after, before_range, after_range);
        let (wb, wa) = extend_aligned_ascii_context(before, after, wb, wa, &raw, idx..=idx);
        before_range = wb;
        after_range = wa;

        let from_initial = before
            .get(before_range.as_range())
            .ok_or(CoreError::InvalidRange)?;
        let to_initial = after
            .get(after_range.as_range())
            .ok_or(CoreError::InvalidRange)?;
        let gf = grapheme_count(from_initial);
        let gt = grapheme_count(to_initial);
        if (gf == 1 && gt > 1) || (gt == 1 && gf > 1) {
            let delta =
                shared_term_prefix_extension(before, after, before_range.start, after_range.start);
            if delta > 0 && before_range.start >= delta && after_range.start >= delta {
                let expanded_b = ByteRange::new(before_range.start - delta, before_range.end);
                let expanded_a = ByteRange::new(after_range.start - delta, after_range.end);
                if !ranges_overlap_others(&raw, &consumed, &[idx], expanded_b, expanded_a) {
                    before_range = expanded_b;
                    after_range = expanded_a;
                }
            }
        }

        let from = before
            .get(before_range.as_range())
            .ok_or(CoreError::InvalidRange)?
            .to_string();
        let to = after
            .get(after_range.as_range())
            .ok_or(CoreError::InvalidRange)?
            .to_string();

        if let Some(reason) =
            protected_reason_for_ranges(&before_spans, &after_spans, before_range, after_range)
        {
            let ids = vec![idx];
            consumed[idx] = true;
            decisions.push(Decision::skip(ids, from, to, reason));
            ranges.push(DecisionRange {
                before: before_range,
                after: after_range,
                protected: true,
            });
            continue;
        }

        let (kind, reason) = classify_change(ChangeContext {
            before,
            after,
            from: &from,
            to: &to,
            before_range,
            after_range,
        });
        let ids = vec![idx];
        consumed[idx] = true;
        let decision = match kind {
            DecisionKind::Candidate => Decision::candidate(ids, from, to, reason),
            DecisionKind::Skip => Decision::skip(ids, from, to, reason),
            DecisionKind::Uncertain => Decision::uncertain(ids, from, to, reason),
            DecisionKind::Ambiguous => Decision::ambiguous(ids, from, to, reason),
            DecisionKind::Reverted => Decision::uncertain(ids, from, to, reason),
        };
        decisions.push(decision);
        ranges.push(DecisionRange {
            before: before_range,
            after: after_range,
            protected: is_protected_reason(reason),
        });
    }

    Ok(DetailedAnalysis {
        analysis: Analysis {
            raw_changes: raw,
            decisions,
        },
        ranges,
    })
}

pub fn is_protected_reason(reason: &str) -> bool {
    matches!(
        reason,
        reasons::PROTECTED_NUMBER
            | reasons::PROTECTED_NEGATION
            | reasons::PROTECTED_PARAMETER
            | reasons::PROTECTED_PATH
            | reasons::PROTECTED_URL
            | reasons::PROTECTED_COMMAND
            | reasons::PROTECTED_SECRET
            | reasons::PROTECTED_CODE
            | reasons::PROTECTED_EMAIL
    )
}

fn handle_applied(
    app: &AppliedRef,
    before: &str,
    raw: &[RawChange],
    consumed: &mut [bool],
    decisions: &mut Vec<Decision>,
    ranges: &mut Vec<DecisionRange>,
) {
    let display = app.display_bytes;
    if display.start > display.end || display.end > before.len() {
        return;
    }
    if !before.is_char_boundary(display.start) || !before.is_char_boundary(display.end) {
        return;
    }
    let Some(display_text) = before.get(display.as_range()) else {
        return;
    };

    let overlapping: Vec<usize> = raw
        .iter()
        .enumerate()
        .filter(|(_, change)| {
            change.before_bytes.overlaps(display)
                || (change.before_bytes.is_empty()
                    && change.before_bytes.start >= display.start
                    && change.before_bytes.start <= display.end)
        })
        .map(|(idx, _)| idx)
        .collect();
    if overlapping.is_empty() {
        return;
    }

    if display_text != app.to {
        for idx in overlapping {
            if consumed[idx] {
                continue;
            }
            consumed[idx] = true;
            decisions.push(Decision::uncertain(
                vec![idx],
                raw[idx].from.clone(),
                raw[idx].to.clone(),
                reasons::STALE_APPLIED_REF,
            ));
            ranges.push(DecisionRange {
                before: raw[idx].before_bytes,
                after: raw[idx].after_bytes,
                protected: false,
            });
        }
        return;
    }

    let exact = raw
        .iter()
        .enumerate()
        .find(|(idx, change)| !consumed[*idx] && change.before_bytes == display);
    if let Some((idx, change)) = exact {
        consumed[idx] = true;
        if change.to == app.from && change.from == app.to {
            if unique_occurrence_context(before, display, &app.to) {
                decisions.push(Decision::reverted(
                    vec![idx],
                    change.from.clone(),
                    change.to.clone(),
                    app.rule_id.clone(),
                    app.revision,
                ));
            } else {
                decisions.push(Decision::uncertain(
                    vec![idx],
                    change.from.clone(),
                    change.to.clone(),
                    reasons::AMBIGUOUS_ALIGNMENT,
                ));
            }
        } else if change.to.is_empty() {
            decisions.push(Decision::uncertain(
                vec![idx],
                change.from.clone(),
                change.to.clone(),
                reasons::APPLIED_DELETED,
            ));
        } else {
            decisions.push(Decision::uncertain(
                vec![idx],
                change.from.clone(),
                change.to.clone(),
                reasons::REVERT_UNCERTAIN,
            ));
        }
        ranges.push(DecisionRange {
            before: change.before_bytes,
            after: change.after_bytes,
            protected: false,
        });
        return;
    }

    // Myers may split a whole-word replacement into several small raw changes
    // (`Neovim -> Claude` or `Cmux -> Cmax`) when letters are shared. Rebuild
    // the full replacement over the applied display range when every raw change
    // is contained inside it; this preserves exact-revert priority and avoids
    // mistaking a full revert for an uncertain partial edit.
    let all_unconsumed = overlapping.iter().all(|idx| !consumed[*idx]);
    if all_unconsumed {
        let mut ordered = overlapping.clone();
        ordered.sort_by_key(|idx| raw[*idx].before_bytes.start);
        let mut rebuilt = String::new();
        let mut cursor = display.start;
        let mut contained = true;
        for idx in &ordered {
            let change = &raw[*idx];
            if !display.contains_range(change.before_bytes)
                || change.before_bytes.start < cursor
                || change.before_bytes.end > display.end
            {
                contained = false;
                break;
            }
            let Some(gap) = before.get(cursor..change.before_bytes.start) else {
                contained = false;
                break;
            };
            rebuilt.push_str(gap);
            rebuilt.push_str(&change.to);
            cursor = change.before_bytes.end;
        }
        if contained {
            if let Some(tail) = before.get(cursor..display.end) {
                rebuilt.push_str(tail);
            } else {
                contained = false;
            }
        }
        if contained && rebuilt == app.from {
            for idx in &overlapping {
                consumed[*idx] = true;
            }
            if unique_occurrence_context(before, display, &app.to) {
                decisions.push(Decision::reverted(
                    overlapping.clone(),
                    display_text.to_string(),
                    rebuilt.clone(),
                    app.rule_id.clone(),
                    app.revision,
                ));
            } else {
                decisions.push(Decision::uncertain(
                    overlapping.clone(),
                    display_text.to_string(),
                    rebuilt.clone(),
                    reasons::AMBIGUOUS_ALIGNMENT,
                ));
            }
            let after_start = after_offset_for_position(raw, display.start);
            ranges.push(DecisionRange {
                before: display,
                after: ByteRange::new(after_start, after_start + rebuilt.len()),
                protected: false,
            });
            return;
        }
        if contained && rebuilt.is_empty() {
            for idx in &overlapping {
                consumed[*idx] = true;
            }
            decisions.push(Decision::uncertain(
                overlapping,
                display_text.to_string(),
                rebuilt,
                reasons::APPLIED_DELETED,
            ));
            let after_start = after_offset_for_position(raw, display.start);
            ranges.push(DecisionRange {
                before: display,
                after: ByteRange::new(after_start, after_start),
                protected: false,
            });
            return;
        }
    }

    for idx in overlapping {
        if consumed[idx] {
            continue;
        }
        let change = &raw[idx];
        consumed[idx] = true;
        let reason = if change.to.is_empty() && change.before_bytes.contains_range(display) {
            reasons::APPLIED_DELETED
        } else {
            reasons::REVERT_UNCERTAIN
        };
        decisions.push(Decision::uncertain(
            vec![idx],
            change.from.clone(),
            change.to.clone(),
            reason,
        ));
        ranges.push(DecisionRange {
            before: change.before_bytes,
            after: change.after_bytes,
            protected: false,
        });
    }
}

fn after_offset_for_position(raw: &[RawChange], position: usize) -> usize {
    let mut delta: isize = 0;
    for change in raw {
        let before = change.before_bytes;
        if before.is_empty() {
            if before.start < position {
                delta += change.after_bytes.len() as isize;
            }
        } else if before.end <= position {
            delta += change.after_bytes.len() as isize - before.len() as isize;
        }
    }
    (position as isize + delta).max(0) as usize
}

fn unique_occurrence_context(text: &str, target: ByteRange, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let occurrences: Vec<usize> = text.match_indices(needle).map(|(idx, _)| idx).collect();
    if occurrences.len() <= 1 {
        return true;
    }
    let target_context = context_window(text, target.start, target.end);
    for start in occurrences {
        let end = start + needle.len();
        if start == target.start && end == target.end {
            continue;
        }
        if context_window(text, start, end) == target_context {
            return false;
        }
    }
    true
}

fn context_window(text: &str, start: usize, end: usize) -> (String, String) {
    let left: Vec<char> = text[..start].chars().rev().take(8).collect();
    let left: String = left.into_iter().rev().collect();
    let right: String = text[end..].chars().take(8).collect();
    (left, right)
}

fn combined_expanded_range(
    before: &str,
    after: &str,
    raw: &[RawChange],
    start_idx: usize,
    end_idx: usize,
) -> Option<(ByteRange, ByteRange)> {
    let first = &raw[start_idx];
    let last = &raw[end_idx];
    let raw_b = ByteRange::new(first.before_bytes.start, last.before_bytes.end);
    let raw_a = ByteRange::new(first.after_bytes.start, last.after_bytes.end);
    if raw_b.end > before.len() || raw_a.end > after.len() {
        return None;
    }
    let (b, a) = expand_identifier_bounds(before, after, raw_b, raw_a);
    let (b, a) = extend_aligned_ascii_context(before, after, b, a, raw, start_idx..=end_idx);
    if !before.is_char_boundary(b.start)
        || !before.is_char_boundary(b.end)
        || !after.is_char_boundary(a.start)
        || !after.is_char_boundary(a.end)
    {
        return None;
    }
    Some((b, a))
}

fn changes_are_adjacent(before: &str, after: &str, prev: &RawChange, next: &RawChange) -> bool {
    if next.before_bytes.start < prev.before_bytes.end
        || next.after_bytes.start < prev.after_bytes.end
    {
        return false;
    }
    let Some(bgap) = before.get(prev.before_bytes.end..next.before_bytes.start) else {
        return false;
    };
    let Some(agap) = after.get(prev.after_bytes.end..next.after_bytes.start) else {
        return false;
    };
    gap_all_identifier_chars(bgap) && gap_all_identifier_chars(agap)
}

fn gap_all_identifier_chars(gap: &str) -> bool {
    gap.chars()
        .all(|c| c.is_ascii() && crate::boundary::is_ascii_term_char(c))
}

/// Adjacent English fragments in one phrase may be merged when the unchanged
/// gap between them is identical on both sides and contains at most one ASCII
/// space/tab run plus identifier characters (e.g. `sublime text -> Sublime
/// Text`). Punctuation, line breaks and other edits stop the merge.
fn changes_can_merge(before: &str, after: &str, prev: &RawChange, next: &RawChange) -> bool {
    if changes_are_adjacent(before, after, prev, next) {
        return true;
    }
    let Some(bgap) = before.get(prev.before_bytes.end..next.before_bytes.start) else {
        return false;
    };
    let Some(agap) = after.get(prev.after_bytes.end..next.after_bytes.start) else {
        return false;
    };
    if bgap != agap || bgap.contains('\n') || bgap.contains('\r') || bgap.is_empty() {
        return false;
    }
    let mut whitespace_runs = 0usize;
    let mut in_whitespace = false;
    for c in bgap.chars() {
        if c == ' ' || c == '\t' {
            if !in_whitespace {
                whitespace_runs += 1;
                in_whitespace = true;
            }
            if whitespace_runs > 1 {
                return false;
            }
        } else if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
            in_whitespace = false;
        } else {
            // Punctuation (including '.') stops phrase merging.
            return false;
        }
    }
    whitespace_runs == 1
}

/// Extend both sides over identical ASCII term characters directly before or
/// after the change, giving whole mixed terms such as `麦克OS -> macOS`.
fn extend_aligned_ascii_context(
    before: &str,
    after: &str,
    before_range: ByteRange,
    after_range: ByteRange,
    raw: &[RawChange],
    own_ids: std::ops::RangeInclusive<usize>,
) -> (ByteRange, ByteRange) {
    if before_range.is_empty() || after_range.is_empty() {
        return (before_range, after_range);
    }
    let mut b = before_range;
    let mut a = after_range;
    // Shared ASCII prefix.
    loop {
        if b.start == 0 || a.start == 0 {
            break;
        }
        let Some(bc) = before[..b.start].chars().next_back() else {
            break;
        };
        let Some(ac) = after[..a.start].chars().next_back() else {
            break;
        };
        if bc != ac || !bc.is_ascii() || !crate::boundary::is_ascii_term_char(bc) {
            break;
        }
        b.start -= bc.len_utf8();
        a.start -= ac.len_utf8();
    }
    // Shared ASCII suffix.
    while let Some(bc) = before[b.end..].chars().next() {
        let Some(ac) = after[a.end..].chars().next() else {
            break;
        };
        if bc != ac || !bc.is_ascii() || !crate::boundary::is_ascii_term_char(bc) {
            break;
        }
        b.end += bc.len_utf8();
        a.end += ac.len_utf8();
    }
    for (idx, change) in raw.iter().enumerate() {
        if own_ids.contains(&idx) {
            continue;
        }
        if range_conflicts(b, change.before_bytes) || range_conflicts(a, change.after_bytes) {
            return (before_range, after_range);
        }
    }
    (b, a)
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

fn ranges_overlap_others(
    raw: &[RawChange],
    _consumed: &[bool],
    group_ids: &[usize],
    before_range: ByteRange,
    after_range: ByteRange,
) -> bool {
    for (idx, change) in raw.iter().enumerate() {
        if group_ids.contains(&idx) {
            continue;
        }
        if range_conflicts(before_range, change.before_bytes)
            || range_conflicts(after_range, change.after_bytes)
        {
            return true;
        }
    }
    false
}

type LatinGroupMatch = (
    usize,
    Vec<usize>,
    String,
    String,
    &'static str,
    bool,
    ByteRange,
    ByteRange,
);

pub(crate) fn latin_normalization(from: &str, to: &str) -> Option<&'static str> {
    if from == to || !is_latin_term(from) || !is_latin_term(to) {
        return None;
    }
    if from.eq_ignore_ascii_case(to) {
        return Some(reasons::CASE_NORMALIZATION);
    }
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| !matches!(c, ' ' | '.' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect()
    };
    if norm(from) == norm(to) {
        return Some(reasons::SEPARATOR_NORMALIZATION);
    }
    None
}

struct ChangeContext<'a> {
    before: &'a str,
    after: &'a str,
    from: &'a str,
    to: &'a str,
    before_range: ByteRange,
    after_range: ByteRange,
}

fn classify_change(ctx: ChangeContext<'_>) -> (DecisionKind, &'static str) {
    let ChangeContext {
        before,
        after,
        from,
        to,
        before_range,
        after_range,
    } = ctx;
    if (from.trim().is_empty() && to.trim().is_empty())
        || (is_whitespace_only(from) && is_whitespace_only(to))
    {
        return (DecisionKind::Skip, reasons::WHITESPACE_ONLY);
    }

    // Protected material takes priority over other skips. Structural context
    // (token and line) catches small changes inside paths, flags, commands or
    // URLs even when only one character was edited.
    let combined_changed = format!("{from}\n{to}");
    if looks_like_secret(&combined_changed) {
        return (DecisionKind::Skip, reasons::PROTECTED_SECRET);
    }
    if looks_like_url(&combined_changed) {
        return (DecisionKind::Skip, reasons::PROTECTED_URL);
    }
    if looks_like_path(&combined_changed) {
        return (DecisionKind::Skip, reasons::PROTECTED_PATH);
    }
    if looks_like_command(&combined_changed) {
        return (DecisionKind::Skip, reasons::PROTECTED_COMMAND);
    }
    if looks_like_parameter(&combined_changed) {
        return (DecisionKind::Skip, reasons::PROTECTED_PARAMETER);
    }
    // 纯数量/日期/否定变化保护；但中文到含字母与数字的技术标识符（如
    // 型号/版本/项目名）属于术语替换，不能因目标含数字而整体跳过。
    let technical_identifier_target = contains_cjk(from)
        && is_latin_term(to)
        && to.chars().any(|c| c.is_ascii_alphabetic())
        && to.chars().any(|c| c.is_ascii_digit());
    if (contains_numeric(from) || contains_numeric(to)) && !technical_identifier_target {
        return (DecisionKind::Skip, reasons::PROTECTED_NUMBER);
    }
    if contains_negation(from) || contains_negation(to) {
        return (DecisionKind::Skip, reasons::PROTECTED_NEGATION);
    }

    let max_graphemes = grapheme_count(from).max(grapheme_count(to));
    let max_bytes = from.len().max(to.len());
    if max_graphemes > 24 || max_bytes > 80 {
        return (DecisionKind::Skip, reasons::LONG_REWRITE);
    }

    // Pure insertions/deletions need unambiguous alignment.
    if before_range.is_empty() && !after_range.is_empty() {
        if after.match_indices(to).count() > 1 {
            return (DecisionKind::Ambiguous, reasons::AMBIGUOUS_ALIGNMENT);
        }
        return (DecisionKind::Skip, reasons::PURE_INSERT);
    }
    if !before_range.is_empty() && after_range.is_empty() {
        if before.match_indices(from).count() > 1 {
            return (DecisionKind::Ambiguous, reasons::AMBIGUOUS_ALIGNMENT);
        }
        return (DecisionKind::Skip, reasons::PURE_DELETE);
    }

    if grapheme_count(from) <= 1 || grapheme_count(to) <= 1 {
        return (DecisionKind::Skip, reasons::SINGLE_GRAPHEME);
    }

    if contains_cjk(from)
        && is_latin_term(to)
        && !to.contains(' ')
        && has_camel_boundary(to)
        && grapheme_count(from) >= 4
        && !has_aligned_ascii_affix(from, to)
    {
        return (DecisionKind::Ambiguous, reasons::AMBIGUOUS_SPLIT);
    }

    if is_latin_term(from) && is_latin_term(to) {
        if let Some(reason) = latin_normalization(from, to) {
            return (DecisionKind::Candidate, reason);
        }
        return (DecisionKind::Skip, reasons::ENGLISH_TO_ENGLISH);
    }

    if contains_cjk(from) && is_latin_term(to) {
        return (DecisionKind::Candidate, reasons::TERM_LIKE);
    }

    if is_safe_phrase_replacement(from, to) {
        return (DecisionKind::Candidate, reasons::TERM_PHRASE);
    }

    (DecisionKind::Skip, reasons::NON_TERM_REPLACEMENT)
}

/// Shared ASCII prefix/suffix aligned on both sides of a CJK-to-Latin change
/// (e.g. `麦克OS -> macOS`) is evidence of a complete mixed term, not an
/// ambiguous split. Only ASCII term characters count as aligned affixes.
fn has_aligned_ascii_affix(from: &str, to: &str) -> bool {
    let shared_prefix = from
        .chars()
        .zip(to.chars())
        .take_while(|(a, b)| a == b && a.is_ascii() && crate::boundary::is_ascii_term_char(*a))
        .count();
    if shared_prefix > 0 {
        return true;
    }
    let shared_suffix = from
        .chars()
        .rev()
        .zip(to.chars().rev())
        .take_while(|(a, b)| a == b && a.is_ascii() && crate::boundary::is_ascii_term_char(*a))
        .count();
    shared_suffix > 0
}

/// New phrase-like replacements that do not fit the four observation
/// categories are sent to manual review (legacy candidate / review-only in
/// experiment paths), never silently auto-promoted. Pure CJK rewrites retain
/// the historical non_term_replacement skip; mixed CJK/ASCII phrases or CJK
/// phrases with spaces qualify.
fn is_safe_phrase_replacement(from: &str, to: &str) -> bool {
    let from_has_cjk = contains_cjk(from);
    let to_has_cjk = contains_cjk(to);
    let from_ascii = from.chars().any(|c| c.is_ascii());
    let to_ascii = to.chars().any(|c| c.is_ascii());
    let mixed =
        (from_has_cjk && from_ascii) || (to_has_cjk && to_ascii) || (from_has_cjk != to_has_cjk);
    let spaced_cjk = (from_has_cjk || to_has_cjk) && (from.contains(' ') || to.contains(' '));
    if !(mixed || spaced_cjk) {
        return false;
    }
    valid_phrase_side(from) && valid_phrase_side(to)
}

fn valid_phrase_side(text: &str) -> bool {
    if text.is_empty() || text.trim() != text || text.contains('\n') || text.contains('\t') {
        return false;
    }
    if text.contains("  ") {
        return false;
    }
    text.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || crate::boundary::is_ascii_term_char(c)
            || crate::boundary::is_cjk(c)
    })
}
