use unicode_segmentation::UnicodeSegmentation;

use crate::model::ByteRange;

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF
        | 0x3040..=0x30FF
        | 0xAC00..=0xD7AF
        | 0x20000..=0x2A6DF
        | 0x2A700..=0x2EBEF
        | 0x2F800..=0x2FA1F
        | 0x30000..=0x323AF
    )
}

pub fn contains_cjk(text: &str) -> bool {
    text.chars().any(is_cjk)
}

/// Characters allowed inside an English technical term/identifier.
pub fn is_ascii_term_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '#' | '-' | '_')
}

/// Identifier characters used for complete-word matching protection.
pub fn is_identifier_char(c: char) -> bool {
    is_ascii_term_char(c)
}

/// True when the text is a compact Latin/technical term or phrase, such as
/// `Neovim`, `Claude Code`, `C++`, `Node.js`, `neo vim`.
pub fn is_latin_term(text: &str) -> bool {
    if text.is_empty() || text.trim() != text {
        return false;
    }
    let mut has_letter = false;
    let mut prev_space = false;
    for c in text.chars() {
        if c == ' ' {
            if prev_space {
                return false;
            }
            prev_space = true;
        } else if is_ascii_term_char(c) {
            if c.is_ascii_alphabetic() {
                has_letter = true;
            }
            prev_space = false;
        } else {
            return false;
        }
    }
    has_letter
}

pub fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

pub fn is_whitespace_only(text: &str) -> bool {
    !text.is_empty() && text.chars().all(char::is_whitespace)
}

pub fn is_numeral_char(c: char) -> bool {
    c.is_ascii_digit()
        || ('０'..='９').contains(&c)
        || matches!(
            c,
            '零' | '〇'
                | '一'
                | '二'
                | '三'
                | '四'
                | '五'
                | '六'
                | '七'
                | '八'
                | '九'
                | '十'
                | '百'
                | '千'
                | '万'
                | '亿'
                | '两'
                | '兆'
                | '壹'
                | '贰'
                | '叁'
                | '肆'
                | '伍'
                | '陆'
                | '柒'
                | '捌'
                | '玖'
                | '拾'
                | '佰'
                | '仟'
        )
}

pub fn contains_numeric(text: &str) -> bool {
    text.chars().any(is_numeral_char)
}

