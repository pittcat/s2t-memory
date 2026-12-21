use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_s2t-memory");
const NOW: &str = "2026-12-20T02:01:00Z";
const GEN: &str = "g-enhanced-cli";

fn compiled() -> Vec<&'static str> {
    let mut out = Vec::new();
    if cfg!(feature = "unicode") {
        out.push("unicode");
    }
    if cfg!(feature = "pinyin") {
        out.push("pinyin");
    }
    if cfg!(feature = "spelling") {
        out.push("spelling");
    }
    if cfg!(feature = "index") {
        out.push("index");
    }
    out
}

fn run_cli_env(
    data_dir: Option<&Path>,
    resources: Option<&Path>,
    home: Option<&Path>,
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
        .env_remove("S2T_MEMORY_RESOURCES_DIR");
    if let Some(home) = home {
        command.env("HOME", home);
    }
    command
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

fn run_cli(data_dir: Option<&Path>, args: &[&str], input: Option<&str>) -> Output {
    run_cli_env(data_dir, None, None, args, input)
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
    let output = run_cli(Some(dir), args, input);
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
    let output = run_cli(Some(dir), args, input);
    assert_eq!(output.status.code(), Some(2), "args={args:?}");
    let value = parse_json(&output);
    assert_eq!(value["error"]["code"], code);
    assert!(String::from_utf8_lossy(&output.stderr).contains(code));
    value
}

fn init_dir(dir: &Path) -> Value {
    let value = ok(dir, &["memory", "init"], None);
    assert_eq!(value["schema_version"], 5);
    value
}

fn add_rule(dir: &Path, source: &str, target: &str) -> String {
    let value = ok(
        dir,
        &[
            "memory", "add", "--source", source, "--target", target, "--state", "active",
        ],
        None,
    );
    value["rule"]["id"].as_str().unwrap().to_string()
}

fn correct_request(mode: &str, text: &str, observe: bool) -> String {
    json!({"v": 1, "mode": mode, "text": text, "observe": observe}).to_string()
}

fn enhance_args(list: &str) -> Vec<String> {
    vec![
        "correct".to_string(),
        "--enhance".to_string(),
        list.to_string(),
    ]
}

#[test]
fn help_and_setup_match_compiled_enhancement_options() {
    let compiled = compiled();
    let help = Command::new(BIN).arg("--help").output().unwrap();
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("correct --enhance"), "{help_text}");
    if compiled.is_empty() {
        assert!(help_text.contains("compiled: none"), "{help_text}");
    } else {
        assert!(
            help_text.contains(&format!("compiled: {}", compiled.join(","))),
            "{help_text}"
        );
    }
    let root = TempDir::new().unwrap();
    let missing = root.path().join("never-created");
    let setup = ok(&missing, &["setup"], None);
    let options: Vec<String> = setup["setup"]["enhancement"]["enhance_options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(options, compiled);
    assert_eq!(
        setup["setup"]["enhancement"]["enhance_flag"],
        "correct --enhance <comma-list>"
    );
    assert!(!missing.exists(), "setup must not create data dir");
}

#[test]
fn unknown_or_uncompiled_enhance_options_are_argument_errors_without_side_effects() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let data = root.path().join("never-created-data");
    let body = correct_request("suggest", "配置蓝途时检查插件", false);
    let output = run_cli_env(
        Some(&data),
        None,
        Some(&home),
        &["correct", "--enhance", "bogus"],
        Some(&body),
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(parse_json(&output)["error"]["code"], "bad_arguments");
    assert!(!data.exists(), "argument error must not create data dir");
    assert!(!home.join("Library").exists() && !home.join(".local").exists());

    for option in ["unicode", "pinyin", "spelling", "index"] {
        if compiled().contains(&option) {
            continue;
        }
        let output = run_cli_env(
            Some(&data),
            None,
            Some(&home),
            &["correct", "--enhance", option],
            Some(&body),
        );
        assert_eq!(output.status.code(), Some(2), "uncompiled {option}");
        assert_eq!(parse_json(&output)["error"]["code"], "bad_arguments");
        assert!(!data.exists());
    }
    // Empty list is accepted as the baseline empty set.
    let empty = run_cli_env(
        Some(&data),
        None,
        Some(&home),
        &["correct", "--enhance", ""],
        Some(&body),
    );
    assert!(empty.status.success(), "{empty:?}");
    assert_eq!(parse_json(&empty)["not_ready"], true);
}

#[test]
fn mode_matrix_resource_and_database_degradation_do_not_leak_text() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "牛维姆", "Neovim");
    add_rule(dir.path(), "科德X", "CodeX");

    // Suggest applies exact rules, returns suggestions, and observe never
    // changes text or applied while keeping suggestions.
    let suggest = ok(
        dir.path(),
        &["correct"],
        Some(&correct_request("suggest", "配置扭维姆时检查插件", false)),
    );
    assert_eq!(suggest["text"], "配置扭维姆时检查插件");
    assert_eq!(suggest["applied"], json!([]));
    assert_eq!(suggest["suggestions"][0]["target"], "Neovim");
    let observed = ok(
        dir.path(),
        &["correct"],
        Some(&correct_request("suggest", "用牛维姆打开", true)),
    );
    assert_eq!(observed["text"], "用牛维姆打开");
    assert_eq!(observed["applied"], json!([]));

    // Off and protect ignore valid enhancement option lists.
    let valid_list = if compiled().is_empty() {
        String::new()
    } else {
        compiled().join(",")
    };
    for mode in ["off", "protect"] {
        let args_owned: Vec<String> = if valid_list.is_empty() {
            vec!["correct".to_string()]
        } else {
            enhance_args(&valid_list)
        };
        let args: Vec<&str> = args_owned.iter().map(String::as_str).collect();
        let value = ok(
            dir.path(),
            &args,
            Some(&correct_request(mode, "用牛维姆打开", false)),
        );
        assert_eq!(value["text"], "用Neovim打开", "mode={mode}");
        assert_eq!(value["suggestions"], json!([]), "mode={mode}");
        assert_eq!(
            value["enhancement"],
            if mode == "off" { "off" } else { "available" }
        );
    }

    // Missing explicit resource override falls back to exact behavior.
    let missing_resources = dir.path().join("missing-resources");
    let output = run_cli_env(
        Some(dir.path()),
        Some(&missing_resources),
        None,
        &["correct"],
        Some(&correct_request("suggest", "用牛维姆打开", false)),
    );
    assert!(output.status.success());
    let fallback = parse_json(&output);
    assert_eq!(fallback["enhancement"], "unavailable");
    assert_eq!(fallback["text"], "用Neovim打开");
    assert_eq!(fallback["suggestions"], json!([]));

    // Degraded database paths keep original text, exit 0, and never echo body.
    let body_text = "配置蓝途时检查独特私有测试句子";
    let request = correct_request("suggest", body_text, false);
    let missing_data = dir.path().join("does-not-exist");
    let output = run_cli(Some(&missing_data), &["correct"], Some(&request));
    assert!(output.status.success());
    let value = parse_json(&output);
    assert_eq!(value["not_ready"], true);
    assert_eq!(value["text"], body_text);
    assert_eq!(value["applied"], json!([]));
    assert_eq!(value["suggestions"], json!([]));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not_ready"));
    assert!(!stderr.contains("独特私有测试句子"));
    assert!(!missing_data.exists());

    let corrupt = TempDir::new().unwrap();
    let corrupt_file = corrupt.path().join("memory.sqlite3");
    fs::write(&corrupt_file, b"not a sqlite database").unwrap();
    let before = fs::read(&corrupt_file).unwrap();
    let output = run_cli(Some(corrupt.path()), &["correct"], Some(&request));
    assert!(output.status.success());
    assert_eq!(parse_json(&output)["not_ready"], true);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("独特私有测试句子"));
    assert_eq!(fs::read(&corrupt_file).unwrap(), before);

    let future = TempDir::new().unwrap();
    init_dir(future.path());
    let conn = rusqlite::Connection::open(future.path().join("memory.sqlite3")).unwrap();
    conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    drop(conn);
    let output = run_cli(Some(future.path()), &["correct"], Some(&request));
    assert!(output.status.success());
    let value = parse_json(&output);
    assert_eq!(value["not_ready"], true);
    assert_eq!(value["text"], body_text);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("schema_too_new"));
    assert!(!stderr.contains("独特私有测试句子"));
}

