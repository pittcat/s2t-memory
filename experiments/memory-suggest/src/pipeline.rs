use std::collections::{BTreeMap, BTreeSet};

use memory_core::boundary::{is_identifier_char, is_latin_term};
use memory_core::features::is_han_char;
use memory_core::{correct, find_protected_spans, ByteRange};
use memory_storage::SuggestionSnapshot;
use serde::Serialize;

use crate::lexicon::{build_lexicon, Layer, Lexicon, LexiconEntry};
use crate::packs::DictionaryPack;
use crate::phones::{self, PronunciationCoverage};

pub const MAX_CANDIDATES: usize = 3;
pub const MIN_SCORE: f64 = 0.72;
pub const MIN_MARGIN: f64 = 0.08;
pub const CONTEXT_BOOST: f64 = 0.06;
pub const ALIAS_HOMOPHONE_MIN: f64 = 0.80;
pub const PHONETIC_MIN: f64 = 0.78;

const ORDINARY_CONFUSABLES: &[&str] = &[
    "cloud", "go", "rust", "swift", "react", "view", "fish", "bash", "bun", "node", "deno",
    "docker", "java", "code", "google", "claude",
];

const ORDINARY_CJK: &[&str] = &[
    "人物", "任务", "权力", "权利", "公司", "公式", "部署", "部属", "反应", "反映", "牛奶", "牛排",
    "派森", "麦克",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuggestConfig {
    pub enable_alias: bool,
    pub enable_variants: bool,
    pub enable_phonetic: bool,
    pub enable_context: bool,
}

impl Default for SuggestConfig {
    fn default() -> Self {
        Self {
            enable_alias: true,
            enable_variants: true,
            enable_phonetic: true,
            enable_context: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuggestCandidate {
    pub term: String,
    pub channel: String,
    pub layer: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_form: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pack: Option<String>,
    pub score: f64,
    pub context_supported: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuggestionSpan {
    pub range: ByteRange,
    pub source_text: String,
    pub candidates: Vec<SuggestCandidate>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AbstentionSpan {
    pub range: ByteRange,
    pub source_text: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuggestOutput {
    pub v: u32,
    pub text: String,
    pub suggestions: Vec<SuggestionSpan>,
    pub abstentions: Vec<AbstentionSpan>,
}

struct PronTarget {
    term: String,
    layer: Layer,
    pack: Option<String>,
    tokens: Vec<String>,
    coverage: PronunciationCoverage,
}

#[derive(Debug, Clone)]
struct RawCandidate {
    range: ByteRange,
    term: String,
    channel: &'static str,
    layer: Layer,
    pack: Option<String>,
    reason: String,
    matched_form: Option<String>,
    score: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct FinalCandidate {
    candidate: SuggestCandidate,
    layer: Layer,
    channel_rank: u8,
}

fn channel_rank(channel: &str) -> u8 {
    match channel {
        "alias" => 0,
        "variant" => 1,
        "edit_distance" => 2,
        "phonetic" => 3,
        _ => 4,
    }
}

fn round_score(score: f64) -> f64 {
    (score.clamp(0.0, 1.0) * 10_000.0).round() / 10_000.0
}

fn ranges_overlap(a: ByteRange, b: ByteRange) -> bool {
    !(a.end <= b.start || b.end <= a.start)
}

fn protected_ranges(text: &str, lexicon: &Lexicon) -> Vec<(ByteRange, &'static str)> {
    let mut ranges: Vec<(ByteRange, &'static str)> = find_protected_spans(text)
        .into_iter()
        .map(|span| (span.range, span.reason))
        .collect();
    for phrase in &lexicon.protection_phrases {
        for range in phrase_ranges(text, phrase) {
            ranges.push((range, "protected_phrase"));
        }
    }
    ranges
}

fn phrase_ranges(text: &str, phrase: &str) -> Vec<ByteRange> {
    if phrase.is_empty() {
        return Vec::new();
    }
    let mut found: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (start, _) in text.match_indices(phrase) {
        found.insert((start, start + phrase.len()));
    }
    if phrase.is_ascii() {
        let lowered_text = text.to_ascii_lowercase();
        let lowered_phrase = phrase.to_ascii_lowercase();
        if lowered_text.len() == text.len() {
            for (start, _) in lowered_text.match_indices(&lowered_phrase) {
                found.insert((start, start + phrase.len()));
            }
        }
    }
    found
        .into_iter()
        .map(|(start, end)| ByteRange::new(start, end))
        .collect()
}

fn context_matches(text: &str, keywords: &[String]) -> bool {
    let lower_text = text.to_ascii_lowercase();
    for keyword in keywords {
        if keyword.is_empty() {
            continue;
        }
        if keyword.is_ascii() {
            let needle = keyword.to_ascii_lowercase();
            let hay = lower_text.as_bytes();
            let ndl = needle.as_bytes();
            if ndl.len() > hay.len() {
                continue;
            }
            for start in 0..=hay.len() - ndl.len() {
                if &hay[start..start + ndl.len()] == ndl {
                    let before_ok = start == 0
                        || !(hay[start - 1].is_ascii_alphanumeric() || hay[start - 1] == b'_');
                    let after_ok = start + ndl.len() == hay.len()
                        || !(hay[start + ndl.len()].is_ascii_alphanumeric()
                            || hay[start + ndl.len()] == b'_');
                    if before_ok && after_ok {
                        return true;
                    }
                }
            }
        } else if text.contains(keyword) {
            return true;
        }
    }
    false
}

fn ascii_token_windows(text: &str) -> Vec<(ByteRange, String)> {
    #[derive(Clone)]
    struct Token {
        start: usize,
        end: usize,
    }
    let mut tokens: Vec<Token> = Vec::new();
    let mut current: Option<usize> = None;
    for (idx, c) in text.char_indices() {
        if c.is_ascii() && is_identifier_char(c) {
            if current.is_none() {
                current = Some(idx);
            }
        } else if let Some(start) = current.take() {
            if idx > start {
                tokens.push(Token { start, end: idx });
            }
        }
    }
    if let Some(start) = current {
        if text.len() > start {
            tokens.push(Token {
                start,
                end: text.len(),
            });
        }
    }
    // Trim trailing sentence punctuation that happens to be identifier chars.
    for token in &mut tokens {
        while token.end > token.start {
            let slice = &text[token.start..token.end];
            let last = slice.chars().next_back().unwrap_or(' ');
            if matches!(last, '.' | '-') {
                token.end -= last.len_utf8();
            } else {
                break;
            }
        }
        while token.start < token.end {
            let first = text[token.start..token.end].chars().next().unwrap_or(' ');
            if matches!(first, '-' | '.') {
                token.start += first.len_utf8();
            } else {
                break;
            }
        }
    }
    tokens.retain(|token| token.end > token.start);
    let mut windows = Vec::new();
    for i in 0..tokens.len() {
        for count in 1..=3usize {
            let j = i + count - 1;
            if j >= tokens.len() {
                break;
            }
            if count > 1 {
                let gap_start = tokens[j - 1].end;
                let gap_end = tokens[j].start;
                if text.get(gap_start..gap_end) != Some(" ") {
                    break;
                }
            }
            let start = tokens[i].start;
            let end = tokens[j].end;
            windows.push((ByteRange::new(start, end), text[start..end].to_string()));
        }
    }
    windows
}

fn cjk_windows(text: &str) -> Vec<(ByteRange, String)> {
    let mut windows = Vec::new();
    let mut run_start: Option<usize> = None;
    let mut run_end = 0usize;
    let flush = |start: usize, end: usize, out: &mut Vec<(ByteRange, String)>| {
        let run = &text[start..end];
        let offsets: Vec<(usize, char)> = run.char_indices().collect();
        for i in 0..offsets.len() {
            for len in 2..=8usize {
                if i + len > offsets.len() {
                    break;
                }
                let byte_start = start + offsets[i].0;
                let byte_end = start
                    + offsets
                        .get(i + len)
                        .map(|(offset, _)| *offset)
                        .unwrap_or(run.len());
                out.push((
                    ByteRange::new(byte_start, byte_end),
                    text[byte_start..byte_end].to_string(),
                ));
            }
        }
    };
    for (idx, c) in text.char_indices() {
        if is_han_char(c) {
            if run_start.is_none() {
                run_start = Some(idx);
            }
            run_end = idx + c.len_utf8();
        } else if let Some(start) = run_start.take() {
            flush(start, run_end, &mut windows);
        }
    }
    if let Some(start) = run_start {
        flush(start, run_end, &mut windows);
    }
    windows
}

fn complete_alias_boundary(text: &str, start: usize, end: usize, alias: &str) -> bool {
    let starts_ident = alias
        .chars()
        .next()
        .map(is_identifier_char)
        .unwrap_or(false);
    let ends_ident = alias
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

fn normalize_form(text: &str) -> String {
    text.chars()
        .filter(|c| *c != ' ' && *c != '.' && *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

fn restricted_edit_distance(a: &str, b: &str) -> Option<usize> {
    if a == b {
        return Some(0);
    }
    let la: Vec<char> = a.chars().collect();
    let lb: Vec<char> = b.chars().collect();
    if la.len().abs_diff(lb.len()) > 1 || la.len().min(lb.len()) < 3 {
        return None;
    }
    // Adjacent transposition counts as one restricted edit.
    if la.len() == lb.len() {
        let diffs: Vec<usize> = la
            .iter()
            .zip(lb.iter())
            .enumerate()
            .filter(|(_, (x, y))| x != y)
            .map(|(idx, _)| idx)
            .collect();
        if diffs.len() == 1 {
            return Some(1);
        }
        if diffs.len() == 2
            && diffs[1] == diffs[0] + 1
            && la[diffs[0]] == lb[diffs[1]]
            && la[diffs[1]] == lb[diffs[0]]
        {
            return Some(1);
        }
        if diffs.is_empty() {
            return Some(0);
        }
        return None;
    }
    let (short, long) = if la.len() < lb.len() {
        (la, lb)
    } else {
        (lb, la)
    };
    let mut i = 0usize;
    let mut j = 0usize;
    let mut skipped = false;
    while i < short.len() && j < long.len() {
        if short[i] == long[j] {
            i += 1;
            j += 1;
        } else if !skipped {
            skipped = true;
            j += 1;
        } else {
            return None;
        }
    }
    Some(1)
}

fn term_targets(lexicon: &Lexicon) -> Vec<(String, Layer, Option<String>)> {
    let mut map: BTreeMap<String, (Layer, Option<String>)> = BTreeMap::new();
    for entry in &lexicon.entries {
        if entry.alias.is_some() {
            continue;
        }
        let slot = map
            .entry(entry.term.clone())
            .or_insert((entry.layer, entry.pack.clone()));
        if entry.layer < slot.0 {
            slot.0 = entry.layer;
            slot.1 = entry.pack.clone();
        }
    }
    map.into_iter()
        .map(|(term, (layer, pack))| (term, layer, pack))
        .collect()
}

pub fn suggest(
    text: &str,
    snapshot: Option<&SuggestionSnapshot>,
    packs: &[(DictionaryPack, crate::packs::PackMeta)],
    config: &SuggestConfig,
) -> SuggestOutput {
    let lexicon = build_lexicon(snapshot, packs);
    let protected = protected_ranges(text, &lexicon);
    let active_ranges: Vec<ByteRange> = snapshot
        .map(|snapshot| {
            correct(text, &snapshot.active_rules)
                .applied
                .into_iter()
                .map(|applied| applied.source_bytes)
                .collect()
        })
        .unwrap_or_default();

    let mut raw_candidates: Vec<RawCandidate> = Vec::new();
    let mut abstentions: BTreeSet<(ByteRange, String)> = BTreeSet::new();

    // 1. Alias exact and near-homophone candidates.
    if config.enable_alias {
        let mut aliases: Vec<&LexiconEntry> = lexicon
            .entries
            .iter()
            .filter(|entry| entry.alias.is_some())
            .collect();
        aliases.sort_by(|a, b| {
            a.layer
                .cmp(&b.layer)
                .then_with(|| a.term.cmp(&b.term))
                .then_with(|| a.alias.cmp(&b.alias))
        });
        for entry in &aliases {
            let alias = entry.alias.as_deref().unwrap_or("");
            if alias.is_empty() {
                continue;
            }
            for (start, _) in text.match_indices(alias) {
                let end = start + alias.len();
                if !complete_alias_boundary(text, start, end, alias) {
                    continue;
                }
                raw_candidates.push(RawCandidate {
                    range: ByteRange::new(start, end),
                    term: entry.term.clone(),
                    channel: "alias",
                    layer: entry.layer,
                    pack: entry.pack.clone(),
                    reason: match entry.layer {
                        Layer::ConfirmedAlias => "exact_confirmed_alias",
                        Layer::Dictionary => "exact_dictionary_alias",
                        Layer::PersonalTarget => "exact_personal_alias",
                    }
                    .to_string(),
                    matched_form: Some(alias.to_string()),
                    score: 1.0,
                });
            }
        }
        // Homophone/near-homophone of stored Chinese aliases.
        let mut alias_syllables: Vec<(String, Vec<String>, &LexiconEntry)> = Vec::new();
        for entry in &aliases {
            let alias = entry.alias.as_deref().unwrap_or("");
            if let Ok(syllables) = phones::normalized_syllables(alias) {
                alias_syllables.push((alias.to_string(), syllables, entry));
            }
        }
        for (range, window_text) in cjk_windows(text) {
            let Ok(window_syllables) = phones::normalized_syllables(&window_text) else {
                continue;
            };
            for (alias, syllables, entry) in &alias_syllables {
                if window_text == *alias {
                    continue;
                }
                if window_syllables.len().abs_diff(syllables.len()) > 1 {
                    continue;
                }
                let similarity = phones::syllable_similarity(&window_syllables, syllables);
                if similarity >= ALIAS_HOMOPHONE_MIN {
                    raw_candidates.push(RawCandidate {
                        range,
                        term: entry.term.clone(),
                        channel: "alias",
                        layer: entry.layer,
                        pack: entry.pack.clone(),
                        reason: "homophone_of_alias".to_string(),
                        matched_form: Some(alias.clone()),
                        score: similarity,
                    });
                }
            }
        }
    }

    // 2. Format variants and restricted edit distance against term targets.
    let targets = term_targets(&lexicon);
    let ascii_windows = ascii_token_windows(text);
    if config.enable_variants {
        for (term, layer, pack) in &targets {
            if !is_latin_term(term) {
                continue;
            }
            let normalized_term = normalize_form(term);
            if normalized_term.is_empty() {
                continue;
            }
            for (range, span_text) in &ascii_windows {
                if span_text == term {
                    continue;
                }
                let normalized_span = normalize_form(span_text);
                if normalized_span == normalized_term {
                    raw_candidates.push(RawCandidate {
                        range: *range,
                        term: term.clone(),
                        channel: "variant",
                        layer: *layer,
                        pack: pack.clone(),
                        reason: "format_variant".to_string(),
                        matched_form: None,
                        score: 0.98,
                    });
                    continue;
                }
                let span_compact = normalized_span.clone();
                let term_compact = normalized_term.clone();
                if restricted_edit_distance(&span_compact, &term_compact)
                    .map(|distance| distance == 1)
                    .unwrap_or(false)
                {
                    let max_len = span_compact.len().max(term_compact.len()) as f64;
                    let score = 1.0 - 1.0 / max_len.max(1.0);
                    if score >= MIN_SCORE {
                        raw_candidates.push(RawCandidate {
                            range: *range,
                            term: term.clone(),
                            channel: "edit_distance",
                            layer: *layer,
                            pack: pack.clone(),
                            reason: "restricted_edit_distance".to_string(),
                            matched_form: None,
                            score,
                        });
                    }
                }
            }
        }
    }

    // 3. Cross-language phonetic candidates from technical term pronunciations.
    if config.enable_phonetic {
        let mut pronunciations: Vec<PronTarget> = Vec::new();
        for (term, layer, pack) in &targets {
            let pron = phones::term_pronunciation(term);
            if pron.coverage != PronunciationCoverage::Missing && !pron.tokens.is_empty() {
                pronunciations.push(PronTarget {
                    term: term.clone(),
                    layer: *layer,
                    pack: pack.clone(),
                    tokens: pron.tokens,
                    coverage: pron.coverage,
                });
            }
        }
        if !pronunciations.is_empty() {
            let windows = cjk_windows(text);
            for (range, window_text) in windows {
                let Ok(window_phones) = phones::mandarin_phones(&window_text) else {
                    continue;
                };
                for target in &pronunciations {
                    let similarity = phones::phone_similarity(&window_phones, &target.tokens);
                    if similarity >= PHONETIC_MIN {
                        raw_candidates.push(RawCandidate {
                            range,
                            term: target.term.clone(),
                            channel: "phonetic",
                            layer: target.layer,
                            pack: target.pack.clone(),
                            reason: match target.coverage {
                                PronunciationCoverage::Table => "term_pronunciation",
                                PronunciationCoverage::Fallback => "term_pronunciation_fallback",
                                PronunciationCoverage::Missing => continue,
                            }
                            .to_string(),
                            matched_form: None,
                            score: similarity,
                        });
                    }
                }
            }
        }
    }

    // 4. Filter by protection/active ranges, ordinary-word context guards,
    // context boost, and merge same-target candidates per span.
    let mut by_range: BTreeMap<ByteRange, Vec<FinalCandidate>> = BTreeMap::new();
    for raw in raw_candidates {
        if raw.range.start >= raw.range.end || raw.range.end > text.len() {
            continue;
        }
        if !text.is_char_boundary(raw.range.start) || !text.is_char_boundary(raw.range.end) {
            continue;
        }
        let source_text = &text[raw.range.start..raw.range.end];
        if source_text == raw.term {
            continue;
        }
        if let Some(snapshot) = snapshot {
            let source_trim = source_text.trim();
            let vetoed = snapshot.paused_sources.iter().any(|source| {
                !source.is_empty()
                    && (source_trim == source || source_trim.contains(source.as_str()))
            }) || snapshot.banned_pairs.iter().any(|(source, target)| {
                !source.is_empty()
                    && target == &raw.term
                    && (source_trim == source || source_trim.contains(source.as_str()))
            });
            if vetoed {
                abstentions.insert((raw.range, "vetoed_by_snapshot".to_string()));
                continue;
            }
        }
        if let Some((_, _reason)) = protected
            .iter()
            .find(|(range, _)| ranges_overlap(*range, raw.range))
        {
            abstentions.insert((raw.range, "protected_context".to_string()));
            continue;
        }
        if active_ranges
            .iter()
            .any(|range| ranges_overlap(*range, raw.range))
        {
            // Exact active rules exclusively own their matched ranges.
            continue;
        }
        let context_supported =
            config.enable_context && context_matches(text, &lexicon.context_for(&raw.term));
        if raw.reason == "term_pronunciation_fallback" && !context_supported {
            abstentions.insert((
                raw.range,
                "fallback_pronunciation_without_context".to_string(),
            ));
            continue;
        }
        let source_trim = source_text.trim();
        let lower = source_trim.to_ascii_lowercase();
        let ordinary =
            ORDINARY_CONFUSABLES.contains(&lower.as_str()) || ORDINARY_CJK.contains(&source_trim);
        let case_only = source_trim.is_ascii()
            && source_trim != raw.term
            && source_trim.eq_ignore_ascii_case(&raw.term);
        let lowercase_edit = raw.channel == "edit_distance"
            && source_trim
                .chars()
                .all(|c| c.is_ascii_lowercase() && !c.is_whitespace());
        if (ordinary || case_only || lowercase_edit) && !context_supported {
            abstentions.insert((
                raw.range,
                "ordinary_or_confusable_without_context".to_string(),
            ));
            continue;
        }
        let mut score = raw.score;
        if context_supported && config.enable_context {
            score = (score + CONTEXT_BOOST).min(1.0);
        }
        score = round_score(score);
        let candidate = SuggestCandidate {
            term: raw.term.clone(),
            channel: raw.channel.to_string(),
            layer: raw.layer.as_str().to_string(),
            reason: raw.reason,
            matched_form: raw.matched_form,
            pack: raw.pack,
            score,
            context_supported,
        };
        by_range.entry(raw.range).or_default().push(FinalCandidate {
            candidate,
            layer: raw.layer,
            channel_rank: channel_rank(raw.channel),
        });
    }

    // 5. Merge same target per range, sort deterministically, apply margin/score
    // abstention, and limit to top 3 candidates.
    let mut accepted: Vec<SuggestionSpan> = Vec::new();
    for (range, mut pool) in by_range {
        let mut merged: BTreeMap<String, FinalCandidate> = BTreeMap::new();
        for item in pool.drain(..) {
            let replace = match merged.get(&item.candidate.term) {
                None => true,
                Some(existing) => match item
                    .candidate
                    .score
                    .partial_cmp(&existing.candidate.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                {
                    std::cmp::Ordering::Greater => true,
                    std::cmp::Ordering::Less => false,
                    std::cmp::Ordering::Equal => {
                        (item.layer, item.channel_rank) < (existing.layer, existing.channel_rank)
                    }
                },
            };
            if replace {
                merged.insert(item.candidate.term.clone(), item);
            }
        }
        let mut sorted: Vec<FinalCandidate> = merged.into_values().collect();
        sorted.sort_by(|a, b| {
            b.candidate
                .score
                .partial_cmp(&a.candidate.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.layer.cmp(&b.layer))
                .then_with(|| a.channel_rank.cmp(&b.channel_rank))
                .then_with(|| a.candidate.term.cmp(&b.candidate.term))
        });
        if sorted.is_empty() {
            continue;
        }
        let source_text = text[range.start..range.end].to_string();
        if sorted[0].candidate.score < MIN_SCORE {
            abstentions.insert((range, "insufficient_evidence".to_string()));
            continue;
        }
        if sorted.len() >= 2 {
            let margin = sorted[0].candidate.score - sorted[1].candidate.score;
            if margin + 1e-12 < MIN_MARGIN {
                let reason =
                    if (sorted[0].candidate.score - sorted[1].candidate.score).abs() < 1e-12 {
                        "ambiguous_equal_score"
                    } else {
                        "ambiguous_margin"
                    };
                abstentions.insert((range, reason.to_string()));
                continue;
            }
        }
        let candidates: Vec<SuggestCandidate> = sorted
            .into_iter()
            .take(MAX_CANDIDATES)
            .map(|item| item.candidate)
            .collect();
        accepted.push(SuggestionSpan {
            range,
            source_text,
            candidates,
        });
    }

    // 6. Resolve overlapping accepted spans deterministically by top score,
    // then earlier start / longer span, then emit sorted by range.
    accepted.sort_by(|a, b| {
        b.candidates[0]
            .score
            .partial_cmp(&a.candidates[0].score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| (b.range.end - b.range.start).cmp(&(a.range.end - a.range.start)))
            .then_with(|| a.range.start.cmp(&b.range.start))
            .then_with(|| b.range.end.cmp(&a.range.end))
            .then_with(|| a.source_text.cmp(&b.source_text))
    });
    let mut suggestions: Vec<SuggestionSpan> = Vec::new();
    for span in accepted {
        if suggestions
            .iter()
            .any(|kept| ranges_overlap(kept.range, span.range))
        {
            continue;
        }
        suggestions.push(span);
    }
    suggestions.sort_by(|a, b| {
        a.range
            .start
            .cmp(&b.range.start)
            .then_with(|| a.range.end.cmp(&b.range.end))
            .then_with(|| a.source_text.cmp(&b.source_text))
    });
    let abstentions: Vec<AbstentionSpan> = abstentions
        .into_iter()
        .filter(|(range, _)| {
            !suggestions
                .iter()
                .any(|span| ranges_overlap(span.range, *range))
        })
        .map(|(range, reason)| AbstentionSpan {
            range,
            source_text: text[range.start..range.end].to_string(),
            reason,
        })
        .collect();
    SuggestOutput {
        v: 1,
        text: text.to_string(),
        suggestions,
        abstentions,
    }
}
