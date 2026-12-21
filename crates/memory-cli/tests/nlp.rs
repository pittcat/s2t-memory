use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_s2t-memory");
const NOW: &str = "2026-12-20T02:01:00Z";
const CREATED_AT: &str = "2026-12-20T02:00:00Z";
const GEN: &str = "g-cli-test";

fn run_cli(
    data_dir: Option<&Path>,
    resources: Option<&Path>,
    args: &[&str],
    input: Option<&str>,
) -> Output {
    let mut command = Command::new(BIN);
    if let Some(dir) = data_dir {
        command.arg("--data-dir").arg(dir);
    }
    if let Some(dir) = resources {
        command.arg("--resources-dir").arg(dir);
    }
    command.args(args);
    command
        .env("S2T_MEMORY_NOW", NOW)
        .env("S2T_MEMORY_GENERATION", GEN)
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
        stdin.write_all(text.as_bytes()).expect("write request");
    }
    child.wait_with_output().expect("wait s2t-memory")
}

fn parse_json(output: &Output) -> Value {
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(text.trim()).unwrap_or_else(|err| {
        panic!(
            "stdout not one JSON object: {err}: {text:?}; stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn ok(dir: &Path, args: &[&str], input: Option<&str>) -> Value {
    let output = run_cli(Some(dir), None, args, input);
    assert!(
        output.status.success(),
        "args={args:?} status={:?} stdout={} stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_json(&output)
}

fn error(dir: &Path, args: &[&str], input: Option<&str>, code: &str) -> Value {
    let output = run_cli(Some(dir), None, args, input);
    assert_eq!(output.status.code(), Some(2), "args={args:?}");
    let value = parse_json(&output);
    assert_eq!(value["error"]["code"], code);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(code),
        "stderr names only stable code"
    );
    value
}

fn init_dir(dir: &Path) -> Value {
    let value = ok(dir, &["memory", "init"], None);
    assert_eq!(value["v"], 1);
    assert_eq!(value["protocol_version"], 1);
    assert_eq!(value["schema_version"], 4);
    assert_eq!(value["db_generation"], GEN);
    value
}

fn add_rule(dir: &Path, source: &str, target: &str, state: &str) -> String {
    let value = ok(
        dir,
        &[
            "memory", "add", "--source", source, "--target", target, "--state", state,
        ],
        None,
    );
    value["rule"]["id"].as_str().unwrap().to_string()
}

fn correct(dir: &Path, mode: &str, text: &str) -> Value {
    let input = json!({"v": 1, "mode": mode, "text": text}).to_string();
    ok(dir, &["correct"], Some(&input))
}

fn learn_input(mode: &str, event: &str, before: &str, after: &str, applied: Value) -> String {
    json!({
        "v": 1,
        "mode": mode,
        "event_id": event,
        "created_at": CREATED_AT,
        "utterance_id": format!("{event}-u"),
        "db_generation": GEN,
        "segments": [{
            "stage": "asr",
            "before": before,
            "after": after,
            "applied": applied,
        }]
    })
    .to_string()
}

fn confirm(dir: &Path, body: Value) -> Value {
    ok(dir, &["memory", "confirm"], Some(&body.to_string()))
}

fn confirm_error(dir: &Path, body: Value, code: &str) {
    error(dir, &["memory", "confirm"], Some(&body.to_string()), code);
}

fn rule_count(dir: &Path) -> i64 {
    let conn = rusqlite::Connection::open(dir.join("memory.sqlite3")).unwrap();
    conn.query_row("SELECT COUNT(*) FROM rules", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn version_mode_contract_and_unknown_version_rejection() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let version = Command::new(BIN).arg("--version").output().unwrap();
    assert!(String::from_utf8_lossy(&version.stdout).contains("protocol 1, schema 4"));

    let bad = run_cli(
        Some(dir.path()),
        None,
        &["correct"],
        Some(r#"{"v":2,"mode":"off","text":"x"}"#),
    );
    assert_eq!(bad.status.code(), Some(2));
    assert_eq!(parse_json(&bad)["error"]["code"], "version_mismatch");

    // mode is optional and defaults to suggest.
    let omitted = ok(dir.path(), &["correct"], Some(r#"{"v":1,"text":"x"}"#));
    assert_eq!(omitted["mode"], "suggest");
    assert_eq!(omitted["enhancement"], "available");

    error(
        dir.path(),
        &["correct"],
        Some(r#"{"v":1,"mode":"bogus","text":"x"}"#),
        "invalid_request",
    );
    error(
        dir.path(),
        &["analyze"],
        Some(r#"{"v":1,"mode":"bogus","before":"a","after":"b"}"#),
        "invalid_request",
    );
    error(
        dir.path(),
        &["learn"],
        Some(
            &json!({
                "v":1,"mode":"bogus","event_id":"e","created_at":CREATED_AT,
                "utterance_id":"u","db_generation":GEN,"segments":[]
            })
            .to_string(),
        ),
        "invalid_request",
    );
}

#[test]
fn analyze_is_database_free_and_off_skips_lexicon() {
    let root = TempDir::new().unwrap();
    let missing_data = root.path().join("never-created-data");
    let missing_resources = root.path().join("missing-resources");
    let request = json!({
        "v": 1,
        "mode": "off",
        "before": "升级麦克OS系统",
        "after": "升级macOS系统",
        "applied": []
    })
    .to_string();
    let output = run_cli(
        Some(&missing_data),
        Some(&missing_resources),
        &["analyze"],
        Some(&request),
    );
    assert!(output.status.success());
    let value = parse_json(&output);
    assert_eq!(value["enhancement"], "off");
    assert!(!missing_data.exists(), "analyze must not create a database");

    let suggest = json!({
        "v": 1,
        "mode": "suggest",
        "before": "升级麦克OS系统",
        "after": "升级macOS系统",
        "applied": []
    })
    .to_string();
    let no_resource = run_cli(
        Some(&missing_data),
        Some(&missing_resources),
        &["analyze"],
        Some(&suggest),
    );
    assert!(no_resource.status.success());
    assert_eq!(parse_json(&no_resource)["enhancement"], "unavailable");

    let enhanced = ok(&missing_data, &["analyze"], Some(&suggest));
    assert_eq!(enhanced["enhancement"], "available");
    assert_eq!(enhanced["decisions"][0]["from"], "麦克OS");
    assert_eq!(enhanced["decisions"][0]["to"], "macOS");
    assert_eq!(enhanced["decisions"][0]["kind"], "candidate");
    assert!(!missing_data.exists());
}

#[test]
fn ae1_enhanced_learning_and_negative_replay() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let analysis = ok(
        dir.path(),
        &["analyze"],
        Some(
            &json!({
                "v":1,"mode":"suggest",
                "before":"升级麦克OS系统","after":"升级macOS系统","applied":[]
            })
            .to_string(),
        ),
    );
    assert_eq!(analysis["decisions"][0]["from"], "麦克OS");
    assert_eq!(analysis["decisions"][0]["to"], "macOS");

    let learn = ok(
        dir.path(),
        &["learn"],
        Some(&learn_input(
            "suggest",
            "ae1",
            "升级麦克OS系统",
            "升级macOS系统",
            json!([]),
        )),
    );
    assert_eq!(learn["enhancement"], "available");
    let enhanced = learn["enhanced_candidates"].as_array().unwrap();
    assert!(
        learn["candidates"].as_u64().unwrap() >= 1
            || enhanced
                .iter()
                .any(|c| c["source"] == "麦克OS" && c["target"] == "macOS")
    );
    let rules = ok(dir.path(), &["memory", "review"], None);
    let rule_id = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "麦克OS" && r["target"] == "macOS")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(dir.path(), &["memory", "approve", &rule_id], None);

    let output = correct(dir.path(), "off", "升级麦克OS系统和麦克风");
    assert_eq!(output["text"], "升级macOS系统和麦克风");
    assert_eq!(output["applied"].as_array().unwrap().len(), 1);
}

#[test]
fn ae2_boundary_learning_keeps_anchors() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let learn = ok(
        dir.path(),
        &["learn"],
        Some(&learn_input(
            "suggest",
            "ae2",
            "帮我在牛维姆里面安装插件",
            "帮我在Neovim里面安装插件",
            json!([]),
        )),
    );
    let candidates = learn["enhanced_candidates"].as_array().unwrap();
    assert!(
        learn["candidates"].as_u64().unwrap() >= 1
            || candidates
                .iter()
                .any(|c| c["source"] == "牛维姆" && c["target"] == "Neovim")
    );
    let rules = ok(dir.path(), &["memory", "list"], None);
    let arr = rules["rules"].as_array().unwrap();
    assert!(arr
        .iter()
        .any(|r| r["source"] == "牛维姆" && r["target"] == "Neovim"));
    assert!(!arr.iter().any(|r| {
        let source = r["source"].as_str().unwrap_or("");
        source.contains('在') || source.contains("里面")
    }));
}

#[test]
fn learn_returns_enhanced_candidate_when_exact_boundary_is_partial() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let mut request: Value = serde_json::from_str(&learn_input(
        "suggest",
        "enhanced-boundary",
        "在终端测试VS 科德的命令说明（测试教学006）。",
        "在终端测试VS Code的命令说明（测试教学006）。",
        json!([]),
    ))
    .unwrap();
    request["experience"] = json!({"learning_guard": false});
    let learn = ok(dir.path(), &["learn"], Some(&request.to_string()));
    assert_eq!(learn["enhancement"], "available");
    assert!(learn["enhanced_candidates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["source"] == "VS 科德" && c["target"] == "VS Code"));
}

#[test]
fn ae3_local_alias_evidence_never_creates_character_rule() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "牛维姆", "Neovim", "active");
    add_rule(dir.path(), "纽维姆", "Neovim", "active");
    let rules = ok(dir.path(), &["memory", "list"], None);
    let arr = rules["rules"].as_array().unwrap();
    assert!(!arr
        .iter()
        .any(|r| r["source"] == "牛" && r["target"] == "纽"));
    let suggestions = correct(dir.path(), "suggest", "配置牛和纽时");
    assert!(suggestions["suggestions"].as_array().unwrap().is_empty());
}

#[test]
fn ae4_context_support_and_neutral_abstention() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "马森", "Mason", "active");
    add_rule(dir.path(), "梅生", "Mason", "active");
    add_rule(dir.path(), "莱斯皮", "LSP", "active");
    let positive = correct(dir.path(), "suggest", "配置梅森和 LSP");
    let first = &positive["suggestions"][0];
    assert_eq!(first["source"], "梅森");
    assert_eq!(first["target"], "Mason");
    let negative = correct(dir.path(), "suggest", "梅森今天到家");
    assert!(negative["suggestions"].as_array().unwrap().is_empty());
}

#[test]
fn ae5_protect_intercepts_auto_only_and_preserves_manual_output() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let manual_id = add_rule(dir.path(), "麦克", "Mac", "active");
    let before = correct(dir.path(), "protect", "升级麦克风系统");
    assert_eq!(before["text"], "升级Mac风系统");
    assert!(!before["warnings"].as_array().unwrap().is_empty());
    assert!(before["interceptions"].as_array().unwrap().is_empty());
    assert_eq!(before["applied"][0]["rule_id"], manual_id);

    // Convert the same rule into a current-revision automatic rule.
    let conn = rusqlite::Connection::open(dir.path().join("memory.sqlite3")).unwrap();
    conn.execute(
        "UPDATE rule_meta SET confirmed_revision = NULL, auto_policy_version = 'dynamic-v1', auto_revision = 1 WHERE rule_id = ?1",
        [&manual_id],
    )
    .unwrap();
    drop(conn);
    let auto = correct(dir.path(), "protect", "升级麦克风系统");
    assert_eq!(auto["text"], "升级麦克风系统");
    assert!(auto["applied"].as_array().unwrap().is_empty());
    assert_eq!(auto["interceptions"].as_array().unwrap().len(), 1);
    assert!(auto["warnings"].as_array().unwrap().is_empty());

    let observe = ok(
        dir.path(),
        &["correct"],
        Some(r#"{"v":1,"mode":"protect","text":"用麦克","observe":true}"#),
    );
    assert_eq!(observe["text"], "用麦克");
    assert!(observe["applied"].as_array().unwrap().is_empty());
}

#[test]
fn ae6_commands_stay_protected_and_unsuggested() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let analysis = ok(
        dir.path(),
        &["analyze"],
        Some(
            &json!({
                "v":1,"mode":"suggest",
                "before":"安装牛维姆，执行 $ 牛维姆",
                "after":"安装Neovim，执行 $ Neovim",
                "applied":[]
            })
            .to_string(),
        ),
    );
    let pairs: Vec<(String, String)> = analysis["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["kind"] == "candidate")
        .map(|d| {
            (
                d["from"].as_str().unwrap_or("").to_string(),
                d["to"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    assert_eq!(pairs, vec![("牛维姆".to_string(), "Neovim".to_string())]);

    add_rule(dir.path(), "牛维姆", "Neovim", "active");
    let suggestions = correct(dir.path(), "suggest", "安装牛维姆，执行 $ 牛维姆");
    let text = "安装牛维姆，执行 $ 牛维姆";
    let second = text.rfind("牛维姆").unwrap();
    let command_span = (second, second + "牛维姆".len());
    assert!(!suggestions["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| {
            s["start"].as_u64().unwrap() as usize == command_span.0
                || s["end"].as_u64().unwrap() as usize > command_span.0
        }));
}

#[test]
fn ae7_revert_pauses_and_clear_rotates_generation() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "牛维姆", "Neovim", "active");
    let applied = correct(dir.path(), "off", "用牛维姆打开");
    assert_eq!(applied["text"], "用Neovim打开");
    let applied_refs = applied["applied"].clone();

    let revert = ok(
        dir.path(),
        &["learn"],
        Some(&learn_input(
            "suggest",
            "ae7-revert",
            "用Neovim打开",
            "用牛维姆打开",
            applied_refs,
        )),
    );
    assert_eq!(revert["paused"], 1);
    assert_eq!(revert["candidates"], 0);
    assert!(revert["enhanced_candidates"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["source"] != "Neovim" || c["target"] != "牛维姆"));

    let rules = ok(dir.path(), &["memory", "list"], None);
    let arr = rules["rules"].as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["state"], "paused");
    assert_eq!(arr[0]["revision"], 2);
    assert!(!arr
        .iter()
        .any(|r| r["source"] == "Neovim" && r["target"] == "牛维姆"));
    let after = correct(dir.path(), "suggest", "配置牛威姆插件");
    assert!(after["suggestions"].as_array().unwrap().is_empty());

    let cleared = ok(dir.path(), &["memory", "clear", "--yes"], None);
    assert_ne!(cleared["db_generation"], GEN);
    let suggestions = correct(dir.path(), "suggest", "配置牛威姆插件");
    assert!(suggestions["suggestions"].as_array().unwrap().is_empty());
}

#[test]
fn resource_missing_falls_back_to_exact_and_reports_unavailable() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "牛维姆", "Neovim", "active");
    let missing = dir.path().join("no-resources");
    let request = json!({"v":1,"mode":"suggest","text":"用牛维姆打开"}).to_string();
    let output = run_cli(
        Some(dir.path()),
        Some(&missing),
        &["correct"],
        Some(&request),
    );
    assert!(output.status.success());
    let value = parse_json(&output);
    assert_eq!(value["enhancement"], "unavailable");
    assert_eq!(value["text"], "用Neovim打开");
    assert_eq!(value["applied"].as_array().unwrap().len(), 1);
    assert!(value["suggestions"].as_array().unwrap().is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("用牛维姆打开"));

    let protect = json!({"v":1,"mode":"protect","text":"用牛维姆打开"}).to_string();
    let output = run_cli(
        Some(dir.path()),
        Some(&missing),
        &["correct"],
        Some(&protect),
    );
    assert!(output.status.success());
    let value = parse_json(&output);
    assert_eq!(value["enhancement"], "unavailable");
    assert_eq!(value["text"], "用Neovim打开");
}

#[test]
fn correct_db_failures_fail_open_with_status_zero() {
    let root = TempDir::new().unwrap();
    let missing = root.path().join("missing-data");
    let request = json!({"v":1,"mode":"suggest","text":"用牛维姆打开"}).to_string();
    let output = run_cli(Some(&missing), None, &["correct"], Some(&request));
    assert!(output.status.success());
    let value = parse_json(&output);
    assert_eq!(value["text"], "用牛维姆打开");
    assert_eq!(value["applied"], json!([]));
    assert_eq!(value["db_generation"], Value::Null);
    assert_eq!(value["not_ready"], true);

    let corrupt = TempDir::new().unwrap();
    fs::write(
        corrupt.path().join("memory.sqlite3"),
        b"not a sqlite database",
    )
    .unwrap();
    let output = run_cli(Some(corrupt.path()), None, &["correct"], Some(&request));
    assert!(output.status.success());
    assert_eq!(parse_json(&output)["not_ready"], true);

    let future = TempDir::new().unwrap();
    init_dir(future.path());
    let conn = rusqlite::Connection::open(future.path().join("memory.sqlite3")).unwrap();
    conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    drop(conn);
    let output = run_cli(Some(future.path()), None, &["correct"], Some(&request));
    assert!(output.status.success());
    let value = parse_json(&output);
    assert_eq!(value["not_ready"], true);
    assert_eq!(value["text"], "用牛维姆打开");
    assert!(String::from_utf8_lossy(&output.stderr).contains("schema_too_new"));
}

#[test]
fn confirm_add_checks_generation_suppression_and_related_revisions() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    // Stale generation after clear: zero writes.
    ok(dir.path(), &["memory", "clear", "--yes"], None);
    let current = ok(dir.path(), &["memory", "init"], None);
    let current_generation = current["db_generation"].as_str().unwrap().to_string();
    confirm_error(
        dir.path(),
        json!({
            "v":1,"db_generation":GEN,"action":"add",
            "source":"扭维姆","target":"Neovim","state":"active"
        }),
        "stale_generation",
    );
    assert_eq!(rule_count(dir.path()), 0);

    // Rejected pair is suppressed inside the same write transaction.
    let rejected_id = add_rule(dir.path(), "旧词", "OldTarget", "pending");
    ok(dir.path(), &["memory", "reject", &rejected_id], None);
    confirm_error(
        dir.path(),
        json!({
            "v":1,"db_generation":current_generation,"action":"add",
            "source":"旧词","target":"OldTarget","state":"active"
        }),
        "suppressed",
    );
    assert_eq!(rule_count(dir.path()), 1);

    // Related rule revision mismatch rejects the whole request.
    let related_id = add_rule(dir.path(), "相关源", "RelatedTarget", "active");
    confirm_error(
        dir.path(),
        json!({
            "v":1,"db_generation":current_generation,"action":"add",
            "source":"扭维姆","target":"Neovim","state":"active",
            "related_rules":[{"id":related_id,"revision":99}]
        }),
        "stale_suggestion",
    );
    let added = confirm(
        dir.path(),
        json!({
            "v":1,"db_generation":current_generation,"action":"add",
            "source":"扭维姆","target":"Neovim","state":"active"
        }),
    );
    assert_eq!(added["ok"], true);
    assert_eq!(added["rule"]["state"], "active");
}