pub fn contains_negation(text: &str) -> bool {
    if text
        .chars()
        .any(|c| matches!(c, '不' | '没' | '别' | '勿' | '未' | '非' | '无' | '莫'))
    {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    for word in [
        "not", "no", "never", "without", "don't", "dont", "cannot", "can't", "doesn't", "doesnt",
    ] {
        if contains_ascii_word(&lower, word) {
            return true;
        }
    }
    false
}

fn contains_ascii_word(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let w = word.as_bytes();
    if w.is_empty() || w.len() > bytes.len() {
        return false;
    }
    let is_word_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'';
    for start in 0..=bytes.len() - w.len() {
        if &bytes[start..start + w.len()] == w {
            let before_ok = start == 0 || !is_word_byte(bytes[start - 1]);
            let after_ok = start + w.len() == bytes.len() || !is_word_byte(bytes[start + w.len()]);
            if before_ok && after_ok {
                return true;
            }
        }
    }
    false
}

pub fn looks_like_parameter(text: &str) -> bool {
    // Long options: --flag or --unicode-key=value. Accept any non-whitespace
    // key character so localized parameter names stay protected.
    for (idx, c) in text.char_indices() {
        if c == '-' {
            if let Some(after) = text[idx..].strip_prefix("--") {
                if after
                    .chars()
                    .next()
                    .map(|n| !n.is_whitespace() && !matches!(n, '-' | '='))
                    .unwrap_or(false)
                {
                    return true;
                }
            }
        }
    }
    // Short options at token start: -x
    for (idx, c) in text.char_indices() {
        if c == '-' {
            let at_token_start = idx == 0
                || text[..idx]
                    .chars()
                    .next_back()
                    .map(|p| p.is_whitespace() || p == '(' || p == '[')
                    .unwrap_or(true);
            let next_ok = text[idx + 1..]
                .chars()
                .next()
                .map(|n| n.is_ascii_alphabetic())
                .unwrap_or(false);
            if at_token_start && next_ok {
                return true;
            }
        }
    }
    // key=value assignments, including Unicode keys.
    for (idx, c) in text.char_indices() {
        if c == '=' {
            let left = text[..idx].chars().next_back();
            let right = text[idx + 1..].chars().next();
            if left
                .map(|l| l.is_alphanumeric() || l == '_')
                .unwrap_or(false)
                && right.map(|r| !r.is_whitespace()).unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

pub fn looks_like_path(text: &str) -> bool {
    if text.len() > 1
        && (text.starts_with('/')
            || text.starts_with("./")
            || text.starts_with("../")
            || text.starts_with("~/")
            || text.starts_with("\\\\"))
    {
        return true;
    }
    let chars: Vec<char> = text.chars().collect();
    for i in 1..chars.len().saturating_sub(1) {
        if chars[i] == '/' || chars[i] == '\\' {
            let left_ok = chars[i - 1].is_ascii_alphanumeric()
                || matches!(chars[i - 1], '_' | '-' | '.' | '~');
            let right_ok =
                chars[i + 1].is_ascii_alphanumeric() || matches!(chars[i + 1], '_' | '-' | '.');
            if left_ok && right_ok {
                return true;
            }
        }
    }
    // Windows drive path
    chars.len() >= 3
        && chars[0].is_ascii_alphabetic()
        && chars[1] == ':'
        && (chars[2] == '\\' || chars[2] == '/')
}

pub fn looks_like_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("://") || lower.starts_with("www.") || lower.contains("mailto:") {
        return true;
    }
    for suffix in [
        ".com", ".org", ".net", ".io", ".dev", ".app", ".ai", ".cn", ".co", ".edu", ".gov",
    ] {
        if lower.contains(suffix) {
            return true;
        }
    }
    false
}

pub fn looks_like_command(text: &str) -> bool {
    let trimmed = text.trim_start();
    if trimmed.starts_with('$') {
        return true;
    }
    if text.contains("&&") || text.contains(" | ") || text.contains("||") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    for prefix in [
        "sudo ", "git ", "cargo ", "npm ", "npx ", "pnpm ", "python ", "python3 ", "node ", "cd ",
        "ls ", "rm ", "curl ", "wget ", "mkdir ", "cp ", "mv ", "docker ", "kubectl ", "brew ",
        "cat ", "echo ", "sed ", "grep ", "find ", "ssh ", "scp ", "tar ", "make ", "go ",
        "rustc ", "chmod ", "chown ", "kill ", "ps ",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let first = rest.split_whitespace().next().unwrap_or("");
            // “python 三点一二”这类整段中文数字/点读法不是命令行参数。
            let number_reading = !first.is_empty()
                && first.chars().all(|c| {
                    matches!(
                        c,
                        '零' | '〇'
                            | '一'
                            | '二'
                            | '两'
                            | '三'
                            | '四'
                            | '五'
                            | '六'
                            | '七'
                            | '八'
                            | '九'
                            | '点'
                            | '十'
                            | '版'
                    )
                });
            if first.is_empty() || !number_reading {
                return true;
            }
        }
    }
    false
}

pub fn looks_like_secret(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    for marker in [
        "password",
        "passwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "bearer ",
        "authorization:",
        "private key",
        "ssh-rsa",
        "-----begin",
        "sk-",
    ] {
        if lower.contains(marker) {
            return true;
        }
    }
    for token in text.split_whitespace() {
        let len = token.len();
        if len >= 32
            && token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+/=-_".contains(c))
        {
            return true;
        }
        if len >= 20
            && token.chars().any(|c| c.is_ascii_digit())
            && token.chars().any(|c| c.is_ascii_uppercase())
            && token.chars().any(|c| c.is_ascii_lowercase())
            && token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+/=-_".contains(c))
        {
            return true;
        }
    }
    false
}

/// A rough guard against combining two adjacent terms when their split cannot
/// be determined. `NeovimVue` has an internal camel-case boundary.
pub fn has_camel_boundary(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut seen_lower = false;
    for c in chars {
        if c.is_ascii_lowercase() {
            seen_lower = true;
        } else if c.is_ascii_uppercase() && seen_lower {
            return true;
        }
    }
    false
}

fn expand_range_over_identifier(text: &str, range: ByteRange) -> ByteRange {
    let mut start = range.start;
    let mut end = range.end;
    let bytes = text.as_bytes();
    while start > 0 {
        let prev = text[..start].chars().next_back();
        match prev {
            Some(c) if c.is_ascii() && is_character_identifier(c) => {
                start -= c.len_utf8();
            }
            _ => break,
        }
    }
    while end < bytes.len() {
        let next = text[end..].chars().next();
        match next {
            Some(c) if c.is_ascii() && is_character_identifier(c) => {
                end += c.len_utf8();
            }
            _ => break,
        }
    }
    ByteRange::new(start, end)
}

fn is_character_identifier(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '#')
}

/// A side is eligible for identifier-boundary expansion only when it is
/// made solely of ASCII term characters and horizontal spaces. CJK or other
/// punctuation stays fixed, so deleting `用` next to `Neovim` cannot absorb
/// `Neovim` into a false term candidate.
fn side_is_latinish(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii() && (is_ascii_term_char(c) || matches!(c, ' ' | '\t')))
}

fn expand_empty_inside_identifier(text: &str, position: usize) -> ByteRange {
    let prev = text[..position].chars().next_back();
    let next = text[position..].chars().next();
    let prev_ident = prev
        .map(|c| c.is_ascii() && is_character_identifier(c))
        .unwrap_or(false);
    let next_ident = next
        .map(|c| c.is_ascii() && is_character_identifier(c))
        .unwrap_or(false);
    if prev_ident && next_ident {
        expand_range_over_identifier(text, ByteRange::new(position, position))
    } else {
        ByteRange::new(position, position)
    }
}

