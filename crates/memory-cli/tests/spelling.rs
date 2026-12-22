#![cfg(feature = "spelling")]
#[path = "../src/nlp/mod.rs"]
mod nlp;

use memory_core::correct;
use memory_storage::SnapshotRule;

use nlp::config::SuggestionConfig;
use nlp::confusion::ConfusionModel;
use nlp::personal::PersonalLexicon;
use nlp::ranking::{suggest, Suggestion};
use nlp::spelling::{is_spelling_word, levenshtein_distance, spelling_config};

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
    let lexicon = PersonalLexicon::from_rules("spelling".to_string(), rules);
    let confusion = ConfusionModel::from_lexicon(&lexicon);
    suggest(text, &lexicon, &confusion, cfg).suggestions
}

#[test]
fn ae3_transposition_distance_two_and_tie_abstention() {
    assert_eq!(levenshtein_distance("Neovim", "Neovmi"), 2);
    let rules = vec![rule("r1", "内维姆", "Neovim")];
    let cfg = spelling_config();
    let text = "配置Neovmi时检查插件";
    let suggestions = suggest_cfg(rules.clone(), text, &cfg);
    assert_eq!(suggestions.len(), 1, "suggestions: {suggestions:?}");
    let suggestion = &suggestions[0];
    let start = text.find("Neovmi").unwrap();
    assert_eq!(
        [suggestion.start, suggestion.end],
        [start, start + "Neovmi".len()]
    );
    assert_eq!(suggestion.source, "Neovmi");
    assert_eq!(suggestion.target, "Neovim");
    assert!(suggestion
        .reasons
        .iter()
        .any(|reason| reason == "spelling_levenshtein_2"));
    assert_eq!(&text[suggestion.start..suggestion.end], "Neovmi");

    let mut distance_one = cfg;
    distance_one.spelling_max_distance = 1;
    assert!(suggest_cfg(rules.clone(), text, &distance_one).is_empty());

    // Another target at the same distance/score makes the choice ambiguous.
    let tie_rules = vec![
        rule("r1", "内维姆", "Neovim"),
        rule("r2", "内维宁", "Neovin"),
    ];
    assert_eq!(levenshtein_distance("Neovin", "Neovmi"), 2);
    assert!(
        suggest_cfg(tie_rules, text, &cfg).is_empty(),
        "equal-score targets must abstain"
    );
}

#[test]
fn preceding_length_changing_exact_hit_keeps_original_slice() {
    let rules = vec![
        rule("r1", "牛维姆", "Neovim"),
        rule("r2", "内维姆", "Neovim"),
    ];
    let cfg = spelling_config();
    let text = "用牛维姆打开，配置Neovmi时检查插件";
    let lexicon = PersonalLexicon::from_rules("spelling".to_string(), rules.clone());
    let corrected = correct(text, &lexicon.active_rules);
    assert_ne!(corrected.text.len(), text.len());
    let confusion = ConfusionModel::from_lexicon(&lexicon);
    let suggestions = suggest(text, &lexicon, &confusion, &cfg).suggestions;
    assert_eq!(suggestions.len(), 1, "suggestions: {suggestions:?}");
    let start = text.find("Neovmi").unwrap();
    assert_eq!(
        [suggestions[0].start, suggestions[0].end],
        [start, start + "Neovmi".len()]
    );
    assert_eq!(
        &text[suggestions[0].start..suggestions[0].end],
        suggestions[0].source
    );
    // Applying the suggestion bytes to the corrected output would misalign.
    assert_ne!(corrected.text.find("Neovmi"), Some(start));
}

#[test]
fn insertion_and_deletion_match_legacy_control() {
    let rules = vec![rule("r1", "内维姆", "Neovim")];
    let cfg = spelling_config();
    // Internal insertion and deletion are typos, not a known word nested in
    // a longer identifier.
    for (query, text) in [
        ("Neovxim", "配置Neovxim时检查插件"),
        ("Neovm", "配置Neovm时检查插件"),
    ] {
        let spelling = suggest_cfg(rules.clone(), text, &cfg);
        let legacy = suggest_cfg(rules.clone(), text, &SuggestionConfig::default());
        assert_eq!(spelling.len(), 1, "spelling {query}: {spelling:?}");
        assert_eq!(legacy.len(), 1, "legacy {query}: {legacy:?}");
        assert_eq!(spelling[0].start, legacy[0].start);
        assert_eq!(spelling[0].end, legacy[0].end);
        assert_eq!(spelling[0].target, legacy[0].target);
        assert_eq!(spelling[0].source, query);
    }
}

#[test]
fn short_terms_and_nested_identifiers_do_not_trigger_new_channel() {
    assert!(!is_spelling_word("Go"));
    assert!(!is_spelling_word("Rust"));
    assert!(is_spelling_word("Neovim"));
    assert!(!is_spelling_word("Neo维姆"));
    let rules = vec![
        rule("r1", "拉斯", "Rust"),
        rule("r2", "高", "Go"),
        rule("r3", "内维姆", "Neovim"),
    ];
    let mut cfg = spelling_config();
    // Isolate the new spelling channel from the legacy distance-1 matcher so
    // this test proves the new channel itself does not trigger.
    cfg.common_max_distance = 0;
    cfg.common_max_len_diff = 0;
    for text in [
        "配置Rxsty时检查插件",
        "配置Goxx时检查插件",
        "配置NeovimPlugin时检查插件",
        "配置XNeovim时检查插件",
    ] {
        assert!(
            suggest_cfg(rules.clone(), text, &cfg).is_empty(),
            "short/nested identifier must not trigger spelling: {text}"
        );
    }
}

#[test]
fn similarity_threshold_boundaries_are_stable() {
    let rules = vec![rule("r1", "内维姆", "Neovim")];
    let text = "配置Neovmi时检查插件"; // 1 - 2/6 = 0.666666...
    let mut cfg = spelling_config();
    cfg.spelling_min_similarity = 0.65;
    assert_eq!(suggest_cfg(rules.clone(), text, &cfg).len(), 1);
    cfg.spelling_min_similarity = 0.66;
    assert_eq!(suggest_cfg(rules.clone(), text, &cfg).len(), 1);
    cfg.spelling_min_similarity = 0.67;
    assert!(suggest_cfg(rules.clone(), text, &cfg).is_empty());
    cfg.spelling_min_similarity = 0.75;
    assert!(suggest_cfg(rules, text, &cfg).is_empty());
}

#[test]
fn approved_chinese_combining_and_case_rules_are_not_rewritten() {
    let cfg = spelling_config();
    let chinese = vec![rule("r1", "内维姆", "Neovim")];
    let text = "配置内维姆时检查插件";
    let suggestions = suggest_cfg(chinese, text, &cfg);
    assert!(
        suggestions.is_empty(),
        "exact Chinese hit reserved: {suggestions:?}"
    );

    assert!(!is_spelling_word("Cafe\u{301}"));
    let combining = vec![rule("r1", "咖啡", "Café")];
    let text = "配置Cafe\u{301}时检查插件";
    let mut isolate_spelling = cfg;
    isolate_spelling.common_max_distance = 0;
    isolate_spelling.common_max_len_diff = 0;
    assert!(suggest_cfg(combining, text, &isolate_spelling).is_empty());

    let case_rule = vec![rule("r1", "neovim", "Neovim")];
    let text = "配置neovim时检查插件";
    assert!(
        suggest_cfg(case_rule, text, &cfg).is_empty(),
        "case-specific approved rule remains exact-only"
    );
}
