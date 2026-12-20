use std::collections::BTreeMap;

use crate::nlp::config::SuggestionConfig;
use crate::nlp::context::{complete_ascii_edges, ContextSupport};
use crate::nlp::personal::KnownForm;
use crate::nlp::ranking::{base_score, support_bonus, Candidate, RequestContext};

pub type Syllable = (&'static str, char);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneticMatch {
    Homophone,
    ToneOnly,
    NearInitial,
}

fn is_han(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF
        | 0x20000..=0x2A6DF
        | 0x2A700..=0x2EBEF
        | 0x2F800..=0x2FA1F
        | 0x30000..=0x323AF
    )
}

/// Return the single authoritative reading of one Han character.
///
/// All candidate readings are enumerated via `ToPinyinMulti` and deduplicated.
/// Readings without an explicit tone number are ignored (they cannot support
/// tone-sensitive comparison); if zero or more than one usable reading remains
/// the character's evidence is discarded. This deliberately avoids guessing a
/// first reading for common polyphones such as 行 or 重.
#[cfg(feature = "pinyin")]
pub fn char_reading(c: char) -> Option<Syllable> {
    use pinyin::ToPinyinMulti;
    if !is_han(c) {
        return None;
    }
    let multi = c.to_pinyin_multi()?;
    let mut readings: Vec<&'static str> = Vec::new();
    for pinyin in multi {
        let numbered = pinyin.with_tone_num_end();
        let Some(last) = numbered.chars().last() else {
            continue;
        };
        if !last.is_ascii_digit() {
            continue;
        }
        if !readings.contains(&numbered) {
            readings.push(numbered);
        }
    }
    if readings.len() != 1 {
        return None;
    }
    let numbered = readings[0];
    let (base, tone) = numbered.split_at(numbered.len() - 1);
    let tone = tone.as_bytes().first().copied()? as char;
    Some((base, tone))
}

#[cfg(not(feature = "pinyin"))]
pub fn char_reading(_c: char) -> Option<Syllable> {
    None
}

pub fn text_syllables(text: &str) -> Option<Vec<Syllable>> {
    let mut out = Vec::new();
    for c in text.chars() {
        out.push(char_reading(c)?);
    }
    Some(out)
}

fn near_initial_pair(a: &str, b: &str) -> bool {
    for (long, short) in [("zh", "z"), ("ch", "c"), ("sh", "s")] {
        if let (Some(a_rest), Some(b_rest)) = (a.strip_prefix(long), b.strip_prefix(short)) {
            if a_rest == b_rest {
                return true;
            }
        }
        if let (Some(b_rest), Some(a_rest)) = (b.strip_prefix(long), a.strip_prefix(short)) {
            if a_rest == b_rest {
                return true;
            }
        }
    }
    false
}

/// Compare two equal-length syllable sequences. Categories are exclusive:
/// tone-only differences and near-initial differences are never combined, and
/// more than one near-initial difference is rejected.
pub fn compare_syllables(a: &[Syllable], b: &[Syllable]) -> Option<PhoneticMatch> {
    if a.len() != b.len() || a.len() < 2 {
        return None;
    }
    if a == b {
        return Some(PhoneticMatch::Homophone);
    }
    let bases_equal = a
        .iter()
        .zip(b.iter())
        .all(|((base_a, _), (base_b, _))| base_a == base_b);
    if bases_equal {
        return Some(PhoneticMatch::ToneOnly);
    }
    let mut near_count = 0usize;
    for ((base_a, tone_a), (base_b, tone_b)) in a.iter().zip(b.iter()) {
        if base_a == base_b {
            if tone_a != tone_b {
                // Tone difference must not be combined with a near-sound match.
                return None;
            }
        } else if tone_a == tone_b && near_initial_pair(base_a, base_b) {
            near_count += 1;
        } else {
            return None;
        }
    }
    if near_count == 1 {
        Some(PhoneticMatch::NearInitial)
    } else {
        None
    }
}

fn context_reason(support: ContextSupport) -> Option<&'static str> {
    match support {
        ContextSupport::None => None,
        ContextSupport::Technical => Some("context_technical_template"),
        ContextSupport::StrongTarget => Some("context_strong_target"),
    }
}

struct PhoneticForm<'a> {
    known: &'a KnownForm,
    syllables: Vec<Syllable>,
}

fn match_reason(kind: PhoneticMatch) -> &'static str {
    match kind {
        PhoneticMatch::Homophone => "pinyin_homophone",
        PhoneticMatch::ToneOnly => "pinyin_tone_only",
        PhoneticMatch::NearInitial => "pinyin_near_initial",
    }
}

fn match_cost(kind: PhoneticMatch, similarity_scaled: bool) -> f64 {
    if !similarity_scaled {
        return 1.0;
    }
    match kind {
        PhoneticMatch::Homophone => 0.0,
        PhoneticMatch::ToneOnly => 0.5,
        PhoneticMatch::NearInitial => 1.0,
    }
}