#[test]
fn confirm_approve_races_after_disable_and_edit_write_nothing() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let pending_id = add_rule(dir.path(), "扭维姆", "Neovim", "pending");
    ok(dir.path(), &["memory", "disable", &pending_id], None);
    confirm_error(
        dir.path(),
        json!({
            "v":1,"db_generation":GEN,"action":"approve",
            "rule_id":pending_id,"expected_revision":1,
            "expected_source":"扭维姆","expected_target":"Neovim"
        }),
        "revision_mismatch",
    );
    let rules = ok(dir.path(), &["memory", "list"], None);
    assert_eq!(rules["rules"][0]["state"], "disabled");

    let second = add_rule(dir.path(), "旧源", "OldTarget", "pending");
    ok(
        dir.path(),
        &["memory", "edit", &second, "--source", "新源"],
        None,
    );
    confirm_error(
        dir.path(),
        json!({
            "v":1,"db_generation":GEN,"action":"approve",
            "rule_id":second,"expected_revision":1,
            "expected_source":"旧源","expected_target":"OldTarget"
        }),
        "revision_mismatch",
    );
    let rules = ok(dir.path(), &["memory", "list"], None);
    let edited = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == second)
        .unwrap();
    assert_eq!(edited["source"], "新源");
    assert_eq!(edited["state"], "pending");
}

