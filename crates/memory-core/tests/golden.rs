use memory_core::model::{DecisionKind, RawChange};
use memory_core::{analyze, ByteRange};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct GoldenFile {
    version: u32,
    cases: Vec<GoldenCase>,
}

#[derive(Debug, Deserialize)]
struct GoldenCase {
    name: String,
    before: String,
    after: String,
    #[serde(default)]
    raw: Vec<ExpectedRaw>,
    #[serde(default)]
    candidates: Vec<ExpectedCandidate>,
    #[serde(default)]
    reasons_any: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ExpectedRaw {
    before_bytes: [usize; 2],
    after_bytes: [usize; 2],
    from: String,
    to: String,
}

#[derive(Debug, Deserialize)]
struct ExpectedCandidate {
    from: String,
    to: String,
    reason: String,
}

#[test]
fn golden_fixture_matches_plan_matrix() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/golden/cases.json"
    );
    let text = std::fs::read_to_string(path).expect("read golden cases");
    let file: GoldenFile = serde_json::from_str(&text).expect("parse golden cases");
    assert_eq!(file.version, 1);
    assert!(file.cases.len() >= 20);

    for case in &file.cases {
        let analysis = analyze(&case.before, &case.after, &[])
            .unwrap_or_else(|err| panic!("{}: analyze failed: {err}", case.name));

        if !case.raw.is_empty() {
            let expected: Vec<RawChange> = case
                .raw
                .iter()
                .map(|raw| RawChange {
                    before_bytes: ByteRange::new(raw.before_bytes[0], raw.before_bytes[1]),
                    after_bytes: ByteRange::new(raw.after_bytes[0], raw.after_bytes[1]),
                    from: raw.from.clone(),
                    to: raw.to.clone(),
                })
                .collect();
            assert_eq!(analysis.raw_changes, expected, "{}: raw changes", case.name);
        }

        let actual_candidates: Vec<(String, String, String)> = analysis
            .decisions
            .iter()
            .filter(|decision| decision.kind == DecisionKind::Candidate)
            .map(|decision| {
                (
                    decision.from.clone().unwrap_or_default(),
                    decision.to.clone().unwrap_or_default(),
                    decision.reason.clone(),
                )
            })
            .collect();
        let expected_candidates: Vec<(String, String, String)> = case
            .candidates
            .iter()
            .map(|candidate| {
                (
                    candidate.from.clone(),
                    candidate.to.clone(),
                    candidate.reason.clone(),
                )
            })
            .collect();
        assert_eq!(
            actual_candidates, expected_candidates,
            "{}: candidate list",
            case.name
        );

        let actual_reasons: Vec<&str> = analysis
            .decisions
            .iter()
            .map(|decision| decision.reason.as_str())
            .collect();
        for reason in &case.reasons_any {
            assert!(
                actual_reasons.contains(&reason.as_str()),
                "{}: expected reason {reason}, got {actual_reasons:?}",
                case.name
            );
        }
        assert!(
            !analysis
                .decisions
                .iter()
                .any(|d| d.reason == "term_like" && expected_candidates.is_empty()),
            "{}: unexpected term_like decision",
            case.name
        );
        let decision_ids: Vec<usize> = analysis
            .decisions
            .iter()
            .flat_map(|decision| decision.change_ids.iter().copied())
            .collect();
        assert_eq!(
            decision_ids.len(),
            analysis.raw_changes.len(),
            "{}: every raw change must be attributed by exactly one decision",
            case.name
        );
    }
}
