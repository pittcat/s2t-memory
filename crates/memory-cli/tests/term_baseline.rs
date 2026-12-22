#[path = "../src/nlp/mod.rs"]
mod nlp;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use memory_storage::SnapshotRule;
use nlp::config::SuggestionConfig;
use nlp::confusion::ConfusionModel;
use nlp::evaluation::{evaluate_dataset, forbid_case, positive_case, score_cases, TermDataset};
use nlp::personal::PersonalLexicon;
use nlp::ranking::{suggest, Suggestion};

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(relative)
}

fn fixture() -> TermDataset {
    let path = repo_path("testdata/learning/term-suggestions.json");
    let text = fs::read_to_string(path).expect("fixture readable");
    let dataset = TermDataset::parse(&text).expect("fixture parses");
    dataset.validate().expect("fixture validates");
    dataset
}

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

fn suggestions_for(rules: Vec<SnapshotRule>, text: &str) -> Vec<Suggestion> {
    let lexicon = PersonalLexicon::from_rules("baseline-test".to_string(), rules);
    let confusion = ConfusionModel::from_lexicon(&lexicon);
    suggest(text, &lexicon, &confusion, &SuggestionConfig::default()).suggestions
}

#[test]
fn empty_negative_only_and_exact_hit_produce_no_extra_candidates() {
    let text = "配置兰途时检查 BlueMap 插件";
    assert!(suggestions_for(Vec::new(), text).is_empty());

    let negative_only = vec![
        rule("r1", "蓝途", "BlueMap", "rejected"),
        rule("r2", "兰途", "BlueMap", "disabled"),
        rule("r3", "蓝图", "BlueMap", "paused"),
    ];
    assert!(suggestions_for(negative_only, text).is_empty());

    let exact = vec![rule("r4", "兰途", "BlueMap", "active")];
    let suggestions = suggestions_for(exact, "配置兰途时检查插件");
    assert!(
        suggestions.is_empty(),
        "exact active hit must be reserved for the exact matcher: {suggestions:?}"
    );
    // The stored base form itself is an exact hit for this rule.
    let exact_target = suggestions_for(
        vec![rule("r5", "牛维姆", "Neovim", "active")],
        "配置牛维姆时检查插件",
    );
    assert!(
        exact_target.iter().all(|s| s.source != "牛维姆"),
        "exact alias must not be suggested: {exact_target:?}"
    );
}

#[test]
fn rule_order_permutation_produces_identical_report() {
    let dataset = fixture();
    for split in ["calibration", "validation", "test"] {
        let forward = evaluate_dataset(&dataset, Some(split), &SuggestionConfig::default(), false)
            .expect("forward evaluation");
        let reversed = evaluate_dataset(&dataset, Some(split), &SuggestionConfig::default(), true)
            .expect("reversed evaluation");
        assert_eq!(
            serde_json::to_value(&forward).unwrap(),
            serde_json::to_value(&reversed).unwrap(),
            "rule order changed {split} report"
        );
    }
}

#[test]
fn duplicate_family_across_splits_is_rejected() {
    let mut dataset = fixture();
    let mut duplicated = dataset
        .families
        .iter()
        .find(|family| family.split == "test")
        .cloned()
        .expect("test family exists");
    duplicated.split = "validation".to_string();
    dataset.families.push(duplicated);
    let err = dataset.validate().expect_err("duplicate family must fail");
    assert!(err.contains("crosses splits"), "unexpected error: {err}");
    let err = evaluate_dataset(&dataset, None, &SuggestionConfig::default(), false)
        .expect_err("duplicate family must fail evaluation");
    assert!(err.contains("crosses splits"), "unexpected error: {err}");
}

#[test]
fn small_sample_denominator_counts_only_exact_hits() {
    let correct = positive_case(
        "ok",
        "test",
        "spelling",
        "配置 Badefx 时检查项目文档",
        "Badefx",
        "Badefi",
    );
    let wrong_range = positive_case(
        "range",
        "test",
        "spelling",
        "配置 Badefx 时检查项目文档",
        "Badefx",
        "Badefi",
    );
    let abstain = forbid_case(
        "abstain",
        "test",
        "negative",
        "今天天气不错，适合去公园散步",
    );
    let cases = vec![correct.clone(), wrong_range.clone(), abstain.clone()];
    let target_suggestion = Suggestion {
        start: correct.expected.range.unwrap()[0],
        end: correct.expected.range.unwrap()[1],
        source: "Badefx".to_string(),
        target: "Badefi".to_string(),
        matched_form: "Badefi".to_string(),
        matched_kind: "target".to_string(),
        support: "technical".to_string(),
        reasons: vec!["spelling_levenshtein_2".to_string()],
        score: 0.9,
        related_rules: Vec::new(),
        origin_kind: None,
    };
    let wrong_suggestion = Suggestion {
        start: target_suggestion.start + 1,
        end: target_suggestion.end + 1,
        ..target_suggestion.clone()
    };
    let mut outputs: BTreeMap<String, Vec<Suggestion>> = BTreeMap::new();
    outputs.insert("ok".to_string(), vec![target_suggestion]);
    outputs.insert("range".to_string(), vec![wrong_suggestion]);
    outputs.insert("abstain".to_string(), Vec::new());
    let report = score_cases(&cases, &outputs).expect("score sample");
    let metrics = &report.total_channel_metrics["spelling"];
    assert_eq!(metrics.total, 2);
    assert_eq!(metrics.correct, 1);
    assert_eq!(metrics.wrong, 1);
    assert_eq!(metrics.abstained, 0);
    assert_eq!(metrics.returned_suggestions, 2);
    assert_eq!(metrics.correct_returned, 1);
    let negative = &report.total_channel_metrics["negative"];
    assert_eq!(negative.total, 1);
    assert_eq!(negative.correct, 1);
    assert_eq!(negative.interference_sentences, 0);
}

#[test]
fn no_enhance_matches_recorded_baseline() {
    let dataset = fixture();
    let baseline_path = repo_path("testdata/learning/term-suggestions-baseline.json");
    let baseline_text = fs::read_to_string(&baseline_path).expect("baseline readable");
    let baseline: serde_json::Value = serde_json::from_str(&baseline_text).expect("baseline json");
    let recorded = baseline["cases"].as_object().expect("baseline cases");
    let cfg = SuggestionConfig::default();
    let mut lexicons: BTreeMap<String, (PersonalLexicon, ConfusionModel)> = BTreeMap::new();
    for case in &dataset.cases {
        if !lexicons.contains_key(&case.snapshot) {
            let snapshot = &dataset.snapshots[&case.snapshot];
            let personal =
                PersonalLexicon::from_rules(case.snapshot.clone(), snapshot.rules.clone());
            let confusion = ConfusionModel::from_lexicon(&personal);
            lexicons.insert(case.snapshot.clone(), (personal, confusion));
        }
        let (personal, confusion) = &lexicons[&case.snapshot];
        let outcome = suggest(&case.text, personal, confusion, &cfg);
        let actual = serde_json::to_value(&outcome.suggestions).expect("serialize suggestions");
        assert_eq!(
            actual, recorded[&case.id],
            "no-enhance output changed for {} ({} {})",
            case.id, case.channel, case.text
        );
    }
}
