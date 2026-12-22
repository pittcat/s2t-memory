#![cfg(feature = "unicode")]
#[path = "../src/nlp/mod.rs"]
mod nlp;

use memory_storage::SnapshotRule;
use proptest::prelude::*;

use nlp::config::SuggestionConfig;
use nlp::confusion::ConfusionModel;
use nlp::normalization::{comparison_key, unicode_config};
use nlp::personal::PersonalLexicon;
use nlp::ranking::{suggest, Suggestion};

fn rule(id: &str, source: &str, target: &str, state: &str) -> SnapshotRule {
    SnapshotRule {
        id: id.to_string(),
        scope: "personal".to_string(),
        source: source.to_string(),
        target: target.to_string(),
        state: state.to_string(),
        origin: "manual".to_string(),
        revision: 1,
        confirmed_revision: Some(1),
        experiment_policy_version: None,
        auto_policy_version: None,
        auto_revision: None,
        match_mode: Default::default(),
    }
}

fn suggest_with(rules: Vec<SnapshotRule>, text: &str, cfg: &SuggestionConfig) -> Vec<Suggestion> {
    let lexicon = PersonalLexicon::from_rules("normalization".to_string(), rules);
    let confusion = ConfusionModel::from_lexicon(&lexicon);
    suggest(text, &lexicon, &confusion, cfg).suggestions
}

fn byte_range_of(text: &str, needle: &str) -> (usize, usize) {
    let start = text.find(needle).expect("needle present");
    (start, start + needle.len())
}

#[test]
fn ae2_fullwidth_surface_exact_range_and_path_protection() {
    let rules = vec![rule("r1", "科德X", "CodeX", "active")];
    let cfg = unicode_config(true);
    let text = "使用ＣｏｄｅＸ";
    let suggestions = suggest_with(rules.clone(), text, &cfg);
    assert_eq!(suggestions.len(), 1, "suggestions: {suggestions:?}");
    let suggestion = &suggestions[0];
    assert_eq!(suggestion.source, "ＣｏｄｅＸ");
    assert_eq!([suggestion.start, suggestion.end], [6, 21]);
    assert_eq!(&text[suggestion.start..suggestion.end], "ＣｏｄｅＸ");
    assert_eq!(suggestion.target, "CodeX");
    assert!(suggestion
        .reasons
        .iter()
        .any(|reason| reason == "unicode_width_fold_equivalent"));
    for reason in &suggestion.reasons {
        assert!(
            !reason.contains("安全") && !reason.contains("配置"),
            "reason must be a stable enum: {reason}"
        );
    }

    let path_text = "使用 /tmp/ＣｏｄｅＸ";
    let (start, end) = byte_range_of(path_text, "ＣｏｄｅＸ");
    let blocked = suggest_with(rules, path_text, &cfg);
    assert!(
        !blocked
            .iter()
            .any(|item| item.start < end && item.end > start),
        "path occurrence must not be suggested: {blocked:?}"
    );
}

#[test]
fn decomposed_accent_matches_precomposed_without_splitting_graphemes() {
    assert_eq!(
        comparison_key("Cafe\u{301}", true),
        comparison_key("Café", true)
    );
    assert_eq!(
        comparison_key("Cafe\u{301}", false),
        comparison_key("Café", false)
    );
    let rules = vec![rule("r1", "咖啡馆", "Café", "active")];
    let cfg = unicode_config(true);
    let surface = "Cafe\u{301}";
    let text = format!("😀配置{surface}时检查插件");
    let (start, end) = byte_range_of(&text, surface);
    let suggestions = suggest_with(rules, &text, &cfg);
    assert_eq!(suggestions.len(), 1, "suggestions: {suggestions:?}");
    let suggestion = &suggestions[0];
    assert_eq!([suggestion.start, suggestion.end], [start, end]);
    assert_eq!(suggestion.source, surface);
    assert_eq!(&text[suggestion.start..suggestion.end], surface);
    assert_eq!(suggestion.target, "Café");
    assert!(suggestion
        .reasons
        .iter()
        .any(|reason| reason == "unicode_nfc_equivalent"));
}