#[test]
fn confirm_concurrent_active_adds_keep_single_source_active() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let targets = ["TargetA", "TargetB", "TargetC", "TargetD"];
    let mut children = Vec::new();
    for target in targets {
        let body = json!({
            "v":1,"db_generation":GEN,"action":"add",
            "source":"并发源","target":target,"state":"active"
        })
        .to_string();
        let mut command = Command::new(BIN);
        command
            .arg("--data-dir")
            .arg(dir.path())
            .args(["memory", "confirm"])
            .env("S2T_MEMORY_NOW", NOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(body.as_bytes()).unwrap();
        children.push(child);
    }
    let mut successes = 0;
    for child in children {
        let output = child.wait_with_output().unwrap();
        if output.status.success() {
            successes += 1;
        } else {
            assert_eq!(parse_json(&output)["error"]["code"], "conflict");
        }
    }
    assert_eq!(successes, 1);
    let active = ok(dir.path(), &["memory", "list", "--state", "active"], None);
    assert_eq!(active["rules"].as_array().unwrap().len(), 1);
}

#[test]
fn learn_mode_off_does_not_require_resource_and_is_idempotent() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    let missing = dir.path().join("missing-resources");
    let body = learn_input("off", "idem", "配置VS 科德时", "配置VS Code时", json!([]));
    let output = run_cli(Some(dir.path()), Some(&missing), &["learn"], Some(&body));
    assert!(output.status.success());
    let first = parse_json(&output);
    assert_eq!(first["enhancement"], "off");
    assert!(first["enhanced_candidates"].as_array().unwrap().is_empty());
    assert_eq!(first["duplicate"], false);
    let second = ok(dir.path(), &["learn"], Some(&body));
    assert_eq!(second["duplicate"], true);
    assert!(second["enhanced_candidates"].as_array().unwrap().is_empty());
}

