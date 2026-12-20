use std::collections::BTreeMap;

use serde::Deserialize;
use tempfile::TempDir;

use memory_core::policy::CURRENT_POLICY_VERSION;
use memory_core::AppliedRef;
use memory_storage::{
    init, open_store, parse_time, EvaluateReport, LearnRequest, LearnSegment, Store, MODE_AUTO,
    MODE_LEGACY, MODE_SHADOW,
};

#[derive(Debug, Deserialize)]
struct SequenceFile {
    version: u32,
    sequences: Vec<Sequence>,
}

#[derive(Debug, Deserialize)]
struct Sequence {
    name: String,
    policy_mode: String,
    manual_rules: Vec<ManualRule>,
    events: Vec<Event>,
}

#[derive(Debug, Deserialize)]
struct ManualRule {
    source: String,
    target: String,
    state: String,
}

#[derive(Debug, Deserialize)]
struct Event {
    label: String,
    event_id: String,
    utterance_id: String,
    created_at: String,
    received_at: String,
    segments: Vec<Segment>,
    expect_duplicate: bool,
    observations: Vec<ExpectedObservation>,
    rules: Vec<ExpectedRule>,
    #[serde(default)]
    predictions: BTreeMap<String, BTreeMap<String, u32>>,
}

#[derive(Debug, Deserialize)]
struct Segment {
    stage: String,
    before: String,
    after: String,
    #[serde(default)]
    applied: Vec<AppliedRef>,
}

#[derive(Debug, Deserialize)]
struct ExpectedObservation {
    source: String,
    target: String,
    category: String,
    votes: u32,
    occurrences: u32,
    days: u32,
}

#[derive(Debug, Deserialize)]
struct ExpectedRule {
    source: String,
    target: String,
    state: String,
}

fn load_sequences() -> SequenceFile {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/learning/sequences.json"
    );
    let text = std::fs::read_to_string(path).expect("read sequences");
    serde_json::from_str(&text).expect("parse sequences")
}

fn evaluate_totals(report: &EvaluateReport) -> BTreeMap<(String, String), u32> {
    let mut out = BTreeMap::new();
    for strategy in &report.strategies {
        for (key, value) in [
            ("consistent", strategy.consistent),
            ("conflict", strategy.conflict),
            ("unknown", strategy.unknown),
            ("excluded_applied", strategy.excluded_breakdown.applied),
            ("excluded_protected", strategy.excluded_breakdown.protected),
            (
                "excluded_overturned",
                strategy.excluded_breakdown.overturned,
            ),
        ] {
            out.insert((strategy.strategy.clone(), key.to_string()), value as u32);
        }
    }
    out
}

#[test]
fn synthetic_sequences_replay_in_shadow_with_expected_votes_and_predictions() {
    let file = load_sequences();
    assert_eq!(file.version, 1);
    for sequence in &file.sequences {
        let dir = TempDir::new().unwrap();
        init(dir.path(), Some("g-seq")).unwrap();
        let first_time = parse_time(&sequence.events[0].received_at).unwrap();
        let store = open_store(dir.path(), first_time).unwrap();
        if sequence.policy_mode == MODE_SHADOW {
            store.set_policy_mode(MODE_SHADOW, None).unwrap();
        } else {
            panic!("fixture replay does not pre-enable auto: {}", sequence.name);
        }
        for rule in &sequence.manual_rules {
            store
                .add_rule(&rule.source, &rule.target, &rule.state, true)
                .unwrap();
        }
        drop(store);

        for event in &sequence.events {
            let now = parse_time(&event.received_at).unwrap();
            let store: Store = open_store(dir.path(), now).unwrap();
            let before = evaluate_totals(&store.evaluate(now).unwrap());
            let request = LearnRequest {
                event_id: event.event_id.clone(),
                created_at: event.created_at.clone(),
                utterance_id: event.utterance_id.clone(),
                db_generation: store.db_generation().to_string(),
                segments: event
                    .segments
                    .iter()
                    .map(|segment| LearnSegment {
                        stage: segment.stage.clone(),
                        before: segment.before.clone(),
                        after: segment.after.clone(),
                        applied: segment.applied.clone(),
                    })
                    .collect(),
            };
            let outcome = store.learn(&request).unwrap_or_else(|err| {
                panic!("{} {}: learn failed: {err}", sequence.name, event.label)
            });
            assert_eq!(
                outcome.duplicate, event.expect_duplicate,
                "{} {}: duplicate flag",
                sequence.name, event.label
            );
            if event.expect_duplicate {
                drop(store);
                continue;
            }
            let after = evaluate_totals(&store.evaluate(now).unwrap());
            for strategy in ["fixed-1", "fixed-2", "fixed-3", "dynamic-v1"] {
                let expected = event.predictions.get(strategy);
                for outcome_name in [
                    "consistent",
                    "conflict",
                    "unknown",
                    "excluded_applied",
                    "excluded_protected",
                    "excluded_overturned",
                ] {
                    let expected_count = expected
                        .and_then(|map| map.get(outcome_name).copied())
                        .unwrap_or(0);
                    let before_count = before
                        .get(&(strategy.to_string(), outcome_name.to_string()))
                        .copied()
                        .unwrap_or(0);
                    let after_count = after
                        .get(&(strategy.to_string(), outcome_name.to_string()))
                        .copied()
                        .unwrap_or(0);
                    let delta = after_count.saturating_sub(before_count);
                    assert_eq!(
                        delta, expected_count,
                        "{} {}: {} {} delta",
                        sequence.name, event.label, strategy, outcome_name
                    );
                }
            }

            let observations = store.observations(now, true, None, None).unwrap();
            for expected in &event.observations {
                let found = observations
                    .observations
                    .iter()
                    .find(|record| {
                        record.source.as_deref() == Some(expected.source.as_str())
                            && record.target.as_deref() == Some(expected.target.as_str())
                    })
                    .unwrap_or_else(|| {
                        panic!(
                            "{} {}: missing observation {} -> {}: {:?}",
                            sequence.name,
                            event.label,
                            expected.source,
                            expected.target,
                            observations
                        )
                    });
                assert_eq!(found.category, expected.category);
                assert_eq!(
                    found.votes, expected.votes,
                    "{} {}",
                    sequence.name, event.label
                );
                assert_eq!(
                    found.occurrences, expected.occurrences,
                    "{} {}",
                    sequence.name, event.label
                );
                assert_eq!(
                    found.days, expected.days,
                    "{} {}",
                    sequence.name, event.label
                );
            }
            let rules = store.list_rules(None).unwrap();
            for expected in &event.rules {
                let found = rules
                    .iter()
                    .find(|rule| rule.source == expected.source && rule.target == expected.target)
                    .unwrap_or_else(|| {
                        panic!(
                            "{} {}: missing rule {} -> {}",
                            sequence.name, event.label, expected.source, expected.target
                        )
                    });
                assert_eq!(
                    found.state, expected.state,
                    "{} {}",
                    sequence.name, event.label
                );
            }
            drop(store);
        }
    }
}

