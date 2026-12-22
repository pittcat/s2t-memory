#[path = "../src/nlp/mod.rs"]
mod nlp;

use memory_core::find_protected_spans;
use memory_storage::SnapshotRule;

use nlp::config::SuggestionConfig;
use nlp::confusion::ConfusionModel;
use nlp::context::ContextSupport;
use nlp::personal::{FormKind, PersonalLexicon};
use nlp::ranking::{select_suggestions, suggest, Candidate, Suggestion};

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

fn suggest_rules(rules: Vec<SnapshotRule>, text: &str) -> Vec<Suggestion> {
    let lexicon = PersonalLexicon::from_rules("guards".to_string(), rules);
    let confusion = ConfusionModel::from_lexicon(&lexicon);
    suggest(text, &lexicon, &confusion, &SuggestionConfig::default()).suggestions
}

fn candidate(start: usize, end: usize, target: &str, score: f64) -> Candidate {
    Candidate {
        start,
        end,
        surface: "surface".to_string(),
        target: target.to_string(),
        matched_form: "form".to_string(),
        matched_kind: FormKind::Alias,
        source_alias: Some("form".to_string()),
        unit_distance: 1,
        weighted_cost: 1.0,
        substitutions: Vec::new(),
        confusion_pairs: Vec::new(),
        support: ContextSupport::Technical,
        reasons: vec!["test".to_string()],
        score,
        origin: nlp::personal::OriginKind::Personal,
        related_rules: Vec::new(),
    }
}

fn byte_range_of(text: &str, needle: &str) -> (usize, usize) {
    let start = text.find(needle).expect("needle present");
    (start, start + needle.len())
}

#[test]
fn same_span_and_target_dedupes_and_equal_targets_abstain() {
    let cfg = SuggestionConfig::default();
    let duplicates = vec![
        candidate(6, 12, "Neovim", 0.9),
        candidate(6, 12, "Neovim", 0.8),
    ];
    let selected = select_suggestions(&duplicates, &cfg);
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].target, "Neovim");
    assert_eq!(selected[0].score, 0.9);

    let tie = vec![
        candidate(6, 12, "Neovim", 0.9),
        candidate(6, 12, "Vim", 0.9),
    ];
    assert!(
        select_suggestions(&tie, &cfg).is_empty(),
        "equal-score different targets must abstain"
    );

    let clear_winner = vec![
        candidate(6, 12, "Neovim", 0.95),
        candidate(6, 12, "Vim", 0.9),
    ];
    let selected = select_suggestions(&clear_winner, &cfg);
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].target, "Neovim");
}

#[test]
fn candidates_inside_protected_contexts_are_filtered() {
    let rules = vec![rule("r1", "蓝图", "BlueMap", "active")];
    // Unprotected control: distance-1 near-homophone has technical context.
    let control = "配置蓝途时检查插件";
    assert!(
        !suggest_rules(rules.clone(), control).is_empty(),
        "control candidate must exist before protection"
    );
    let cases = [
        "配置 /tmp/蓝途 时检查插件",
        "打开 https://example.invalid/蓝途 并检查插件",
        "配置 `蓝途` 时检查插件",
        "$ echo 蓝途",
        "运行命令 --name=蓝途 检查插件",
        "配置 password=蓝途 时检查插件",
    ];
    for text in cases {
        let (start, end) = byte_range_of(text, "蓝途");
        let protected = find_protected_spans(text);
        assert!(
            protected
                .iter()
                .any(|span| span.range.start < end && span.range.end > start),
            "fixture must protect the query: {text}"
        );
        let suggestions = suggest_rules(rules.clone(), text);
        assert!(
            !suggestions
                .iter()
                .any(|item| item.start < end && item.end > start),
            "protected query produced a candidate in {text}: {suggestions:?}"
        );
    }
}

