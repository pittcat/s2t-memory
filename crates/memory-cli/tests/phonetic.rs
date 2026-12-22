#![cfg(feature = "pinyin")]
#[path = "../src/nlp/mod.rs"]
mod nlp;

use memory_storage::SnapshotRule;

use nlp::config::SuggestionConfig;
use nlp::confusion::ConfusionModel;
use nlp::personal::PersonalLexicon;
use nlp::phonetic::{
    char_reading, compare_syllables, pinyin_config, text_syllables, PhoneticMatch,
};
use nlp::ranking::{suggest, Suggestion};

fn rule(id: &str, source: &str, target: &str) -> SnapshotRule {
    SnapshotRule {
        id: id.to_string(),
        scope: "personal".to_string(),
        source: source.to_string(),
        target: target.to_string(),
        state: "active".to_string(),
        origin: "manual".to_string(),
        revision: 1,
        confirmed_revision: Some(1),
        experiment_policy_version: None,
        auto_policy_version: None,
        auto_revision: None,
        match_mode: Default::default(),
    }
}

fn suggest_cfg(rules: Vec<SnapshotRule>, text: &str, cfg: &SuggestionConfig) -> Vec<Suggestion> {
    let lexicon = PersonalLexicon::from_rules("phonetic".to_string(), rules);
    let confusion = ConfusionModel::from_lexicon(&lexicon);
    suggest(text, &lexicon, &confusion, cfg).suggestions
}

#[test]
fn ae1_homophone_requires_strong_context_and_keeps_original_range() {
    let rules = vec![rule("r1", "蓝图", "BlueMap")];
    let cfg = pinyin_config();
    let strong = "配置 BlueMap 时检查兰途";
    let suggestions = suggest_cfg(rules.clone(), strong, &cfg);
    assert_eq!(suggestions.len(), 1, "suggestions: {suggestions:?}");
    let suggestion = &suggestions[0];
    let start = strong.find("兰途").unwrap();
    assert_eq!(
        [suggestion.start, suggestion.end],
        [start, start + "兰途".len()]
    );
    assert_eq!(suggestion.source, "兰途");
    assert_eq!(suggestion.target, "BlueMap");
    assert!(suggestion.reasons.iter().any(|r| r == "pinyin_homophone"));
    assert_eq!(suggestion.support, "strongtarget");
    for reason in &suggestion.reasons {
        assert!(!reason.contains("BlueMap") && !reason.contains("兰途"));
    }
    // Isolated homophone has no context and must not produce a suggestion.
    assert!(suggest_cfg(rules.clone(), "兰途", &cfg).is_empty());
    // Without the pinyin enhancement the distance-2 surface is not recalled.
    assert!(suggest_cfg(rules, strong, &SuggestionConfig::default()).is_empty());
}

#[test]
fn polyphonic_characters_are_not_guessed_by_first_reading() {
    assert!(char_reading('行').is_none());
    assert!(char_reading('重').is_none());
    assert!(text_syllables("行").is_none());
    assert!(text_syllables("重").is_none());
    // The alias contains polyphonic characters, so the channel discards it
    // rather than guessing xing2/zhong4.
    let rules = vec![rule("r1", "行重", "Action")];
    let cfg = pinyin_config();
    let suggestions = suggest_cfg(rules, "配置 Action 时检查性仲", &cfg);
    assert!(
        suggestions.is_empty(),
        "polyphonic alias must not guess readings: {suggestions:?}"
    );
}

#[test]
fn mixed_latin_unknown_and_single_han_characters_do_not_use_channel() {
    assert!(text_syllables("蓝A").is_none());
    assert!(text_syllables("兰？").is_none());
    let rules = vec![rule("r1", "蓝图", "BlueMap")];
    let cfg = pinyin_config();
    for text in [
        "配置 BlueMap 时检查兰A",
        "配置 BlueMap 时检查兰？",
        "配置 BlueMap 时检查兰",
    ] {
        assert!(
            suggest_cfg(rules.clone(), text, &cfg).is_empty(),
            "mixed/unknown/single window must not match: {text}"
        );
    }
    let single_form = vec![rule("r2", "蓝", "Blue")];
    assert!(suggest_cfg(single_form, "配置 Blue 时检查兰", &cfg).is_empty());
}

