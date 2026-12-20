use memory_core::features::{is_han_char, pinyin_for};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PronunciationCoverage {
    Table,
    Fallback,
    Missing,
}

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TermPronunciation {
    pub coverage: PronunciationCoverage,
    pub tokens: Vec<String>,
}

/// Conservative fuzzy mapping used for pinyin-syllable near-homophones.
fn normalize_syllable(syllable: &str) -> String {
    let mut s = syllable.to_string();
    for (from, to) in [
        ("zh", "z"),
        ("ch", "c"),
        ("sh", "s"),
        ("ang", "an"),
        ("eng", "en"),
        ("ing", "in"),
        ("iang", "ian"),
        ("uang", "uan"),
    ] {
        if s.starts_with(from) {
            s = format!("{}{}", to, &s[from.len()..]);
        } else if s.ends_with(from) {
            let keep = s.len() - from.len();
            s = format!("{}{}", &s[..keep], to);
        }
    }
    if s.starts_with('n') && s.len() > 1 && !s.starts_with("ng") {
        // n/l onset confusion on the coda is uncommon; keep onset canonical.
        s = s.to_string();
    }
    if s.starts_with('l') {
        s = format!("n{}", &s[1..]);
    }
    if s.starts_with('h') {
        s = format!("f{}", &s[1..]);
    }
    s
}

pub fn normalized_syllables(text: &str) -> Result<Vec<String>, &'static str> {
    if text.is_empty() {
        return Err("empty");
    }
    let mut out = Vec::new();
    for c in text.chars() {
        if !is_han_char(c) {
            return Err("not_han");
        }
        let syllable = pinyin_for(c)?;
        out.push(normalize_syllable(&syllable));
    }
    Ok(out)
}

pub fn is_han_text(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_han_char)
}

/// Split a pinyin syllable into coarse phone tokens (initial + vowel/coda
/// atoms). Used by the cross-language phonetic channel.
pub fn syllable_to_phones(syllable: &str) -> Vec<String> {
    let s = syllable.to_ascii_lowercase();
    let initials = [
        "zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x",
        "r", "z", "c", "s", "y", "w",
    ];
    let mut rest = s.as_str();
    let mut out = Vec::new();
    for initial in initials {
        if let Some(stripped) = rest.strip_prefix(initial) {
            out.push(initial.to_string());
            rest = stripped;
            break;
        }
    }
    let mut chars = rest.chars().peekable();
    let mut buffer = String::new();
    let flush = |buffer: &mut String, out: &mut Vec<String>| {
        if !buffer.is_empty() {
            out.push(std::mem::take(buffer));
        }
    };
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        match c {
            'a' | 'o' | 'e' | 'i' | 'u' => {
                if c == 'u' && (next == Some('a') || (next == Some('o') && buffer.is_empty())) {
                    buffer.push('u');
                    buffer.push(chars.next().unwrap());
                } else {
                    flush(&mut buffer, &mut out);
                    out.push(c.to_string());
                }
            }
            'n' | 'g' => {
                // Pair "ng" and coda "n"; keep as separate atoms otherwise.
                if c == 'n' && next == Some('g') {
                    flush(&mut buffer, &mut out);
                    out.push("ng".to_string());
                    chars.next();
                } else {
                    flush(&mut buffer, &mut out);
                    out.push(c.to_string());
                }
            }
            _ => buffer.push(c),
        }
    }
    flush(&mut buffer, &mut out);
    out
}

pub fn mandarin_phones(text: &str) -> Result<Vec<String>, &'static str> {
    if !is_han_text(text) {
        return Err("not_han");
    }
    let mut out = Vec::new();
    for c in text.chars() {
        let syllable = pinyin_for(c)?;
        out.extend(syllable_to_phones(&syllable));
    }
    Ok(out)
}

pub fn syllables_to_phones(syllables: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for syllable in syllables {
        out.extend(syllable_to_phones(syllable));
    }
    out
}

fn fuzzy_syllable_equal(a: &str, b: &str) -> bool {
    normalize_syllable(a) == normalize_syllable(b)
}

