use crate::boundary::{
    looks_like_command, looks_like_parameter, looks_like_path, looks_like_secret, looks_like_url,
};
use crate::model::{reasons, ByteRange};

/// A protected region of an original snapshot. Protection is computed before
/// any learning branch (including Latin normalization groups) so expanded
/// boundaries cannot bypass path/command/secret checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProtectedSpan {
    pub range: ByteRange,
    pub reason: &'static str,
}

/// Compute protected UTF-8 half-open ranges for one text snapshot.
///
/// Covers fenced and inline code, command prompts (including inline `$ `),
/// URLs, e-mail addresses, paths, parameters, and secret-like tokens/lines.
pub fn find_protected_spans(text: &str) -> Vec<ProtectedSpan> {
    let mut spans: Vec<ProtectedSpan> = Vec::new();
    let mut offset = 0usize;
    let mut fence: Option<(u8, usize)> = None;

    for line in text.split_inclusive('\n') {
        let line_start = offset;
        let line_with_newline = line;
        offset += line.len();
        let line_no_nl = line_with_newline
            .strip_suffix('\n')
            .unwrap_or(line_with_newline);
        let line_no_cr = line_no_nl.strip_suffix('\r').unwrap_or(line_no_nl);
        let trimmed = line_no_cr.trim_start_matches([' ', '\t']);

        if let Some((fence_char, fence_len)) = fence {
            spans.push(ProtectedSpan {
                range: ByteRange::new(line_start, line_start + line_no_cr.len()),
                reason: reasons::PROTECTED_CODE,
            });
            if is_closing_fence(trimmed, fence_char, fence_len) {
                fence = None;
            }
            continue;
        }

        if let Some((fence_char, fence_len)) = opening_fence(trimmed) {
            fence = Some((fence_char, fence_len));
            spans.push(ProtectedSpan {
                range: ByteRange::new(line_start, line_start + line_no_cr.len()),
                reason: reasons::PROTECTED_CODE,
            });
            continue;
        }

        let line_range = ByteRange::new(line_start, line_start + line_no_cr.len());
        scan_line_protection(line_no_cr, line_start, line_range, &mut spans);
    }

    spans.sort_by(|a, b| {
        a.range
            .start
            .cmp(&b.range.start)
            .then_with(|| b.range.end.cmp(&a.range.end))
            .then_with(|| a.reason.cmp(b.reason))
    });
    spans
}

fn opening_fence(trimmed: &str) -> Option<(u8, usize)> {
    let bytes = trimmed.as_bytes();
    if bytes.len() < 3 {
        return None;
    }
    let ch = bytes[0];
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let len = bytes.iter().take_while(|b| **b == ch).count();
    if len >= 3 {
        Some((ch, len))
    } else {
        None
    }
}

fn is_closing_fence(trimmed: &str, fence_char: u8, fence_len: usize) -> bool {
    let bytes = trimmed.as_bytes();
    let len = bytes.iter().take_while(|b| **b == fence_char).count();
    if len < fence_len {
        return false;
    }
    bytes[len..]
        .iter()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r'))
}

fn scan_line_protection(
    line: &str,
    line_start: usize,
    line_range: ByteRange,
    spans: &mut Vec<ProtectedSpan>,
) {
    // A line carrying an explicit secret marker is protected as a whole so a
    // nearby value never becomes learnable evidence.
    if has_secret_marker(&line.to_ascii_lowercase()) {
        spans.push(ProtectedSpan {
            range: line_range,
            reason: reasons::PROTECTED_SECRET,
        });
        return;
    }

    let code_ranges = inline_code_ranges(line);

    // Inline command prompts and shell control operators protect the rest of
    // the line, including natural-looking tokens that follow `$ `, unless the
    // prompt itself is inside an inline code span.
    if let Some(inline_command_start) = inline_command_offset(line, &code_ranges) {
        for (open, close) in &code_ranges {
            if *close <= inline_command_start {
                spans.push(ProtectedSpan {
                    range: ByteRange::new(line_start + open, line_start + close),
                    reason: reasons::PROTECTED_CODE,
                });
            }
        }
        scan_tokens(line, inline_command_start, line_start, spans);
        spans.push(ProtectedSpan {
            range: ByteRange::new(line_start + inline_command_start, line_range.end),
            reason: reasons::PROTECTED_COMMAND,
        });
        return;
    }
    if looks_like_command(line) {
        spans.push(ProtectedSpan {
            range: line_range,
            reason: reasons::PROTECTED_COMMAND,
        });
        return;
    }

    for (open, close) in &code_ranges {
        spans.push(ProtectedSpan {
            range: ByteRange::new(line_start + open, line_start + close),
            reason: reasons::PROTECTED_CODE,
        });
    }

    scan_tokens(line, line.len(), line_start, spans);
}

