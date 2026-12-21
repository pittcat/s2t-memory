use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Arc;
use std::thread;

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

fn run_value(cmd: &mut Command, stdin: Option<&str>, expect_success: bool) -> Output {
    if let Some(stdin) = stdin {
        use std::io::Write;
        use std::process::Stdio;
        let mut child = cmd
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
        if expect_success {
            assert!(
                output.status.success(),
                "command failed: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        output
    } else {
        let output = cmd.output().expect("run s2t-memory");
        if expect_success {
            assert!(
                output.status.success(),
                "command failed: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        output
    }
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
    let mut cmd = clean_command(args, home);
    parse(&run_value(&mut cmd, None, true))
}

fn run_stdin(args: &[&str], home: &Path, stdin: &str) -> Value {
    let mut cmd = clean_command(args, home);
    parse(&run_value(&mut cmd, Some(stdin), true))
}

fn run_error(args: &[&str], home: &Path, stdin: Option<&str>) -> Output {
    let mut cmd = clean_command(args, home);
    let output = run_value(&mut cmd, stdin, false);
    assert!(!output.status.success(), "expected failure");
    output
}

fn init_data(_root: &TempDir, home: &Path, data: &Path) -> Value {
    fs::create_dir_all(home).unwrap();
    run_json(
        &["--data-dir", data.to_str().unwrap(), "memory", "init"],
        home,
    )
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

fn dictionary_preview(
    home: &Path,
    data: &Path,
    file: &Path,
    name: &str,
    scope: &str,
    project_id: Option<&str>,
) -> Value {
    let data_dir = data.to_str().unwrap();
    let mut args = vec![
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
        args.push("--project-id");
        args.push(project_id);
    }
    run_json(&args, home)
}

fn dictionary_apply(
    home: &Path,
    data: &Path,
    file: &Path,
    name: &str,
    scope: &str,
    project_id: Option<&str>,
    token: &str,
) -> Output {
    let data_dir = data.to_str().unwrap();
    let mut args = vec![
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
        "--apply",
        "--preview-token",
        token,
    ];
    if let Some(project_id) = project_id {
        args.push("--project-id");
        args.push(project_id);
    }
    let mut cmd = clean_command(&args, home);
    run_value(&mut cmd, None, false)
}

fn error_code(output: &Output) -> String {
    parse(output)["error"]["code"]
        .as_str()
        .unwrap_or("")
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
    let preview = dictionary_preview(home, data, file, name, scope, project_id);
    let token = preview["preview_token"].as_str().unwrap();
    let output = dictionary_apply(home, data, file, name, scope, project_id, token);
    assert!(
        output.status.success(),
        "apply failed: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse(&output)
}

#[test]
fn csv_import_previews_with_bom_quotes_commas_duplicates_and_applies_pending() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let csv = root.path().join("rules.csv");
    fs::write(
        &csv,
        "\u{feff}source,target\r\n\"牛,维姆\",\"Neo\"\"vim\"\r\n牛维姆,Neovim\r\n牛维姆,Neovim\r\n",
    )
    .unwrap();
    let data_dir = data.to_str().unwrap();
    let preview_args = [
        "--data-dir",
        data_dir,
        "memory",
        "import",
        "--input",
        csv.to_str().unwrap(),
        "--format",
        "csv",
    ];
    let preview = run_json(&preview_args, &home);
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["total"], 3);
    assert_eq!(preview["valid"], 2);
    assert_eq!(preview["to_import"], 2);
    assert_eq!(preview["invalid"].as_array().unwrap().len(), 0);
    assert_eq!(preview["duplicates"].as_array().unwrap().len(), 1);
    assert_eq!(preview["duplicates"][0]["reason"], "duplicate_in_file");
    assert_eq!(preview["duplicates"][0]["line"], 4);
    let token = preview["preview_token"].as_str().unwrap().to_string();
    assert!(token.starts_with("itok-"));
    let rules_before = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "list",
            "--state",
            "pending",
        ],
        &home,
    );
    assert!(rules_before["rules"].as_array().unwrap().is_empty());

    // Applying without a preview token is refused.
    let mut missing = clean_command(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "import",
            "--input",
            csv.to_str().unwrap(),
            "--format",
            "csv",
            "--apply",
        ],
        &home,
    );
    let missing_output = run_value(&mut missing, None, false);
    assert_eq!(error_code(&missing_output), "invalid_request");

    let apply_args = [
        "--data-dir",
        data_dir,
        "memory",
        "import",
        "--input",
        csv.to_str().unwrap(),
        "--format",
        "csv",
        "--apply",
        "--preview-token",
        &token,
    ];
    let applied = run_json(&apply_args, &home);
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["imported"], 2);
    let pending = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "list",
            "--state",
            "pending",
        ],
        &home,
    );
    let rules = pending["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 2);
    let pairs: Vec<(String, String)> = rules
        .iter()
        .map(|rule| {
            (
                rule["source"].as_str().unwrap().to_string(),
                rule["target"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert!(pairs.contains(&("牛,维姆".to_string(), "Neo\"vim".to_string())));
    assert!(pairs.contains(&("牛维姆".to_string(), "Neovim".to_string())));

    // Importing the same file again skips existing duplicates.
    let second_preview = run_json(&preview_args, &home);
    assert_eq!(second_preview["to_import"], 0);
    let second_token = second_preview["preview_token"].as_str().unwrap();
    let second_apply = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "import",
            "--input",
            csv.to_str().unwrap(),
            "--format",
            "csv",
            "--apply",
            "--preview-token",
            second_token,
        ],
        &home,
    );
    assert_eq!(second_apply["imported"], 0);
}

#[test]
fn csv_and_dictionary_import_errors_are_atomic_without_partial_writes_or_sentinel_echo() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let data_dir = data.to_str().unwrap();
    let sentinel = "SYNTH-PRIVATE-SENTINEL-9F3A";

    // Last line invalid: preview reports the line and apply rejects the whole batch.
    let bad_csv = root.path().join("bad.csv");
    fs::write(
        &bad_csv,
        format!("source,target\n好词,GoodTerm\n{sentinel}\n"),
    )
    .unwrap();
    let preview = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "import",
            "--input",
            bad_csv.to_str().unwrap(),
            "--format",
            "csv",
        ],
        &home,
    );
    assert_eq!(preview["invalid"].as_array().unwrap().len(), 1);
    assert_eq!(preview["invalid"][0]["line"], 3);
    let token = preview["preview_token"].as_str().unwrap();
    let mut cmd = clean_command(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "import",
            "--input",
            bad_csv.to_str().unwrap(),
            "--format",
            "csv",
            "--apply",
            "--preview-token",
            token,
        ],
        &home,
    );
    let failed = run_value(&mut cmd, None, false);
    assert_eq!(error_code(&failed), "invalid_export");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&failed.stdout),
        String::from_utf8_lossy(&failed.stderr)
    );
    assert!(!combined.contains(sentinel));
    let list = run_json(&["--data-dir", data_dir, "memory", "list"], &home);
    assert!(list["rules"].as_array().unwrap().is_empty());

    // Unknown dictionary format version.
    let unknown_version = root.path().join("v2.json");
    fs::write(
        &unknown_version,
        json!({
            "kind": "s2t-memory-dictionary",
            "format_version": 2,
            "source": sentinel,
            "license": "MIT",
            "terms": [{"target": "Neovim", "aliases": null, "source_type": "project"}]
        })
        .to_string(),
    )
    .unwrap();
    let mut cmd = clean_command(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "import",
            "--input",
            unknown_version.to_str().unwrap(),
            "--format",
            "json",
            "--name",
            "editor",
            "--scope",
            "personal",
        ],
        &home,
    );
    let unknown = run_value(&mut cmd, None, false);
    assert_eq!(error_code(&unknown), "invalid_export");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&unknown.stdout),
        String::from_utf8_lossy(&unknown.stderr)
    );
    assert!(!combined.contains(sentinel));

    // Invalid UTF-8.
    let bad_utf8 = root.path().join("bad.txt");
    fs::write(&bad_utf8, [0xff, 0xfe, b'a']).unwrap();
    let mut cmd = clean_command(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "import",
            "--input",
            bad_utf8.to_str().unwrap(),
            "--format",
            "txt",
            "--name",
            "bad",
            "--scope",
            "personal",
            "--source",
            "synthetic",
            "--license",
            "MIT",
        ],
        &home,
    );
    let utf8 = run_value(&mut cmd, None, false);
    assert_eq!(error_code(&utf8), "invalid_export");
    let list = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "list",
            "--scope",
            "personal",
        ],
        &home,
    );
    assert!(list["dictionaries"].as_array().unwrap().is_empty());
}