fn seq_similarity_eq<T, F>(a: &[T], b: &[T], eq: F) -> f64
where
    F: Fn(&T, &T) -> bool,
{
    let max_len = a.len().max(b.len());
    if max_len == 0 {
        return 0.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(!eq(ca, cb));
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    1.0 - (prev[b.len()] as f64 / max_len as f64)
}

/// Near-homophone similarity between two Mandarin syllable sequences.
pub fn syllable_similarity(a: &[String], b: &[String]) -> f64 {
    seq_similarity_eq(a, b, |x, y| fuzzy_syllable_equal(x, y))
}

fn phone_substitution_cost(a: &str, b: &str) -> f64 {
    if a == b {
        return 0.0;
    }
    let vowels = |token: &str| {
        matches!(
            token,
            "a" | "o"
                | "e"
                | "i"
                | "u"
                | "ua"
                | "uo"
                | "ai"
                | "ei"
                | "ao"
                | "ou"
                | "an"
                | "en"
                | "in"
                | "un"
                | "ng"
        )
    };
    if vowels(a) && vowels(b) {
        return 0.45;
    }
    let fuzzy_pairs = [
        ("b", "p"),
        ("d", "t"),
        ("g", "k"),
        ("z", "s"),
        ("zh", "sh"),
        ("c", "sh"),
        ("j", "zh"),
        ("n", "l"),
        ("r", "l"),
        ("f", "h"),
        ("n", "ng"),
        ("v", "w"),
        ("th", "s"),
    ];
    if fuzzy_pairs
        .iter()
        .any(|(x, y)| (*x == a && *y == b) || (*x == b && *y == a))
    {
        return 35.0 / 100.0;
    }
    0.9
}

/// Weighted phonetic similarity in [0, 1] with insertion/deletion cost 1 and
/// self-authored confusion costs for common Mandarin/English phone pairs.
pub fn phone_similarity(a: &[String], b: &[String]) -> f64 {
    let max_len = a.len().max(b.len());
    if max_len == 0 {
        return 0.0;
    }
    let mut prev: Vec<f64> = (0..=b.len()).map(|j| j as f64).collect();
    let mut cur = vec![0.0f64; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = (i + 1) as f64;
        for (j, cb) in b.iter().enumerate() {
            let delete = prev[j + 1] + 1.0;
            let insert = cur[j] + 1.0;
            let substitute = prev[j] + phone_substitution_cost(ca, cb);
            cur[j + 1] = delete.min(insert).min(substitute);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    (1.0 - prev[b.len()] / max_len as f64).max(0.0)
}

/// Self-authored approximate pronunciations for common technical terms in
/// Mandarin-like syllable form, kept local and deterministic.
fn table_pronunciation(term: &str) -> Option<&'static [&'static str]> {
    let key = term.trim().to_ascii_lowercase();
    let table: &[(&str, &[&str])] = &[
        ("neovim", &["niu", "wei", "mu"]),
        ("vim", &["wei", "mu"]),
        ("claude", &["ke", "lao", "de"]),
        ("claude code", &["ke", "lao", "de", "ke", "de"]),
        ("google", &["gu", "ge"]),
        ("google cloud", &["gu", "ge", "ke", "lao", "de"]),
        ("cloud", &["ke", "lao", "de"]),
        ("go", &["gou"]),
        ("rust", &["ru", "si", "te"]),
        ("react", &["rui", "ai", "ke", "te"]),
        ("tmux", &["ti", "mu", "ke", "si"]),
        ("cmux", &["ke", "mu", "ke", "si"]),
        ("python", &["pai", "sen"]),
        ("claude code", &["ke", "lao", "de", "ke", "de"]),
        ("cursor", &["ke", "se"]),
        ("docker", &["duo", "ke", "er"]),
        ("github", &["ji", "te", "ha", "bu"]),
        ("git", &["ji", "te"]),
        ("linux", &["li", "na", "ke", "si"]),
        ("sqlite", &["se", "ku", "lai", "te"]),
        ("postgresql", &["pu", "si", "te", "ge", "se", "ku", "er"]),
        ("neovmi", &["niu", "wei", "mu"]),
    ];
    table
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, tokens)| *tokens)
}

fn fallback_pronunciation(term: &str) -> Option<Vec<String>> {
    let compact: String = term
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if compact.len() < 2 || compact.len() != term.chars().filter(|c| !c.is_whitespace()).count() {
        return None;
    }
    // Very conservative letter-name fallback; marks coverage as fallback.
    let mut tokens = Vec::new();
    for c in compact.chars() {
        tokens.push(c.to_string());
    }
    Some(tokens)
}

pub fn term_pronunciation(term: &str) -> TermPronunciation {
    if let Some(syllables) = table_pronunciation(term) {
        return TermPronunciation {
            coverage: PronunciationCoverage::Table,
            tokens: syllables_to_phones(
                &syllables.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            ),
        };
    }
    if let Some(tokens) = fallback_pronunciation(term) {
        return TermPronunciation {
            coverage: PronunciationCoverage::Fallback,
            tokens,
        };
    }
    TermPronunciation {
        coverage: PronunciationCoverage::Missing,
        tokens: Vec::new(),
    }
}