// Token-level URL/e-mail/path/parameter/secret detection. Split on ASCII and
// Unicode whitespace; mixed CJK tokens are narrowed to the detected protected
// subrange so adjacent prose remains processable.
fn scan_tokens(line: &str, scan_end: usize, line_start: usize, spans: &mut Vec<ProtectedSpan>) {
    let mut token_start: Option<usize> = None;
    let mut pending_option_value = false;
    let handle_token =
        |start: usize, end: usize, spans: &mut Vec<ProtectedSpan>, pending: &mut bool| {
            let token = &line[start..end];
            if *pending {
                *pending = false;
                let next_is_option = token
                    .trim_matches(|c: char| "\"'()[]{}<>，。；：,:;!?".contains(c))
                    .starts_with('-');
                if !next_is_option {
                    spans.push(ProtectedSpan {
                        range: ByteRange::new(line_start + start, line_start + end),
                        reason: reasons::PROTECTED_PARAMETER,
                    });
                    return;
                }
            }
            classify_token(line, start, end, line_start, spans);
            let core = trim_token_punctuation(token);
            if core.starts_with('-')
                && !core.contains('=')
                && core.len() > 1
                && looks_like_parameter(core)
            {
                *pending = true;
            }
        };
    for (idx, ch) in line[..scan_end].char_indices() {
        if ch.is_whitespace() || is_cjk_protection_delimiter(ch) {
            if let Some(start) = token_start.take() {
                handle_token(start, idx, spans, &mut pending_option_value);
            }
        } else if token_start.is_none() {
            token_start = Some(idx);
        }
    }
    if let Some(start) = token_start {
        handle_token(start, scan_end, spans, &mut pending_option_value);
    }
}

fn inline_code_ranges(line: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut i = 0usize;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|b| **b == b'`').count();
            let open = i;
            let mut j = i + run;
            let mut close = None;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let close_run = bytes[j..].iter().take_while(|b| **b == b'`').count();
                    if close_run == run {
                        close = Some(j + close_run);
                        break;
                    }
                    j += close_run;
                } else {
                    j += 1;
                }
            }
            let end = close.unwrap_or(bytes.len());
            ranges.push((open, end));
            i = end;
        } else {
            i += 1;
        }
    }
    ranges
}

fn classify_token(
    line: &str,
    start: usize,
    end: usize,
    line_start: usize,
    spans: &mut Vec<ProtectedSpan>,
) {
    let token = &line[start..end];
    let range = ByteRange::new(line_start + start, line_start + end);
    let trimmed = trim_token_punctuation(token);
    let core = if trimmed.is_empty() { token } else { trimmed };

    if looks_like_secret(core) {
        spans.push(ProtectedSpan {
            range,
            reason: reasons::PROTECTED_SECRET,
        });
        return;
    }
    let emails = email_ranges(token);
    if !emails.is_empty() {
        for (email_start, email_end) in emails {
            spans.push(ProtectedSpan {
                range: ByteRange::new(
                    line_start + start + email_start,
                    line_start + start + email_end,
                ),
                reason: reasons::PROTECTED_EMAIL,
            });
        }
        return;
    }
    if let Some(url_start) = url_start_in_token(token) {
        spans.push(ProtectedSpan {
            range: ByteRange::new(line_start + start + url_start, range.end),
            reason: reasons::PROTECTED_URL,
        });
        return;
    }
    if let Some(path_start) = path_start_in_token(token) {
        spans.push(ProtectedSpan {
            range: ByteRange::new(line_start + start + path_start, range.end),
            reason: reasons::PROTECTED_PATH,
        });
        return;
    }
    if looks_like_parameter(core) || looks_like_parameter(token) {
        spans.push(ProtectedSpan {
            range,
            reason: reasons::PROTECTED_PARAMETER,
        });
    } else if looks_like_secret(token) {
        spans.push(ProtectedSpan {
            range,
            reason: reasons::PROTECTED_SECRET,
        });
    }
}

