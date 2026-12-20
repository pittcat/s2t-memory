use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn python() -> String {
    std::env::var("PYTHON").unwrap_or_else(|_| "python3".to_string())
}

fn run_generate(out: &Path) -> std::process::Output {
    Command::new(python())
        .arg(workspace_root().join("scripts/generate_mock.py"))
        .arg("--out")
        .arg(out)
        .output()
        .expect("run generate_mock.py")
}

fn run_replay(dataset: &Path, out: &Path, extra: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(python());
    cmd.arg(workspace_root().join("scripts/replay_memory.py"))
        .arg("--bin")
        .arg(env!("CARGO_BIN_EXE_s2t-memory"))
        .arg("--dataset")
        .arg(dataset)
        .arg("--out")
        .arg(out)
        .args(extra);
    cmd.output().expect("run replay_memory.py")
}

#[test]
fn mock_generator_is_deterministic_and_leakage_checked() {
    let tmp = tempfile::TempDir::new().unwrap();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    let out_a = run_generate(&a);
    assert!(
        out_a.status.success(),
        "generate failed: {}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    let out_b = run_generate(&b);
    assert!(
        out_b.status.success(),
        "generate failed: {}",
        String::from_utf8_lossy(&out_b.stderr)
    );
    for name in ["terms.json", "splits.json", "manifest.json"] {
        let left = std::fs::read(a.join(name)).unwrap();
        let right = std::fs::read(b.join(name)).unwrap();
        assert_eq!(
            left, right,
            "{name} must be byte-identical for a fixed seed"
        );
        let repo =
            std::fs::read(workspace_root().join("testdata/learning/mock").join(name)).unwrap();
        assert_eq!(left, repo, "committed {name} must match generator output");
    }
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(a.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["seed"], 20261220);
    assert_eq!(manifest["counts"]["test"]["positive_known"], 150);
    assert_eq!(manifest["counts"]["test"]["positive_unseen"], 150);
    assert_eq!(manifest["counts"]["test"]["negative"], 300);
    assert_eq!(manifest["counts"]["test"]["ambiguity"], 50);
    assert_eq!(manifest["counts"]["test"]["protection"], 50);
    assert_eq!(manifest["counts"]["validation"]["positive_known"], 60);
    assert_eq!(manifest["counts"]["validation"]["negative"], 120);

    // Unseen test forms must not be in the lexicon side.
    let terms: serde_json::Value =
        serde_json::from_slice(&std::fs::read(a.join("terms.json")).unwrap()).unwrap();
    let splits: serde_json::Value =
        serde_json::from_slice(&std::fs::read(a.join("splits.json")).unwrap()).unwrap();
    let mut forms = std::collections::BTreeSet::new();
    for term in terms["terms"].as_array().unwrap() {
        forms.insert(term["term"].as_str().unwrap().to_string());
        for alias in term["aliases"].as_array().unwrap() {
            forms.insert(alias.as_str().unwrap().to_string());
        }
    }
    for item in splits["splits"]["test"]["positive_unseen"]
        .as_array()
        .unwrap()
    {
        assert!(
            !forms.contains(item["wrong"].as_str().unwrap()),
            "unseen form leaked into lexicon: {}",
            item["id"]
        );
    }
}

#[test]
fn replay_stops_on_missing_dataset_and_reports_deterministically() {
    let tmp = tempfile::TempDir::new().unwrap();
    let empty = tmp.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let missing_out = tmp.path().join("missing.json");
    let missing = run_replay(&empty, &missing_out, &["--limit", "1"]);
    assert!(!missing.status.success());
    assert!(!missing_out.exists());
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(stderr.contains("missing required mock file"), "{stderr}");

    let dataset = workspace_root().join("testdata/learning/mock");
    let out_a = tmp.path().join("a.json");
    let out_b = tmp.path().join("b.json");
    let first = run_replay(
        &dataset,
        &out_a,
        &[
            "--suite",
            "validation",
            "--limit",
            "1",
            "--lexicon-limit",
            "2",
        ],
    );
    assert!(
        first.status.success(),
        "replay failed: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = run_replay(
        &dataset,
        &out_b,
        &[
            "--suite",
            "validation",
            "--limit",
            "1",
            "--lexicon-limit",
            "2",
        ],
    );
    assert!(
        second.status.success(),
        "replay failed: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    let a = std::fs::read(&out_a).unwrap();
    let b = std::fs::read(&out_b).unwrap();
    assert_eq!(a, b, "same seed/input must produce identical report bytes");
    let report: serde_json::Value = serde_json::from_slice(&a).unwrap();
    assert_eq!(report["report_kind"], "s2t-memory-mock-replay");
    assert_eq!(report["teaching"]["samples"], 1);
    assert_eq!(report["teaching"]["expected_replay"], 1);
    assert_eq!(report["teaching"]["wrong"], 0);
    assert!(report["failures"].as_array().unwrap().is_empty());
    // Report must not contain random rule IDs or temp paths.
    let text = String::from_utf8_lossy(&a);
    assert!(!text.contains("r-"), "{text}");
    assert!(!text.contains(&tmp.path().to_string_lossy().to_string()));
}