#[test]
fn circled_digits_and_punctuation_are_not_folded() {
    assert_ne!(comparison_key("①", true), comparison_key("1", true));
    assert_ne!(comparison_key("①", false), comparison_key("1", false));
    assert_eq!(comparison_key("１２３", true), "123");
    assert_eq!(comparison_key("！", true), "！");
    assert_eq!(comparison_key("\u{3000}", true), "\u{3000}");
    assert_eq!(comparison_key("①", true), "①");
}

#[test]
fn fullwidth_cannot_bypass_rejected_mapping() {
    let rules = vec![
        rule("r1", "科德X", "CodeX", "active"),
        rule("r2", "CodeX", "CodeX", "rejected"),
    ];
    let cfg = unicode_config(true);
    let suggestions = suggest_with(rules, "配置ＣｏｄｅＸ时检查插件", &cfg);
    assert!(
        suggestions.is_empty(),
        "normalized form must still be suppressed: {suggestions:?}"
    );
}

#[test]
fn key_collision_without_margin_abstains() {
    let rules = vec![
        rule("r1", "科德甲", "Café", "active"),
        rule("r2", "科德乙", "Cafe\u{301}", "active"),
    ];
    let cfg = unicode_config(true);
    let suggestions = suggest_with(rules, "配置Ｃａｆé时检查插件", &cfg);
    assert!(
        suggestions.is_empty(),
        "equal-score key collision must abstain: {suggestions:?}"
    );
}

fn text_char() -> impl Strategy<Value = char> {
    prop_oneof![
        prop::char::range('a', 'z'),
        prop::char::range('0', '9'),
        Just('Ａ'),
        Just('１'),
        Just('é'),
        Just('ö'),
        Just('ü'),
        Just('😀'),
    ]
}

fn normalize_nfd_once(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            'é' => out.push_str("e\u{301}"),
            'ö' => out.push_str("o\u{308}"),
            'ü' => out.push_str("u\u{308}"),
            other => out.push(other),
        }
    }
    out
}

fn normalize_nfc_once(text: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() {
            let pair = (chars[i], chars[i + 1]);
            let composed = match pair {
                ('e', '\u{301}') => Some('é'),
                ('o', '\u{308}') => Some('ö'),
                ('u', '\u{308}') => Some('ü'),
                _ => None,
            };
            if let Some(c) = composed {
                out.push(c);
                i += 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]
    #[test]
    fn key_is_idempotent_and_nfc_equivalent(raw in proptest::collection::vec(text_char(), 0..8)) {
        let text: String = raw.into_iter().collect();
        let nfd = normalize_nfd_once(&text);
        let nfc = normalize_nfc_once(&nfd);
        for fold in [false, true] {
            let key = comparison_key(&text, fold);
            prop_assert_eq!(comparison_key(&key, fold), key.clone());
            prop_assert_eq!(comparison_key(&nfd, fold), comparison_key(&nfc, fold));
            prop_assert_eq!(comparison_key(&nfc, fold), comparison_key(&nfc, fold));
        }
    }

    #[test]
    fn source_ranges_always_slice_original_graphemes(raw in proptest::collection::vec(text_char(), 1..5)) {
        let mut raw_surface = String::from("é");
        raw_surface.extend(raw);
        let surface = normalize_nfd_once(&raw_surface);
        let target = normalize_nfc_once(&surface);
        prop_assert_ne!(&target, &surface);
        let rules = vec![rule("r1", "测试别名", &target, "active")];
        let text = format!("配置{surface}时检查插件");
        let Some(start) = text.find(&surface) else {
            return Ok(());
        };
        let end = start + surface.len();
        let suggestions = suggest_with(rules, &text, &unicode_config(true));
        for suggestion in &suggestions {
            prop_assert!(suggestion.start < suggestion.end);
            prop_assert!(suggestion.end <= text.len());
            prop_assert!(text.is_char_boundary(suggestion.start));
            prop_assert!(text.is_char_boundary(suggestion.end));
            prop_assert_eq!(&text[suggestion.start..suggestion.end], suggestion.source.as_str());
        }
        prop_assert!(
            suggestions
                .iter()
                .any(|item| item.start == start && item.end == end && item.target == target),
            "expected normalized candidate for {:?} -> {:?}, got {:?}",
            surface,
            target,
            suggestions
        );
    }
}
