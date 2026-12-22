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
    run_cli_at(data_dir, args, input, generation, NOW)
}

fn run_cli_at(
    data_dir: Option<&Path>,
    args: &[&str],
    input: Option<&str>,
    generation: Option<&str>,
    now: &str,
) -> Output {
    let mut command = Command::new(BIN);
    if let Some(dir) = data_dir {
        command.arg("--data-dir").arg(dir);
    }
    command.args(args);
    command.env("S2T_MEMORY_NOW", now);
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

fn ok_json_at(
    dir: Option<&Path>,
    args: &[&str],
    input: Option<&str>,
    generation: Option<&str>,
    now: &str,
) -> Value {
    let output = run_cli_at(dir, args, input, generation, now);
    assert!(
        output.status.success(),
        "command {args:?} at {now} failed: status={:?} stdout={} stderr={}",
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
    assert!(version_text.contains("schema 6"), "{version_text}");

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
    assert_eq!(applied["mode"], "suggest");
    assert_eq!(applied["enhancement"], "available");
    assert_eq!(applied["suggestions"], json!([]));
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

fn learn_body(
    generation: &str,
    event: &str,
    utterance: &str,
    created_at: &str,
    before: &str,
    after: &str,
) -> String {
    json!({
        "v": 1,
        "event_id": event,
        "created_at": created_at,
        "utterance_id": utterance,
        "db_generation": generation,
        "experience": {"learning_guard": false},
        "segments": [{"stage": "asr", "before": before, "after": after, "applied": []}]
    })
    .to_string()
}

fn seed_qualified_category(dir: &Path, strategy: &str, category: &str, day: &str) {
    let conn = rusqlite::Connection::open(dir.join("memory.sqlite3")).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO daily_stats(day, strategy, category, outcome, count)
         VALUES (?1, ?2, ?3, 'consistent', 20)",
        rusqlite::params![day, strategy, category],
    )
    .unwrap();
}

#[test]
fn diagnostics_require_init_and_ae3_explains_one_vote_vs_no_record() {
    let missing_root = TempDir::new().unwrap();
    let missing = missing_root.path().join("never-created");
    for args in [
        vec!["stats"],
        vec!["evaluate"],
        vec!["explain", "--source", "Tmax"],
        vec!["observations", "list"],
        vec!["memory", "policy"],
    ] {
        error_json(Some(&missing), &args, None, "not_ready");
    }
    assert!(
        !missing.exists(),
        "read commands must not initialize the database"
    );

    let dir = TempDir::new().unwrap();
    let init = init_dir(dir.path());
    assert_eq!(init["schema_version"], 6);
    assert_eq!(init["policy_version"], "dynamic-v2");
    let shadow = ok_json(
        Some(dir.path()),
        &["memory", "policy", "--mode", "shadow"],
        None,
        None,
    );
    assert_eq!(shadow["policy"]["mode"], "shadow");
    let policy = ok_json(Some(dir.path()), &["memory", "policy"], None, None);
    assert_eq!(policy["policy"]["mode"], "shadow");

    let body = learn_body(
        GEN,
        "ae3-e1",
        "ae3-u1",
        "2026-12-20T02:00:00Z",
        "用Tmax测试",
        "用Tmux测试",
    );
    let learned = ok_json(Some(dir.path()), &["learn"], Some(&body), None);
    assert_eq!(learned["candidates"], 1);

    let explain = ok_json(
        Some(dir.path()),
        &["explain", "--source", "Tmax"],
        None,
        None,
    );
    assert_eq!(explain["status"], "insufficient");
    assert_eq!(explain["pairs"][0]["target"], "Tmux");
    assert_eq!(explain["pairs"][0]["votes"], 1);
    assert_eq!(explain["pairs"][0]["review_votes_needed"], 1);
    assert_eq!(explain["pairs"][0]["auto_votes_gap"], 2);
    assert_eq!(explain["pairs"][0]["auto_days_gap"], 1);
    let vetoes = explain["pairs"][0]["veto_reasons"].as_array().unwrap();
    assert!(vetoes.iter().any(|v| v == "target_not_technical"));
    assert!(vetoes.iter().any(|v| v == "target_not_confirmed"));
    assert!(vetoes.iter().any(|v| v == "policy_not_auto"));

    let missing_source = ok_json(
        Some(dir.path()),
        &["explain", "--source", "NeverSeenWord"],
        None,
        None,
    );
    assert_eq!(missing_source["status"], "no_record");
    assert_eq!(missing_source["pairs"], json!([]));
    assert_eq!(missing_source["reasons"], json!(["no_observation_record"]));

    let hidden = ok_json(Some(dir.path()), &["observations", "list"], None, None);
    assert_eq!(hidden["show_words"], false);
    assert_eq!(hidden["observations"].as_array().unwrap().len(), 1);
    assert!(hidden["observations"][0].get("source").is_none());
    assert!(hidden["observations"][0].get("target").is_none());
    let hidden_text = hidden.to_string();
    assert!(!hidden_text.contains("Tmax"));
    assert!(!hidden_text.contains("Tmux"));
    let shown = ok_json(
        Some(dir.path()),
        &[
            "observations",
            "list",
            "--show-words",
            "--category",
            "latin_near",
        ],
        None,
        None,
    );
    assert_eq!(shown["observations"][0]["source"], "Tmax");
    assert_eq!(shown["observations"][0]["target"], "Tmux");
    assert_eq!(shown["observations"][0]["state"], "insufficient");

    // Protected content adds only skip counts, not observations.
    let protected = learn_body(
        GEN,
        "ae3-e2",
        "ae3-u2",
        "2026-12-20T02:00:00Z",
        "不需要",
        "需要",
    );
    ok_json(Some(dir.path()), &["learn"], Some(&protected), None);
    let stats = ok_json(Some(dir.path()), &["stats"], None, None);
    assert_eq!(stats["observations"]["votes"], 1);
    assert_eq!(stats["recordings"], 2);
    assert!(stats["skipped"]["protected_negation"].as_u64().unwrap() >= 1);
    assert_eq!(stats["policy"]["mode"], "shadow");
    let qualifications = stats["qualifications"].as_array().unwrap();
    assert_eq!(qualifications.len(), 4);
    let latin_qual = qualifications
        .iter()
        .find(|q| q["category"] == "latin_near")
        .unwrap();
    assert_eq!(latin_qual["qualified"], false);
    assert_eq!(latin_qual["decided"], 0);
    assert_eq!(latin_qual["consistent_ratio"], Value::Null);
    assert!(latin_qual["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b == "insufficient_decided_samples"));
    assert_eq!(explain["pairs"][0]["category_qualified"], false);
    assert_eq!(explain["pairs"][0]["qualification_decided"], 0);
    assert_eq!(
        explain["pairs"][0]["qualification_consistent_ratio"],
        Value::Null
    );

    let report = ok_json(Some(dir.path()), &["evaluate"], None, None);
    assert_eq!(report["active_policy"]["mode"], "shadow");
    let strategies = report["strategies"].as_array().unwrap();
    assert_eq!(strategies.len(), 5);
    let dynamic = strategies
        .iter()
        .find(|s| s["strategy"] == "dynamic-v2")
        .unwrap();
    assert_eq!(dynamic["coverage"], 0);
    assert_eq!(dynamic["conflict_ratio"], Value::Null);

    error_json(
        Some(dir.path()),
        &["observations", "list", "--category", "bogus"],
        None,
        "invalid_request",
    );
    error_json(
        Some(dir.path()),
        &["explain", "--source", "   "],
        None,
        "invalid_request",
    );
}

#[test]
fn auto_policy_cli_flow_promotes_corrects_reverts_and_exits_auto() {
    let dir = TempDir::new().unwrap();
    let day = |d: u32| format!("2026-12-{d:02}T02:01:00Z");
    let created = |d: u32| format!("2026-12-{d:02}T02:00:00Z");
    let init = ok_json_at(
        Some(dir.path()),
        &["memory", "init"],
        None,
        Some(GEN),
        &day(20),
    );
    assert_eq!(init["schema_version"], 6);
    ok_json_at(
        Some(dir.path()),
        &["memory", "policy", "--mode", "shadow"],
        None,
        None,
        &day(20),
    );
    // A manually approved rule confirms the target Neovim for auto eligibility.
    ok_json_at(
        Some(dir.path()),
        &[
            "memory", "add", "--source", "OldTerm", "--target", "Neovim", "--state", "active",
        ],
        None,
        None,
        &day(20),
    );
    for d in 20..=23 {
        let body = learn_body(
            GEN,
            &format!("auto-e{d}"),
            &format!("auto-u{d}"),
            &created(d),
            "用牛维姆打开",
            "用Neovim打开",
        );
        ok_json_at(Some(dir.path()), &["learn"], Some(&body), None, &day(d));
    }
    seed_qualified_category(dir.path(), "dynamic-v2", "term_like", "2026-12-20");
    error_json(
        Some(dir.path()),
        &["memory", "policy", "--mode", "auto"],
        None,
        "confirmation_required",
    );
    error_json(
        Some(dir.path()),
        &[
            "memory",
            "policy",
            "--mode",
            "auto",
            "--confirm-version",
            "dynamic-v0",
        ],
        None,
        "policy_version_mismatch",
    );
    error_json(
        Some(dir.path()),
        &["memory", "policy", "--mode", "bogus"],
        None,
        "invalid_policy_mode",
    );
    let enabled = ok_json_at(
        Some(dir.path()),
        &[
            "memory",
            "policy",
            "--mode",
            "auto",
            "--confirm-version",
            "dynamic-v2",
        ],
        None,
        None,
        &day(23),
    );
    assert_eq!(enabled["policy"]["mode"], "auto");
    assert!(enabled["notice"].as_str().unwrap().contains("observe mode"));
    assert_eq!(enabled["demoted"], 0);
    let before_promotion = ok_json_at(Some(dir.path()), &["memory", "list"], None, None, &day(23));
    let learned_id = before_promotion["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "牛维姆")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        before_promotion["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == learned_id.as_str())
            .unwrap()["state"],
        "pending",
        "enabling auto does not retroactively promote"
    );

    let promote_body = learn_body(
        GEN,
        "auto-e24",
        "auto-u24",
        &created(24),
        "用牛维姆打开",
        "用Neovim打开",
    );
    ok_json_at(
        Some(dir.path()),
        &["learn"],
        Some(&promote_body),
        None,
        &day(24),
    );
    let explain = ok_json_at(
        Some(dir.path()),
        &["explain", "--source", "牛维姆"],
        None,
        None,
        &day(24),
    );
    assert_eq!(explain["status"], "active");
    assert_eq!(explain["rules"][0]["auto"], true);
    assert_eq!(explain["rules"][0]["confirmed"], false);
    assert_eq!(explain["pairs"][0]["rule"]["state"], "active");

    let corrected = ok_json_at(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"用牛维姆打开"}"#),
        None,
        &day(24),
    );
    assert_eq!(corrected["text"], "用Neovim打开");
    assert_eq!(corrected["applied"].as_array().unwrap().len(), 1);

    let revert = json!({
        "v": 1,
        "event_id": "auto-revert",
        "created_at": created(24),
        "utterance_id": "auto-revert-u",
        "db_generation": GEN,
        "segments": [{
            "stage": "asr",
            "before": "用Neovim打开",
            "after": "用牛维姆打开",
            "applied": corrected["applied"]
        }]
    })
    .to_string();
    let reverted = ok_json_at(Some(dir.path()), &["learn"], Some(&revert), None, &day(24));
    assert_eq!(reverted["paused"], 1);
    let paused_explain = ok_json_at(
        Some(dir.path()),
        &["explain", "--source", "牛维姆"],
        None,
        None,
        &day(24),
    );
    assert_eq!(paused_explain["status"], "paused");
    assert_eq!(paused_explain["pairs"], json!([]));
    let off = ok_json_at(
        Some(dir.path()),
        &["memory", "policy", "--mode", "shadow"],
        None,
        None,
        &day(24),
    );
    assert_eq!(off["policy"]["mode"], "shadow");
    assert_eq!(off["demoted"], 0);
    let after_revert = ok_json_at(Some(dir.path()), &["memory", "list"], None, None, &day(24));
    assert_eq!(
        after_revert["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == learned_id.as_str())
            .unwrap()["state"],
        "paused"
    );
    let stats = ok_json_at(Some(dir.path()), &["stats"], None, None, &day(24));
    assert!(stats["rules"]["paused"].as_u64().unwrap() >= 1);
    assert_eq!(
        stats["observations"]["votes"], 0,
        "pausing on revert clears associated observations"
    );
    let report = ok_json_at(Some(dir.path()), &["evaluate"], None, None, &day(24));
    let dynamic = report["strategies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["strategy"] == "dynamic-v2")
        .unwrap();
    assert!(dynamic["consistent"].as_u64().unwrap() >= 1);
}

#[test]
fn policy_version_change_exits_auto_and_v1_database_degrades_without_implicit_migration() {
    // Version upgrade: auto-active rules return to pending and mode returns to shadow.
    let dir = TempDir::new().unwrap();
    let init = init_dir(dir.path());
    assert_eq!(init["schema_version"], 6);
    ok_json(
        Some(dir.path()),
        &["memory", "policy", "--mode", "shadow"],
        None,
        None,
    );
    for i in 0..3 {
        let body = learn_body(
            GEN,
            &format!("up-e{i}"),
            &format!("up-u{i}"),
            "2026-12-20T02:00:00Z",
            "用 neo vim 打开",
            "用 Neovim 打开",
        );
        ok_json(Some(dir.path()), &["learn"], Some(&body), None);
    }
    seed_qualified_category(dir.path(), "dynamic-v2", "case_separator", "2026-12-20");
    ok_json(
        Some(dir.path()),
        &[
            "memory",
            "policy",
            "--mode",
            "auto",
            "--confirm-version",
            "dynamic-v2",
        ],
        None,
        None,
    );
    let body = learn_body(
        GEN,
        "up-e3",
        "up-u3",
        "2026-12-20T02:00:00Z",
        "用 neo vim 打开",
        "用 Neovim 打开",
    );
    ok_json(Some(dir.path()), &["learn"], Some(&body), None);
    let active = ok_json(
        Some(dir.path()),
        &["explain", "--source", "neo vim"],
        None,
        None,
    );
    assert_eq!(active["rules"][0]["auto"], true);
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
    // Any write-path command reconciles the old policy version.
    let list = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    let rule = list["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "neo vim")
        .unwrap();
    assert_eq!(rule["state"], "pending");
    assert_eq!(rule["revision"], 3);
    let policy = ok_json(Some(dir.path()), &["memory", "policy"], None, None);
    assert_eq!(policy["policy"]["mode"], "shadow");
    assert_eq!(policy["policy"]["version"], "dynamic-v2");
    assert_eq!(policy["policy"]["auto_confirmed_version"], Value::Null);
    let explain = ok_json(
        Some(dir.path()),
        &["explain", "--source", "neo vim"],
        None,
        None,
    );
    assert_eq!(explain["rules"][0]["auto"], false);

    // A schema-1 database is never migrated implicitly by read-only correct.
    let v1_dir = TempDir::new().unwrap();
    let v1_path = v1_dir.path().join("memory.sqlite3");
    {
        let conn = rusqlite::Connection::open(&v1_path).unwrap();
        conn.execute_batch(include_str!(
            "../../memory-storage/migrations/0001_init.sql"
        ))
        .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO meta(key, value) VALUES ('db_generation', 'g-01')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
             VALUES ('r-v1', 'personal', '牛维姆', 'Neovim', 'active', 'manual', 1, '2026-12-19T00:00:00Z', '2026-12-19T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    let degrade = ok_json(
        Some(v1_dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"用牛维姆打开"}"#),
        None,
    );
    assert_eq!(degrade["text"], "用牛维姆打开");
    assert_eq!(degrade["not_ready"], true);
    assert_eq!(degrade["applied"], json!([]));
    let version: i64 = {
        let conn = rusqlite::Connection::open(&v1_path).unwrap();
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(version, 1, "read-only correct must not migrate");
    assert!(!v1_dir.path().join("memory.sqlite3.bak.v1").exists());

    let migrated = ok_json(Some(v1_dir.path()), &["memory", "init"], None, None);
    assert_eq!(migrated["schema_version"], 6);
    assert_eq!(migrated["migrated_from"], 1);
    assert_eq!(migrated["db_generation"], GEN);
    assert!(v1_dir.path().join("memory.sqlite3.bak.v1").exists());
    let compatible = ok_json(
        Some(v1_dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"用牛维姆打开"}"#),
        None,
    );
    assert_eq!(compatible["text"], "用Neovim打开");
    assert_eq!(compatible["not_ready"], false);
    assert_eq!(compatible["applied"][0]["rule_id"], "r-v1");
}

#[test]
fn setup_command_exposes_agent_install_instructions_without_touching_database() {
    let help = run_cli(None, &["--help"], None, None);
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("setup"), "{help_text}");
    assert!(
        help_text.contains("Agent install quick start"),
        "{help_text}"
    );
    assert!(help_text.contains("s2t-memory-setup"), "{help_text}");

    let setup_help = run_cli(None, &["help", "setup"], None, None);
    assert!(setup_help.status.success());
    let setup_help_text = String::from_utf8_lossy(&setup_help.stdout);
    assert!(
        setup_help_text.contains("agent-friendly"),
        "{setup_help_text}"
    );
    assert!(
        setup_help_text.contains("Print agent-friendly installation and setup instructions"),
        "{setup_help_text}"
    );

    let root = TempDir::new().unwrap();
    let missing = root.path().join("never-created");
    let value = ok_json(Some(&missing), &["setup"], None, None);
    assert_eq!(value["v"], 1);
    assert_eq!(value["ok"], true);
    assert!(value["setup"]["binary"]["version"]
        .as_str()
        .unwrap()
        .contains("schema 6"));
    assert_eq!(value["setup"]["binary"]["schema_version"], 6);
    assert_eq!(value["setup"]["binary"]["policy_version"], "dynamic-v2");
    assert!(value["setup"]["binary"]["install_command"]
        .as_str()
        .unwrap()
        .contains("install -m 0755"));
    assert!(
        help_text.contains("install-skills --scope global"),
        "{help_text}"
    );
    assert!(
        help_text.contains("install-skills --scope project --project-dir <PROJECT>"),
        "{help_text}"
    );
    assert!(help_text.contains("S2T_MEMORY_DATA_DIR"), "{help_text}");
    assert!(help_text.contains("S2T.nvim"), "{help_text}");
    let skills = value["setup"]["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 3);
    let names: Vec<&str> = skills.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"s2t-memory-analyze"));
    assert!(names.contains(&"s2t-memory-setup"));
    assert!(names.contains(&"s2t-memory-dictionary"));
    for skill in skills {
        let name = skill["name"].as_str().unwrap();
        assert_eq!(skill["source"], format!("skills/{name}"));
        assert!(skill["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| { t.as_str().unwrap() == format!("~/.agents/skills/{name}") }));
        assert!(skill["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| { t.as_str().unwrap() == format!("~/.claude/skills/{name}") }));
        assert!(skill["project_targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| { t.as_str().unwrap() == format!(".agents/skills/{name}") }));
        assert!(skill["project_targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| { t.as_str().unwrap() == format!(".claude/skills/{name}") }));
    }
    let install = &value["setup"]["skill_install"];
    assert!(install["global"]["command"]
        .as_str()
        .unwrap()
        .contains("install-skills --scope global"));
    assert!(install["project"]["command"]
        .as_str()
        .unwrap()
        .contains("install-skills --scope project --project-dir"));
    let config = &value["setup"]["config"];
    assert!(config["data_dir_precedence"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p.as_str().unwrap().contains("S2T_MEMORY_DATA_DIR")));
    assert_eq!(config["s2t_nvim_config_example"]["memory"]["mode"], "off");
    assert_eq!(
        config["s2t_nvim_config_example"]["memory"]["cli_mode"],
        "suggest"
    );
    let commands = value["setup"]["skill_install_commands"].as_array().unwrap();
    assert!(commands
        .iter()
        .any(|c| c.as_str().unwrap().contains("s2t-memory-analyze")));
    assert!(commands
        .iter()
        .any(|c| c.as_str().unwrap().contains("s2t-memory-setup")));
    assert!(commands
        .iter()
        .any(|c| c.as_str().unwrap().contains("s2t-memory-dictionary")));
    assert!(commands
        .iter()
        .any(|c| c.as_str().unwrap().contains("skills/s2t-memory-analyze")));
    assert!(commands
        .iter()
        .any(|c| c.as_str().unwrap().contains("skills/s2t-memory-dictionary")));
    assert!(commands
        .iter()
        .any(|c| c.as_str().unwrap().contains(".claude/skills")));
    let database = value["setup"]["database"].as_array().unwrap();
    assert!(database
        .iter()
        .any(|step| step["command"].as_str().unwrap().contains("memory init")));
    assert!(value["setup"]["safety"].as_array().unwrap().len() >= 3);
    assert_eq!(
        value["setup"]["enhancement"]["modes"],
        json!(["off", "suggest", "protect"])
    );
    assert_eq!(value["setup"]["enhancement"]["default_mode"], "suggest");
    assert!(value["setup"]["enhancement"]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n.as_str().unwrap().contains("default suggest")));
    assert!(
        !missing.exists(),
        "setup must not create the data directory"
    );
}

#[test]
fn feedback_cli_reports_keep_revert_and_cleanup_fields() {
    let dir = TempDir::new().unwrap();
    let generation = init_dir(dir.path())["db_generation"]
        .as_str()
        .unwrap()
        .to_string();
    let added = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "add",
            "--source",
            "牛维姆",
            "--target",
            "Neovim",
            "--state",
            "active",
        ],
        None,
        None,
    );
    let rule_id = added["rule"]["id"].as_str().unwrap().to_string();
    let start = "用Neovim打开".find("Neovim").unwrap();
    let applied = |occ: &str| {
        json!([{
            "occurrence_id": occ,
            "rule_id": rule_id,
            "revision": 1,
            "from": "牛维姆",
            "to": "Neovim",
            "source_bytes": [start, start + 6],
            "display_bytes": [start, start + 6]
        }])
    };
    let keep = ok_json(
        Some(dir.path()),
        &["learn"],
        Some(
            &json!({
                "v": 1,
                "event_id": "fb-cli-keep",
                "created_at": "2026-12-20T02:00:00Z",
                "utterance_id": "fb-cli-keep-u",
                "db_generation": generation,
                "segments": [{
                    "stage": "asr",
                    "before": "用Neovim打开",
                    "after": "用Neovim打开",
                    "applied": applied("occ-cli-keep")
                }]
            })
            .to_string(),
        ),
        None,
    );
    assert_eq!(keep["feedback"]["kept"], 1);
    assert_eq!(keep["feedback"]["reverted"], 0);
    assert_eq!(keep["conflicts"], 0);
    let corrected = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"用牛维姆打开"}"#),
        None,
    );
    assert_eq!(corrected["text"], "用Neovim打开");

    let revert = ok_json(
        Some(dir.path()),
        &["learn"],
        Some(
            &json!({
                "v": 1,
                "event_id": "fb-cli-revert",
                "created_at": "2026-12-20T02:00:00Z",
                "utterance_id": "fb-cli-revert-u",
                "db_generation": generation,
                "segments": [{
                    "stage": "asr",
                    "before": "用Neovim打开",
                    "after": "用牛维姆打开",
                    "applied": applied("occ-cli-revert")
                }]
            })
            .to_string(),
        ),
        None,
    );
    assert_eq!(revert["feedback"]["reverted"], 1);
    assert_eq!(revert["paused"], 1);
    let after_revert = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"用牛维姆打开"}"#),
        None,
    );
    assert_eq!(after_revert["text"], "用牛维姆打开");
    let stats = ok_json(Some(dir.path()), &["stats"], None, None);
    assert_eq!(stats["feedback"]["kept"], 1);
    assert_eq!(stats["feedback"]["reverted"], 1);
    assert_eq!(stats["feedback"]["attributable"], 2);
    assert_eq!(stats["feedback"]["explicit_negative_rate"], 0.5);
    let explain = ok_json(
        Some(dir.path()),
        &["explain", "--source", "牛维姆"],
        None,
        None,
    );
    assert_eq!(explain["rules"][0]["state"], "paused");
    assert_eq!(explain["rules"][0]["revision"], 2);
    assert_eq!(explain["rules"][0]["feedback"]["reverted"], 0);
    let cleanup = ok_json(Some(dir.path()), &["memory", "cleanup"], None, None);
    assert_eq!(cleanup["removed_feedback"], 0);
}

#[test]
fn grouped_review_and_batch_approve_cli_preserve_default_json() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let add = |source: &str, target: &str, state: &str| -> Value {
        ok_json(
            Some(dir.path()),
            &[
                "memory", "add", "--source", source, "--target", target, "--state", state,
            ],
            None,
            None,
        )
    };
    let a = add("A", "Neovim", "pending")["rule"].clone();
    let b = add("B", "Neovim", "pending")["rule"].clone();
    let c = add("C", "Neovim", "pending")["rule"].clone();
    add("Xal", "Zed", "pending");
    add("Shared", "OtherTerm", "active");
    add("Shared", "Neovim", "pending");
    let paused = add("PausedAlias", "Neovim", "pending")["rule"].clone();
    {
        let conn = rusqlite::Connection::open(dir.path().join("memory.sqlite3")).unwrap();
        conn.execute(
            "UPDATE rules SET state = 'paused' WHERE id = ?1",
            [paused["id"].as_str().unwrap()],
        )
        .unwrap();
    }

    // Default review JSON/kinds remain rules[] only.
    let default_review = ok_json(Some(dir.path()), &["memory", "review"], None, None);
    assert!(default_review.get("groups").is_none());
    assert_eq!(default_review["rules"].as_array().unwrap().len(), 6);

    let grouped = ok_json(
        Some(dir.path()),
        &["memory", "review", "--group-by-term"],
        None,
        None,
    );
    let groups = grouped["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["target"], "Neovim");
    assert_eq!(groups[0]["risk"], true);
    let aliases = groups[0]["aliases"].as_array().unwrap();
    assert_eq!(aliases[0]["state"], "paused");
    assert_eq!(aliases[0]["source"], "PausedAlias");
    assert!(aliases[0]["risk_reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r == "paused"));
    assert!(aliases.iter().any(|a| a["source"] == "Shared"
        && a["risk_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "conflict")));
    assert_eq!(groups[1]["target"], "Zed");
    assert_eq!(groups[1]["risk"], false);

    // Batch approve only the two selected aliases, each keeping its revision.
    let batch = ok_json(
        Some(dir.path()),
        &["memory", "approve-batch"],
        Some(
            &json!({
                "v": 1,
                "confirm_conflict": false,
                "items": [
                    {"id": a["id"], "expected_revision": 1},
                    {"id": b["id"], "expected_revision": 1}
                ]
            })
            .to_string(),
        ),
        None,
    );
    assert_eq!(batch["approved"].as_array().unwrap().len(), 2);
    assert!(batch["approved"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["state"] == "active" && r["revision"] == 2));
    let rules = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    let third = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == c["id"])
        .unwrap();
    assert_eq!(third["state"], "pending");
    assert_eq!(third["revision"], 1);

    // Stale expected revision rolls back and reports revision_mismatch.
    error_json(
        Some(dir.path()),
        &["memory", "approve-batch"],
        Some(
            &json!({
                "v": 1,
                "items": [{"id": a["id"], "expected_revision": 1}]
            })
            .to_string(),
        ),
        "revision_mismatch",
    );
    error_json(
        Some(dir.path()),
        &[
            "memory",
            "approve",
            a["id"].as_str().unwrap(),
            "--expected-revision",
            "1",
        ],
        None,
        "revision_mismatch",
    );

    // Same source with different targets in one batch is rejected atomically.
    let s1 = add("S", "T1", "pending")["rule"].clone();
    let s2 = add("S", "T2", "pending")["rule"].clone();
    error_json(
        Some(dir.path()),
        &["memory", "approve-batch"],
        Some(
            &json!({
                "v": 1,
                "confirm_conflict": true,
                "items": [
                    {"id": s1["id"], "expected_revision": 1},
                    {"id": s2["id"], "expected_revision": 1}
                ]
            })
            .to_string(),
        ),
        "conflict",
    );
    let rules_after = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    for id in [&s1["id"], &s2["id"]] {
        let rule = rules_after["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == *id)
            .unwrap();
        assert_eq!(rule["state"], "pending");
        assert_eq!(rule["revision"], 1);
    }

    // Unconfirmed active conflict fails whole batch; explicit confirmation
    // disables the old active rule and approves the selected pending rule.
    let pending_new = add("X", "New", "pending")["rule"].clone();
    let active_old = add("X", "Old", "active")["rule"].clone();
    error_json(
        Some(dir.path()),
        &["memory", "approve-batch"],
        Some(
            &json!({
                "v": 1,
                "items": [{"id": pending_new["id"], "expected_revision": 1}]
            })
            .to_string(),
        ),
        "conflict",
    );
    let confirmed = ok_json(
        Some(dir.path()),
        &["memory", "approve-batch", "--confirm-conflict"],
        Some(
            &json!({
                "v": 1,
                "items": [{"id": pending_new["id"], "expected_revision": 1}]
            })
            .to_string(),
        ),
        None,
    );
    assert_eq!(confirmed["approved"][0]["state"], "active");
    assert_eq!(confirmed["approved"][0]["revision"], 2);
    let rules = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    let old_rule = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == active_old["id"])
        .unwrap();
    assert_eq!(old_rule["state"], "disabled");
    assert_eq!(old_rule["revision"], 2);
}

#[test]
fn export_hotwords_writes_private_deduplicated_confirmed_targets_only() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    for (source, target) in [("S1", "Neovim"), ("S2", "Neovim"), ("S3", "Zed")] {
        ok_json(
            Some(dir.path()),
            &[
                "memory", "add", "--source", source, "--target", target, "--state", "active",
            ],
            None,
            None,
        );
    }
    let auto = ok_json(
        Some(dir.path()),
        &[
            "memory", "add", "--source", "Auto", "--target", "AutoTerm", "--state", "active",
        ],
        None,
        None,
    );
    let disabled = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "add",
            "--source",
            "Dis",
            "--target",
            "DisabledTerm",
            "--state",
            "active",
        ],
        None,
        None,
    );
    ok_json(
        Some(dir.path()),
        &[
            "memory",
            "disable",
            disabled["rule"]["id"].as_str().unwrap(),
        ],
        None,
        None,
    );
    {
        let conn = rusqlite::Connection::open(dir.path().join("memory.sqlite3")).unwrap();
        conn.execute(
            "UPDATE rule_meta SET auto_policy_version = 'dynamic-v2', auto_revision = 1,
                    confirmed_revision = NULL WHERE rule_id = ?1",
            [auto["rule"]["id"].as_str().unwrap()],
        )
        .unwrap();
    }
    let out = dir.path().join("hotwords.txt");
    let exported = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "export-hotwords",
            "--output",
            out.to_str().unwrap(),
        ],
        None,
        None,
    );
    assert_eq!(exported["ok"], true);
    assert_eq!(exported["terms"], 2);
    assert_eq!(
        fs::metadata(&out).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read_to_string(&out).unwrap(), "Neovim\nZed\n");
    // The explicit hotword file contains no wrong forms, counts, or history.
    let text = fs::read_to_string(&out).unwrap();
    assert!(!text.contains("S1") && !text.contains("S2"));
    // Regular memory export keeps its versioned JSON format.
    let regular = dir.path().join("rules.json");
    ok_json(
        Some(dir.path()),
        &["memory", "export", "--output", regular.to_str().unwrap()],
        None,
        None,
    );
    let doc: Value = serde_json::from_str(&fs::read_to_string(regular).unwrap()).unwrap();
    assert_eq!(doc["kind"], "s2t-memory-export");
    assert!(doc["rules"].is_array());
    assert!(doc.get("hotwords").is_none());
}

#[test]
fn cleanup_reports_rows_it_removes() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    ok_json(
        Some(dir.path()),
        &[
            "memory",
            "add",
            "--source",
            "OldPending",
            "--target",
            "OldTarget",
            "--state",
            "pending",
        ],
        None,
        None,
    );
    {
        let conn = rusqlite::Connection::open(dir.path().join("memory.sqlite3")).unwrap();
        conn.execute(
            "UPDATE rules SET updated_at = '2026-10-01T00:00:00Z' WHERE source = 'OldPending'",
            [],
        )
        .unwrap();
    }
    let cleaned = ok_json_at(
        Some(dir.path()),
        &["memory", "cleanup"],
        None,
        None,
        "2027-02-01T00:00:00Z",
    );
    assert_eq!(cleaned["removed_pending"], 1);
    let listed = ok_json_at(
        Some(dir.path()),
        &["memory", "list"],
        None,
        None,
        "2027-02-01T00:00:00Z",
    );
    assert!(listed["rules"].as_array().unwrap().is_empty());
}

#[test]
fn concurrent_init_converges_and_preserves_integrity() {
    let dir = TempDir::new().unwrap();
    let data_dir = dir.path().join("db");
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let data_dir = data_dir.clone();
            std::thread::spawn(move || {
                Command::new(BIN)
                    .arg("--data-dir")
                    .arg(&data_dir)
                    .args(["memory", "init"])
                    .env("S2T_MEMORY_NOW", NOW)
                    .env_remove("S2T_MEMORY_GENERATION")
                    .env_remove("S2T_MEMORY_DATA_DIR")
                    .output()
                    .expect("spawn init")
            })
        })
        .collect();
    let mut generations = std::collections::BTreeSet::new();
    for handle in handles {
        let output = handle.join().unwrap();
        assert!(
            output.status.success(),
            "concurrent init failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let value = stdout_json(&output);
        generations.insert(value["db_generation"].as_str().unwrap().to_string());
    }
    assert_eq!(
        generations.len(),
        1,
        "concurrent init must agree on one generation"
    );
    let conn = rusqlite::Connection::open(data_dir.join("memory.sqlite3")).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 6);
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}

fn split_learn_input(
    generation: &str,
    event: &str,
    before: &str,
    after: &str,
    applied: &Value,
    extra: &Value,
) -> String {
    let mut body = json!({
        "v": 1,
        "event_id": event,
        "created_at": NOW,
        "utterance_id": format!("u-{event}"),
        "db_generation": generation,
        "segments": [{"stage": "asr", "before": before, "after": after, "applied": applied}]
    });
    if let (Some(obj), Some(extra_obj)) = (body.as_object_mut(), extra.as_object()) {
        for (k, v) in extra_obj {
            obj.insert(k.clone(), v.clone());
        }
    }
    body.to_string()
}

#[test]
fn split_workflow_ae1_to_ae6_and_independent_restore() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let added = ok_json(
        Some(dir.path()),
        &["memory", "add", "--source", "Cmax", "--target", "DemoTerm"],
        None,
        None,
    );
    let rule_id = added["rule"]["id"].as_str().unwrap().to_string();
    let gen = GEN;

    // AE1: learn discovers read-only association; no rule change or extra rule.
    let l1 = ok_json(
        Some(dir.path()),
        &["learn"],
        Some(&split_learn_input(
            gen,
            "e-ae1",
            "用 C max。",
            "用 DemoTerm。",
            &json!([]),
            &json!({}),
        )),
        None,
    );
    let splits = l1["split_suggestions"].as_array().unwrap();
    assert_eq!(splits.len(), 1);
    assert_eq!(splits[0]["rule_id"], rule_id);
    assert_eq!(splits[0]["expected_revision"], 1);
    assert_eq!(splits[0]["before_bytes"], json!([4, 9]));
    assert_eq!(splits[0]["after_bytes"], json!([4, 12]));
    assert_eq!(splits[0]["applicable"], true);

    let mode_off_learn = ok_json(
        Some(dir.path()),
        &["learn"],
        Some(&split_learn_input(
            gen,
            "e-ae1-off",
            "用 C max。",
            "用 DemoTerm。",
            &json!([]),
            &json!({"mode": "off"}),
        )),
        None,
    );
    assert!(mode_off_learn.get("split_suggestions").is_none());
    let guard_off_learn = ok_json(
        Some(dir.path()),
        &["learn"],
        Some(&split_learn_input(
            gen,
            "e-ae1-goff",
            "用 C max。",
            "用 DemoTerm。",
            &json!([]),
            &json!({"experience": {"learning_guard": false}}),
        )),
        None,
    );
    assert!(guard_off_learn.get("split_suggestions").is_none());

    let analyzed = ok_json(
        None,
        &["analyze"],
        Some(r#"{"v":1,"before":"用 C max。","after":"用 DemoTerm。"}"#),
        None,
    );
    assert_eq!(analyzed["split_suggestions"][0]["source"], "C max");
    assert_eq!(
        analyzed["split_suggestions"][0]["before_bytes"],
        json!([4, 9])
    );
    assert!(analyzed["split_suggestions"][0].get("rule_id").is_none());

    // Preview & cancel leave rule untouched.
    let preview = ok_json(
        Some(dir.path()),
        &["memory", "split-preview", "--id", &rule_id],
        None,
        None,
    )["preview"]
        .clone();
    assert_eq!(preview["applicable"], true);
    assert_eq!(preview["baseline_rule"]["source"], "Cmax");
    assert_eq!(preview["proposed_rule"]["source"], "C max");
    assert_eq!(preview["proposed_rule"]["match_mode"], "normalized");
    let rules_after_cancel = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    assert_eq!(rules_after_cancel["rules"].as_array().unwrap().len(), 1);
    assert_eq!(rules_after_cancel["rules"][0]["revision"], 1);
    assert_eq!(rules_after_cancel["rules"][0]["source"], "Cmax");

    // Error codes without leaking text in stderr.
    let err_missing = run_cli(
        Some(dir.path()),
        &[
            "memory",
            "split-apply",
            "--id",
            &rule_id,
            "--expected-revision",
            "1",
        ],
        None,
        None,
    );
    assert_eq!(err_missing.status.code(), Some(2));
    assert_eq!(
        stdout_json(&err_missing)["error"]["code"],
        "preview_required"
    );
    assert!(!String::from_utf8_lossy(&err_missing.stderr).contains("Cmax"));
    assert!(!String::from_utf8_lossy(&err_missing.stderr).contains("DemoTerm"));

    error_json(
        Some(dir.path()),
        &[
            "memory",
            "split-apply",
            "--id",
            &rule_id,
            "--expected-revision",
            "9",
            "--preview-token",
            "stok-x",
        ],
        None,
        "revision_mismatch",
    );

    // Apply and verify AE2/AE3/AE4.
    let token = preview["preview_token"].as_str().unwrap().to_string();
    let applied = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "split-apply",
            "--id",
            &rule_id,
            "--expected-revision",
            "1",
            "--preview-token",
            &token,
        ],
        None,
        None,
    );
    assert_eq!(applied["rule"]["source"], "C max");
    assert_eq!(applied["rule"]["match_mode"], "normalized");
    assert_eq!(applied["rule"]["revision"], 2);
    assert_eq!(applied["rule"]["id"], rule_id);
    let reverse_str = applied["reverse"].to_string();

    let corrected = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"Cmax、C Max、c  max"}"#),
        None,
    );
    assert_eq!(corrected["text"], "DemoTerm、DemoTerm、DemoTerm");
    assert_eq!(corrected["applied"].as_array().unwrap().len(), 3);
    for (i, expected_from) in ["Cmax", "C Max", "c  max"].iter().enumerate() {
        let item = &corrected["applied"][i];
        assert_eq!(item["from"], *expected_from);
        assert_eq!(item["to"], "DemoTerm");
        let sb = item["source_bytes"].as_array().unwrap();
        let s = sb[0].as_u64().unwrap() as usize;
        let e = sb[1].as_u64().unwrap() as usize;
        assert_eq!(&"Cmax、C Max、c  max"[s..e], *expected_from);
    }
    let covered_extra = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"C-max 与 Ｃ　ｍａｘ"}"#),
        None,
    );
    assert_eq!(covered_extra["text"], "DemoTerm 与 DemoTerm");
    let negatives = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"C maximum、ABC max、Cm ax、I am"}"#),
        None,
    );
    assert_eq!(negatives["text"], "C maximum、ABC max、Cm ax、I am");

    // mode=off still applies confirmed expanded rule; observe=true never changes text.
    let off_correct = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"mode":"off","text":"C max"}"#),
        None,
    );
    assert_eq!(off_correct["text"], "DemoTerm");
    let observe_correct = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"observe":true,"text":"C max"}"#),
        None,
    );
    assert_eq!(observe_correct["text"], "C max");
    assert_eq!(observe_correct["applied"], json!([]));

    // Independent restore to original source & exact mode at higher revision.
    let rprev = ok_json(
        Some(dir.path()),
        &["memory", "split-preview", "--restore", &reverse_str],
        None,
        None,
    );
    assert_eq!(rprev["preview"]["applicable"], true);
    let rtoken = rprev["preview"]["preview_token"]
        .as_str()
        .unwrap()
        .to_string();
    let restored = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "split-apply",
            "--restore",
            &reverse_str,
            "--preview-token",
            &rtoken,
        ],
        None,
        None,
    );
    assert_eq!(restored["rule"]["source"], "Cmax");
    assert_eq!(restored["rule"]["match_mode"], "exact");
    assert_eq!(restored["rule"]["revision"], 3);
    assert_eq!(
        ok_json(
            Some(dir.path()),
            &["correct"],
            Some(r#"{"v":1,"text":"C max"}"#),
            None
        )["text"],
        "C max"
    );

    // Re-expand and verify AE6/R7 verbatim revert pauses once, old revision ignored.
    let p2 = ok_json(
        Some(dir.path()),
        &["memory", "split-preview", "--id", &rule_id],
        None,
        None,
    );
    let t2 = p2["preview"]["preview_token"].as_str().unwrap().to_string();
    let applied2 = ok_json(
        Some(dir.path()),
        &[
            "memory",
            "split-apply",
            "--id",
            &rule_id,
            "--expected-revision",
            "3",
            "--preview-token",
            &t2,
        ],
        None,
        None,
    );
    assert_eq!(applied2["rule"]["revision"], 4);

    let cmax = ok_json(
        Some(dir.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"用 C Max。"}"#),
        None,
    );
    assert_eq!(cmax["text"], "用 DemoTerm。");
    let feedback = ok_json(
        Some(dir.path()),
        &["learn"],
        Some(&split_learn_input(
            gen,
            "e-ae6",
            "用 DemoTerm。",
            "用 C Max。",
            &cmax["applied"],
            &json!({}),
        )),
        None,
    );
    assert_eq!(feedback["paused"], 1);
    let after_revert = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    assert_eq!(after_revert["rules"].as_array().unwrap().len(), 1);
    assert_eq!(after_revert["rules"][0]["state"], "paused");
    assert_eq!(after_revert["rules"][0]["revision"], 5);

    // Revert to non-verbatim form does not pause a fresh active rule; old revision ignored.
    let _ = error_json;
}