fn init_shadow(dir: &TempDir, now: time::OffsetDateTime) -> Store {
    init(dir.path(), Some("g-test")).unwrap();
    let store = open_store(dir.path(), now).unwrap();
    store.set_policy_mode(MODE_SHADOW, None).unwrap();
    store
}

fn learn_req(
    store: &Store,
    event: &str,
    utterance: &str,
    received_at: &str,
    segments: Vec<(&str, &str)>,
) -> LearnRequest {
    LearnRequest {
        event_id: event.to_string(),
        created_at: received_at.to_string(),
        utterance_id: utterance.to_string(),
        db_generation: store.db_generation().to_string(),
        segments: segments
            .into_iter()
            .map(|(before, after)| LearnSegment {
                stage: "asr".to_string(),
                before: before.to_string(),
                after: after.to_string(),
                applied: vec![],
            })
            .collect(),
    }
}

fn seed_category_qualification(dir: &TempDir, category: &str) {
    let conn = rusqlite::Connection::open(memory_storage::db_path_in(dir.path())).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO daily_stats(day, strategy, category, outcome, count)
         VALUES ('2026-12-20', ?1, ?2, 'consistent', 20)",
        rusqlite::params![CURRENT_POLICY_VERSION, category],
    )
    .unwrap();
}

#[test]
fn auto_policy_requires_confirmation_version_and_decided_samples() {
    let dir = TempDir::new().unwrap();
    let t1 = parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = init_shadow(&dir, t1);
    assert_eq!(store.policy_state().unwrap().mode, MODE_SHADOW);

    assert_eq!(
        store
            .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
            .unwrap_err()
            .code(),
        "policy_not_evaluated",
        "empty report refuses auto"
    );
    assert_eq!(
        store.set_policy_mode(MODE_AUTO, None).unwrap_err().code(),
        "confirmation_required"
    );
    assert_eq!(
        store
            .set_policy_mode(MODE_AUTO, Some("dynamic-v0"))
            .unwrap_err()
            .code(),
        "policy_version_mismatch"
    );
    assert_eq!(
        store.set_policy_mode("bogus", None).unwrap_err().code(),
        "invalid_policy_mode"
    );

    // Event 1 and 2 establish two same-day votes for a case-separator pair.
    store
        .learn(&learn_req(
            &store,
            "e1",
            "u1",
            "2026-12-20T02:00:00Z",
            vec![("用 neo vim 打开", "用 Neovim 打开")],
        ))
        .unwrap();
    store
        .learn(&learn_req(
            &store,
            "e2",
            "u2",
            "2026-12-20T02:00:30Z",
            vec![("用 neo vim 打开", "用 Neovim 打开")],
        ))
        .unwrap();
    // Event 3 makes a prediction (dynamic has 2 votes / 1 day) but the user
    // leaves the text unchanged, so the only report is pure unknown.
    store
        .learn(&learn_req(
            &store,
            "e3",
            "u3",
            "2026-12-20T02:01:00Z",
            vec![("用 neo vim 打开", "用 neo vim 打开")],
        ))
        .unwrap();
    let report = store.evaluate(t1).unwrap();
    let dynamic = report
        .strategies
        .iter()
        .find(|s| s.strategy == CURRENT_POLICY_VERSION)
        .unwrap();
    assert_eq!(dynamic.unknown, 1);
    assert_eq!(dynamic.decided, 0);
    assert!(!dynamic.has_decided_samples);
    assert_eq!(
        store
            .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
            .unwrap_err()
            .code(),
        "policy_not_evaluated",
        "pure unknown report refuses auto"
    );

    // Event 4 provides a consistent decided sample.
    store
        .learn(&learn_req(
            &store,
            "e4",
            "u4",
            "2026-12-20T02:01:00Z",
            vec![("用 neo vim 打开", "用 Neovim 打开")],
        ))
        .unwrap();
    seed_category_qualification(&dir, "case_separator");
    let change = store
        .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
        .unwrap();
    assert_eq!(change.state.mode, MODE_AUTO);
    assert_eq!(
        change.state.auto_confirmed_version.as_deref(),
        Some(CURRENT_POLICY_VERSION)
    );
    assert!(change.notice.as_deref().unwrap().contains("observe mode"));
    assert_eq!(change.demoted, 0);

    // Switching does not retroactively promote the existing pending rule.
    let rules = store.list_rules(None).unwrap();
    let rule = rules.iter().find(|r| r.source == "neo vim").unwrap();
    assert_eq!(rule.state, "pending");

    // New evidence in auto mode promotes the experiment-generated pending rule.
    store
        .learn(&learn_req(
            &store,
            "e5",
            "u5",
            "2026-12-20T02:01:00Z",
            vec![("用 neo vim 打开", "用 Neovim 打开")],
        ))
        .unwrap();
    let rules = store.list_rules(None).unwrap();
    let rule = rules.iter().find(|r| r.source == "neo vim").unwrap();
    assert_eq!(rule.state, "active");
    let explain = store.explain(t1, "neo vim").unwrap();
    assert!(explain.rules[0].auto);
    assert!(!explain.rules[0].confirmed);
    let applied = memory_core::correct("用 neo vim 打开", &store.active_rules().unwrap());
    assert_eq!(applied.text, "用 Neovim 打开");

    // Turning auto off demotes matching auto-active rules to pending.
    let off = store.set_policy_mode(MODE_SHADOW, None).unwrap();
    assert_eq!(off.demoted, 1);
    let rules = store.list_rules(None).unwrap();
    let rule = rules.iter().find(|r| r.source == "neo vim").unwrap();
    assert_eq!(rule.state, "pending");
    assert!(store.active_rules().unwrap().is_empty());
    assert!(!store.explain(t1, "neo vim").unwrap().rules[0].auto);

    // Re-enable and promote again, then explicitly confirm the auto rule.
    store
        .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
        .unwrap();
    store
        .learn(&learn_req(
            &store,
            "e6",
            "u6",
            "2026-12-20T02:01:00Z",
            vec![("用 neo vim 打开", "用 Neovim 打开")],
        ))
        .unwrap();
    let rules = store.list_rules(None).unwrap();
    let rule = rules.iter().find(|r| r.source == "neo vim").unwrap();
    assert_eq!(rule.state, "active");
    assert!(store.explain(t1, "neo vim").unwrap().rules[0].auto);
    let confirmed = store.approve_rule(&rule.id, false).unwrap();
    assert_eq!(confirmed.state, "active");
    let explain = store.explain(t1, "neo vim").unwrap();
    assert!(!explain.rules[0].auto);
    assert!(explain.rules[0].confirmed);
    let manual_revision = confirmed.revision;
    let switched = store.set_policy_mode(MODE_LEGACY, None).unwrap();
    assert_eq!(
        switched.demoted, 0,
        "manually confirmed rules are preserved"
    );
    let rules = store.list_rules(None).unwrap();
    let rule = rules.iter().find(|r| r.source == "neo vim").unwrap();
    assert_eq!(rule.state, "active");
    assert_eq!(rule.revision, manual_revision);
}

