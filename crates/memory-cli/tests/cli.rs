use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_s2t-memory");
const NOW: &str = "2026-12-20T02:01:00Z";
const GEN: &str = "g-01";

fn run_cli(
    data_dir: Option<&Path>,
    args: &[&str],
    input: Option<&str>,
    generation: Option<&str>,
) -> Output {
    let mut command = Command::new(BIN);
    if let Some(dir) = data_dir {
        command.arg("--data-dir").arg(dir);
    }
    command.args(args);
    command.env("S2T_MEMORY_NOW", NOW);
    match generation {
        Some(value) => {
            command.env("S2T_MEMORY_GENERATION", value);
        }
        None => {
            command.env_remove("S2T_MEMORY_GENERATION");
        }
    }
    command
        .env_remove("S2T_MEMORY_DATA_DIR")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn s2t-memory");
    if let Some(text) = input {
        let mut stdin = child.stdin.take().expect("piped stdin");
        stdin
            .write_all(text.as_bytes())
            .expect("write memory request");
    }
    child.wait_with_output().expect("wait s2t-memory")
}

fn stdout_json(output: &Output) -> Value {
    let text = String::from_utf8(output.stdout.clone()).expect("utf8 stdout");
    serde_json::from_str(text.trim()).unwrap_or_else(|err| {
        panic!(
            "stdout was not one JSON object: {err}: {text:?}; stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn ok_json(
    dir: Option<&Path>,
    args: &[&str],
    input: Option<&str>,
    generation: Option<&str>,
) -> Value {
    let output = run_cli(dir, args, input, generation);
    assert!(
        output.status.success(),
        "command {args:?} failed: status={:?} stdout={} stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    stdout_json(&output)
}

fn error_json(dir: Option<&Path>, args: &[&str], input: Option<&str>, code: &str) -> Value {
    let output = run_cli(dir, args, input, None);
    assert_eq!(output.status.code(), Some(2), "error commands exit 2");
    let value = stdout_json(&output);
    assert_eq!(value["error"]["code"], code);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(code),
        "stderr names only the code: {stderr:?}"
    );
    value
}

fn init_dir(dir: &Path) -> Value {
    ok_json(Some(dir), &["memory", "init"], None, Some(GEN))
}

fn fixed_learn_request(dir: &Path) -> String {
    let generation = init_dir(dir)["db_generation"].as_str().unwrap().to_string();
    json!({
        "v": 1,
        "event_id": "e-01",
        "created_at": "2026-12-20T02:00:00Z",
        "utterance_id": "u-01",
        "db_generation": generation,
        "segments": [
            {"stage": "asr", "before": "用牛维姆。", "after": "用Neovim。", "applied": []},
            {"stage": "polish_1", "before": "请使用Neovim。", "after": "请使用Neovim。", "applied": []}
        ]
    })
    .to_string()
}

#[test]
fn analyze_golden_bytes_without_creating_database() {
    let dir = TempDir::new().unwrap();
    let missing = dir.path().join("never-created");
    let output = run_cli(
        Some(&missing),
        &["analyze"],
        Some(r#"{"v":1,"before":"用牛维姆。","after":"用Neovim。","applied":[]}"#),
        None,
    );
    assert!(output.status.success());
    let value = stdout_json(&output);
    assert_eq!(value["v"], 1);
    assert_eq!(
        value["raw_changes"],
        json!([{
            "before_bytes": [3, 12],
            "after_bytes": [3, 9],
            "from": "牛维姆",
            "to": "Neovim"
        }])
    );
    let decisions = value["decisions"].as_array().unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0]["kind"], "candidate");
    assert_eq!(decisions[0]["from"], "牛维姆");
    assert_eq!(decisions[0]["to"], "Neovim");
    assert_eq!(decisions[0]["reason"], "term_like");
    assert_eq!(decisions[0]["change_ids"], json!([0]));
    assert!(
        !missing.exists(),
        "analyze must not touch the data directory"
    );

    let number = ok_json(
        None,
        &["analyze"],
        Some(r#"{"v":1,"before":"用牛维姆跑十次","after":"用Neovim跑二十次","applied":[]}"#),
        None,
    );
    let reason_list: Vec<&str> = number["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["reason"].as_str().unwrap())
        .collect();
    assert!(reason_list.contains(&"term_like"));
    assert!(reason_list.contains(&"protected_number"));
    let candidates: Vec<&Value> = number["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["kind"] == "candidate")
        .collect();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0]["from"], "牛维姆");
    assert_eq!(candidates[0]["to"], "Neovim");
}

#[test]
fn protocol_errors_and_help_are_stable_and_do_not_leak_body() {
    let dir = TempDir::new().unwrap();
    let errors = [
        ("not json", "invalid_json"),
        (
            r#"{"v":2,"before":"用牛维姆。","after":"用Neovim。"}"#,
            "version_mismatch",
        ),
        (r#"{"v":1,"before":"用牛维姆。"}"#, "invalid_request"),
    ];
    for (body, code) in errors {
        let output = run_cli(Some(dir.path()), &["analyze"], Some(body), None);
        assert_eq!(output.status.code(), Some(2));
        let value = stdout_json(&output);
        assert_eq!(value["error"]["code"], code);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(code));
        assert!(!stderr.contains("牛维姆"));
    }
    let oversized = format!(
        r#"{{"v":1,"before":"{}","after":"x"}}"#,
        "a".repeat(memory_core::model::MAX_SIDE_BYTES + 1)
    );
    error_json(
        Some(dir.path()),
        &["analyze"],
        Some(&oversized),
        "input_too_large",
    );

    let binary_bytes = run_cli(None, &["analyze"], None, None);
    // Empty stdin is a request/runtime failure with a stable JSON error.
    assert_eq!(binary_bytes.status.code(), Some(2));
    assert_eq!(stdout_json(&binary_bytes)["error"]["code"], "invalid_json");

    let version = run_cli(None, &["--version"], None, None);
    assert!(version.status.success());
    let version_text = String::from_utf8_lossy(&version.stdout);
    assert!(version_text.contains("protocol 1"), "{version_text}");
    assert!(version_text.contains("schema 1"), "{version_text}");

    let bad_args = run_cli(None, &["unknown-command"], None, None);
    assert_eq!(bad_args.status.code(), Some(2));
    assert_eq!(stdout_json(&bad_args)["error"]["code"], "bad_arguments");
}

#[test]
fn full_example_workflow_survives_restart_and_revert() {
    let dir = TempDir::new().unwrap();
    let generation = init_dir(dir.path())["db_generation"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(generation, GEN);
    assert_eq!(
        fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(dir.path().join("memory.sqlite3"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    // Repeated init keeps the generation.
    assert_eq!(init_dir(dir.path())["db_generation"], GEN);

    let correct_input = json!({"v": 1, "text": "用牛维姆打开"}).to_string();
    let before = ok_json(Some(dir.path()), &["correct"], Some(&correct_input), None);
    assert_eq!(before["text"], "用牛维姆打开");
    assert_eq!(before["applied"], json!([]));
    assert_eq!(before["db_generation"], GEN);
    assert_eq!(before["not_ready"], false);

    let learn = ok_json(
        Some(dir.path()),
        &["learn"],
        Some(&fixed_learn_request(dir.path())),
        None,
    );
    assert_eq!(learn["candidates"], 1);
    assert_eq!(learn["paused"], 0);
    assert_eq!(learn["duplicate"], false);
    assert_eq!(learn["stale_generation"], false);
    assert_eq!(learn["stale_event"], false);

    let replay = ok_json(
        Some(dir.path()),
        &["learn"],
        Some(&fixed_learn_request(dir.path())),
        None,
    );
    assert_eq!(replay["duplicate"], true);
    assert_eq!(replay["candidates"], 0);

    // Pending rules never affect output.
    let pending = ok_json(Some(dir.path()), &["correct"], Some(&correct_input), None);
    assert_eq!(pending["text"], "用牛维姆打开");
    assert_eq!(pending["applied"], json!([]));

    let review = ok_json(Some(dir.path()), &["memory", "review"], None, None);
    let rules = review["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["source"], "牛维姆");
    assert_eq!(rules[0]["target"], "Neovim");
    assert_eq!(rules[0]["state"], "pending");
    let rule_id = rules[0]["id"].as_str().unwrap().to_string();

    let approved = ok_json(
        Some(dir.path()),
        &["memory", "approve", &rule_id],
        None,
        None,
    );
    assert_eq!(approved["rule"]["state"], "active");
    assert_eq!(approved["rule"]["revision"], 2);

    // A brand new CLI process applies the rule without extra spacing.
    let applied = ok_json(Some(dir.path()), &["correct"], Some(&correct_input), None);
    assert_eq!(applied["text"], "用Neovim打开");
    let hits = applied["applied"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["rule_id"], rule_id);
    assert_eq!(hits[0]["revision"], 2);
    assert_eq!(hits[0]["from"], "牛维姆");
    assert_eq!(hits[0]["to"], "Neovim");
    assert_eq!(hits[0]["source_bytes"], json!([3, 12]));
    assert_eq!(hits[0]["display_bytes"], json!([3, 9]));

    let repeated_input = json!({"v": 1, "text": "用牛维姆和牛维姆"}).to_string();
    let repeated = ok_json(Some(dir.path()), &["correct"], Some(&repeated_input), None);
    assert_eq!(repeated["text"], "用Neovim和Neovim");
    assert_eq!(repeated["applied"].as_array().unwrap().len(), 2);

    // Observe reports readiness/generation but never changes text.
    let observe_input = json!({"v": 1, "text": "用牛维姆打开", "observe": true}).to_string();
    let observe = ok_json(Some(dir.path()), &["correct"], Some(&observe_input), None);
    assert_eq!(observe["text"], "用牛维姆打开");
    assert_eq!(observe["applied"], json!([]));
    assert_eq!(observe["db_generation"], GEN);
    assert_eq!(observe["not_ready"], false);

    // User reverts the applied output exactly: learn pauses that revision.
    let revert_request = json!({
        "v": 1,
        "event_id": "e-revert",
        "created_at": "2026-12-20T02:00:00Z",
        "utterance_id": "u-revert",
        "db_generation": GEN,
        "segments": [{
            "stage": "asr",
            "before": "用Neovim打开",
            "after": "用牛维姆打开",
            "applied": applied["applied"]
        }]
    })
    .to_string();
    let revert = ok_json(Some(dir.path()), &["learn"], Some(&revert_request), None);
    assert_eq!(revert["paused"], 1);
    assert_eq!(revert["candidates"], 0);

    let all = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    let rules = all["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 1, "revert must not create a reverse rule");
    assert_eq!(rules[0]["state"], "paused");
    assert_eq!(rules[0]["revision"], 3);
    let paused_correct = ok_json(Some(dir.path()), &["correct"], Some(&correct_input), None);
    assert_eq!(paused_correct["text"], "用牛维姆打开");
    assert_eq!(paused_correct["applied"], json!([]));
}

#[test]
fn management_conflicts_review_clear_and_private_export() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let a = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "add",
            "--source",
            "牛维姆",
            "--target",
            "Neovim",
            "--state",
            "pending",
        ],
        None,
        None,
    );
    let a_id = a["rule"]["id"].as_str().unwrap().to_string();
    let b = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "add",
            "--source",
            "牛维姆",
            "--target",
            "NeoVim",
            "--state",
            "pending",
        ],
        None,
        None,
    );
    let b_id = b["rule"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        ok_json(Some(dir.path()), &["memory", "review"], None, None)["rules"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    ok_json(Some(dir.path()), &["memory", "approve", &a_id], None, None);
    error_json(
        Some(dir.path()),
        &["memory", "approve", &b_id],
        None,
        "conflict",
    );
    let b_active = ok_json(
        Some(dir.path()),
        &["memory", "approve", &b_id, "--confirm-conflict"],
        None,
        None,
    );
    assert_eq!(b_active["rule"]["state"], "active");
    let list = ok_json(
        Some(dir.path()),
        &["memory", "list", "--state", "active"],
        None,
        None,
    );
    let active = list["rules"].as_array().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["id"], b_id);
    let disabled = ok_json(
        Some(dir.path()),
        &["memory", "list", "--state", "disabled"],
        None,
        None,
    );
    assert_eq!(disabled["rules"][0]["id"], a_id);

    let edited = ok_json(
        Some(dir.path()),
        &["memory", "edit", &b_id, "--source", "牛维"],
        None,
        None,
    );
    assert_eq!(edited["rule"]["source"], "牛维");
    assert_eq!(edited["rule"]["revision"], 3);

    let output_dir = dir.path().join("exports");
    let export_path = output_dir.join("rules.json");
    let exported = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "export",
            "--output",
            export_path.to_str().unwrap(),
        ],
        None,
        None,
    );
    assert_eq!(exported["rules"], 2);
    assert_eq!(
        fs::metadata(&export_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let doc: Value = serde_json::from_str(&fs::read_to_string(&export_path).unwrap()).unwrap();
    assert_eq!(doc["v"], 1);
    assert_eq!(doc["kind"], "s2t-memory-export");
    assert_eq!(doc["rules"].as_array().unwrap().len(), 2);
    assert!(doc["rules"][0].get("id").is_none());

    let import_dir = TempDir::new().unwrap();
    init_dir(import_dir.path());
    let preview = ok_json(
        Some(import_dir.path()),
        &["memory", "import", "--input", export_path.to_str().unwrap()],
        None,
        None,
    );
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["imported"], 0);
    assert_eq!(preview["to_import"], 2);
    let applied = ok_json(
        Some(import_dir.path()),
        &[
            "memory",
            "import",
            "--input",
            export_path.to_str().unwrap(),
            "--apply",
        ],
        None,
        None,
    );
    assert_eq!(applied["imported"], 2);
    let imported = ok_json(Some(import_dir.path()), &["memory", "review"], None, None);
    assert!(imported["rules"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["state"] == "pending" && r["origin"] == "imported"));

    error_json(
        Some(dir.path()),
        &["memory", "delete", &a_id],
        None,
        "confirmation_required",
    );
    let deleted = ok_json(
        Some(dir.path()),
        &["memory", "delete", &a_id, "--yes"],
        None,
        None,
    );
    assert_eq!(deleted["deleted"]["id"], a_id);

    error_json(
        Some(dir.path()),
        &["memory", "clear"],
        None,
        "confirmation_required",
    );
    let cleared = ok_json(Some(dir.path()), &["memory", "clear", "--yes"], None, None);
    assert_ne!(cleared["db_generation"], GEN);
    let after_clear = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"用牛维打开"}"#),
        None,
    );
    assert_eq!(after_clear["text"], "用牛维打开");
    assert_eq!(after_clear["applied"], json!([]));
    assert_eq!(after_clear["db_generation"], cleared["db_generation"]);

    let cleanup = ok_json(Some(dir.path()), &["memory", "cleanup"], None, None);
    assert_eq!(cleanup["removed_pending"], 0);
    assert_eq!(cleanup["removed_evidence"], 0);
    assert_eq!(cleanup["removed_commits"], 0);
}

#[test]
fn correct_degrades_on_uninitialized_corrupt_and_future_databases() {
    let dir = TempDir::new().unwrap();
    let near = dir.path().join("uninitialized");
    let input = r#"{"v":1,"text":"用牛维姆打开"}"#;
    let missing = ok_json(Some(&near), &["correct"], Some(input), None);
    assert_eq!(missing["text"], "用牛维姆打开");
    assert_eq!(missing["applied"], json!([]));
    assert_eq!(missing["not_ready"], true);
    assert_eq!(missing["db_generation"], Value::Null);
    assert!(!near.exists(), "correct must not create the data dir");

    let observe = ok_json(
        Some(&near),
        &["correct"],
        Some(r#"{"v":1,"text":"用牛维姆打开","observe":true}"#),
        None,
    );
    assert_eq!(observe["text"], "用牛维姆打开");
    assert_eq!(observe["not_ready"], true);

    let corrupt_dir = TempDir::new().unwrap();
    let corrupt_path = corrupt_dir.path().join("memory.sqlite3");
    fs::write(&corrupt_path, b"not sqlite").unwrap();
    let output = run_cli(Some(corrupt_dir.path()), &["correct"], Some(input), None);
    assert!(output.status.success());
    let corrupt = stdout_json(&output);
    assert_eq!(corrupt["text"], "用牛维姆打开");
    assert_eq!(corrupt["not_ready"], true);
    assert_eq!(corrupt["applied"], json!([]));
    assert_eq!(fs::read(&corrupt_path).unwrap(), b"not sqlite");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("db_corrupt"));

    let future_dir = TempDir::new().unwrap();
    init_dir(future_dir.path());
    {
        let conn = rusqlite::Connection::open(future_dir.path().join("memory.sqlite3")).unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
    }
    let doubt = ok_json(Some(future_dir.path()), &["correct"], Some(input), None);
    assert_eq!(doubt["text"], "用牛维姆打开");
    assert_eq!(doubt["not_ready"], true);

    error_json(
        Some(&near),
        &["correct"],
        Some(r#"{"v":2,"text":"x"}"#),
        "version_mismatch",
    );
    error_json(
        Some(&near),
        &["correct"],
        Some(r#"{"v":1}"#),
        "invalid_request",
    );
    error_json(Some(&near), &["memory", "list"], None, "not_ready");
}

#[test]
fn replay_twenty_times_and_multiprocess_approve_have_no_dual_active() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let learn_request = fixed_learn_request(dir.path());
    for _ in 0..20 {
        let outcome = ok_json(Some(dir.path()), &["learn"], Some(&learn_request), None);
        assert!(outcome["duplicate"] == true || outcome["candidates"] == 1);
    }
    let commits: i64 = {
        let conn = rusqlite::Connection::open(dir.path().join("memory.sqlite3")).unwrap();
        conn.query_row("SELECT COUNT(*) FROM commits", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(commits, 1, "20 replays commit exactly once");
    let evidence: i64 = {
        let conn = rusqlite::Connection::open(dir.path().join("memory.sqlite3")).unwrap();
        conn.query_row("SELECT COUNT(*) FROM evidence", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(evidence, 1);

    let a = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "add",
            "--source",
            "克劳德扣",
            "--target",
            "Claude Code",
            "--state",
            "pending",
        ],
        None,
        None,
    );
    let a_id = a["rule"]["id"].as_str().unwrap().to_string();
    let b = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "add",
            "--source",
            "克劳德扣",
            "--target",
            "ClaudeCode",
            "--state",
            "pending",
        ],
        None,
        None,
    );
    let b_id = b["rule"]["id"].as_str().unwrap().to_string();

    let mut children = Vec::new();
    for index in 0..8 {
        let id = if index % 2 == 0 { &a_id } else { &b_id };
        let mut command = Command::new(BIN);
        command
            .arg("--data-dir")
            .arg(dir.path())
            .args(["memory", "approve", id])
            .env("S2T_MEMORY_NOW", NOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        children.push(command.spawn().expect("spawn concurrent approve"));
    }
    let mut success_count = 0usize;
    for child in children {
        let output = child.wait_with_output().unwrap();
        let value = stdout_json(&output);
        if output.status.success() {
            success_count += 1;
        } else {
            assert_eq!(output.status.code(), Some(2), "{value}");
            assert_eq!(value["error"]["code"], "conflict");
        }
    }
    assert!(success_count >= 1);
    let active = ok_json(
        Some(dir.path()),
        &["memory", "list", "--state", "active"],
        None,
        None,
    );
    assert_eq!(
        active["rules"].as_array().unwrap().len(),
        1,
        "concurrent approvals must never leave two active rules for one source"
    );
}
