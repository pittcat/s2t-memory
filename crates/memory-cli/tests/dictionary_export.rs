use std::fs;
use std::os::unix::fs::PermissionsExt;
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

fn run_error(args: &[&str], home: &Path, _stdin: Option<&str>) -> Output {
    let output = clean_command(args, home).output().unwrap();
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
    let preview = run_json(&base, home);
    let token = preview["preview_token"].as_str().unwrap();
    let mut apply = base.clone();
    apply.push("--apply");
    apply.push("--preview-token");
    apply.push(token);
    run_json(&apply, home)
}

#[test]
fn authorized_dictionary_hotword_export_respects_scope_grants_and_disabled_state() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    let data = root.path().join("data");
    init_data(&root, &home, &data);
    let data_dir = data.to_str().unwrap();
    let file_a = root.path().join("a.json");
    let file_b = root.path().join("b.json");
    fs::write(
        &file_a,
        dict_json(json!([
            {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project"},
            {"target": "LSP", "aliases": null, "source_type": "project"}
        ])),
    )
    .unwrap();
    fs::write(
        &file_b,
        dict_json(json!([
            {"target": "SecretB", "aliases": ["森特B"], "source_type": "project"}
        ])),
    )
    .unwrap();
    let applied_a = preview_and_apply(&home, &data, &file_a, "a-dict", "project", Some("proj-a"));
    let _applied_b = preview_and_apply(&home, &data, &file_b, "b-dict", "project", Some("proj-b"));
    assert_eq!(applied_a["revision"], 1);

    // Grant one standard target in project A.
    let granted = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "allow-export",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            "1",
            "--target",
            "Neovim",
        ],
        &home,
    );
    assert_eq!(granted["revision"], 2);
    assert_eq!(granted["target"], "Neovim");
    let out = root.path().join("hotwords.txt");
    let exported = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "export-hotwords",
            "--output",
            out.to_str().unwrap(),
            "--dictionary",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        ],
        &home,
    );
    assert_eq!(exported["terms"], 1);
    assert_eq!(fs::read_to_string(&out).unwrap(), "Neovim\n");
    assert_eq!(
        fs::metadata(&out).unwrap().permissions().mode() & 0o777,
        0o600
    );

    // Default personal export does not include project dictionary data.
    let personal_out = root.path().join("personal.txt");
    let personal = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "export-hotwords",
            "--output",
            personal_out.to_str().unwrap(),
        ],
        &home,
    );
    assert_eq!(personal["terms"], 0);
    assert_eq!(fs::read_to_string(&personal_out).unwrap(), "");

    // No explicit project selection, other project and personal scope cannot see target.
    let other_out = root.path().join("other.txt");
    let other = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "export-hotwords",
            "--output",
            other_out.to_str().unwrap(),
            "--dictionary",
            "b-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-b",
        ],
        &home,
    );
    assert_eq!(other["terms"], 0);
    assert_eq!(fs::read_to_string(&other_out).unwrap(), "");
    let wrong_scope = run_error(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "export-hotwords",
            "--output",
            other_out.to_str().unwrap(),
            "--dictionary",
            "a-dict",
            "--scope",
            "personal",
        ],
        &home,
        None,
    );
    assert_eq!(error_code(&wrong_scope), "not_found");

    // Disabling blocks export even with a valid grant.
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
            "2",
        ],
        &home,
    );
    let disabled_out = root.path().join("disabled.txt");
    let disabled = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "export-hotwords",
            "--output",
            disabled_out.to_str().unwrap(),
            "--dictionary",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        ],
        &home,
    );
    assert_eq!(disabled["terms"], 0);
    assert_eq!(disabled["enabled"], false);
    assert_eq!(fs::read_to_string(&disabled_out).unwrap(), "");

    // Enable, update version -> old grant cleared.
    run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "enable",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            "3",
        ],
        &home,
    );
    let updated_file = root.path().join("a2.json");
    fs::write(
        &updated_file,
        dict_json(json!([
            {"target": "Neovim", "aliases": ["牛维姆"], "source_type": "project"},
            {"target": "LSP", "aliases": null, "source_type": "project"},
            {"target": "Tree-sitter", "aliases": null, "source_type": "project"}
        ])),
    )
    .unwrap();
    let updated = preview_and_apply(
        &home,
        &data,
        &updated_file,
        "a-dict",
        "project",
        Some("proj-a"),
    );
    assert_eq!(updated["version"], 2);
    let after_update = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "export-hotwords",
            "--output",
            disabled_out.to_str().unwrap(),
            "--dictionary",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        ],
        &home,
    );
    assert_eq!(after_update["terms"], 0);

    // Re-grant, rollback clears grants too.
    let rev = updated["revision"].as_u64().unwrap();
    let grant2 = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "allow-export",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            &rev.to_string(),
            "--target",
            "Neovim",
        ],
        &home,
    );
    let rev2 = grant2["revision"].as_u64().unwrap();
    run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "rollback",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            &rev2.to_string(),
        ],
        &home,
    );
    let after_rollback = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "export-hotwords",
            "--output",
            disabled_out.to_str().unwrap(),
            "--dictionary",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        ],
        &home,
    );
    assert_eq!(after_rollback["terms"], 0);

    // Revoke works and requires an existing grant.
    let rev3 = after_rollback["terms"].as_u64().unwrap_or(0);
    let _ = rev3;
    let current_rev = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "show",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
        ],
        &home,
    )["dictionary"]["revision"]
        .as_u64()
        .unwrap();
    let grant3 = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "allow-export",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            &current_rev.to_string(),
            "--target",
            "LSP",
        ],
        &home,
    );
    let revoke = run_json(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "revoke-export",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            &grant3["revision"].as_u64().unwrap().to_string(),
            "--target",
            "LSP",
        ],
        &home,
    );
    assert_eq!(revoke["removed"], true);
    let missing_grant = run_error(
        &[
            "--data-dir",
            data_dir,
            "memory",
            "dictionary",
            "revoke-export",
            "--name",
            "a-dict",
            "--scope",
            "project",
            "--project-id",
            "proj-a",
            "--expected-revision",
            &revoke["revision"].as_u64().unwrap().to_string(),
            "--target",
            "LSP",
        ],
        &home,
        None,
    );
    assert_eq!(error_code(&missing_grant), "not_found");
}