pub(crate) fn generate_candidates(ctx: &RequestContext<'_>) -> Vec<Candidate> {
    if !ctx.cfg.enhancements.pinyin || !cfg!(feature = "pinyin") {
        return Vec::new();
    }
    if !ctx.cfg.pinyin_homophone && !ctx.cfg.pinyin_tone_only && !ctx.cfg.pinyin_near_initial {
        return Vec::new();
    }
    // Reuse readings within one request: characters repeat across known forms
    // and windows.
    let mut reading_cache: BTreeMap<char, Option<Syllable>> = BTreeMap::new();
    let reading = |cache: &mut BTreeMap<char, Option<Syllable>>, c: char| -> Option<Syllable> {
        *cache.entry(c).or_insert_with(|| char_reading(c))
    };

    let mut buckets: BTreeMap<usize, Vec<PhoneticForm<'_>>> = BTreeMap::new();
    for known in ctx.lexicon.all_known_forms() {
        if known.form.chars().count() < 2 {
            continue;
        }
        let mut syllables = Vec::new();
        let mut valid = true;
        for c in known.form.chars() {
            match reading(&mut reading_cache, c) {
                Some(syllable) => syllables.push(syllable),
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid || syllables.len() < 2 {
            continue;
        }
        buckets
            .entry(syllables.len())
            .or_default()
            .push(PhoneticForm { known, syllables });
    }
    if buckets.is_empty() {
        return Vec::new();
    }
    let total = ctx.total_graphemes();
    let mut candidates = Vec::new();
    for (length, forms) in buckets {
        if length > total {
            continue;
        }
        for start in 0..=(total - length) {
            let end = start + length;
            let span_range = ctx.span_range(start, end);
            if ctx.overlaps_zone(span_range) {
                continue;
            }
            let words = ctx.window_words(start, end);
            if words.len() != length {
                continue;
            }
            let mut window_syllables = Vec::with_capacity(length);
            let mut valid = true;
            for word in &words {
                let mut chars = word.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    valid = false;
                    break;
                };
                match reading(&mut reading_cache, c) {
                    Some(syllable) => window_syllables.push(syllable),
                    None => {
                        valid = false;
                        break;
                    }
                }
            }
            if !valid {
                continue;
            }
            let surface = ctx.surface(start, end);
            for form in &forms {
                if surface == form.known.form || surface == form.known.target {
                    continue;
                }
                let Some(kind) = compare_syllables(&form.syllables, &window_syllables) else {
                    continue;
                };
                let allowed = match kind {
                    PhoneticMatch::Homophone => ctx.cfg.pinyin_homophone,
                    PhoneticMatch::ToneOnly => ctx.cfg.pinyin_tone_only,
                    PhoneticMatch::NearInitial => ctx.cfg.pinyin_near_initial,
                };
                if !allowed {
                    continue;
                }
                if !complete_ascii_edges(ctx.text, span_range.start, span_range.end, surface) {
                    continue;
                }
                if ctx.lexicon.is_suppressed(
                    surface,
                    &form.known.target,
                    form.known.source_alias.as_deref(),
                ) {
                    continue;
                }
                let assessment = ctx.assess(span_range, &form.known.target);
                if ctx.cfg.context_enabled {
                    if assessment.negative.is_some() {
                        continue;
                    }
                    if ctx.cfg.require_context_support && assessment.support == ContextSupport::None
                    {
                        continue;
                    }
                }
                if kind == PhoneticMatch::NearInitial
                    && ctx.cfg.pinyin_near_requires_strong
                    && assessment.support != ContextSupport::StrongTarget
                {
                    continue;
                }
                let mut reasons = vec![match_reason(kind).to_string()];
                if let Some(reason) = context_reason(assessment.support) {
                    reasons.push(reason.to_string());
                }
                let cost = match_cost(kind, ctx.cfg.spelling_similarity_cost);
                let score = base_score(ctx.cfg, cost) + support_bonus(ctx.cfg, assessment.support);
                candidates.push(Candidate {
                    start: span_range.start,
                    end: span_range.end,
                    surface: surface.to_string(),
                    target: form.known.target.clone(),
                    matched_form: form.known.form.clone(),
                    matched_kind: form.known.kind,
                    source_alias: form.known.source_alias.clone(),
                    unit_distance: match kind {
                        PhoneticMatch::Homophone => 0,
                        PhoneticMatch::ToneOnly => 1,
                        PhoneticMatch::NearInitial => 1,
                    },
                    weighted_cost: cost,
                    substitutions: Vec::new(),
                    confusion_pairs: Vec::new(),
                    support: assessment.support,
                    reasons,
                    score,
                });
            }
        }
    }
    candidates
}

pub fn pinyin_config() -> SuggestionConfig {
    let mut cfg = SuggestionConfig::default();
    cfg.enhancements.pinyin = cfg!(feature = "pinyin");
    cfg
}