#[test]
fn auto_rule_pauses_on_new_competition_and_conflict_vetoes_promotion() {
    let dir = TempDir::new().unwrap();
    let t1 = parse_time("2026-12-20T02:01:00Z").unwrap();
    {
        let store = init_shadow(&dir, t1);
        store.add_rule("Kmax", "Cmux", "active", true).unwrap();
    }
    // Build decided dynamic samples with three prior votes across days.
    for (i, day) in ["2026-12-20", "2026-12-21", "2026-12-22", "2026-12-23"]
        .iter()
        .enumerate()
    {
        let now = parse_time(&format!("{day}T02:01:00Z")).unwrap();
        let store = open_store(dir.path(), now).unwrap();
        store
            .learn(&learn_req(
                &store,
                &format!("e{i}"),
                &format!("u{i}"),
                &format!("{day}T02:00:00Z"),
                vec![("用Cmax打开", "用Cmux打开")],
            ))
            .unwrap();
    }
    // Event 4's dynamic prediction was consistent, so auto can be enabled once
    // the category has enough per-recording decided samples.
    seed_category_qualification(&dir, "latin_near");
    let t4 = parse_time("2026-12-24T02:01:00Z").unwrap();
    let store = open_store(dir.path(), t4).unwrap();
    store
        .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
        .unwrap();
    // Event 5 promotes the existing experiment pending rule.
    store
        .learn(&learn_req(
            &store,
            "e4",
            "u4",
            "2026-12-24T02:00:00Z",
            vec![("用Cmax打开", "用Cmux打开")],
        ))
        .unwrap();
    let rule = store
        .list_rules(None)
        .unwrap()
        .into_iter()
        .find(|r| r.source == "Cmax")
        .unwrap();
    assert_eq!(rule.state, "active");
    assert!(store.explain(t1, "Cmax").unwrap().rules[0].auto);

    // A conflicting explicit replacement pauses the auto rule and clears its
    // observations; it must not promote a competing target.
    drop(store);
    let t5 = parse_time("2026-12-25T02:01:00Z").unwrap();
    let store = open_store(dir.path(), t5).unwrap();
    let outcome = store
        .learn(&learn_req(
            &store,
            "e5",
            "u5",
            "2026-12-25T02:00:00Z",
            vec![("用Cmax打开", "用CMake打开")],
        ))
        .unwrap();
    assert!(!outcome.stale_event);
    let rules = store.list_rules(None).unwrap();
    let rule = rules.iter().find(|r| r.source == "Cmax").unwrap();
    assert_eq!(rule.state, "paused");
    assert_eq!(rule.revision, 3);
    let explain = store.explain(t5, "Cmax").unwrap();
    assert_eq!(explain.status, "paused");
    assert!(explain.pairs.is_empty(), "pause clears observations");
    assert!(store
        .active_rules()
        .unwrap()
        .iter()
        .all(|r| r.source != "Cmax"));
}

