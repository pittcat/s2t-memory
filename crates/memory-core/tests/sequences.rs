use memory_core::features::{extract_candidates, Category};
use memory_core::model::{DecisionKind, RawChange};
use memory_core::{analyze, analyze_detailed};
use serde::Deserialize;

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
    predictions: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct Segment {
    stage: String,
    before: String,
    after: String,
    #[serde(default)]
    applied: Vec<serde_json::Value>,
    #[serde(default)]
    expected_candidates: Vec<ExpectedCandidate>,
}

#[derive(Debug, Deserialize)]
struct ExpectedCandidate {
    from: String,
    to: String,
    reason: String,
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

#[test]
fn synthetic_sequences_are_valid_and_match_v1_classification() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/learning/sequences.json"
    );
    let text = std::fs::read_to_string(path).expect("read sequences");
    let file: SequenceFile = serde_json::from_str(&text).expect("parse sequences");
    assert_eq!(file.version, 1);
    assert!(file.sequences.len() >= 4);
    let names: Vec<&str> = file.sequences.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"ae1_one_vote_two_occurrences"));
    assert!(names.contains(&"ae2_conflict_vetoes_promotion"));

    for sequence in &file.sequences {
        assert!(!sequence.events.is_empty(), "{}", sequence.name);
        assert!(
            matches!(sequence.policy_mode.as_str(), "shadow" | "auto"),
            "{}",
            sequence.name
        );
        for rule in &sequence.manual_rules {
            assert!(!rule.source.is_empty());
            assert!(!rule.target.is_empty());
            assert!(!rule.state.is_empty());
        }
        for event in &sequence.events {
            assert!(!event.label.is_empty());
            assert!(!event.event_id.is_empty());
            assert!(!event.utterance_id.is_empty());
            assert!(event.created_at.contains('T'));
            assert!(event.received_at.contains('T'));
            assert!(
                event.expect_duplicate
                    || event.event_id.starts_with("ae")
                    || event.event_id.starts_with("homo")
                    || event.event_id.starts_with("pp")
            );
            for obs in &event.observations {
                assert!(Category::parse(&obs.category).is_some());
                assert!(!obs.source.is_empty() && !obs.target.is_empty());
                assert!(obs.votes >= 1 && obs.days >= 1 && obs.occurrences >= obs.votes);
            }
            for rule in &event.rules {
                assert!(!rule.source.is_empty() && !rule.target.is_empty());
                assert!(matches!(
                    rule.state.as_str(),
                    "pending" | "active" | "paused"
                ));
            }
            for (strategy, outcomes) in &event.predictions {
                assert!(
                    ["fixed-1", "fixed-2", "fixed-3", "dynamic-v1"].contains(&strategy.as_str()),
                    "unknown strategy: {strategy}"
                );
                assert!(outcomes.is_object());
            }
            for segment in &event.segments {
                assert!(
                    segment.applied.is_empty() || segment.applied.iter().all(|v| v.is_object())
                );
                let analysis = analyze(&segment.before, &segment.after, &[])
                    .unwrap_or_else(|err| panic!("{}: {err}", sequence.name));
                let attributed: Vec<usize> = analysis
                    .decisions
                    .iter()
                    .flat_map(|d| d.change_ids.iter().copied())
                    .collect();
                let raw: Vec<RawChange> = analysis.raw_changes.clone();
                assert_eq!(attributed.len(), raw.len());
                let actual: Vec<(String, String, String)> = analysis
                    .decisions
                    .iter()
                    .filter(|d| d.kind == DecisionKind::Candidate)
                    .map(|d| {
                        (
                            d.from.clone().unwrap_or_default(),
                            d.to.clone().unwrap_or_default(),
                            d.reason.clone(),
                        )
                    })
                    .collect();
                let expected: Vec<(String, String, String)> = segment
                    .expected_candidates
                    .iter()
                    .map(|c| (c.from.clone(), c.to.clone(), c.reason.clone()))
                    .collect();
                assert_eq!(
                    actual, expected,
                    "{} {} {}: v1 candidates",
                    sequence.name, event.label, segment.stage
                );
                if segment.stage == "asr" && !segment.before.is_empty() && !segment.after.is_empty()
                {
                    let detailed = analyze_detailed(&segment.before, &segment.after, &[]).unwrap();
                    let extracted =
                        extract_candidates(&segment.before, &segment.after, &detailed).unwrap();
                    // Protected text must never become an observation candidate.
                    if segment.before.contains("/tmp/") || segment.before.contains("token=") {
                        assert!(extracted.candidates.is_empty());
                    }
                    for candidate in extracted.candidates {
                        assert!(candidate.before_range.start <= candidate.before_range.end);
                        assert!(candidate.after_range.end <= segment.after.len());
                        assert_ne!(candidate.from, candidate.to);
                    }
                }
            }
        }
    }

    // Specific AE1/AE2 shapes remain discoverable in the fixture.
    let ae1 = file
        .sequences
        .iter()
        .find(|s| s.name == "ae1_one_vote_two_occurrences")
        .unwrap();
    assert_eq!(ae1.events[0].observations[0].votes, 1);
    assert_eq!(ae1.events[0].observations[0].occurrences, 2);
    assert_eq!(ae1.events[0].observations[0].days, 1);
    assert_eq!(ae1.events[1].observations[0].votes, 2);
    let ae2 = file
        .sequences
        .iter()
        .find(|s| s.name == "ae2_conflict_vetoes_promotion")
        .unwrap();
    let last = ae2.events.last().unwrap();
    assert_eq!(last.predictions["dynamic-v1"]["conflict"], 1);
    assert_eq!(last.rules[0].state, "pending");
}

#[test]
fn skill_sample_draft_matches_u1_sequence_shape() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../.agents/skills/s2t-memory-analyze/references/sample-draft.json"
    );
    let text = std::fs::read_to_string(path).expect("read skill draft");
    let file: SequenceFile = serde_json::from_str(&text).expect("parse skill draft");
    assert_eq!(file.version, 1);
    assert!(file.sequences.len() >= 2);
    let mut saw_cross_day = false;
    let mut saw_competition = false;
    for sequence in &file.sequences {
        assert!(!sequence.events.is_empty());
        assert_eq!(sequence.policy_mode, "shadow");
        let mut days = std::collections::BTreeSet::new();
        for event in &sequence.events {
            assert!(event.event_id.starts_with("draft-"));
            assert!(event.utterance_id.starts_with("draft-"));
            days.insert(event.received_at[..10].to_string());
            for segment in &event.segments {
                assert!(!segment.stage.is_empty());
                assert!(!segment.before.is_empty());
                assert!(!segment.after.is_empty());
                let analysis = analyze(&segment.before, &segment.after, &[])
                    .unwrap_or_else(|err| panic!("{}: {err}", sequence.name));
                let attributed: usize = analysis.decisions.iter().map(|d| d.change_ids.len()).sum();
                assert_eq!(attributed, analysis.raw_changes.len());
            }
            for (strategy, outcomes) in &event.predictions {
                assert!(
                    ["fixed-1", "fixed-2", "fixed-3", "dynamic-v1"].contains(&strategy.as_str())
                );
                if outcomes
                    .get("conflict")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
                    > 0
                {
                    saw_competition = true;
                }
            }
        }
        if days.len() > 1 {
            saw_cross_day = true;
        }
    }
    assert!(saw_cross_day, "draft must include a cross-day sequence");
    assert!(
        saw_competition,
        "draft must include a competing-target sequence"
    );
}