#[test]
fn preview_is_read_only_in_unwritable_directory_and_token_binds_input() {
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
    let preview = dictionary_preview(&home, &data, &file, "editor", "personal", None);
    let old_token = preview["preview_token"].as_str().unwrap().to_string();
    let db_before = fs::read(data.join("memory.sqlite3")).unwrap();
    let entries_before: Vec<_> = fs::read_dir(&data)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o500)).unwrap();
    let readonly_preview = dictionary_preview(&home, &data, &file, "editor", "personal", None);
    assert_eq!(readonly_preview["mode"], "preview");
    assert_eq!(readonly_preview["preview_token"], old_token.as_str());
    // CSV preview in the same unwritable directory is also read-only.
    let csv = root.path().join("rules.csv");
    fs::write(&csv, "source,target\n牛维姆,Neovim\n").unwrap();
    let csv_preview = run_json(
        &[
            "--data-dir",
            data.to_str().unwrap(),
            "memory",
            "import",
            "--input",
            csv.to_str().unwrap(),
            "--format",
            "csv",
        ],
        &home,
    );
    assert_eq!(csv_preview["applied"], false);
    fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fs::read(data.join("memory.sqlite3")).unwrap(), db_before);
    let entries_after: Vec<_> = fs::read_dir(&data)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries_before.len(), entries_after.len());

    // Changing the input invalidates the old token.
    fs::write(
        &file,
        dict_json(json!([
            {"target": "Neovim", "aliases": ["牛维姆", "Neo"], "source_type": "project"}
        ])),
    )
    .unwrap();
    let stale = dictionary_apply(&home, &data, &file, "editor", "personal", None, &old_token);
    assert_eq!(error_code(&stale), "stale_suggestion");
    let list = run_json(
        &[
            "--data-dir",
            data.to_str().unwrap(),
            "memory",
            "dictionary",
            "list",
            "--scope",
            "personal",
        ],
        &home,
    );
    assert!(list["dictionaries"].as_array().unwrap().is_empty());
}