fn email_ranges(token: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for (at, ch) in token.char_indices() {
        if ch != '@' {
            continue;
        }
        let mut start = at;
        while start > 0 {
            let Some(prev) = token[..start].chars().next_back() else {
                break;
            };
            if prev.is_ascii_alphanumeric() || matches!(prev, '.' | '_' | '%' | '+' | '-') {
                start -= prev.len_utf8();
            } else {
                break;
            }
        }
        let mut end = at + ch.len_utf8();
        while end < token.len() {
            let Some(next) = token[end..].chars().next() else {
                break;
            };
            if next.is_ascii_alphanumeric() || matches!(next, '.' | '-') {
                end += next.len_utf8();
            } else {
                break;
            }
        }
        let mut core_end = end;
        while core_end > at {
            let Some(last) = token[..core_end].chars().next_back() else {
                break;
            };
            if matches!(last, '.' | ':') {
                core_end -= last.len_utf8();
            } else {
                break;
            }
        }
        if looks_like_email(&token[start..core_end]) {
            ranges.push((start, core_end));
        }
    }
    ranges.sort_unstable();
    ranges.dedup();
    ranges
}

fn url_start_in_token(token: &str) -> Option<usize> {
    let lower = token.to_ascii_lowercase();
    if let Some(sep) = lower.find("://") {
        let mut start = sep;
        while start > 0 {
            let Some(prev) = lower[..start].chars().next_back() else {
                break;
            };
            if prev.is_ascii_alphanumeric() || matches!(prev, '+' | '-' | '.') {
                start -= prev.len_utf8();
            } else {
                break;
            }
        }
        return Some(start);
    }
    for needle in ["www.", "mailto:"] {
        if let Some(index) = lower.find(needle) {
            return Some(index);
        }
    }
    None
}

fn is_ascii_path_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '~' | '+')
}

fn path_start_in_token(token: &str) -> Option<usize> {
    for (idx, c) in token.char_indices() {
        if token[idx..].starts_with("./")
            || token[idx..].starts_with("../")
            || token[idx..].starts_with("~/")
            || token[idx..].starts_with("\\\\")
        {
            return Some(idx);
        }
        if c.is_ascii_alphabetic() {
            let rest = &token[idx + c.len_utf8()..];
            if rest.starts_with(":/") || rest.starts_with(":\\") {
                return Some(idx);
            }
        }
        if c != '/' && c != '\\' {
            continue;
        }
        let prev = token[..idx].chars().next_back();
        let prev_path = prev.map(is_ascii_path_char).unwrap_or(false);
        let next = token[idx + c.len_utf8()..].chars().next();
        let next_ok = next
            .map(|n| n.is_ascii_alphanumeric() || matches!(n, '_' | '-' | '.' | '~' | '/' | '\\'))
            .unwrap_or(false);
        if !prev_path && next_ok {
            return Some(idx);
        }
        if prev_path {
            let mut start = idx;
            while start > 0 {
                let Some(prev) = token[..start].chars().next_back() else {
                    break;
                };
                if is_ascii_path_char(prev) {
                    start -= prev.len_utf8();
                } else {
                    break;
                }
            }
            if next_ok || next.map(crate::boundary::is_cjk).unwrap_or(false) {
                return Some(start);
            }
        }
    }
    None
}

fn is_cjk_protection_delimiter(c: char) -> bool {
    matches!(
        c,
        '，' | '。'
            | '；'
            | '：'
            | '！'
            | '？'
            | '、'
            | '（'
            | '）'
            | '【'
            | '】'
            | '「'
            | '」'
            | '『'
            | '』'
            | '《'
            | '》'
            | '“'
            | '”'
            | '‘'
            | '’'
    )
}