#[test]
fn context_inside_protected_zone_does_not_provide_support() {
    let rules = vec![rule("r1", "蓝图", "BlueMap", "active")];
    let plain = "打开 BlueMap 时蓝途";
    assert!(
        !suggest_rules(rules.clone(), plain).is_empty(),
        "same-target reliable word outside protection provides strong context"
    );
    let protected = "打开 /tmp/BlueMap 时蓝途";
    let suggestions = suggest_rules(rules, protected);
    assert!(
        suggestions.is_empty(),
        "protected zone must not supply context support: {suggestions:?}"
    );
}

#[test]
fn paused_rejected_and_disabled_evidence_are_suppressed() {
    let text = "配置蓝途时检查插件";
    let active = rule("r1", "蓝图", "BlueMap", "active");
    let baseline = suggest_rules(vec![active.clone()], text);
    assert_eq!(baseline.len(), 1);
    assert_eq!(baseline[0].source, "蓝途");
    assert_eq!(baseline[0].target, "BlueMap");

    // The matched alias itself is paused: source-level suppression applies.
    let paused_alias = suggest_rules(
        vec![active.clone(), rule("r2", "蓝图", "BlueMap", "paused")],
        text,
    );
    assert!(
        paused_alias.is_empty(),
        "paused matched alias must suppress candidates: {paused_alias:?}"
    );

    // The surfaced variant is paused.
    let paused_surface = suggest_rules(
        vec![active.clone(), rule("r2", "蓝途", "BlueMap", "paused")],
        text,
    );
    assert!(paused_surface.is_empty());

    // Rejected word pair suppresses only the matching target association.
    let rejected_pair = suggest_rules(
        vec![active.clone(), rule("r2", "蓝途", "BlueMap", "rejected")],
        text,
    );
    assert!(rejected_pair.is_empty());
    let rejected_other_target = suggest_rules(
        vec![active.clone(), rule("r2", "蓝途", "OtherTerm", "rejected")],
        text,
    );
    assert_eq!(rejected_other_target.len(), 1);
    assert_eq!(rejected_other_target[0].target, "BlueMap");

    // Disabled association suppresses the pair, and disabled-only rules are
    // not positive evidence at all.
    let disabled_pair = suggest_rules(
        vec![active.clone(), rule("r2", "蓝途", "BlueMap", "disabled")],
        text,
    );
    assert!(disabled_pair.is_empty());
    let disabled_only = suggest_rules(vec![rule("r3", "蓝图", "BlueMap", "disabled")], text);
    assert!(disabled_only.is_empty());
}

#[test]
fn dictionary_forms_are_suggestions_only_and_never_confusion_or_positive_evidence() {
    use nlp::personal::{KnownForm, OriginKind};

    let lexicon = PersonalLexicon::from_rules("guards-dict".to_string(), Vec::new());
    let dict_forms = vec![
        KnownForm {
            form: "牛维姆".to_string(),
            target: "Neovim".to_string(),
            kind: FormKind::Alias,
            source_alias: Some("牛维姆".to_string()),
            origin: OriginKind::Dictionary,
            rule_id: None,
            revision: None,
        },
        KnownForm {
            form: "内维姆".to_string(),
            target: "Neovim".to_string(),
            kind: FormKind::Alias,
            source_alias: Some("内维姆".to_string()),
            origin: OriginKind::Dictionary,
            rule_id: None,
            revision: None,
        },
        KnownForm {
            form: "Neovim".to_string(),
            target: "Neovim".to_string(),
            kind: FormKind::Target,
            source_alias: None,
            origin: OriginKind::Dictionary,
            rule_id: None,
            revision: None,
        },
    ];
    let extended = lexicon.with_experience_data(dict_forms, std::collections::BTreeSet::new());
    assert!(extended
        .all_known_forms()
        .iter()
        .any(|form| form.form == "Neovim"));
    assert!(extended.active_rules.is_empty());
    let confusion = ConfusionModel::from_lexicon(&extended);
    assert_eq!(
        confusion.local_pairs("Neovim"),
        std::collections::BTreeMap::new()
    );
    assert!(suggest(
        "配置牛维姆时检查插件",
        &extended,
        &confusion,
        &SuggestionConfig::default()
    )
    .suggestions
    .iter()
    .any(|item| item.target == "Neovim" && item.origin_kind.as_deref() == Some("dictionary")));
}
