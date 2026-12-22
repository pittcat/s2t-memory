use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_s2t-memory");

fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(relative)
}

fn run(args: &[&str], home: &Path) -> Output {
    Command::new(BIN)
        .args(args)
        .env("HOME", home)
        .env_remove("S2T_MEMORY_DATA_DIR")
        .env_remove("S2T_MEMORY_RESOURCES_DIR")
        .env_remove("S2T_MEMORY_SKILLS_DIR")
        .env_remove("S2T_MEMORY_GENERATION")
        .output()
        .expect("run s2t-memory")
}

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

#[test]
fn setup_and_help_are_read_only_and_report_build_capabilities() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let setup_output = run(&["setup"], &home);
    assert!(setup_output.status.success());
    let value: Value = serde_json::from_slice(&setup_output.stdout).unwrap();
    assert_eq!(value["v"], 1);
    assert_eq!(value["ok"], true);
    assert_eq!(value["setup"]["binary"]["protocol_version"], 1);
    assert_eq!(value["setup"]["binary"]["schema_version"], 6);
    let enhancement = &value["setup"]["enhancement"];
    assert_eq!(
        enhancement["modes"],
        serde_json::json!(["off", "suggest", "protect"])
    );
    assert_eq!(enhancement["default_mode"], "suggest");
    assert_eq!(
        enhancement["enhance_options"],
        serde_json::json!(compiled())
    );
    assert_eq!(
        enhancement["qualified_options"],
        serde_json::json!(["unicode", "pinyin", "spelling"])
    );
    assert_eq!(
        enhancement["experimental_options"],
        serde_json::json!(["index"])
    );
    assert!(enhancement["qualified_build_command"]
        .as_str()
        .unwrap()
        .contains("--features unicode,pinyin,spelling"));
    assert!(!enhancement["notes"].as_array().unwrap().is_empty());
    // Default build compiles the qualified set; the minimal baseline uses
    // --no-default-features and is reported explicitly.
    assert!(!value["setup"]["binary"]["build_command"]
        .as_str()
        .unwrap()
        .contains("--features"));
    assert!(value["setup"]["binary"]["baseline_build_command"]
        .as_str()
        .unwrap()
        .contains("--no-default-features"));

    let help = run(&["--help"], &home);
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("correct --enhance"));
    assert!(help_text.contains("install-skills --scope global"));
    assert!(help_text.contains("install-skills --scope project --project-dir <PROJECT>"));
    assert!(help_text.contains("S2T_MEMORY_DATA_DIR"));
    assert!(help_text.contains("S2T.nvim"));
    if compiled().is_empty() {
        assert!(help_text.contains("compiled: none"));
    } else {
        assert!(help_text.contains(&format!("compiled: {}", compiled().join(","))));
    }
    assert_eq!(
        fs::read_dir(&home).unwrap().count(),
        0,
        "setup/help must not create files or default data directories"
    );
}