#[test]
fn ordinary_near_word_is_blocked_from_auto_and_diagnostics_explain_each_state() {
    let dir = TempDir::new().unwrap();
    let t1 = parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = init_shadow(&dir, t1);

    // One vote for a near-word with a non-technical, unconfirmed target.
    store
        .learn(&learn_req(
            &store,
            "t1",
            "tu1",
            "2026-12-20T02:00:00Z",
            vec![("用Tmax测试", "用Tmux测试")],
        ))
        .unwrap();
    let hidden = store.observations(t1, false, None, None).unwrap();
    assert_eq!(hidden.observations.len(), 1);
    assert!(hidden.observations[0].source.is_none());
    assert!(hidden.observations[0].target.is_none());
    let hidden_json = serde_json::to_string(&hidden).unwrap();
    assert!(!hidden_json.contains("Tmax"));
    let shown = store
        .observations(t1, true, Some("latin_near"), None)
        .unwrap();
    assert_eq!(shown.observations[0].source.as_deref(), Some("Tmax"));
    assert_eq!(shown.observations[0].target.as_deref(), Some("Tmux"));
    assert_eq!(shown.observations[0].state, "insufficient");
    assert_eq!(shown.observations[0].votes, 1);
    assert_eq!(shown.observations[0].days, 1);

    let explain = store.explain(t1, "Tmax").unwrap();
    assert_eq!(explain.status, "insufficient");
    assert_eq!(explain.pairs.len(), 1);
    let pair = &explain.pairs[0];
    assert_eq!(pair.review_votes_needed, 1);
    assert_eq!(pair.auto_votes_gap, Some(2));
    assert_eq!(pair.auto_days_gap, Some(1));
    assert!(pair
        .veto_reasons
        .contains(&"target_not_technical".to_string()));
    assert!(pair
        .veto_reasons
        .contains(&"target_not_confirmed".to_string()));

    let missing = store.explain(t1, "NoSuchWord").unwrap();
    assert_eq!(missing.status, "no_record");
    assert!(missing.pairs.is_empty());
    assert_eq!(missing.reasons, vec!["no_observation_record"]);

    let stats = store.stats(t1).unwrap();
    assert_eq!(stats.observations.votes, 1);
    assert_eq!(stats.observations.occurrences, 1);
    assert_eq!(stats.observations.pairs, 1);
    assert_eq!(stats.recordings, 1);
    let report = store.evaluate(t1).unwrap();
    let fixed1 = report
        .strategies
        .iter()
        .find(|s| s.strategy == "fixed-1")
        .unwrap();
    assert_eq!(fixed1.conflict_ratio, None);
    assert_eq!(fixed1.coverage, 0);
}

#[test]
fn auto_blocks_unconfirmed_near_word_target_and_policy_version_upgrade_leaves_auto() {
    let dir = TempDir::new().unwrap();
    init(dir.path(), Some("g-test")).unwrap();
    {
        let store = open_store(dir.path(), parse_time("2026-12-20T02:01:00Z").unwrap()).unwrap();
        store.set_policy_mode(MODE_SHADOW, None).unwrap();
        store.add_rule("Kmax", "Cmux", "active", true).unwrap();
    }
    for (i, day) in ["2026-12-20", "2026-12-21", "2026-12-22"]
        .iter()
        .enumerate()
    {
        let now = parse_time(&format!("{day}T02:01:00Z")).unwrap();
        let store = open_store(dir.path(), now).unwrap();
        store
            .learn(&learn_req(
                &store,
                &format!("mix-{i}"),
                &format!("mix-u{i}"),
                &format!("{day}T02:00:00Z"),
                vec![("用Tmax测试，用 neo vim 打开", "用Tmux测试，用 Neovim 打开")],
            ))
            .unwrap();
    }
    // Day 4: enable auto, then promote the case-separator rule while the
    // unconfirmed near-word target is blocked.
    seed_category_qualification(&dir, "case_separator");
    let t4 = parse_time("2026-12-23T02:01:00Z").unwrap();
    let store = open_store(dir.path(), t4).unwrap();
    store
        .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
        .unwrap();
    store
        .learn(&learn_req(
            &store,
            "day4",
            "day4-u",
            "2026-12-23T02:00:00Z",
            vec![("用Tmax测试，用 neo vim 打开", "用Tmux测试，用 Neovim 打开")],
        ))
        .unwrap();
    let rules = store.list_rules(None).unwrap();
    let near = rules.iter().find(|r| r.source == "Tmax").unwrap();
    assert_eq!(near.state, "pending", "near-word target is not eligible");
    let case = rules.iter().find(|r| r.source == "neo vim").unwrap();
    assert_eq!(case.state, "active");
    assert!(store.explain(t4, "neo vim").unwrap().rules[0].auto);
    let stats = store.stats(t4).unwrap();
    assert!(
        stats
            .skipped
            .get("auto_blocked_target")
            .copied()
            .unwrap_or(0)
            >= 1
    );

    // Simulate a policy version change by editing the stored state and auto
    // attribution, then reopening the store.
    {
        let conn = rusqlite::Connection::open(dir.path().join("memory.sqlite3")).unwrap();
        conn.execute_batch(
            "UPDATE policy_state
             SET policy_version = 'dynamic-v0', mode = 'auto', auto_confirmed_version = 'dynamic-v0'
             WHERE id = 1;
             UPDATE rule_meta SET auto_policy_version = 'dynamic-v0' WHERE auto_policy_version IS NOT NULL;",
        )
        .unwrap();
    }
    let t5 = parse_time("2026-12-24T02:01:00Z").unwrap();
    let store = open_store(dir.path(), t5).unwrap();
    let state = store.policy_state().unwrap();
    assert_eq!(state.mode, MODE_SHADOW);
    assert_eq!(state.version, CURRENT_POLICY_VERSION);
    assert_eq!(state.auto_confirmed_version, None);
    let rules = store.list_rules(None).unwrap();
    let case = rules.iter().find(|r| r.source == "neo vim").unwrap();
    assert_eq!(case.state, "pending");
    assert_eq!(case.revision, 3);
    let explain = store.explain(t5, "neo vim").unwrap();
    assert!(!explain.rules[0].auto);
    let manual = rules.iter().find(|r| r.source == "Kmax").unwrap();
    assert_eq!(
        manual.state, "active",
        "manual rules survive version upgrade"
    );
}

