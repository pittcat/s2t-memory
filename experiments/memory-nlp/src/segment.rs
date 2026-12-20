use std::collections::{BTreeMap, BTreeSet};

use unicode_segmentation::UnicodeSegmentation;

use crate::model::LexiconDoc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SegmentToken {
    pub byte_start: usize,
    pub byte_end: usize,
}

pub trait Segmenter {
    fn name(&self) -> &'static str;
    fn tokenize(&self, text: &str) -> Vec<SegmentToken>;
}

pub fn grapheme_boundaries(text: &str) -> BTreeSet<usize> {
    let mut set = BTreeSet::new();
    for (idx, _) in text.grapheme_indices(true) {
        set.insert(idx);
    }
    set.insert(text.len());
    set
}

#[derive(Debug, Clone)]
pub struct Lexicon {
    pub entries: Vec<(String, u64)>,
    by_first_char: BTreeMap<char, Vec<String>>,
}

impl Lexicon {
    pub fn from_doc(doc: &LexiconDoc) -> Self {
        let entries = doc
            .words
            .iter()
            .map(|w| (w.word.clone(), w.freq))
            .collect();
        Self::from_entries(entries)
    }

    pub fn from_entries(mut entries: Vec<(String, u64)>) -> Self {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries.dedup_by(|a, b| a.0 == b.0);
        let mut by_first_char: BTreeMap<char, Vec<String>> = BTreeMap::new();
        for (word, _freq) in &entries {
            if let Some(first) = word.chars().next() {
                by_first_char
                    .entry(first)
                    .or_default()
                    .push(word.clone());
            }
        }
        for words in by_first_char.values_mut() {
            words.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
            words.dedup();
        }
        Self {
            entries,
            by_first_char,
        }
    }

    fn longest_match(&self, text: &str, pos: usize, boundaries: &BTreeSet<usize>) -> Option<&str> {
        let first = text[pos..].chars().next()?;
        let words = self.by_first_char.get(&first)?;
        for word in words {
            if text[pos..].starts_with(word.as_str()) {
                let end = pos + word.len();
                if text.is_char_boundary(end) && boundaries.contains(&end) {
                    return Some(word.as_str());
                }
            }
        }
        None
    }
}

fn ascii_identifier(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '#')
}

#[derive(Debug, Clone)]
pub struct LightweightSegmenter {
    lexicon: Lexicon,
}

impl LightweightSegmenter {
    pub fn new(lexicon: Lexicon) -> Self {
        Self { lexicon }
    }

    pub fn tokenize_text(&self, text: &str) -> Vec<SegmentToken> {
        tokenize_longest_match(&self.lexicon, text)
    }
}

impl Segmenter for LightweightSegmenter {
    fn name(&self) -> &'static str {
        "lightweight-longest-match"
    }

    fn tokenize(&self, text: &str) -> Vec<SegmentToken> {
        tokenize_longest_match(&self.lexicon, text)
    }
}

/// Shared forward maximum-matching implementation. Unknown runs of ASCII
/// identifier characters are emitted together; unknown CJK graphemes are
/// emitted one grapheme at a time. Every byte of `text` belongs to exactly one
/// token and every boundary is a grapheme boundary.
pub fn tokenize_longest_match(lexicon: &Lexicon, text: &str) -> Vec<SegmentToken> {
    let graphemes: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
    let boundaries = grapheme_boundaries(text);
    let mut tokens = Vec::new();
    let mut grapheme_idx = 0usize;
    while grapheme_idx < graphemes.len() {
        let (pos, grapheme) = graphemes[grapheme_idx];
        if let Some(word) = lexicon.longest_match(text, pos, &boundaries) {
            let end = pos + word.len();
            tokens.push(SegmentToken {
                byte_start: pos,
                byte_end: end,
            });
            while grapheme_idx < graphemes.len() && graphemes[grapheme_idx].0 < end {
                grapheme_idx += 1;
            }
            continue;
        }
        let first = text[pos..].chars().next().unwrap();
        if ascii_identifier(first) {
            let mut end = pos;
            let mut next_g = grapheme_idx;
            while next_g < graphemes.len() {
                let (gpos, g) = graphemes[next_g];
                if gpos != end {
                    break;
                }
                let c = text[gpos..].chars().next().unwrap();
                if !ascii_identifier(c) {
                    break;
                }
                end = gpos + g.len();
                next_g += 1;
            }
            tokens.push(SegmentToken {
                byte_start: pos,
                byte_end: end,
            });
            grapheme_idx = next_g;
        } else {
            let end = pos + grapheme.len();
            tokens.push(SegmentToken {
                byte_start: pos,
                byte_end: end,
            });
            grapheme_idx += 1;
        }
    }
    tokens
}

pub fn validate_tokens(text: &str, tokens: &[SegmentToken]) -> Result<(), &'static str> {
    let mut cursor = 0usize;
    for token in tokens {
        if token.byte_start != cursor
            || token.byte_end <= token.byte_start
            || token.byte_end > text.len()
            || !text.is_char_boundary(token.byte_start)
            || !text.is_char_boundary(token.byte_end)
        {
            return Err("invalid segment token coverage");
        }
        cursor = token.byte_end;
    }
    if cursor != text.len() {
        return Err("segment tokens do not cover text");
    }
    Ok(())
}