#[cfg(feature = "unicode")]
#[test]
fn unicode_enhancement_cli_is_opt_in() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "科德X", "CodeX");
    let request = correct_request("suggest", "使用ＣｏｄｅＸ", false);
    let baseline = ok(dir.path(), &["correct"], Some(&request));
    assert_eq!(baseline["suggestions"], json!([]));
    let args = ["correct", "--enhance", "unicode"];
    let enhanced = ok(dir.path(), &args, Some(&request));
    assert_eq!(enhanced["text"], "使用ＣｏｄｅＸ");
    assert_eq!(enhanced["suggestions"][0]["source"], "ＣｏｄｅＸ");
    assert_eq!(enhanced["suggestions"][0]["target"], "CodeX");
    assert_eq!(
        enhanced["suggestions"][0]["start"],
        json!(6),
        "start={}",
        enhanced["suggestions"][0]["start"]
    );
    assert_eq!(enhanced["suggestions"][0]["end"], json!(21));
    let observed = ok(
        dir.path(),
        &args,
        Some(&correct_request("suggest", "使用ＣｏｄｅＸ", true)),
    );
    assert_eq!(observed["text"], "使用ＣｏｄｅＸ");
    assert_eq!(observed["applied"], json!([]));
    assert_eq!(observed["suggestions"].as_array().unwrap().len(), 1);
}