#[test]
fn dictionary_lifecycle_disable_update_rollback_delete_and_recreate() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let data_dir = data.to_str().unwrap();
    let file = root.path().join("dict.json");
    let v1 = json!([
        {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project"},
        {"target": "LSP", "aliases": null, "source_type": "project"}
    ]);
    fs::write(&file, dict_json(v1.clone())).unwrap();
    let first = preview_and_apply(&home, &data, &file, "editor", "personal", None);
    assert_eq!(first["changed"], true);
    assert_eq!(first["version"], 1);
    assert_eq!(first["revision"], 1);
    assert_eq!(first["enabled"], true);
    let dictionary_id = first["dictionary_id"].as_str().unwrap().to_string();

    // Identical content is a no-op: no version bump, no revision bump.
    let same = preview_and_apply(&home, &data, &file, "editor", "personal", None);
    assert_eq!(same["changed"], false);
    assert_eq!(same["version"], 1);
    assert_eq!(same["revision"], 1);

    // Capture a token for an update that will be used after delete/recreate.
    let v2 = json!([
        {"target": "Neovim", "aliases": ["牛维姆", "Neo"], "source_type": "project"},
        {"target": "Treesitter", "aliases": null, "source_type": "project"}
    ]);
    fs::write(&file, dict_json(v2.clone())).unwrap();
    let v2_preview = dictionary_preview(&home, &data, &file, "editor", "personal", None);
    assert_eq!(v2_preview["pending_add"].as_array().unwrap().len(), 2);
    assert_eq!(v2_preview["pending_remove"].as_array().unwrap().len(), 2);
    let old_update_token = v2_preview["preview_token"].as_str().unwrap().to_string();
    let v2_applied = parse(&dictionary_apply(
        &home,
        &data,
        &file,
        "editor",
        "personal",
        None,
        &old_update_token,
    ));
    assert_eq!(v2_applied["version"], 2);
    assert_eq!(v2_applied["revision"], 2);

    // Disable persists across update.
    let disabled = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "disable",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--expected-revision",
            "2",
        ],
        &home,
    );
    assert_eq!(disabled["enabled"], false);
    assert_eq!(disabled["revision"], 3);
    fs::write(&file, dict_json(v1.clone())).unwrap();
    let v3_applied = preview_and_apply(&home, &data, &file, "editor", "personal", None);
    assert_eq!(v3_applied["version"], 3);
    assert_eq!(v3_applied["enabled"], false);
    assert_eq!(v3_applied["revision"], 4);

    // Enable then rollback; rollback keeps enabled and history remains viewable.
    let enabled = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "enable",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--expected-revision",
            "4",
        ],
        &home,
    );
    assert_eq!(enabled["enabled"], true);
    assert_eq!(enabled["revision"], 5);
    let rollback = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "rollback",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--expected-revision",
            "5",
        ],
        &home,
    );
    assert_eq!(rollback["current_version"], 2);
    assert_eq!(rollback["enabled"], true);
    assert_eq!(rollback["revision"], 6);
    assert_eq!(rollback["dictionary_id"], dictionary_id);
    let show_v2 = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "show",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--version",
            "2",
        ],
        &home,
    );
    assert_eq!(show_v2["current"], true);
    assert_eq!(show_v2["terms"].as_array().unwrap().len(), 2);
    assert!(show_v2["terms"]
        .as_array()
        .unwrap()
        .iter()
        .any(|term| term["target"] == "Treesitter"));

    // Update after rollback uses max historical version + 1.
    let v4 = json!([
        {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "user"},
        {"target": "LSP", "aliases": null, "source_type": "project"},
        {"target": "Treesitter", "aliases": null, "source_type": "project"}
    ]);
    fs::write(&file, dict_json(v4)).unwrap();
    let v4_preview = dictionary_preview(&home, &data, &file, "editor", "personal", None);
    assert_eq!(v4_preview["expected_revision"], 6);
    assert_eq!(v4_preview["target_version"], 4);
    let v4_applied = preview_and_apply(&home, &data, &file, "editor", "personal", None);
    assert_eq!(v4_applied["version"], 4);
    let show_v3 = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "show",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--version",
            "3",
        ],
        &home,
    );
    assert_eq!(show_v3["terms"].as_array().unwrap().len(), 2);

    // Delete requires --yes, then same-name recreate has a new id and old tokens fail.
    let no_confirm = run_error(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "delete",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--expected-revision",
            "7",
        ],
        &home,
        None,
    );
    assert_eq!(error_code(&no_confirm), "confirmation_required");
    let deleted = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "delete",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--expected-revision",
            "7",
            "--yes",
        ],
        &home,
    );
    assert_eq!(deleted["removed"], true);
    fs::write(&file, dict_json(v1)).unwrap();
    let recreated = preview_and_apply(&home, &data, &file, "editor", "personal", None);
    assert_eq!(recreated["version"], 1);
    assert_eq!(recreated["revision"], 1);
    assert_ne!(recreated["dictionary_id"], dictionary_id.as_str());
    fs::write(&file, dict_json(v2)).unwrap();
    let stale = dictionary_apply(
        &home,
        &data,
        &file,
        "editor",
        "personal",
        None,
        &old_update_token,
    );
    assert_eq!(error_code(&stale), "stale_suggestion");
}