fn seed_cmax_vote(store: &Store) {
    store.set_policy_mode(MODE_SHADOW, None).unwrap();
    store.add_rule("Kmax", "Cmux", "active", true).unwrap();
    store
        .learn(&learn_req(
            store,
            "seed-e",
            "seed-u",
            "2026-12-20T02:00:00Z",
            vec![("用Cmax打开", "用Cmux打开")],
        ))
        .unwrap();
}

fn fixed1_latin_totals(store: &Store, now: time::OffsetDateTime) -> (u64, u64, u64, u64) {
    let report = store.evaluate(now).unwrap();
    let fixed1 = report
        .strategies
        .iter()
        .find(|s| s.strategy == "fixed-1")
        .unwrap();
    let cat = fixed1
        .categories
        .iter()
        .find(|c| c.category == "latin_near");
    match cat {
        Some(c) => (c.consistent, c.conflict, c.unknown, c.excluded),
        None => (0, 0, 0, 0),
    }
}

#[test]
fn shadow_outcomes_separate_applied_protected_overturned_and_unknown() {
    // Unchanged text is unknown.
    {
        let dir = TempDir::new().unwrap();
        let t = parse_time("2026-12-20T02:01:00Z").unwrap();
        let store = init_shadow(&dir, t);
        seed_cmax_vote(&store);
        let before = fixed1_latin_totals(&store, t);
        store
            .learn(&learn_req(
                &store,
                "sc-e",
                "sc-u",
                "2026-12-20T02:00:00Z",
                vec![("用Cmax打开", "用Cmax打开")],
            ))
            .unwrap();
        let after = fixed1_latin_totals(&store, t);
        assert_eq!(after.2 - before.2, 1, "unchanged prediction is unknown");
    }

    // Coordinates covered by a valid applied reference are excluded.
    {
        let dir = TempDir::new().unwrap();
        let t = parse_time("2026-12-20T02:01:00Z").unwrap();
        let store = init_shadow(&dir, t);
        seed_cmax_vote(&store);
        let before = fixed1_latin_totals(&store, t);
        let req = LearnRequest {
            event_id: "ap-e".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "ap-u".into(),
            db_generation: store.db_generation().to_string(),
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Cmax打开".into(),
                after: "用Cmax打开".into(),
                applied: vec![AppliedRef {
                    occurrence_id: "occ-ap".into(),
                    rule_id: "r-gone".into(),
                    revision: 1,
                    from: "Kmax".into(),
                    to: "Cmax".into(),
                    source_bytes: memory_core::ByteRange::new(3, 7),
                    display_bytes: memory_core::ByteRange::new(3, 7),
                }],
            }],
        };
        store.learn(&req).unwrap();
        let after = fixed1_latin_totals(&store, t);
        assert_eq!(after.3 - before.3, 1, "applied coverage is excluded");
    }

    // Protected edits are excluded rather than counted as conflicts.
    {
        let dir = TempDir::new().unwrap();
        let t = parse_time("2026-12-20T02:01:00Z").unwrap();
        let store = init_shadow(&dir, t);
        seed_cmax_vote(&store);
        let before = fixed1_latin_totals(&store, t);
        store
            .learn(&learn_req(
                &store,
                "pr-e",
                "pr-u",
                "2026-12-20T02:00:00Z",
                vec![("用Cmax打开", "用不要关闭")],
            ))
            .unwrap();
        let after = fixed1_latin_totals(&store, t);
        assert_eq!(after.3 - before.3, 1, "protected edit is excluded");
    }

    // A later polish stage overturning the ASR edit excludes the prediction.
    {
        let dir = TempDir::new().unwrap();
        let t = parse_time("2026-12-20T02:01:00Z").unwrap();
        let store = init_shadow(&dir, t);
        seed_cmax_vote(&store);
        let before = fixed1_latin_totals(&store, t);
        let req = LearnRequest {
            event_id: "ov-e".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "ov-u".into(),
            db_generation: store.db_generation().to_string(),
            segments: vec![
                LearnSegment {
                    stage: "asr".into(),
                    before: "用Cmax打开".into(),
                    after: "用Cmux打开".into(),
                    applied: vec![],
                },
                LearnSegment {
                    stage: "polish_1".into(),
                    before: "用Cmux打开".into(),
                    after: "用Cmax打开".into(),
                    applied: vec![],
                },
            ],
        };
        store.learn(&req).unwrap();
        let after = fixed1_latin_totals(&store, t);
        assert_eq!(after.3 - before.3, 1, "overturned edit is excluded");
    }

    // A partial/overlapping edit that cannot be uniquely aligned is unknown.
    {
        let dir = TempDir::new().unwrap();
        let t = parse_time("2026-12-20T02:01:00Z").unwrap();
        let store = init_shadow(&dir, t);
        seed_cmax_vote(&store);
        let before = fixed1_latin_totals(&store, t);
        store
            .learn(&learn_req(
                &store,
                "ovl-e",
                "ovl-u",
                "2026-12-20T02:00:00Z",
                vec![("用Cmax打开", "用 Cmax打开")],
            ))
            .unwrap();
        let after = fixed1_latin_totals(&store, t);
        assert_eq!(after.2 - before.2, 1, "unalignable edit is unknown");
    }
}