#[cfg(feature = "pinyin")]
#[test]
fn pinyin_enhancement_cli_is_opt_in() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "蓝图", "BlueMap");
    let request = correct_request("suggest", "配置 BlueMap 时检查兰途", false);
    let baseline = ok(dir.path(), &["correct"], Some(&request));
    assert_eq!(baseline["suggestions"], json!([]));
    let enhanced = ok(
        dir.path(),
        &["correct", "--enhance", "pinyin"],
        Some(&request),
    );
    assert_eq!(enhanced["suggestions"][0]["source"], "兰途");
    assert_eq!(enhanced["suggestions"][0]["target"], "BlueMap");
    let isolated = ok(
        dir.path(),
        &["correct", "--enhance", "pinyin"],
        Some(&correct_request("suggest", "兰途", false)),
    );
    assert_eq!(isolated["suggestions"], json!([]));
}

#[cfg(feature = "spelling")]
#[test]
fn spelling_enhancement_cli_and_length_changing_exact_hit() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "内维姆", "Neovim");
    let request = correct_request("suggest", "配置Neovmi时检查插件", false);
    let baseline = ok(dir.path(), &["correct"], Some(&request));
    assert_eq!(baseline["suggestions"], json!([]));
    let enhanced = ok(
        dir.path(),
        &["correct", "--enhance", "spelling"],
        Some(&request),
    );
    assert_eq!(enhanced["suggestions"][0]["source"], "Neovmi");
    assert_eq!(enhanced["suggestions"][0]["target"], "Neovim");

    // AE3: a preceding exact rule changes output length; suggestions still
    // slice the original request text.
    add_rule(dir.path(), "牛维姆", "Neovim");
    let text = "用牛维姆打开，配置Neovmi时检查插件";
    let value = ok(
        dir.path(),
        &["correct", "--enhance", "spelling"],
        Some(&correct_request("suggest", text, false)),
    );
    assert_eq!(value["applied"].as_array().unwrap().len(), 1);
    assert!(value["text"].as_str().unwrap().len() < text.len());
    let suggestion = &value["suggestions"][0];
    let start = suggestion["start"].as_u64().unwrap() as usize;
    let end = suggestion["end"].as_u64().unwrap() as usize;
    assert_eq!(&text[start..end], suggestion["source"].as_str().unwrap());
    assert_eq!(suggestion["source"], "Neovmi");
    let output_text = value["text"].as_str().unwrap();
    assert_ne!(
        output_text.find("Neovmi"),
        Some(start),
        "callers must map the original range, not apply it to output text"
    );
    assert_ne!(
        output_text.get(start..end),
        Some(suggestion["source"].as_str().unwrap())
    );
}

#[cfg(feature = "index")]
#[test]
fn index_enhancement_cli_is_response_identical() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "牛维姆", "Neovim");
    let request = correct_request("suggest", "配置扭维姆时检查插件", false);
    let baseline = ok(dir.path(), &["correct"], Some(&request));
    let enhanced = ok(
        dir.path(),
        &["correct", "--enhance", "index"],
        Some(&request),
    );
    assert_eq!(baseline, enhanced);
}

#[test]
fn all_compiled_options_accept_dedup_and_disable_to_baseline() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "牛维姆", "Neovim");
    let request = correct_request("suggest", "配置扭维姆时检查插件", false);
    let baseline = ok(dir.path(), &["correct"], Some(&request));
    if compiled().is_empty() {
        return;
    }
    let list = compiled().join(",");
    let duplicated = format!("{list},{list}");
    let args = enhance_args(&duplicated);
    let enhanced = ok(
        dir.path(),
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
        Some(&request),
    );
    assert_eq!(enhanced["text"], baseline["text"]);
    assert_eq!(enhanced["applied"], baseline["applied"]);
    // Every released combo is disabled by omitting the flag or passing empty.
    let disabled = ok(dir.path(), &["correct", "--enhance", ""], Some(&request));
    assert_eq!(disabled, baseline);
    for option in compiled() {
        let single = ok(
            dir.path(),
            &["correct", "--enhance", option],
            Some(&request),
        );
        assert_eq!(single["text"], baseline["text"]);
        assert_eq!(single["applied"], baseline["applied"]);
    }
}

