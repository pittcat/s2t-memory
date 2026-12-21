use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::nlp::context::ContextSupport;
use crate::nlp::personal::{FormKind, KnownForm, OriginKind};
use crate::nlp::ranking::{Candidate, RequestContext};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechnicalEntry {
    pub target: String,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct TechnicalDocument {
    version: u32,
    entries: Vec<TechnicalEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct TechnicalDictionary {
    by_key: BTreeMap<String, TechnicalEntry>,
}

fn canonical_key(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

fn validate_entry(entry: &TechnicalEntry) -> bool {
    let target = entry.target.trim();
    if target.is_empty()
        || target.len() > 64
        || entry.target != target
        || entry.target.chars().any(|c| c.is_control())
        || canonical_key(target).is_empty()
    {
        return false;
    }
    matches!(
        entry.category.as_str(),
        "abbreviation" | "model" | "symbol" | "version"
    )
}

impl TechnicalDictionary {
    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: TechnicalDocument =
            serde_json::from_str(text).map_err(|_| "invalid_technical_dictionary".to_string())?;
        if doc.version != 1 {
            return Err("unsupported_technical_dictionary_version".to_string());
        }
        if doc.entries.is_empty() || doc.entries.len() > 4096 {
            return Err("invalid_technical_entries".to_string());
        }
        let mut by_key = BTreeMap::new();
        for entry in doc.entries {
            if !validate_entry(&entry) {
                return Err("invalid_technical_entry".to_string());
            }
            let key = canonical_key(&entry.target);
            if by_key.insert(key, entry).is_some() {
                return Err("duplicate_technical_entry".to_string());
            }
        }
        Ok(Self { by_key })
    }

    pub fn load(explicit_dir: Option<&Path>) -> Result<Self, String> {
        if let Some(dir) = explicit_dir {
            let path = dir.join("technical.json");
            if path.exists() {
                let text = std::fs::read_to_string(&path)
                    .map_err(|_| "technical_dictionary_unreadable".to_string())?;
                return Self::parse(&text);
            }
        }
        Ok(Self::embedded())
    }

    pub fn embedded() -> Self {
        static EMBEDDED: OnceLock<TechnicalDictionary> = OnceLock::new();
        EMBEDDED
            .get_or_init(|| {
                TechnicalDictionary::parse(include_str!("../../resources/technical.json"))
                    .unwrap_or_default()
            })
            .clone()
    }

    fn lookup(&self, canonical: &str) -> Option<&TechnicalEntry> {
        self.by_key.get(&canonical_key(canonical))
    }
}

fn chinese_digit(c: char) -> Option<char> {
    match c {
        '零' | '〇' => Some('0'),
        '一' => Some('1'),
        '二' | '两' => Some('2'),
        '三' => Some('3'),
        '四' => Some('4'),
        '五' => Some('5'),
        '六' => Some('6'),
        '七' => Some('7'),
        '八' => Some('8'),
        '九' => Some('9'),
        _ => None,
    }
}

fn is_ascii_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    AsciiLetter,
    AsciiDigit,
    ChineseDigit,
    PlusPlus,
}

#[derive(Debug, Clone)]
struct ReadingItem {
    start: usize,
    end: usize,
    kind: ItemKind,
    text: String,
    char_start: usize,
    char_end: usize,
}

fn item_at(chars: &[(usize, char)], idx: usize) -> Option<ReadingItem> {
    let (start, c) = *chars.get(idx)?;
    let next_char = chars.get(idx + 1).map(|(_, c)| *c);
    let prev_char = if idx == 0 {
        None
    } else {
        chars.get(idx - 1).map(|(_, c)| *c)
    };
    if c.is_ascii_alphabetic() {
        if prev_char.is_some_and(is_ascii_alnum) || next_char.is_some_and(is_ascii_alnum) {
            return None;
        }
        Some(ReadingItem {
            start,
            end: start + c.len_utf8(),
            kind: ItemKind::AsciiLetter,
            text: c.to_string(),
            char_start: idx,
            char_end: idx + 1,
        })
    } else if c.is_ascii_digit() {
        if prev_char.is_some_and(is_ascii_alnum) {
            return None;
        }
        let mut end = start;
        let mut out = String::new();
        let mut j = idx;
        while let Some((_, d)) = chars.get(j) {
            if d.is_ascii_digit() {
                out.push(*d);
                end += d.len_utf8();
                j += 1;
            } else {
                break;
            }
        }
        Some(ReadingItem {
            start,
            end,
            kind: ItemKind::AsciiDigit,
            text: out,
            char_start: idx,
            char_end: j,
        })
    } else if let Some(d) = chinese_digit(c) {
        Some(ReadingItem {
            start,
            end: start + c.len_utf8(),
            kind: ItemKind::ChineseDigit,
            text: d.to_string(),
            char_start: idx,
            char_end: idx + 1,
        })
    } else if c == '加' {
        if let Some((_, '加')) = chars.get(idx + 1) {
            let end = start + c.len_utf8() * 2;
            Some(ReadingItem {
                start,
                end,
                kind: ItemKind::PlusPlus,
                text: "++".to_string(),
                char_start: idx,
                char_end: idx + 2,
            })
        } else {
            None
        }
    } else {
        None
    }
}

fn collect_items(chars: &[(usize, char)]) -> Vec<ReadingItem> {
    let mut items = Vec::new();
    let mut idx = 0usize;
    while idx < chars.len() {
        if let Some(item) = item_at(chars, idx) {
            idx = item.char_end;
            items.push(item);
        } else {
            idx += 1;
        }
    }
    items
}

fn gap_is_spaces(text: &str, prev_end: usize, next_start: usize) -> bool {
    text.get(prev_end..next_start)
        .map(|gap| gap.chars().all(|c| c == ' ' || c == '\t'))
        .unwrap_or(false)
}

fn sequence_matches(
    text: &str,
    chars: &[(usize, char)],
    items: &[ReadingItem],
    dictionary: &TechnicalDictionary,
    out: &mut Vec<(usize, usize, TechnicalEntry, String)>,
) {
    for i in 0..items.len() {
        let mut canonical = String::new();
        let mut has_space = false;
        let mut has_letter = false;
        let mut has_chinese_digit = false;
        let mut has_plus = false;
        for j in i..items.len() {
            if j > i {
                if !gap_is_spaces(text, items[j - 1].end, items[j].start) {
                    break;
                }
                if items[j].start > items[j - 1].end {
                    has_space = true;
                }
                // 相邻两个 ASCII 字母属于普通单词，不拼成拆读序列。
                if items[j - 1].kind == ItemKind::AsciiLetter
                    && items[j].kind == ItemKind::AsciiLetter
                    && items[j].start == items[j - 1].end
                {
                    break;
                }
            }
            match items[j].kind {
                ItemKind::AsciiLetter => has_letter = true,
                ItemKind::ChineseDigit => has_chinese_digit = true,
                ItemKind::PlusPlus => has_plus = true,
                ItemKind::AsciiDigit => {}
            }
            canonical.push_str(&items[j].text);
            if !has_letter || !(has_chinese_digit || has_space || has_plus) {
                continue;
            }
            let start = items[i].start;
            let end = items[j].end;
            if start > 0
                && chars
                    .iter()
                    .find(|(pos, _)| *pos == start)
                    .and_then(|(idx, _)| idx.checked_sub(1).and_then(|p| chars.get(p)))
                    .map(|(_, c)| is_ascii_alnum(*c))
                    .unwrap_or(false)
            {
                continue;
            }
            if let Some((_, next)) = chars.iter().find(|(pos, _)| *pos == end) {
                if is_ascii_alnum(*next) {
                    continue;
                }
            }
            if let Some(entry) = dictionary.lookup(&canonical) {
                out.push((start, end, entry.clone(), "sequence".to_string()));
            }
        }
    }
}

fn parse_version_matches(
    _text: &str,
    chars: &[(usize, char)],
    dictionary: &TechnicalDictionary,
) -> Vec<(usize, usize, TechnicalEntry)> {
    let mut out = Vec::new();
    for (idx, _) in chars.iter().enumerate() {
        let start = chars[idx].0;
        if idx > 0 && is_ascii_alnum(chars[idx - 1].1) {
            continue;
        }
        let mut j = idx;
        let mut base = String::new();
        while let Some((_, c)) = chars.get(j) {
            if c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '.' | '_' | '-') {
                base.push(*c);
                j += 1;
            } else {
                break;
            }
        }
        if base.is_empty() || !base.chars().any(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        if j < chars.len() && chars[j].1.is_ascii_alphanumeric() {
            continue;
        }
        let base_end = if j == 0 {
            start
        } else {
            chars[j - 1].0 + chars[j - 1].1.len_utf8()
        };
        let mut k = j;
        while let Some((_, c)) = chars.get(k) {
            if *c == ' ' || *c == '\t' {
                k += 1;
            } else {
                break;
            }
        }
        let mut version = String::new();
        let mut saw_digit = false;
        let mut saw_dot = false;
        let mut after_dot_digits = 0usize;
        let mut version_end = base_end;
        while let Some((pos, c)) = chars.get(k).copied() {
            if let Some(d) = chinese_digit(c) {
                version.push(d);
                saw_digit = true;
                if saw_dot {
                    after_dot_digits += 1;
                }
                version_end = pos + c.len_utf8();
                k += 1;
            } else if c.is_ascii_digit() {
                let mut run = String::new();
                let mut end = pos;
                while let Some((p2, d2)) = chars.get(k).copied() {
                    if d2.is_ascii_digit() {
                        run.push(d2);
                        end = p2 + d2.len_utf8();
                        k += 1;
                    } else {
                        break;
                    }
                }
                saw_digit = true;
                if saw_dot {
                    after_dot_digits += run.len();
                }
                version.push_str(&run);
                version_end = end;
            } else if c == '点' && !saw_dot {
                version.push('.');
                saw_dot = true;
                version_end = pos + c.len_utf8();
                k += 1;
            } else {
                break;
            }
        }
        if !saw_digit || !saw_dot || after_dot_digits == 0 {
            continue;
        }
        if let Some((_, next)) = chars.get(k) {
            if is_ascii_alnum(*next) {
                continue;
            }
        }
        let canonical = format!("{base} {version}");
        if let Some(entry) = dictionary.lookup(&canonical) {
            out.push((start, version_end, entry.clone()));
        }
    }
    out
}

fn make_candidate(
    ctx: &RequestContext<'_>,
    start: usize,
    end: usize,
    entry: &TechnicalEntry,
    reason: &str,
) -> Option<Candidate> {
    let surface = ctx.text.get(start..end)?;
    if surface == entry.target {
        return None;
    }
    let span = memory_core::ByteRange::new(start, end);
    if ctx.overlaps_zone(span) {
        return None;
    }
    if ctx.lexicon.is_suppressed(surface, &entry.target, None) {
        return None;
    }
    let known = KnownForm {
        form: surface.to_string(),
        target: entry.target.clone(),
        kind: FormKind::Alias,
        source_alias: None,
        origin: OriginKind::Technical,
        rule_id: None,
        revision: None,
    };
    let reasons = vec![reason.to_string()];
    Some(Candidate::from_known(
        start,
        end,
        surface.to_string(),
        &known,
        0,
        0.0,
        Vec::new(),
        Vec::new(),
        ContextSupport::None,
        reasons,
        0.95,
    ))
}

pub(crate) fn generate_candidates_with_dictionary(
    ctx: &RequestContext<'_>,
    dictionary: &TechnicalDictionary,
) -> Vec<Candidate> {
    if !ctx.cfg.technical_enabled {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = ctx.text.char_indices().collect();
    let items = collect_items(&chars);
    let mut matches: Vec<(usize, usize, TechnicalEntry, String)> = Vec::new();
    sequence_matches(ctx.text, &chars, &items, dictionary, &mut matches);
    let mut version_spans: Vec<(usize, usize, TechnicalEntry)> =
        parse_version_matches(ctx.text, &chars, dictionary);
    version_spans.sort_by_key(|(start, end, _)| (*start, usize::MAX - *end));
    // 版本候选与拆分序列重叠时优先保留版本候选。
    for (start, end, entry) in version_spans {
        if !matches.iter().any(|(s, e, _, _)| *s < end && start < *e) {
            matches.push((start, end, entry, "version".to_string()));
        }
    }
    // 选择不重叠的最长候选，按起点排序。
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| (b.1 - b.0).cmp(&(a.1 - a.0))));
    let mut selected: Vec<(usize, usize, TechnicalEntry, String)> = Vec::new();
    for candidate in matches {
        if selected
            .iter()
            .any(|(s, e, _, _)| *s < candidate.1 && candidate.0 < *e)
        {
            continue;
        }
        selected.push(candidate);
    }
    selected.sort_by_key(|(start, _, _, _)| *start);
    let mut out = Vec::new();
    let mut seen: BTreeSet<(usize, usize, String)> = BTreeSet::new();
    for (start, end, entry, kind) in selected {
        let reason = if kind == "version" {
            "technical_version"
        } else {
            match entry.category.as_str() {
                "model" => "technical_model",
                "symbol" => "technical_symbol",
                "version" => "technical_version",
                _ => "technical_abbreviation",
            }
        };
        if let Some(candidate) = make_candidate(ctx, start, end, &entry, reason) {
            if seen.insert((candidate.start, candidate.end, candidate.target.clone())) {
                out.push(candidate);
            }
        }
    }
    out
}

pub(crate) fn generate_candidates(ctx: &RequestContext<'_>) -> Vec<Candidate> {
    generate_candidates_with_dictionary(ctx, &TechnicalDictionary::embedded())
}
