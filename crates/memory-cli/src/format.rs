use memory_core::boundary::is_cjk;
use memory_core::find_protected_spans;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormatEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatOutcome {
    pub text: String,
    pub edits: Vec<FormatEdit>,
    pub status: &'static str,
}

fn is_term_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '#' | '-' | '_')
}

fn valid_term(token: &str) -> bool {
    token.chars().any(|c| c.is_ascii_alphabetic())
        && token
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
}

fn overlaps_protected(start: usize, end: usize, protected: &[memory_core::ProtectedSpan]) -> bool {
    protected
        .iter()
        .any(|span| span.range.start < end && start < span.range.end)
}

/// 轻量排版引擎：只在汉字与完整拉丁术语或已识别数字型号交界处插入一个空格。
/// 保护区间、换行、缩进、Emoji 与组合字符保持逐字节不变。
pub fn format_text(text: &str) -> FormatOutcome {
    let protected = find_protected_spans(text);
    let mut edits: Vec<FormatEdit> = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for idx in 1..chars.len() {
        let (pos, right) = chars[idx];
        let (left_pos, left) = chars[idx - 1];
        if left.is_whitespace() || right.is_whitespace() {
            continue;
        }
        let left_is_cjk = is_cjk(left);
        let right_is_cjk = is_cjk(right);
        if left_is_cjk == right_is_cjk {
            continue;
        }
        let term_range = if right_is_cjk {
            // 左侧必须是完整拉丁术语
            if !is_term_char(left) {
                continue;
            }
            let mut start_idx = idx - 1;
            while start_idx > 0 && is_term_char(chars[start_idx - 1].1) {
                start_idx -= 1;
            }
            let start = chars[start_idx].0;
            let end = left_pos + left.len_utf8();
            (start, end)
        } else {
            if !is_term_char(right) {
                continue;
            }
            let mut end_idx = idx;
            while end_idx + 1 < chars.len() && is_term_char(chars[end_idx + 1].1) {
                end_idx += 1;
            }
            let start = pos;
            let end = chars[end_idx].0 + chars[end_idx].1.len_utf8();
            (start, end)
        };
        let (token_start, token_end) = term_range;
        let Some(token) = text.get(token_start..token_end) else {
            continue;
        };
        if !valid_term(token) {
            continue;
        }
        if overlaps_protected(token_start, token_end, &protected)
            || overlaps_protected(pos, pos + 1, &protected)
        {
            continue;
        }
        edits.push(FormatEdit {
            start: pos,
            end: pos,
            replacement: " ".to_string(),
        });
    }
    edits.sort_by_key(|edit| edit.start);
    edits.dedup_by_key(|edit| edit.start);
    if edits.is_empty() {
        return FormatOutcome {
            text: text.to_string(),
            edits,
            status: "ok",
        };
    }
    let mut preview = String::with_capacity(text.len() + edits.len());
    let mut cursor = 0usize;
    for edit in &edits {
        if edit.start < cursor || edit.start > text.len() || !text.is_char_boundary(edit.start) {
            continue;
        }
        preview.push_str(&text[cursor..edit.start]);
        preview.push_str(&edit.replacement);
        cursor = edit.end;
    }
    preview.push_str(&text[cursor..]);
    FormatOutcome {
        text: preview,
        edits,
        status: "ok",
    }
}

pub fn unavailable_outcome(text: &str) -> FormatOutcome {
    FormatOutcome {
        text: text.to_string(),
        edits: Vec::new(),
        status: "unavailable",
    }
}