/// Expand both sides of a change to include any adjoining ASCII identifier
/// characters (e.g. a partial `git` -> `Git` inside `github` -> `GitHub`).
pub fn expand_identifier_bounds(
    before: &str,
    after: &str,
    before_range: ByteRange,
    after_range: ByteRange,
) -> (ByteRange, ByteRange) {
    let before_text = before.get(before_range.as_range()).unwrap_or("");
    let after_text = after.get(after_range.as_range()).unwrap_or("");
    if !side_is_latinish(before_text) || !side_is_latinish(after_text) {
        return (before_range, after_range);
    }
    let expand_side = |text: &str, range: ByteRange, side_text: &str| -> ByteRange {
        if range.is_empty() {
            expand_empty_inside_identifier(text, range.start)
        } else if side_text.chars().all(|c| matches!(c, ' ' | '\t')) {
            // Whitespace is not part of an identifier; expanding would pull
            // neighbouring words into a pure whitespace edit.
            range
        } else {
            expand_range_over_identifier(text, range)
        }
    };
    (
        expand_side(before, before_range, before_text),
        expand_side(after, after_range, after_text),
    )
}

/// Whitespace-delimited token containing `range`.
pub fn token_at(text: &str, range: ByteRange) -> &str {
    let mut start = range.start.min(text.len());
    let mut end = range.end.min(text.len());
    while start > 0 {
        let prev = text[..start].chars().next_back();
        match prev {
            Some(c) if !c.is_whitespace() => start -= c.len_utf8(),
            _ => break,
        }
    }
    while end < text.len() {
        let next = text[end..].chars().next();
        match next {
            Some(c) if !c.is_whitespace() => end += c.len_utf8(),
            _ => break,
        }
    }
    text.get(start..end).unwrap_or("")
}

/// Single line containing `range` (without trailing newline).
pub fn line_at(text: &str, range: ByteRange) -> &str {
    let mut start = range.start.min(text.len());
    let mut end = range.end.min(text.len());
    while start > 0 {
        let prev = text[..start].chars().next_back();
        match prev {
            Some('\n') => break,
            Some(c) => start -= c.len_utf8(),
            None => break,
        }
    }
    while end < text.len() {
        let next = text[end..].chars().next();
        match next {
            Some('\n') => break,
            Some(c) => end += c.len_utf8(),
            None => break,
        }
    }
    text.get(start..end).unwrap_or("")
}

fn is_stop_word(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "a" | "an"
            | "the"
            | "to"
            | "in"
            | "of"
            | "for"
            | "and"
            | "or"
            | "with"
            | "is"
            | "it"
            | "on"
            | "at"
            | "my"
            | "use"
            | "using"
            | "please"
            | "this"
            | "that"
            | "from"
    )
}

/// When a single-grapheme change sits right after a shared Latin term token
/// (`Claude 扣` -> `Claude Code`), expand left to include that token so the
/// review item is the whole phrase instead of a single-character mapping.
/// Returns the number of bytes to extend on both sides.
pub fn shared_term_prefix_extension(
    before: &str,
    after: &str,
    before_start: usize,
    after_start: usize,
) -> usize {
    let max_common = before_start.min(after_start);
    if max_common == 0 {
        return 0;
    }
    let mut common = 0usize;
    while common < max_common {
        let b = before.as_bytes()[before_start - 1 - common];
        let a = after.as_bytes()[after_start - 1 - common];
        if b != a {
            break;
        }
        common += 1;
    }
    if common == 0 {
        return 0;
    }
    // Keep whole UTF-8 characters on both sides.
    while common > 0 {
        let bs = before_start - common;
        let as_ = after_start - common;
        if before.is_char_boundary(bs) && after.is_char_boundary(as_) {
            break;
        }
        common -= 1;
    }
    if common == 0 {
        return 0;
    }
    let common_start_before = before_start - common;
    let slice = &before[common_start_before..before_start];
    let bytes = slice.as_bytes();
    let mut p = bytes.len();
    let mut best = bytes.len();
    let mut tokens = 0usize;
    loop {
        // Skip ASCII spaces immediately before the current position.
        let space_end = p;
        while p > 0 && matches!(bytes[p - 1], b' ' | b'\t') {
            p -= 1;
        }
        let had_space = p < space_end;
        let tok_end = p;
        while p > 0 {
            let c = bytes[p - 1] as char;
            if !is_ascii_term_char(c) {
                break;
            }
            p -= 1;
        }
        if p == tok_end {
            break;
        }
        let token = &slice[p..tok_end];
        if token.is_empty() || is_stop_word(token) {
            break;
        }
        let candidate_start = p;
        best = candidate_start;
        tokens += 1;
        if tokens >= 2 || !had_space {
            break;
        }
        // A second token is only considered if a separator space exists;
        // otherwise the loop continues after skipping it.
        if p == 0 {
            break;
        }
    }
    if best == bytes.len() {
        return 0;
    }
    // Never extend if the result is only whitespace.
    let extension = bytes.len() - best;
    if extension == 0 {
        0
    } else {
        extension
    }
}