#[test]
fn skills_docs_and_evals_are_synced_with_enhance_cli() {
    let setup_skill = fs::read_to_string(repo_path("skills/s2t-memory-setup/SKILL.md")).unwrap();
    assert!(setup_skill.contains("--enhance"));
    assert!(setup_skill.contains("unicode,pinyin,spelling"));
    assert!(setup_skill.contains("bad_arguments"));
    assert!(setup_skill.contains("index"));
    assert!(setup_skill.contains("mode"));
    assert!(setup_skill.contains("Never copy real transcripts"));

    let analyze_skill =
        fs::read_to_string(repo_path("skills/s2t-memory-analyze/SKILL.md")).unwrap();
    assert!(analyze_skill.contains("--enhance"));
    assert!(analyze_skill.contains("read-only"));
    assert!(
        analyze_skill.contains("never\n   auto-confirm")
            || analyze_skill.contains("never auto-confirm")
    );
    assert!(analyze_skill.contains("memory confirm"));

    let report =
        fs::read_to_string(repo_path("skills/s2t-memory-analyze/references/report.md")).unwrap();
    assert!(report.contains("--enhance"));

    let dictionary_skill =
        fs::read_to_string(repo_path("skills/s2t-memory-dictionary/SKILL.md")).unwrap();
    assert!(dictionary_skill.contains("draft-only"));
    assert!(dictionary_skill.contains("preview_token"));
    assert!(dictionary_skill.contains("Never edit SQLite"));
    for relative_ref in [
        "references/formats.md",
        "references/project-sources.md",
        "references/update.md",
    ] {
        assert!(repo_path("skills/s2t-memory-dictionary")
            .join(relative_ref)
            .is_file());
    }

    for relative in [
        "skills/s2t-memory-setup/evals/cases.json",
        "skills/s2t-memory-analyze/evals/cases.json",
        "skills/s2t-memory-dictionary/evals/cases.json",
    ] {
        let text = fs::read_to_string(repo_path(relative)).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["version"], 1);
        let cases = value["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            assert!(
                case["commands"].as_array().unwrap().len() >= 2,
                "{relative}"
            );
            assert!(
                !case["expected"].as_array().unwrap().is_empty(),
                "{relative}"
            );
        }
    }
    let setup_evals: Value = serde_json::from_str(
        &fs::read_to_string(repo_path("skills/s2t-memory-setup/evals/cases.json")).unwrap(),
    )
    .unwrap();
    let setup_names: Vec<&str> = setup_evals["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(setup_names.contains(&"enhance_options_match_compiled_build"));
    assert!(setup_names.contains(&"enhancement_rollback_and_synthetic_verification"));

    let analyze_evals: Value = serde_json::from_str(
        &fs::read_to_string(repo_path("skills/s2t-memory-analyze/evals/cases.json")).unwrap(),
    )
    .unwrap();
    let analyze_names: Vec<&str> = analyze_evals["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(analyze_names.contains(&"enhancement_suggestions_remain_readonly"));
}

#[test]
fn release_and_operations_docs_describe_qualified_build_and_rollback() {
    for relative in ["README.md", "docs/operations.md", "docs/protocol-v1.md"] {
        let text = fs::read_to_string(repo_path(relative)).unwrap();
        assert!(text.contains("--enhance"), "{relative}");
        assert!(text.contains("unicode,pinyin,spelling"), "{relative}");
    }
    let report = fs::read_to_string(repo_path("docs/reports/term-suggestions.md")).unwrap();
    assert!(report.contains("index") && report.contains("不进入正式发布组合"));
    assert!(report.contains("--enhance"));
    let dependencies = fs::read_to_string(repo_path("docs/dependencies.md")).unwrap();
    for name in [
        "unicode-normalization",
        "pinyin",
        "rapidfuzz",
        "aho-corasick",
    ] {
        assert!(dependencies.contains(name), "{name}");
    }
    let script = fs::read_to_string(repo_path("scripts/package_release.sh")).unwrap();
    assert!(script.contains("unicode,pinyin,spelling"));
    assert!(script.contains("--features \"$features\""));
    assert!(script.contains("compiled: unicode,pinyin,spelling"));
    assert!(script.contains("s2t-memory-dictionary"));
}

#[test]
fn install_skills_supports_global_and_project_scopes() {
    let roots = TempDir::new().unwrap();
    let home = roots.path().join("home");
    let project = roots.path().join("project");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    // Unrelated skills must survive reinstall.
    let unrelated = home.join(".agents/skills/other-skill/SKILL.md");
    fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
    fs::write(&unrelated, "other").unwrap();
    let project_unrelated = project.join(".claude/skills/project-other/SKILL.md");
    fs::create_dir_all(project_unrelated.parent().unwrap()).unwrap();
    fs::write(&project_unrelated, "other").unwrap();

    let source = repo_path("skills");
    let source_str = source.to_str().unwrap();
    let global = run(
        &[
            "install-skills",
            "--scope",
            "global",
            "--skills-dir",
            source_str,
        ],
        &home,
    );
    assert!(global.status.success(), "{:?}", global);
    let global_json: Value = serde_json::from_slice(&global.stdout).unwrap();
    assert_eq!(global_json["v"], 1);
    assert_eq!(global_json["ok"], true);
    assert_eq!(global_json["install_skills"]["scope"], "global");
    assert_eq!(
        global_json["install_skills"]["skills"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    for base in [".agents/skills", ".claude/skills"] {
        for skill in [
            "s2t-memory-analyze",
            "s2t-memory-setup",
            "s2t-memory-dictionary",
        ] {
            assert!(home.join(base).join(skill).join("SKILL.md").is_file());
        }
    }
    assert_eq!(fs::read_to_string(&unrelated).unwrap(), "other");
    assert!(!home.join(".local").exists());
    assert!(!project.join(".agents").exists());

    let project_output = run(
        &[
            "install-skills",
            "--scope",
            "project",
            "--project-dir",
            project.to_str().unwrap(),
            "--skills-dir",
            source_str,
        ],
        &home,
    );
    assert!(project_output.status.success(), "{:?}", project_output);
    let project_json: Value = serde_json::from_slice(&project_output.stdout).unwrap();
    assert_eq!(project_json["install_skills"]["scope"], "project");
    for base in [".agents/skills", ".claude/skills"] {
        for skill in [
            "s2t-memory-analyze",
            "s2t-memory-setup",
            "s2t-memory-dictionary",
        ] {
            assert!(project.join(base).join(skill).join("SKILL.md").is_file());
        }
    }
    assert!(project
        .join(".agents/skills/s2t-memory-dictionary/scripts/refresh.py")
        .is_file());
    assert_eq!(fs::read_to_string(&project_unrelated).unwrap(), "other");
    assert!(!project.join("memory.sqlite3").exists());
}

#[test]
fn install_skills_rejects_bad_scope_missing_project_and_bad_source() {
    let root = TempDir::new().unwrap();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let source = repo_path("skills");
    let source_str = source.to_str().unwrap();

    let missing_project = run(
        &[
            "install-skills",
            "--scope",
            "project",
            "--skills-dir",
            source_str,
        ],
        &home,
    );
    assert!(!missing_project.status.success());
    assert_eq!(missing_project.status.code(), Some(2));
    let value: Value = serde_json::from_slice(&missing_project.stdout).unwrap();
    assert_eq!(value["error"]["code"], "bad_arguments");

    let absent_root = root.path().join("does-not-exist");
    let absent = run(
        &[
            "install-skills",
            "--scope",
            "project",
            "--project-dir",
            absent_root.to_str().unwrap(),
            "--skills-dir",
            source_str,
        ],
        &home,
    );
    assert!(!absent.status.success());
    let value: Value = serde_json::from_slice(&absent.stdout).unwrap();
    assert_eq!(value["error"]["code"], "not_found");
    assert!(!absent_root.exists());

    let bad_source = root.path().join("bad-skills");
    fs::create_dir_all(&bad_source).unwrap();
    let bad = run(
        &[
            "install-skills",
            "--scope",
            "global",
            "--skills-dir",
            bad_source.to_str().unwrap(),
        ],
        &home,
    );
    assert!(!bad.status.success());
    let value: Value = serde_json::from_slice(&bad.stdout).unwrap();
    assert_eq!(value["error"]["code"], "skills_not_found");
    assert!(!home.join(".agents").exists());
    assert!(!home.join(".claude").exists());
}