#[test]
fn auto_promotion_does_not_override_manual_or_suppressed_decisions() {
    let dir = TempDir::new().unwrap();
    let t = parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = init_shadow(&dir, t);
    for (i, (before, after)) in [
        ("用 neo vim 打开", "用 Neovim 打开"),
        ("用 neo vim 打开", "用 Neovim 打开"),
        ("用Tmax测试", "用Tmux测试"),
        ("用Tmax测试", "用Tmux测试"),
        ("用 neo vim 打开", "用 Neovim 打开"),
    ]
    .iter()
    .enumerate()
    {
        store
            .learn(&learn_req(
                &store,
                &format!("u-e{i}"),
                &format!("u-u{i}"),
                "2026-12-20T02:00:00Z",
                vec![(*before, *after)],
            ))
            .unwrap();
    }
    let rules = store.list_rules(None).unwrap();
    let near = rules.iter().find(|r| r.source == "Tmax").unwrap();
    store.reject_rule(&near.id).unwrap();
    seed_category_qualification(&dir, "case_separator");
    store
        .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
        .unwrap();
    let case = store
        .list_rules(None)
        .unwrap()
        .into_iter()
        .find(|r| r.source == "neo vim")
        .unwrap();
    assert_eq!(case.state, "pending");
    let manual = store.approve_rule(&case.id, false).unwrap();
    assert_eq!(manual.state, "active");
    let manual_revision = manual.revision;

    // New positive evidence leaves the manually approved rule untouched and
    // keeps the rejected pair suppressed.
    let outcome = store
        .learn(&learn_req(
            &store,
            "u-e5",
            "u-u5",
            "2026-12-20T02:00:00Z",
            vec![("用Tmax测试，用 neo vim 打开", "用Tmux测试，用 Neovim 打开")],
        ))
        .unwrap();
    assert!(
        outcome
            .skipped
            .get("rejected_suppressed")
            .copied()
            .unwrap_or(0)
            >= 1
    );
    let rules = store.list_rules(None).unwrap();
    let case = rules.iter().find(|r| r.source == "neo vim").unwrap();
    assert_eq!(case.state, "active");
    assert_eq!(case.revision, manual_revision);
    let explain = store.explain(t, "neo vim").unwrap();
    assert!(explain.rules[0].confirmed);
    assert!(!explain.rules[0].auto);
    let near = rules.iter().find(|r| r.source == "Tmax").unwrap();
    assert_eq!(near.state, "rejected");
    assert_eq!(
        rules.iter().filter(|r| r.source == "Tmax").count(),
        1,
        "rejected pair must not be recreated"
    );
}

#[test]
fn same_batch_competing_targets_veto_auto_promotion() {
    let dir = TempDir::new().unwrap();
    let t = parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = init_shadow(&dir, t);
    for i in 0..3 {
        store
            .learn(&learn_req(
                &store,
                &format!("c-e{i}"),
                &format!("c-u{i}"),
                "2026-12-20T02:00:00Z",
                vec![("用 neo vim 打开", "用 Neovim 打开")],
            ))
            .unwrap();
    }
    seed_category_qualification(&dir, "case_separator");
    store
        .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
        .unwrap();
    // Event 4 gives the existing pending rule new positive evidence while the
    // same batch also supplies a competing target in the same source.
    store
        .learn(&learn_req(
            &store,
            "c-e3",
            "c-u3",
            "2026-12-20T02:00:00Z",
            vec![(
                "用 neo vim 打开，用 neo vim 关闭",
                "用 Neovim 打开，用 NeoVim 关闭",
            )],
        ))
        .unwrap();
    let rules = store.list_rules(None).unwrap();
    let neovim = rules
        .iter()
        .find(|r| r.source == "neo vim" && r.target == "Neovim")
        .unwrap();
    assert_eq!(
        neovim.state, "pending",
        "same-batch competition vetoes promotion"
    );
    let alt = rules
        .iter()
        .find(|r| r.source == "neo vim" && r.target == "NeoVim")
        .unwrap();
    assert_eq!(alt.state, "pending");
    assert!(store.active_rules().unwrap().is_empty());
}

#[test]
fn auto_never_promotes_manual_or_historical_pending_rules() {
    let dir = TempDir::new().unwrap();
    let t = parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = init_shadow(&dir, t);
    // Create a decided dynamic sample with a case-separator pair.
    for i in 0..3 {
        store
            .learn(&learn_req(
                &store,
                &format!("m-e{i}"),
                &format!("m-u{i}"),
                "2026-12-20T02:00:00Z",
                vec![("用 neo vim 打开", "用 Neovim 打开")],
            ))
            .unwrap();
    }
    store.add_rule("Kmax", "Cmux", "active", true).unwrap();
    let manual = store.add_rule("Cmax", "Cmux", "pending", true).unwrap();
    assert_eq!(manual.origin, "manual");
    seed_category_qualification(&dir, "case_separator");
    store
        .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
        .unwrap();
    for i in 0..3 {
        store
            .learn(&learn_req(
                &store,
                &format!("cm-e{i}"),
                &format!("cm-u{i}"),
                "2026-12-20T02:00:00Z",
                vec![("用Cmax打开", "用Cmux打开")],
            ))
            .unwrap();
    }
    let rules = store.list_rules(None).unwrap();
    let manual = rules.iter().find(|r| r.id == manual.id).unwrap();
    assert_eq!(manual.state, "pending");
    assert_eq!(manual.revision, 1);
    assert!(rules
        .iter()
        .filter(|r| r.source == "Cmax" && r.target == "Cmux")
        .all(|r| r.state != "active"));
}

fn seed_daily_outcome(
    dir: &TempDir,
    strategy: &str,
    category: &str,
    outcome: &str,
    count: i64,
    day: &str,
) {
    let conn = rusqlite::Connection::open(memory_storage::db_path_in(dir.path())).unwrap();
    conn.execute(
        "INSERT INTO daily_stats(day, strategy, category, outcome, count)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(day, strategy, category, outcome)
         DO UPDATE SET count = excluded.count",
        rusqlite::params![day, strategy, category, outcome, count],
    )
    .unwrap();
}