fn trim_token_punctuation(token: &str) -> &str {
    let mut out = token;
    while let Some(first) = out.chars().next() {
        if matches!(
            first,
            '"' | '\''
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | ','
                | ';'
                | '。'
                | '，'
                | '、'
                | '：'
                | '；'
                | '（'
                | '）'
                | '“'
                | '”'
                | '「'
                | '」'
        ) {
            out = &out[first.len_utf8()..];
        } else {
            break;
        }
    }
    while let Some(last) = out.chars().next_back() {
        if matches!(
            last,
            '"' | '\''
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | ','
                | ';'
                | '!'
                | '?'
                | '.'
                | ':'
                | '。'
                | '，'
                | '、'
                | '：'
                | '；'
                | '（'
                | '）'
                | '“'
                | '”'
                | '「'
                | '」'
        ) {
            out = &out[..out.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    out
}

fn has_secret_marker(lower: &str) -> bool {
    for marker in [
        "password",
        "passwd",
        "secret",
        "api_key",
        "apikey",
        "bearer ",
        "authorization:",
        "private key",
        "ssh-rsa",
        "-----begin",
    ] {
        if lower.contains(marker) {
            return true;
        }
    }
    false
}

fn looks_like_email(token: &str) -> bool {
    let Some((local, domain)) = token.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.is_empty() {
        return false;
    }
    if !local
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-'))
    {
        return false;
    }
    let Some((host, tld)) = domain.rsplit_once('.') else {
        return false;
    };
    !host.is_empty()
        && !tld.is_empty()
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

fn inline_command_offset(line: &str, code_ranges: &[(usize, usize)]) -> Option<usize> {
    let bytes = line.as_bytes();
    for (idx, b) in bytes.iter().enumerate() {
        if *b != b'$' {
            continue;
        }
        if code_ranges
            .iter()
            .any(|(open, close)| idx >= *open && idx < *close)
        {
            continue;
        }
        let prev_ok = if idx == 0 {
            true
        } else {
            let prev = line[..idx].chars().next_back();
            prev.map(|c| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '"' | '\'' | '`' | '(' | '[' | '（' | '“' | '。' | '，' | '：' | ' ' | '\t'
                    )
            })
            .unwrap_or(true)
        };
        if !prev_ok {
            continue;
        }
        let next = bytes.get(idx + 1).copied();
        if matches!(next, Some(b' ' | b'\t')) {
            let after_space = bytes[idx + 2..]
                .iter()
                .find(|b| !matches!(b, b' ' | b'\t'))
                .copied();
            if after_space.is_some() {
                return Some(idx);
            }
        }
    }
    None
}

/// True when a change over `before_range`/`after_range` intersects a protected
/// span on its corresponding snapshot. Empty (pure insertion/deletion) ranges
/// are checked at their point and against the adjacent token so editing inside
/// a path or fence stays blocked.
pub fn protected_reason_for_ranges(
    before_spans: &[ProtectedSpan],
    after_spans: &[ProtectedSpan],
    before_range: ByteRange,
    after_range: ByteRange,
) -> Option<&'static str> {
    // Priority matches the classifier order: secret, url, path, command,
    // parameter, code, email.
    let mut found: Option<&'static str> = None;
    let mut consider = |reason: &'static str| {
        found = Some(match found {
            Some(existing) if reason_priority(existing) <= reason_priority(reason) => existing,
            _ => reason,
        });
    };
    for span in before_spans {
        if range_conflicts(span.range, before_range) {
            consider(span.reason);
        }
    }
    for span in after_spans {
        if range_conflicts(span.range, after_range) {
            consider(span.reason);
        }
    }
    found
}

pub fn protected_reason_for_range(
    spans: &[ProtectedSpan],
    range: ByteRange,
) -> Option<&'static str> {
    protected_reason_for_ranges(spans, spans, range, range)
}

fn reason_priority(reason: &str) -> u8 {
    match reason {
        reasons::PROTECTED_SECRET => 0,
        reasons::PROTECTED_URL => 1,
        reasons::PROTECTED_PATH => 2,
        reasons::PROTECTED_COMMAND => 3,
        reasons::PROTECTED_PARAMETER => 4,
        reasons::PROTECTED_CODE => 5,
        reasons::PROTECTED_EMAIL => 6,
        reasons::PROTECTED_NUMBER => 7,
        reasons::PROTECTED_NEGATION => 8,
        _ => 9,
    }
}

fn range_conflicts(span: ByteRange, range: ByteRange) -> bool {
    if range.is_empty() {
        if span.is_empty() {
            return span.start == range.start;
        }
        // Insertion at the boundary of a protected token is still adjacent to
        // protected context.
        return span.start <= range.start && range.start <= span.end;
    }
    span.overlaps(range)
}

/// Check protected context using the snapshot token/line in addition to spans.
/// Used by the exact matcher so all runtime protection shares one policy.
pub fn occurrence_protected(text: &str, range: ByteRange, spans: &[ProtectedSpan]) -> bool {
    if protected_reason_for_range(spans, range).is_some() {
        return true;
    }
    let slice = text.get(range.as_range()).unwrap_or("");
    looks_like_path(slice)
        || looks_like_url(slice)
        || looks_like_secret(slice)
        || looks_like_parameter(slice)
        || looks_like_email(slice)
}