#[test]
fn ordinary_homophones_need_more_than_pronunciation() {
    assert_eq!(
        text_syllables("权利"),
        text_syllables("权力"),
        "fixture words must actually be homophones"
    );
    assert_eq!(
        compare_syllables(
            &text_syllables("权利").unwrap(),
            &text_syllables("权力").unwrap()
        ),
        Some(PhoneticMatch::Homophone)
    );
    let rules = vec![rule("r1", "src_term", "权利")];
    let cfg = pinyin_config();
    let ordinary = "这件事需要先确认权力和义务";
    assert!(
        suggest_cfg(rules, ordinary, &cfg).is_empty(),
        "ordinary homophone without target context must not be suggested"
    );
}

#[test]
fn near_initial_rules_reject_two_differences_and_tone_mixing() {
    let rules = vec![rule("r1", "织诗", "Nova")];
    let cfg = pinyin_config();
    let two_near = "配置 Nova 时检查资丝";
    assert_eq!(
        compare_syllables(
            &text_syllables("织诗").unwrap(),
            &text_syllables("资丝").unwrap()
        ),
        None
    );
    assert!(
        suggest_cfg(rules.clone(), two_near, &cfg).is_empty(),
        "two near-initial differences must not match"
    );
    let near_plus_tone = [("zhi", '1'), ("shi", '1')];
    let near_plus_tone_other = [("zi", '2'), ("shi", '1')];
    assert_eq!(
        compare_syllables(&near_plus_tone, &near_plus_tone_other),
        None
    );

    let near_rules = vec![rule("r2", "山诗", "Nova")];
    // 三师 differs from 山诗 by one z/zh-style near initial (s/sh here).
    let strong = "配置 Nova 时检查三师";
    let suggestions = suggest_cfg(near_rules.clone(), strong, &cfg);
    assert_eq!(suggestions.len(), 1, "suggestions: {suggestions:?}");
    assert!(suggestions[0]
        .reasons
        .iter()
        .any(|r| r == "pinyin_near_initial"));
    let technical_only = "配置三师时检查插件";
    assert!(
        suggest_cfg(near_rules, technical_only, &cfg).is_empty(),
        "near-initial requires strong target context"
    );
}

#[test]
fn tone_only_difference_is_separate_from_exact_homophone() {
    let rules = vec![rule("r1", "蓝诗", "BlueMap")];
    let cfg = pinyin_config();
    // Both characters differ from the alias (distance 2 for the legacy path):
    // 蓝 lan2 -> 懒 lan3 (tone-only) and 诗 shi1 -> 师 shi1 (homophone).
    let strong = "配置 BlueMap 时检查懒师";
    let suggestions = suggest_cfg(rules.clone(), strong, &cfg);
    assert_eq!(suggestions.len(), 1, "suggestions: {suggestions:?}");
    assert_eq!(suggestions[0].source, "懒师");
    assert!(suggestions[0]
        .reasons
        .iter()
        .any(|r| r == "pinyin_tone_only"));
    let mut no_tone = cfg;
    no_tone.pinyin_tone_only = false;
    assert!(suggest_cfg(rules.clone(), strong, &no_tone).is_empty());
    let mut no_homophone = cfg;
    no_homophone.pinyin_homophone = false;
    assert!(suggest_cfg(rules.clone(), "配置 BlueMap 时检查兰师", &no_homophone).is_empty());
    assert_eq!(suggest_cfg(rules, "配置 BlueMap 时检查兰师", &cfg).len(), 1);
}