#[test]
fn concurrent_dictionary_apply_only_one_wins_and_faults_roll_back() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let data_dir = data.to_str().unwrap().to_string();
    let file = root.path().join("dict.json");
    fs::write(
        &file,
        dict_json(json!([
            {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project"}
        ])),
    )
    .unwrap();
    let preview = dictionary_preview(&home, &data, &file, "editor", "personal", None);
    let token = preview["preview_token"].as_str().unwrap().to_string();
    let home_arc = Arc::new(home.clone());
    let file_arc = Arc::new(file.clone());
    let data_arc = Arc::new(data.clone());
    let token_arc = Arc::new(token);
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let home = home_arc.clone();
            let file = file_arc.clone();
            let data = data_arc.clone();
            let token = token_arc.clone();
            thread::spawn(move || {
                let mut cmd = clean_command(
                    &[
                        "--data-dir",
                        data.to_str().unwrap(),
                        "memory",
                        "dictionary",
                        "import",
                        "--input",
                        file.to_str().unwrap(),
                        "--format",
                        "json",
                        "--name",
                        "editor",
                        "--scope",
                        "personal",
                        "--apply",
                        "--preview-token",
                        &token,
                    ],
                    &home,
                );
                run_value(&mut cmd, None, false)
            })
        })
        .collect();
    let outputs: Vec<Output> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let successes = outputs.iter().filter(|o| o.status.success()).count();
    let failures: Vec<String> = outputs
        .iter()
        .filter(|o| !o.status.success())
        .map(error_code)
        .collect();
    assert_eq!(successes, 1);
    assert_eq!(failures, vec!["stale_suggestion".to_string()]);

    // Fault during a subsequent import leaves the current version intact.
    let file2 = root.path().join("dict2.json");
    fs::write(
        &file2,
        dict_json(json!([
            {"target": "Neovim", "aliases": ["牛维姆", "Neo"], "source_type": "project"},
            {"target": "LSP", "aliases": null, "source_type": "project"}
        ])),
    )
    .unwrap();
    let preview2 = dictionary_preview(&home, &data, &file2, "editor", "personal", None);
    let token2 = preview2["preview_token"].as_str().unwrap().to_string();
    let mut cmd = clean_command(
        &[
            "--data-dir",
            &data_dir,
            "memory",
            "dictionary",
            "import",
            "--input",
            file2.to_str().unwrap(),
            "--format",
            "json",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--apply",
            "--preview-token",
            &token2,
        ],
        &home,
    );
    cmd.env("S2T_MEMORY_FAULT", "dictionary_import_abort");
    let aborted = run_value(&mut cmd, None, false);
    assert_eq!(error_code(&aborted), "fault_injected");
    let show = run_json(
        &[
            "--data-dir",
            &data_dir,
            "memory",
            "dictionary",
            "show",
            "--name",
            "editor",
            "--scope",
            "personal",
        ],
        &home,
    );
    assert_eq!(show["dictionary"]["current_version"], 1);
    assert_eq!(show["dictionary"]["revision"], 1);
    assert_eq!(show["terms"].as_array().unwrap().len(), 1);

    // Apply cleanly, then a rollback fault also leaves the pointer intact.
    let applied = parse(&dictionary_apply(
        &home, &data, &file2, "editor", "personal", None, &token2,
    ));
    assert_eq!(applied["version"], 2);
    let mut rollback_cmd = clean_command(
        &[
            "--data-dir",
            &data_dir,
            "memory",
            "dictionary",
            "rollback",
            "--name",
            "editor",
            "--scope",
            "personal",
            "--expected-revision",
            "2",
        ],
        &home,
    );
    rollback_cmd.env("S2T_MEMORY_FAULT", "dictionary_rollback_abort");
    let rollback_aborted = run_value(&mut rollback_cmd, None, false);
    assert_eq!(error_code(&rollback_aborted), "fault_injected");
    let show_after = run_json(
        &[
            "--data-dir",
            &data_dir,
            "memory",
            "dictionary",
            "show",
            "--name",
            "editor",
            "--scope",
            "personal",
        ],
        &home,
    );
    assert_eq!(show_after["dictionary"]["current_version"], 2);
    assert_eq!(show_after["dictionary"]["revision"], 2);
}

