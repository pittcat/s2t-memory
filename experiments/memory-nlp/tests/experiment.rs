use std::path::Path;

use memory_nlp::alignment::{analyze_variant, Variant};
use memory_nlp::config::SuggestionConfig;
use memory_nlp::confusion::{normalized_pair, ConfusionModel};
use memory_nlp::interception::apply_with_interception;
use memory_nlp::model::Dataset;
use memory_nlp::personal::PersonalLexicon;
use memory_nlp::ranking::suggest;
use memory_nlp::segment::{validate_tokens, Lexicon};
use memory_nlp::LightweightSegmenter;
use memory_storage::SnapshotRule;

fn dataset() -> Dataset {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/nlp");
    Dataset::load(&root).expect("load synthetic NLP dataset")
}

fn rule(
    id: &str,
    source: &str,
    target: &str,
    state: &str,
    confirmed: Option<u64>,
    auto: bool,
) -> SnapshotRule {
    SnapshotRule {
        id: id.to_string(),
        scope: "personal".to_string(),
        source: source.to_string(),
        target: target.to_string(),
        state: state.to_string(),
        origin: if auto { "learned" } else { "manual" }.to_string(),
        revision: 1,
        confirmed_revision: confirmed,
        experiment_policy_version: None,
        auto_policy_version: auto.then(|| "dynamic-v1".to_string()),
        auto_revision: auto.then_some(1),
    }
}

fn candidate_pairs(analysis: &memory_nlp::alignment::VariantAnalysis) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = analysis
        .decisions
        .iter()
        .filter(|d| d.kind == memory_core::DecisionKind::Candidate)
        .filter_map(|d| Some((d.from.clone()?, d.to.clone()?)))
        .collect();
    pairs.sort();
    pairs
}

#[test]
fn lightweight_tokens_cover_text_and_respect_graphemes() {
    let lexicon = Lexicon::from_entries(vec![
        ("配置".to_string(), 100),
        ("VS Code".to_string(), 100),
        ("牛维姆".to_string(), 100),
    ]);
    let segmenter = LightweightSegmenter::new(lexicon);
    for text in ["配置VS Code", "配置牛维姆", "", "👨‍👩‍👧‍👦e\u{301}组合"]
    {
        let tokens = segmenter.tokenize_text(text);
        validate_tokens(text, &tokens).expect("valid token coverage");
        let mut cursor = 0usize;
        for token in &tokens {
            assert_eq!(token.byte_start, cursor);
            assert!(text.is_char_boundary(token.byte_end));
            cursor = token.byte_end;
        }
        assert_eq!(cursor, text.len());
    }
    let tokens = segmenter.tokenize_text("配置牛维姆");
    let slices: Vec<&str> = tokens
        .iter()
        .map(|t| &"配置牛维姆"[t.byte_start..t.byte_end])
        .collect();
    assert_eq!(slices, vec!["配置", "牛维姆"]);
}

#[test]
fn variant_c_boundary_extraction_and_preservation_acceptance() {
    let dataset = dataset();
    let lexicon = Lexicon::from_doc(&dataset.lexicon);
    let segmenter = LightweightSegmenter::new(lexicon.clone());
    let acceptance = &dataset.splits.acceptance;

    for (ae, expected) in [
        ("AE1", vec![("麦克OS".to_string(), "macOS".to_string())]),
        ("AE2", vec![("牛维姆".to_string(), "Neovim".to_string())]),
        ("AE6", vec![("牛维姆".to_string(), "Neovim".to_string())]),
    ] {
        let before = acceptance[ae]["before"].as_str().unwrap();
        let after = acceptance[ae]["after"].as_str().unwrap();
        let analysis =
            analyze_variant(before, after, Variant::C, Some(&segmenter), Some(&lexicon)).unwrap();
        assert_eq!(candidate_pairs(&analysis), expected, "{ae}");
        // Every raw change is attributed to exactly one decision.
        let mut seen = vec![false; analysis.raw_changes.len()];
        for decision in &analysis.decisions {
            for id in &decision.change_ids {
                assert!(!seen[*id]);
                seen[*id] = true;
            }
        }
        assert!(seen.into_iter().all(|v| v));
    }

    let protected = &dataset.split("test").unwrap().protection;
    for item in protected.iter().take(10) {
        let analysis = analyze_variant(
            &item.before,
            &item.after,
            Variant::C,
            Some(&segmenter),
            Some(&lexicon),
        )
        .unwrap();
        assert!(candidate_pairs(&analysis).is_empty(), "{}", item.id);
    }
}