#[test]
fn ae5_one_conflict_does_not_qualify_and_explain_shows_samples_and_blockers() {
    let dir = TempDir::new().unwrap();
    let t = parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = init_shadow(&dir, t);
    // Establish a latin_near observation pair for explain.
    store
        .learn(&learn_req(
            &store,
            "ae5-e1",
            "ae5-u1",
            "2026-12-20T02:00:00Z",
            vec![("用Tmax测试", "用Tmux测试")],
        ))
        .unwrap();
    seed_daily_outcome(
        &dir,
        CURRENT_POLICY_VERSION,
        "latin_near",
        "conflict",
        1,
        "2026-12-01",
    );
    let explain = store.explain(t, "Tmax").unwrap();
    let pair = explain.pairs.first().expect("pair");
    assert_eq!(pair.qualification_decided, 1);
    assert_eq!(pair.qualification_conflict, 1);
    assert!(!pair.category_qualified);
    assert!(pair
        .qualification_blockers
        .contains(&"insufficient_decided_samples".to_string()));
    assert!(pair
        .qualification_blockers
        .contains(&"consistent_lower_bound_below_threshold".to_string()));
    for blocker in &pair.qualification_blockers {
        assert!(
            pair.veto_reasons.contains(blocker),
            "{:?}",
            pair.veto_reasons
        );
    }
    let qualifications = explain.qualifications;
    let latin = qualifications
        .iter()
        .find(|q| q.category == "latin_near")
        .unwrap();
    assert_eq!(latin.conflict, 1);
    assert!(!latin.qualified);
    assert_eq!(
        store
            .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
            .unwrap_err()
            .code(),
        "policy_not_evaluated"
    );
    let stats = store.stats(t).unwrap();
    let latin = stats
        .qualifications
        .iter()
        .find(|q| q.category == "latin_near")
        .unwrap();
    assert_eq!(latin.decision_samples_for_test(), 1);
    assert!(!latin.qualified);
}

trait DecisionSamplesTest {
    fn decision_samples_for_test(&self) -> u64;
}
impl DecisionSamplesTest for memory_storage::experiment::CategoryQualification {
    fn decision_samples_for_test(&self) -> u64 {
        self.decided
    }
}

#[test]
fn per_recording_category_prediction_is_one_with_conflict_priority() {
    let dir = TempDir::new().unwrap();
    let t = parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = init_shadow(&dir, t);
    seed_cmax_vote(&store);
    // One recording edits two occurrences consistently: fixed-1 contributes
    // one category judgment, not two.
    store
        .learn(&learn_req(
            &store,
            "dedup-e1",
            "dedup-u1",
            "2026-12-20T02:00:00Z",
            vec![("用Cmax和Cmax打开", "用Cmux和Cmux打开")],
        ))
        .unwrap();
    let report = store.evaluate(t).unwrap();
    let fixed1 = report
        .strategies
        .iter()
        .find(|s| s.strategy == "fixed-1")
        .unwrap();
    let latin = fixed1
        .categories
        .iter()
        .find(|c| c.category == "latin_near")
        .unwrap();
    assert_eq!(latin.consistent, 1);
    assert_eq!(latin.conflict, 0);
    // A recording with one consistent and one conflicting prediction is
    // counted once as conflict (conflict priority) and never as consistent.
    store
        .learn(&learn_req(
            &store,
            "dedup-e2",
            "dedup-u2",
            "2026-12-20T02:00:30Z",
            vec![("用Cmax和Cmax打开", "用Cmux和CMake打开")],
        ))
        .unwrap();
    let report = store.evaluate(t).unwrap();
    let fixed1 = report
        .strategies
        .iter()
        .find(|s| s.strategy == "fixed-1")
        .unwrap();
    let latin = fixed1
        .categories
        .iter()
        .find(|c| c.category == "latin_near")
        .unwrap();
    assert_eq!(latin.consistent, 1);
    assert_eq!(latin.conflict, 1);
    assert_eq!(latin.decided, 2);
}