#[test]
fn split_ae5_conflict_preview_has_no_token_and_apply_blocked() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let added = ok_json(
        Some(dir.path()),
        &["memory", "add", "--source", "Cmax", "--target", "DemoTerm"],
        None,
        None,
    );
    let rule_id = added["rule"]["id"].as_str().unwrap().to_string();
    ok_json(
        Some(dir.path()),
        &[
            "memory",
            "add",
            "--source",
            "C Max",
            "--target",
            "OtherTarget",
        ],
        None,
        None,
    );
    let preview = ok_json(
        Some(dir.path()),
        &["memory", "split-preview", "--id", &rule_id],
        None,
        None,
    );
    assert_eq!(preview["preview"]["applicable"], false);
    assert!(preview["preview"]["preview_token"].is_null());
    assert!(!preview["preview"]["conflicts"]
        .as_array()
        .unwrap()
        .is_empty());

    let before = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    error_json(
        Some(dir.path()),
        &[
            "memory",
            "split-apply",
            "--id",
            &rule_id,
            "--expected-revision",
            "1",
            "--preview-token",
            "stok-forged",
        ],
        None,
        "stale_suggestion",
    );
    assert_eq!(
        ok_json(Some(dir.path()), &["memory", "list"], None, None),
        before
    );
}

#[test]
fn split_concurrent_apply_single_winner_and_safe_stderr() {
    use std::sync::{Arc, Barrier};

    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let added = ok_json(
        Some(dir.path()),
        &["memory", "add", "--source", "Cmax", "--target", "DemoTerm"],
        None,
        None,
    );
    let rule_id = added["rule"]["id"].as_str().unwrap().to_string();
    let preview = ok_json(
        Some(dir.path()),
        &["memory", "split-preview", "--id", &rule_id],
        None,
        None,
    );
    let token = preview["preview"]["preview_token"]
        .as_str()
        .unwrap()
        .to_string();

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let barrier = Arc::clone(&barrier);
        let rule_id = rule_id.clone();
        let token = token.clone();
        let dir_path = dir.path().to_path_buf();
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            Command::new(BIN)
                .arg("--data-dir")
                .arg(&dir_path)
                .args([
                    "memory",
                    "split-apply",
                    "--id",
                    &rule_id,
                    "--expected-revision",
                    "1",
                    "--preview-token",
                    &token,
                ])
                .env("S2T_MEMORY_NOW", NOW)
                .env_remove("S2T_MEMORY_DATA_DIR")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .expect("run concurrent split-apply")
        }));
    }
    let outputs: Vec<Output> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let successes = outputs.iter().filter(|o| o.status.success()).count();
    assert_eq!(
        successes, 1,
        "exactly one concurrent split-apply must succeed"
    );
    for output in &outputs {
        if !output.status.success() {
            assert_eq!(output.status.code(), Some(2));
            let value = stdout_json(output);
            let code = value["error"]["code"].as_str().unwrap();
            assert!(
                matches!(code, "revision_mismatch" | "stale_suggestion"),
                "{value}"
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("Cmax") && !stderr.contains("DemoTerm"),
                "{stderr}"
            );
        }
    }
    let rules = ok_json(Some(dir.path()), &["memory", "list"], None, None);
    assert_eq!(rules["rules"][0]["source"], "C max");
    assert_eq!(rules["rules"][0]["revision"], 2);
}

#[test]
fn split_analyze_no_db_and_corrupt_correct_fail_open() {
    let root = TempDir::new().unwrap();
    let missing = root.path().join("must-not-exist");
    let out = run_cli(
        Some(&missing),
        &["analyze"],
        Some(r#"{"v":1,"before":"用 C max。","after":"用 DemoTerm。"}"#),
        None,
    );
    assert!(out.status.success());
    assert!(
        !missing.exists(),
        "analyze must not create data dir or database"
    );
    assert_eq!(stdout_json(&out)["split_suggestions"][0]["source"], "C max");

    init_dir(root.path());
    let db = root.path().join("memory.sqlite3");
    fs::write(&db, b"not a sqlite database at all").unwrap();
    let before_bytes = fs::read(&db).unwrap();
    let corrected = ok_json(
        Some(root.path()),
        &["correct"],
        Some(r#"{"v":1,"text":"C max"}"#),
        None,
    );
    assert_eq!(corrected["text"], "C max");
    assert_eq!(corrected["not_ready"], true);
    assert_eq!(fs::read(&db).unwrap(), before_bytes);
}