fn create_schema4_database(data: &Path) {
    fs::create_dir_all(data).unwrap();
    let conn = rusqlite::Connection::open(data.join("memory.sqlite3")).unwrap();
    for sql in [
        include_str!("../../memory-storage/migrations/0001_init.sql"),
        include_str!("../../memory-storage/migrations/0002_learning.sql"),
        include_str!("../../memory-storage/migrations/0003_feedback.sql"),
        include_str!("../../memory-storage/migrations/0004_projects.sql"),
    ] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 4).unwrap();
    conn.execute(
        "INSERT INTO meta(key, value) VALUES ('db_generation', 'g-old-schema4')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO policy_state(id, mode, policy_version, auto_confirmed_version, updated_at)
         VALUES (1, 'legacy', 'dynamic-v2', NULL, ?1)",
        [NOW],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO projects(project_id, revision, created_at, updated_at)
         VALUES ('proj-a', 1, ?1, ?1)",
        [NOW],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO project_packs(project_id, pack_id, version, license, source, digest, enabled, current, imported_at)
         VALUES ('proj-a', 'editor', 1, 'MIT', 'synthetic', 'abc', 1, 1, ?1)",
        [NOW],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO project_terms(project_id, pack_id, pack_version, source, target, status, origin, created_at)
         VALUES ('proj-a', 'editor', 1, '牛维姆', 'Neovim', 'candidate', 'pack', ?1)",
        [NOW],
    )
    .unwrap();
    drop(conn);
    fs::set_permissions(
        data.join("memory.sqlite3"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
}

#[test]
fn schema4_upgrade_preserves_data_has_private_backup_and_handles_faults_and_newer_schema() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let data = root.path().join("data");
    create_schema4_database(&data);

    // Interrupted migration rolls back atomically and leaves the backup.
    let mut fault_cmd = clean_command(
        &["--data-dir", data.to_str().unwrap(), "memory", "init"],
        &home,
    );
    fault_cmd.env("S2T_MEMORY_FAULT", "migration_abort");
    let fault = run_value(&mut fault_cmd, None, false);
    assert_eq!(error_code(&fault), "migration_failed");
    {
        let conn = rusqlite::Connection::open(data.join("memory.sqlite3")).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 4);
    }
    let backup = data.join("memory.sqlite3.bak.v4");
    assert!(backup.exists());
    assert_eq!(
        fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );

    // Retry upgrades to schema 5 and preserves generation and project records.
    let init = run_json(
        &["--data-dir", data.to_str().unwrap(), "memory", "init"],
        &home,
    );
    assert_eq!(init["schema_version"], 5);
    assert_eq!(init["migrated_from"], 4);
    assert_eq!(init["db_generation"], "g-old-schema4");
    {
        let conn = rusqlite::Connection::open(data.join("memory.sqlite3")).unwrap();
        let pack_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM project_packs", [], |row| row.get(0))
            .unwrap();
        let term_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM project_terms", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pack_count, 1);
        assert_eq!(term_count, 1);
    }

    // A newer database refuses writes and correct degrades safely.
    {
        let conn = rusqlite::Connection::open(data.join("memory.sqlite3")).unwrap();
        conn.pragma_update(None, "user_version", 6).unwrap();
    }
    let newer = run_error(
        &["--data-dir", data.to_str().unwrap(), "memory", "init"],
        &home,
        None,
    );
    assert_eq!(error_code(&newer), "schema_too_new");
    let corrected = run_stdin(
        &["--data-dir", data.to_str().unwrap(), "correct"],
        &home,
        &json!({"v": 1, "text": "原样返回"}).to_string(),
    );
    assert_eq!(corrected["not_ready"], true);
    assert_eq!(corrected["text"], "原样返回");
}

