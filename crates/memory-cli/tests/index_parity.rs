#![cfg(feature = "index")]
#[path = "../src/nlp/mod.rs"]
mod nlp;

use memory_storage::SnapshotRule;
use proptest::prelude::*;

use nlp::config::SuggestionConfig;
use nlp::confusion::ConfusionModel;
use nlp::known_index::{collect_patterns, known_form_zones, scan_zones, ScannerMode};
use nlp::personal::PersonalLexicon;
use nlp::ranking::suggest;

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

fn patterns(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn assert_parity(text: &str, pats: &[String]) {
    let legacy = scan_zones(text, pats, ScannerMode::Legacy);
    let index = scan_zones(text, pats, ScannerMode::ForceIndex);
    let auto = scan_zones(text, pats, ScannerMode::Auto);
    let failed = scan_zones(text, pats, ScannerMode::SimulateBuildFailure);
    assert_eq!(legacy, index, "index vs legacy for {text:?} {pats:?}");
    assert_eq!(legacy, auto, "auto vs legacy for {text:?} {pats:?}");
    assert_eq!(legacy, failed, "fallback vs legacy for {text:?} {pats:?}");
}

#[test]
fn empty_duplicate_prefix_and_crossing_patterns_match_legacy() {
    assert_parity("whatever", &[]);
    assert_parity("aaa", &patterns(&["aa"]));
    assert_parity("aa aa aaa", &patterns(&["aa"]));
    assert_parity("x a aa aaa x", &patterns(&["a", "aa", "aaa"]));
    assert_parity(
        "配置蓝图蓝图时检查图蓝",
        &patterns(&["蓝图", "图蓝", "蓝图蓝", "蓝", "图"]),
    );
    assert_parity("abcab", &patterns(&["ab", "cab", "bc"]));
    assert_parity("abcabc", &patterns(&["abc", "bca", "cab"]));
    // Duplicate raw inputs are still compared consistently even though the
    // production collector deduplicates them first.
    assert_parity("aa aa", &patterns(&["aa", "aa"]));
}

#[test]
fn same_pattern_skip_semantics_after_first_boundary_failure() {
    let pats = patterns(&["a_b"]);
    // `match_indices("a_b")` on "a_ba_b" selects only the match at 0 (the
    // match at 2 overlaps it). That first match fails the trailing ASCII
    // boundary because 'a' follows, so no zone is produced; the overlapping
    // match must not be reconsidered.
    let legacy = scan_zones("a_ba_b", &pats, ScannerMode::Legacy);
    let index = scan_zones("a_ba_b", &pats, ScannerMode::ForceIndex);
    assert!(legacy.is_empty());
    assert_eq!(legacy, index);
    // Contrast: the same pattern alone at the end of a token is a zone.
    assert_parity(" a_b", &pats);
    assert_eq!(scan_zones(" a_b", &pats, ScannerMode::Legacy).len(), 1);
}

#[test]
fn ae4_forced_suggestion_scan_matches_legacy_field_for_field() {
    let mut rules = Vec::new();
    for idx in 0..80 {
        if idx % 3 == 0 {
            rules.push(rule(
                &format!("r{idx:03}"),
                &format!("术语{idx:03}"),
                &format!("Term{idx:03}"),
            ));
        } else {
            rules.push(rule(
                &format!("r{idx:03}"),
                &format!("Term{idx:03}"),
                &format!("Target{idx:03}"),
            ));
        }
    }
    rules.push(rule("r900", "蓝图", "BlueMap"));
    let text = "配置术语000和Term001并检查蓝途，随后保存Term002的文档，蓝途和蓝图都提到";
    let lexicon = PersonalLexicon::from_rules("index".to_string(), rules.clone());
    let reversed =
        PersonalLexicon::from_rules("index".to_string(), rules.into_iter().rev().collect());
    let conf = ConfusionModel::from_lexicon(&lexicon);
    let conf_rev = ConfusionModel::from_lexicon(&reversed);
    let pats = collect_patterns(&lexicon);
    assert!(pats.len() >= 81);
    assert_eq!(
        known_form_zones(text, &lexicon, ScannerMode::Legacy),
        known_form_zones(text, &lexicon, ScannerMode::ForceIndex)
    );
    let mut legacy_cfg = SuggestionConfig::default();
    legacy_cfg.enhancements.index = false;
    let mut index_cfg = SuggestionConfig::default();
    index_cfg.enhancements.index = true;
    let legacy = suggest(text, &lexicon, &conf, &legacy_cfg);
    let indexed = suggest(text, &lexicon, &conf, &index_cfg);
    let reversed_outcome = suggest(text, &reversed, &conf_rev, &index_cfg);
    assert_eq!(
        serde_json::to_value(&legacy.suggestions).unwrap(),
        serde_json::to_value(&indexed.suggestions).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&legacy.suggestions).unwrap(),
        serde_json::to_value(&reversed_outcome.suggestions).unwrap()
    );
    assert_eq!(
        format!("{:?}", legacy.candidates),
        format!("{:?}", indexed.candidates)
    );
}

#[test]
fn auto_cutover_and_simulated_build_failure_keep_same_zones() {
    let mut pats = Vec::new();
    for idx in 0..70 {
        pats.push(format!("Lexi{idx:04}Term"));
    }
    let text = "配置Lexi0000Term和Lexi0042Term并检查Lexi0069Term文档";
    assert_parity(text, &pats);
    assert_eq!(
        scan_zones(text, &pats, ScannerMode::Auto),
        scan_zones(text, &pats, ScannerMode::ForceIndex)
    );
    assert_eq!(
        scan_zones(text, &pats, ScannerMode::Auto),
        scan_zones(text, &pats, ScannerMode::SimulateBuildFailure)
    );
}

fn text_char() -> impl Strategy<Value = char> {
    prop::sample::select(vec!['a', 'b', 'c', '_', '蓝', '图', ' '])
}

fn random_patterns() -> impl Strategy<Value = Vec<String>> {
    proptest::collection::vec(
        proptest::collection::vec(text_char(), 1..5)
            .prop_map(|chars| chars.into_iter().collect::<String>()),
        0..6,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]
    #[test]
    fn random_text_and_patterns_have_zero_scanner_difference(
        text in proptest::collection::vec(text_char(), 0..25),
        pats in random_patterns(),
    ) {
        let text: String = text.into_iter().collect();
        let mut patterns: Vec<String> = pats.into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        assert_parity(&text, &patterns);
        // Rule-order permutation also leaves zones unchanged.
        let rules: Vec<SnapshotRule> = patterns
            .drain(..)
            .enumerate()
            .map(|(idx, source)| rule(&format!("r{idx:03}"), &source, "Target"))
            .collect();
        if !rules.is_empty() {
            let forward = PersonalLexicon::from_rules("fwd".to_string(), rules.clone());
            let reversed = PersonalLexicon::from_rules("rev".to_string(), rules.into_iter().rev().collect());
            prop_assert_eq!(
                known_form_zones(&text, &forward, ScannerMode::Legacy),
                known_form_zones(&text, &reversed, ScannerMode::ForceIndex)
            );
        }
    }
}