#[test]
fn confusion_model_is_local_and_does_not_cross_word() {
    let snapshot = PersonalLexicon::from_rules(
        "g-test".to_string(),
        vec![
            rule("r1", "牛维姆", "Neovim", "active", Some(1), false),
            rule("r2", "纽维姆", "Neovim", "active", Some(1), false),
        ],
    );
    let confusion = ConfusionModel::from_lexicon(&snapshot);
    let pair = normalized_pair('牛', '纽');
    assert!(confusion.local_count("Neovim", pair) > 0);
    assert!(!confusion.can_cross_word(pair));
    assert!(snapshot
        .rules
        .iter()
        .all(|r| !(r.source == "牛" && r.target == "纽")));
}

#[test]
fn suggestion_ablation_context_and_suppression() {
    let personal = PersonalLexicon::from_rules(
        "g-test".to_string(),
        vec![
            rule("r1", "马森", "Mason", "active", Some(1), false),
            rule("r2", "梅生", "Mason", "active", Some(1), false),
            rule("r3", "莱斯皮", "LSP", "active", Some(1), false),
        ],
    );
    let confusion = ConfusionModel::from_lexicon(&personal);
    let final_cfg = SuggestionConfig::final_config();
    let positive = suggest("配置梅森和 LSP", &personal, &confusion, &final_cfg);
    assert_eq!(positive.suggestions.len(), 1);
    assert_eq!(positive.suggestions[0].source, "梅森");
    assert_eq!(positive.suggestions[0].target, "Mason");
    let negative = suggest("梅森今天到家", &personal, &confusion, &final_cfg);
    assert!(negative.suggestions.is_empty());

    let rejected = PersonalLexicon::from_rules(
        "g-test".to_string(),
        vec![
            rule("r1", "马森", "Mason", "active", Some(1), false),
            rule("r2", "梅生", "Mason", "active", Some(1), false),
            rule("r3", "梅生", "Mason", "rejected", None, false),
        ],
    );
    let confusion = ConfusionModel::from_lexicon(&rejected);
    let suppressed = suggest("配置梅生和 LSP", &rejected, &confusion, &final_cfg);
    assert!(suppressed.suggestions.is_empty());
}

#[test]
fn auto_interception_only_filters_automatic_rules() {
    let auto = PersonalLexicon::from_rules(
        "g-auto".to_string(),
        vec![rule("r-auto", "麦克", "Mac", "active", None, true)],
    );
    let manual = PersonalLexicon::from_rules(
        "g-manual".to_string(),
        vec![rule("r-manual", "麦克", "Mac", "active", Some(1), false)],
    );
    let auto_out = apply_with_interception("升级麦克风系统", &auto);
    assert_eq!(auto_out.text, "升级麦克风系统");
    assert!(auto_out.applied.is_empty());
    assert_eq!(auto_out.interceptions.len(), 1);
    assert!(auto_out.warnings.is_empty());

    let manual_out = apply_with_interception("升级麦克风系统", &manual);
    assert_eq!(manual_out.text, "升级Mac风系统");
    assert_eq!(manual_out.applied.len(), 1);
    assert!(manual_out.interceptions.is_empty());
    assert_eq!(manual_out.warnings.len(), 1);
}