#[test]
fn qualification_uses_event_before_history_and_cross_category_does_not_open_auto() {
    let dir = TempDir::new().unwrap();
    init(dir.path(), Some("g-test")).unwrap();
    {
        let t0 = parse_time("2026-12-20T02:01:00Z").unwrap();
        let store = open_store(dir.path(), t0).unwrap();
        store.set_policy_mode(MODE_SHADOW, None).unwrap();
        // Confirm both near-word targets via independent manual active rules.
        store.add_rule("Kmax", "Cmux", "active", false).unwrap();
        store.add_rule("Old", "Tmux", "active", false).unwrap();
    }
    let events = [
        ("2026-12-20", "e1"),
        ("2026-12-21", "e2"),
        ("2026-12-21", "e3"),
    ];
    for (day, event) in events {
        let store =
            open_store(dir.path(), parse_time(&format!("{day}T02:01:00Z")).unwrap()).unwrap();
        store
            .learn(&learn_req(
                &store,
                event,
                &format!("{event}-u"),
                &format!("{day}T02:00:00Z"),
                vec![("用Cmax和Tmax打开", "用Cmux和Tmux打开")],
            ))
            .unwrap();
    }
    // category A (case_separator) is qualified; category B (latin_near) has
    // only 19 consistent samples before the next event.
    seed_daily_outcome(
        &dir,
        CURRENT_POLICY_VERSION,
        "case_separator",
        "consistent",
        20,
        "2026-12-01",
    );
    seed_daily_outcome(
        &dir,
        CURRENT_POLICY_VERSION,
        "latin_near",
        "consistent",
        19,
        "2026-12-01",
    );
    let t4 = parse_time("2026-12-22T02:01:00Z").unwrap();
    let store = open_store(dir.path(), t4).unwrap();
    store
        .set_policy_mode(MODE_AUTO, Some(CURRENT_POLICY_VERSION))
        .unwrap();
    // Event 4 predicts both near-word pairs consistently (one per-recording
    // category judgment) but event-before qualification still has 19, so
    // neither pending rule may promote in this event.
    store
        .learn(&learn_req(
            &store,
            "e4",
            "e4-u",
            "2026-12-22T02:00:00Z",
            vec![("用Cmax和Tmax打开", "用Cmux和Tmux打开")],
        ))
        .unwrap();
    let rules = store.list_rules(None).unwrap();
    assert_eq!(
        rules
            .iter()
            .find(|r| r.source == "Cmax" && r.target == "Cmux")
            .unwrap()
            .state,
        "pending"
    );
    assert_eq!(
        rules
            .iter()
            .find(|r| r.source == "Tmax" && r.target == "Tmux")
            .unwrap()
            .state,
        "pending"
    );
    let report = store.evaluate(t4).unwrap();
    let dynamic = report
        .strategies
        .iter()
        .find(|s| s.strategy == CURRENT_POLICY_VERSION)
        .unwrap();
    let latin = dynamic
        .categories
        .iter()
        .find(|c| c.category == "latin_near")
        .unwrap();
    assert_eq!(latin.consistent, 20, "19 seeded + one recording judgment");
    assert_eq!(latin.conflict, 0);

    // Event 5 adds new evidence and now the previous event's judgment is part
    // of history: category B qualifies and only the edited pending rule promotes.
    store
        .learn(&learn_req(
            &store,
            "e5",
            "e5-u",
            "2026-12-22T02:00:30Z",
            vec![("用Cmax打开", "用Cmux打开")],
        ))
        .unwrap();
    let rules = store.list_rules(None).unwrap();
    let cmax = rules
        .iter()
        .find(|r| r.source == "Cmax" && r.target == "Cmux")
        .unwrap();
    assert_eq!(cmax.state, "active");
    assert_eq!(
        rules
            .iter()
            .find(|r| r.source == "Tmax" && r.target == "Tmux")
            .unwrap()
            .state,
        "pending"
    );
    assert!(store.explain(t4, "Cmax").unwrap().rules[0].auto);

    // Qualification expiry stops only new promotions: existing auto and manual
    // active rules remain active.
    {
        let conn = rusqlite::Connection::open(memory_storage::db_path_in(dir.path())).unwrap();
        conn.execute(
            "DELETE FROM daily_stats
             WHERE strategy = ?1 AND category = 'latin_near'",
            [CURRENT_POLICY_VERSION],
        )
        .unwrap();
    }
    store
        .learn(&learn_req(
            &store,
            "e6",
            "e6-u",
            "2026-12-22T02:01:00Z",
            vec![("用Tmax测试", "用Tmux测试")],
        ))
        .unwrap();
    let rules = store.list_rules(None).unwrap();
    assert_eq!(
        rules
            .iter()
            .find(|r| r.source == "Tmax" && r.target == "Tmux")
            .unwrap()
            .state,
        "pending",
        "expired qualification blocks new promotion"
    );
    assert_eq!(
        rules
            .iter()
            .find(|r| r.source == "Cmax" && r.target == "Cmux")
            .unwrap()
            .state,
        "active",
        "existing auto rule stays active after qualification expiry"
    );
    assert_eq!(
        rules
            .iter()
            .find(|r| r.source == "Kmax" && r.target == "Cmux")
            .unwrap()
            .state,
        "active",
        "manual rule remains active"
    );
    let stats = store.stats(t4).unwrap();
    assert!(
        stats
            .skipped
            .get("category_not_qualified")
            .copied()
            .unwrap_or(0)
            >= 1
    );
}

#[test]
fn old_feature_version_votes_are_isolated_and_old_policy_history_stays_separate() {
    let dir = TempDir::new().unwrap();
    let t = parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = init_shadow(&dir, t);
    {
        let conn = rusqlite::Connection::open(memory_storage::db_path_in(dir.path())).unwrap();
        conn.execute(
            "INSERT INTO commits(event_id, utterance_id, committed_at)
             VALUES ('old-event', 'old-utterance', '2026-12-20T02:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO observations(
               scope, source, target, utterance_id, category, occurrences,
               feature_version, received_at, received_date, extra_hits
             ) VALUES ('personal', 'OldSource', 'OldTarget', 'old-utterance', 'term_like', 1,
                       1, '2026-12-20T02:00:00Z', '2026-12-20', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO daily_stats(day, strategy, category, outcome, count)
             VALUES ('2026-12-01', 'dynamic-v1', 'term_like', 'consistent', 5)",
            [],
        )
        .unwrap();
    }
    let stats = store.stats(t).unwrap();
    assert_eq!(
        stats.observations.votes, 0,
        "old feature votes are isolated"
    );
    assert!(store
        .observations(t, true, None, None)
        .unwrap()
        .observations
        .is_empty());
    let explain = store.explain(t, "OldSource").unwrap();
    assert_eq!(explain.status, "no_record");
    assert!(explain.pairs.is_empty());

    let report = store.evaluate(t).unwrap();
    let old = report
        .strategies
        .iter()
        .find(|s| s.strategy == "dynamic-v1")
        .unwrap();
    assert_eq!(
        old.consistent, 5,
        "old strategy history stays listed separately"
    );
    let current = report
        .strategies
        .iter()
        .find(|s| s.strategy == CURRENT_POLICY_VERSION)
        .unwrap();
    assert_eq!(current.consistent, 0);
}
