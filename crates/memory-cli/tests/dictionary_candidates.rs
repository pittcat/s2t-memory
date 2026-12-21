use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{json, Value};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_s2t-memory");
const NOW: &str = "2026-12-21T02:00:00Z";

fn clean_command(args: &[&str], home: &Path) -> Command {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .env("HOME", home)
        .env("S2T_MEMORY_NOW", NOW)
        .env("S2T_MEMORY_GENERATION", "g-dictionary-test")
        .env_remove("S2T_MEMORY_DATA_DIR")
        .env_remove("S2T_MEMORY_RESOURCES_DIR")
        .env_remove("S2T_MEMORY_FAULT");
    command
}

fn run_stdin(args: &[&str], home: &Path, stdin: &str) -> Value {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = clean_command(args, home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn s2t-memory");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "command failed: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse(&output)
}

fn parse(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "invalid json stdout: {} stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn run_json(args: &[&str], home: &Path) -> Value {
    let output = clean_command(args, home).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    parse(&output)
}

fn run_error(args: &[&str], home: &Path, stdin: Option<&str>) -> Output {
    let mut command = clean_command(args, home);
    let output = if let Some(stdin) = stdin {
        use std::io::Write;
        use std::process::Stdio;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    } else {
        command.output().unwrap()
    };
    assert!(!output.status.success());
    output
}

fn error_code(output: &Output) -> String {
    parse(output)["error"]["code"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn init_data(_root: &TempDir, home: &Path, data: &Path) -> Value {
    fs::create_dir_all(home).unwrap();
    let output = clean_command(
        &["--data-dir", data.to_str().unwrap(), "memory", "init"],
        home,
    )
    .output()
    .unwrap();
    assert!(output.status.success());
    parse(&output)
}

fn dict_json(terms: Value) -> String {
    json!({
        "kind": "s2t-memory-dictionary",
        "format_version": 1,
        "source": "synthetic:dictionary-test",
        "license": "MIT",
        "terms": terms
    })
    .to_string()
}

fn preview_and_apply(
    home: &Path,
    data: &Path,
    file: &Path,
    name: &str,
    scope: &str,
    project_id: Option<&str>,
) -> Value {
    let data_dir = data.to_str().unwrap();
    let mut base = vec![
        "--data-dir",
        data_dir,
        "memory",
        "dictionary",
        "import",
        "--input",
        file.to_str().unwrap(),
        "--format",
        "json",
        "--name",
        name,
        "--scope",
        scope,
    ];
    if let Some(project_id) = project_id {
        base.push("--project-id");
        base.push(project_id);
    }
    let output = clean_command(&base, home).output().unwrap();
    assert!(output.status.success());
    let preview = parse(&output);
    let token = preview["preview_token"].as_str().unwrap();
    let mut apply = base.clone();
    apply.push("--apply");
    apply.push("--preview-token");
    apply.push(token);
    let output = clean_command(&apply, home).output().unwrap();
    assert!(output.status.success());
    parse(&output)
}

fn correct_request(
    home: &Path,
    data: &Path,
    text: &str,
    mode: &str,
    enhance: Option<&str>,
    experience: Value,
) -> Value {
    let mut request = json!({
        "v": 1,
        "mode": mode,
        "text": text,
        "experience": experience,
    });
    if request["experience"].is_null() {
        request.as_object_mut().unwrap().remove("experience");
    }
    if request["experience"]
        .as_object()
        .is_some_and(|object| object.is_empty())
    {
        request.as_object_mut().unwrap().remove("experience");
    }
    let data_dir = data.to_str().unwrap();
    let args_owned: Vec<String> = match enhance {
        Some(list) => vec![
            "--data-dir".to_string(),
            data_dir.to_string(),
            "correct".to_string(),
            "--enhance".to_string(),
            list.to_string(),
        ],
        None => vec![
            "--data-dir".to_string(),
            data_dir.to_string(),
            "correct".to_string(),
        ],
    };
    let args: Vec<&str> = args_owned.iter().map(String::as_str).collect();
    run_stdin(&args, home, &request.to_string())
}

#[test]
fn u3_ae1_standard_only_allows_spelling_and_alias_version_suggests_without_applying() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let file = root.path().join("dict.json");
    fs::write(
        &file,
        dict_json(json!([
            {"target": "Neovim", "aliases": null, "source_type": "project"}
        ])),
    )
    .unwrap();
    preview_and_apply(&home, &data, &file, "editor", "personal", None);

    // Standard term only: Chinese transliteration is not recognized.
    let no_alias = correct_request(
        &home,
        &data,
        "安装牛维姆插件",
        "suggest",
        None,
        json!({"dictionary_diagnostics": true}),
    );
    assert!(
        !no_alias["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|suggestion| suggestion["target"] == "Neovim"),
        "unexpected suggestion: {no_alias}"
    );

    // Standard term enables a spelling suggestion for a nearby typo when the
    // spelling enhancement is compiled into this test build.
    if cfg!(feature = "spelling") {
        // Standard term enables a spelling suggestion for a nearby typo.
        let spelling = correct_request(
            &home,
            &data,
            "配置Neovm时检查插件",
            "suggest",
            Some("spelling"),
            json!({"dictionary_diagnostics": true}),
        );
        assert_eq!(spelling["text"], "配置Neovm时检查插件");
        assert!(spelling["applied"].as_array().unwrap().is_empty());
        let suggestions = spelling["suggestions"].as_array().unwrap();
        assert_eq!(suggestions.len(), 1, "spelling response: {spelling}");
        assert_eq!(suggestions[0]["target"], "Neovim");
        assert_eq!(suggestions[0]["matched_form"], "Neovim");
        assert_eq!(suggestions[0]["matched_kind"], "target");
        assert_eq!(suggestions[0]["origin_kind"], "dictionary");
        assert!(suggestions[0]["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason
                .as_str()
                .unwrap()
                .starts_with("spelling_levenshtein_")));
        assert_eq!(
            spelling["dictionary_diagnostics"]["dictionary_candidates"],
            json!(["Neovim"])
        );
    } else {
        let unsupported = run_error(
            &[
                "--data-dir",
                data.to_str().unwrap(),
                "correct",
                "--enhance",
                "spelling",
            ],
            &home,
            Some(&json!({"v": 1, "text": "配置Neovm时检查插件"}).to_string()),
        );
        assert_eq!(error_code(&unsupported), "bad_arguments");
    }

    // Adding the transliteration alias version makes the exact alias suggestible.
    fs::write(
        &file,
        dict_json(json!([
            {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project"}
        ])),
    )
    .unwrap();
    let applied = preview_and_apply(&home, &data, &file, "editor", "personal", None);
    assert_eq!(applied["version"], 2);
    let alias = correct_request(
        &home,
        &data,
        "安装牛维姆插件",
        "suggest",
        None,
        json!({"dictionary_diagnostics": true}),
    );
    assert_eq!(alias["text"], "安装牛维姆插件");
    assert!(alias["applied"].as_array().unwrap().is_empty());
    let suggestions = alias["suggestions"].as_array().unwrap();
    assert_eq!(suggestions.len(), 1, "alias response: {alias}");
    let suggestion = &suggestions[0];
    assert_eq!(suggestion["target"], "Neovim");
    assert_eq!(suggestion["matched_form"], "牛维姆");
    assert_eq!(suggestion["matched_kind"], "alias");
    assert_eq!(suggestion["origin_kind"], "dictionary");
    assert!(suggestion["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason == "dictionary_term"));
    let start = suggestion["start"].as_u64().unwrap() as usize;
    let end = suggestion["end"].as_u64().unwrap() as usize;
    assert_eq!(&"安装牛维姆插件"[start..end], "牛维姆");

    // Dictionary suggestions never create personal rules or evidence.
    let list = run_json(
        &["--data-dir", data.to_str().unwrap(), "memory", "list"],
        &home,
    );
    assert!(list["rules"].as_array().unwrap().is_empty());
}

#[test]
fn u3_ae4_project_isolation_rejections_disable_and_personal_scope() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let data_dir = data.to_str().unwrap();
    let generation = run_json(&["--data-dir", data_dir, "stats"], &home)["policy"]["updated_at"]
        .as_str()
        .map(|_| "g-dictionary-test".to_string())
        .unwrap();

    // Create project rows so project-scoped requests remain valid after disable.
    for project_id in ["proj-a", "proj-b"] {
        let pack = json!({
            "v": 1,
            "db_generation": generation,
            "project_id": project_id,
            "project_revision": 0,
            "pack": {
                "format_version": 1,
                "pack_id": "base",
                "version": 1,
                "license": "MIT",
                "source": "synthetic",
                "terms": [{"source": "旧词", "target": "OldTerm"}],
                "files": {}
            }
        });
        run_stdin(
            &["--data-dir", data_dir, "memory", "project", "import"],
            &home,
            &pack.to_string(),
        );
    }
    let file_a = root.path().join("a.json");
    let file_b = root.path().join("b.json");
    let file_p = root.path().join("p.json");
    fs::write(
        &file_a,
        dict_json(json!([
            {"target": "Alpha", "aliases": ["阿尔法"], "source_type": "project"}
        ])),
    )
    .unwrap();
    fs::write(
        &file_b,
        dict_json(json!([
            {"target": "Beta", "aliases": ["贝塔"], "source_type": "project"}
        ])),
    )
    .unwrap();
    fs::write(
        &file_p,
        dict_json(json!([
            {"target": "Gamma", "aliases": ["伽马"], "source_type": "user"}
        ])),
    )
    .unwrap();
    let applied_a = preview_and_apply(&home, &data, &file_a, "a-dict", "project", Some("proj-a"));
    preview_and_apply(&home, &data, &file_b, "b-dict", "project", Some("proj-b"));
    preview_and_apply(&home, &data, &file_p, "p-dict", "personal", None);

    let suggest_with = |text: &str, project_id: Option<&str>| {
        let experience = match project_id {
            Some(id) => json!({"project_id": id}),
            None => json!({}),
        };
        correct_request(&home, &data, text, "suggest", None, experience)
    };
    let proj_a = suggest_with("安装阿尔法插件", Some("proj-a"));
    assert!(proj_a["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Alpha"));
    let cross = suggest_with("安装贝塔插件", Some("proj-a"));
    assert!(!cross["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Beta"));
    let cross_b = suggest_with("安装阿尔法插件", Some("proj-b"));
    assert!(!cross_b["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Alpha"));
    let no_project = suggest_with("安装阿尔法插件", None);
    assert!(!no_project["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Alpha"));
    let personal = suggest_with("安装伽马插件", Some("proj-a"));
    assert!(personal["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Gamma"));
    let personal_empty = suggest_with("安装伽马插件", None);
    assert!(personal_empty["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Gamma"));

    // Personal rejection takes priority over a project dictionary mapping.
    let reject = run_stdin(
        &["--data-dir", data_dir, "memory", "reject-suggestion"],
        &home,
        &json!({
            "v": 1,
            "db_generation": generation,
            "source": "阿尔法",
            "target": "Alpha"
        })
        .to_string(),
    );
    assert_eq!(reject["ok"], true);
    let rejected = suggest_with("安装阿尔法插件", Some("proj-a"));
    assert!(!rejected["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Alpha"));

    // Disabling the project dictionary immediately stops its suggestions.
    let revision = applied_a["revision"].as_u64().unwrap();
    run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "disable",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            &revision.to_string(),
        ],
        &home,
    );
    let disabled = suggest_with("安装阿尔法插件", Some("proj-a"));
    assert!(disabled["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| item["target"] != "Alpha"));
}

#[test]
fn u3_byte_ranges_protected_contexts_combining_and_existing_replacements_and_modes() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let data_dir = data.to_str().unwrap();
    let file = root.path().join("dict.json");
    fs::write(
        &file,
        dict_json(json!([
            {"target": "Alpha", "aliases": ["阿尔法"], "source_type": "project"},
            {"target": "Café", "aliases": ["Cafe\u{301}"], "source_type": "user"}
        ])),
    )
    .unwrap();
    preview_and_apply(&home, &data, &file, "editor", "personal", None);

    // Protected contexts are not suggested.
    for text in [
        "配置 /tmp/阿尔法 时检查插件",
        "打开 https://example.invalid/阿尔法 并检查插件",
        "配置 `阿尔法` 时检查插件",
        "$ echo 阿尔法",
        "运行命令 --name=阿尔法 检查插件",
        "配置 password=阿尔法 时检查插件",
    ] {
        let response = correct_request(&home, &data, text, "suggest", None, json!({}));
        assert!(
            !response["suggestions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["target"] == "Alpha"),
            "protected context suggested: {text} -> {response}"
        );
    }

    // Combining-character alias keeps exact UTF-8 byte ranges.
    let combining_text = "配置Cafe\u{301}时检查插件";
    let combining = correct_request(&home, &data, combining_text, "suggest", None, json!({}));
    let suggestion = combining["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["target"] == "Café")
        .unwrap_or_else(|| panic!("combining suggestion missing: {combining}"));
    let start = suggestion["start"].as_u64().unwrap() as usize;
    let end = suggestion["end"].as_u64().unwrap() as usize;
    assert_eq!(&combining_text[start..end], "Cafe\u{301}");

    // Existing personal replacement changes output text; suggestion slices still
    // refer to the original request bytes and dictionary never auto-applies.
    run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "add",
            "--source",
            "牛维姆",
            "--target",
            "Neovim",
        ],
        &home,
    );
    let mixed_text = "用牛维姆打开，配置阿尔法时检查插件";
    let mixed = correct_request(&home, &data, mixed_text, "suggest", None, json!({}));
    assert!(mixed["text"].as_str().unwrap().contains("用Neovim打开"));
    assert!(!mixed["text"].as_str().unwrap().contains("Alpha"));
    let suggestion = mixed["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["target"] == "Alpha")
        .unwrap_or_else(|| panic!("mixed suggestion missing: {mixed}"));
    let start = suggestion["start"].as_u64().unwrap() as usize;
    let end = suggestion["end"].as_u64().unwrap() as usize;
    assert_eq!(&mixed_text[start..end], "阿尔法");

    // off has no suggestions; protect keeps manual exact rules and ignores dictionary;
    // observe reads state but never applies.
    let off = correct_request(
        &home,
        &data,
        "用牛维姆打开，配置阿尔法时检查插件",
        "off",
        None,
        json!({}),
    );
    assert!(off["suggestions"].as_array().unwrap().is_empty());
    assert!(!off["text"].as_str().unwrap().contains("Alpha"));
    let protect = correct_request(
        &home,
        &data,
        "用牛维姆打开，配置阿尔法时检查插件",
        "protect",
        None,
        json!({}),
    );
    assert!(protect["suggestions"].as_array().unwrap().is_empty());
    assert!(!protect["text"].as_str().unwrap().contains("Alpha"));
    let observe = correct_request(
        &home,
        &data,
        "用牛维姆打开，配置阿尔法时检查插件",
        "suggest",
        None,
        json!({"project_id": null}),
    );
    assert!(observe["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Alpha"));
    let observe_req = json!({
        "v": 1,
        "mode": "suggest",
        "text": "配置阿尔法时检查插件",
        "observe": true
    });
    let observed = run_stdin(
        &["--data-dir", data_dir, "correct"],
        &home,
        &observe_req.to_string(),
    );
    assert_eq!(observed["text"], "配置阿尔法时检查插件");
    assert!(observed["applied"].as_array().unwrap().is_empty());
    assert!(observed["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Alpha"));

    // A corrupt database keeps fail-open behavior.
    fs::write(data.join("memory.sqlite3"), b"not a sqlite database").unwrap();
    let corrupt = run_stdin(
        &["--data-dir", data_dir, "correct"],
        &home,
        &json!({"v": 1, "text": "配置阿尔法时检查插件"}).to_string(),
    );
    assert_eq!(corrupt["not_ready"], true);
    assert_eq!(corrupt["text"], "配置阿尔法时检查插件");
}

#[test]
fn u3_pinyin_unicode_channels_and_unavailable_capability_report() {
    if !(cfg!(feature = "pinyin") && cfg!(feature = "unicode")) {
        return;
    }
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let file = root.path().join("dict.json");
    fs::write(
        &file,
        dict_json(json!([
            {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project"}
        ])),
    )
    .unwrap();
    preview_and_apply(&home, &data, &file, "editor", "personal", None);

    let pinyin = correct_request(
        &home,
        &data,
        "配置牛伟姆时检查插件",
        "suggest",
        Some("pinyin"),
        json!({"dictionary_diagnostics": true}),
    );
    let suggestion = pinyin["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["target"] == "Neovim")
        .unwrap_or_else(|| panic!("pinyin suggestion missing: {pinyin}"));
    assert!(suggestion["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason == "pinyin_tone_only"));
    assert_eq!(suggestion["origin_kind"], "dictionary");

    let unicode = correct_request(
        &home,
        &data,
        "配置Ｎｅｏｖｉｍ时检查插件",
        "suggest",
        Some("unicode"),
        json!({"dictionary_diagnostics": true}),
    );
    let unicode_suggestion = unicode["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["target"] == "Neovim")
        .unwrap_or_else(|| panic!("unicode suggestion missing: {unicode}"));
    assert!(unicode_suggestion["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason == "unicode_width_fold_equivalent"));

    // Mark the version index as lacking pinyin; the channel is skipped and reported.
    {
        let conn = rusqlite::Connection::open(data.join("memory.sqlite3")).unwrap();
        conn.execute(
            "UPDATE dictionary_versions SET index_capabilities = 'literal_v1'",
            [],
        )
        .unwrap();
    }
    let skipped = correct_request(
        &home,
        &data,
        "配置牛伟姆时检查插件",
        "suggest",
        Some("pinyin"),
        json!({"dictionary_diagnostics": true}),
    );
    let report = &skipped["dictionary_report"];
    assert!(report["skipped_channels"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["channel"] == "pinyin_v1" && item["reason"] == "capability_unavailable"));
    assert!(!skipped["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["target"] == "Neovim"));
}