#[test]
fn help_and_setup_match_modes_and_create_no_files() {
    let help = Command::new(BIN).arg("--help").output().unwrap();
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(
        help_text.contains("mode off|suggest|protect"),
        "{help_text}"
    );
    assert!(!help_text.contains("separate binary"), "{help_text}");

    let root = TempDir::new().unwrap();
    let missing = root.path().join("never-created");
    let output = run_cli(Some(&missing), None, &["setup"], None);
    assert!(output.status.success());
    let value = parse_json(&output);
    assert_eq!(value["v"], 1);
    assert_eq!(value["ok"], true);
    assert_eq!(value["setup"]["binary"]["protocol_version"], 1);
    assert_eq!(value["setup"]["binary"]["schema_version"], 4);
    let modes: Vec<&str> = value["setup"]["enhancement"]["modes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert_eq!(modes, vec!["off", "suggest", "protect"]);
    assert_eq!(value["setup"]["enhancement"]["default_mode"], "suggest");
    assert!(value["setup"]["binary"]["install_command"]
        .as_str()
        .unwrap()
        .contains("s2t-memory"));
    assert!(!missing.exists(), "setup must not create data dir");
}

#[test]
fn observe_suggest_returns_suggestions_without_changing_text() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "牛维姆", "Neovim", "active");
    let body = json!({
        "v": 1,
        "mode": "suggest",
        "text": "配置扭维姆时先检查插件列表",
        "observe": true
    })
    .to_string();
    let value = ok(dir.path(), &["correct"], Some(&body));
    assert_eq!(value["text"], "配置扭维姆时先检查插件列表");
    assert_eq!(value["applied"], json!([]));
    let suggestions = value["suggestions"].as_array().unwrap();
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0]["source"], "扭维姆");
    assert_eq!(suggestions[0]["target"], "Neovim");
}