#[test]
fn schema4_readonly_preview_does_not_migrate_or_create_files() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let data = root.path().join("data");
    create_schema4_database(&data);
    let before = fs::read(data.join("memory.sqlite3")).unwrap();
    let list = run_error(
        &[
            "--data-dir",
            data.to_str().unwrap(),
            "memory",
            "dictionary",
            "list",
            "--scope",
            "personal",
        ],
        &home,
        None,
    );
    assert_eq!(error_code(&list), "not_ready");
    {
        let conn = rusqlite::Connection::open(data.join("memory.sqlite3")).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 4);
    }
    assert_eq!(fs::read(data.join("memory.sqlite3")).unwrap(), before);
    assert!(!data.join("memory.sqlite3.bak.v4").exists());
}

#[test]
fn dictionary_project_scope_requires_project_id_and_rejects_old_pack_name_conflict() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let data_dir = data.to_str().unwrap();
    let file = root.path().join("dict.json");
    fs::write(
        &file,
        dict_json(json!([
            {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project"}
        ])),
    )
    .unwrap();
    let missing_project = run_error(
        &[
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
            "editor",
            "--scope",
            "project",
        ],
        &home,
        None,
    );
    assert_eq!(error_code(&missing_project), "invalid_request");
    let personal_with_project = run_error(
        &[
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
            "editor",
            "--scope",
            "personal",
            "--project-id",
            "proj-a",
        ],
        &home,
        None,
    );
    assert_eq!(error_code(&personal_with_project), "invalid_request");

    // Old project pack with the same name in the same project conflicts and asks for rename.
    let pack = json!({
        "v": 1,
        "db_generation": "g-dictionary-test",
        "project_id": "proj-a",
        "project_revision": 0,
        "pack": {
            "format_version": 1,
            "pack_id": "editor",
            "version": 1,
            "license": "MIT",
            "source": "synthetic",
            "terms": [{"source": "牛维姆", "target": "Neovim"}],
            "files": {}
        }
    })
    .to_string();
    let imported = run_stdin(
        &["--data-dir", data_dir, "memory", "project", "import"],
        &home,
        &pack,
    );
    assert_eq!(imported["revision"], 1);
    let conflict_preview =
        dictionary_preview(&home, &data, &file, "editor", "project", Some("proj-a"));
    assert_eq!(
        conflict_preview["conflicts"][0]["reason"],
        "project_pack_name_conflict"
    );
    let token = conflict_preview["preview_token"].as_str().unwrap();
    let conflict = dictionary_apply(
        &home,
        &data,
        &file,
        "editor",
        "project",
        Some("proj-a"),
        token,
    );
    assert_eq!(error_code(&conflict), "conflict");
}