fn db_state(dir: &Path) -> (Vec<u8>, Vec<String>) {
    let bytes = fs::read(dir.join("memory.sqlite3")).unwrap();
    let conn = rusqlite::Connection::open(dir.join("memory.sqlite3")).unwrap();
    let mut rows = Vec::new();
    for table in ["rules", "evidence", "commits"] {
        let count: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        rows.push(format!("{table}={count}"));
    }
    let generation: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'db_generation'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    rows.push(format!("generation={generation}"));
    (bytes, rows)
}

#[test]
fn correct_enhancements_are_read_only_and_confirm_races_roll_back() {
    let dir = TempDir::new().unwrap();
    init_dir(dir.path());
    add_rule(dir.path(), "牛维姆", "Neovim");
    let before = db_state(dir.path());
    let request = correct_request("suggest", "配置扭维姆时检查插件", false);
    let args: Vec<String> = if compiled().is_empty() {
        vec!["correct".to_string()]
    } else {
        enhance_args(&compiled().join(","))
    };
    let _ = ok(
        dir.path(),
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
        Some(&request),
    );
    let _ = ok(
        dir.path(),
        &["correct"],
        Some(&correct_request("off", "用牛维姆打开", false)),
    );
    let after = db_state(dir.path());
    assert_eq!(before, after, "correct modes changed database state");

    // Isolated confirmation success and rejection paths.
    let confirm_dir = TempDir::new().unwrap();
    let init = init_dir(confirm_dir.path());
    let generation = init["db_generation"].as_str().unwrap().to_string();
    let pending = ok(
        confirm_dir.path(),
        &[
            "memory",
            "add",
            "--source",
            "原始源",
            "--target",
            "Neovim",
            "--state",
            "pending",
        ],
        None,
    );
    let pending_id = pending["rule"]["id"].as_str().unwrap().to_string();
    let created = ok(
        confirm_dir.path(),
        &["memory", "confirm"],
        Some(
            &json!({
                "v":1,"db_generation":generation,"action":"add",
                "source":"兰途","target":"BlueMap","state":"active"
            })
            .to_string(),
        ),
    );
    assert_eq!(created["ok"], true);
    let duplicate = error(
        confirm_dir.path(),
        &["memory", "confirm"],
        Some(
            &json!({
                "v":1,"db_generation":generation,"action":"add",
                "source":"兰途","target":"BlueMap","state":"active"
            })
            .to_string(),
        ),
        "duplicate",
    );
    assert_eq!(duplicate["error"]["code"], "duplicate");
    let before_race = db_state(confirm_dir.path());
    error(
        confirm_dir.path(),
        &["memory", "confirm"],
        Some(
            &json!({
                "v":1,"db_generation":generation,"action":"add",
                "source":"新源","target":"NewTarget","state":"active",
                "related_rules":[{"id":pending_id,"revision":99}]
            })
            .to_string(),
        ),
        "stale_suggestion",
    );
    error(
        confirm_dir.path(),
        &["memory", "confirm"],
        Some(
            &json!({
                "v":1,"db_generation":"wrong-generation","action":"add",
                "source":"新源","target":"NewTarget","state":"active"
            })
            .to_string(),
        ),
        "stale_generation",
    );
    error(
        confirm_dir.path(),
        &["memory", "confirm"],
        Some(
            &json!({
                "v":1,"db_generation":generation,"action":"approve",
                "rule_id":pending_id,"expected_revision":9,
                "expected_source":"原始源","expected_target":"Neovim"
            })
            .to_string(),
        ),
        "revision_mismatch",
    );
    // Active-source conflict rejects and rolls back with zero writes.
    error(
        confirm_dir.path(),
        &["memory", "confirm"],
        Some(
            &json!({
                "v":1,"db_generation":generation,"action":"add",
                "source":"兰途","target":"OtherTarget","state":"active"
            })
            .to_string(),
        ),
        "conflict",
    );
    let after_race = db_state(confirm_dir.path());
    assert_eq!(before_race, after_race, "failed confirmations wrote state");
}
