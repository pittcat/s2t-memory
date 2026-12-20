use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_memory-suggest");

fn write_pack(dir: &Path, file: &str, value: &Value) -> std::path::PathBuf {
    let path = dir.join(file);
    fs::write(&path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    path
}

fn fixture_pack() -> Value {
    json!({
        "format_version": 1,
        "name": "suggest-fixture",
        "version": "1.0.0",
        "source": "local:synthetic-test",
        "license": "MIT",
        "terms": ["Neovim", "Claude", "Google", "Go", "Rust", "Tmux"],
        "aliases": [
            {"alias": "牛维姆", "term": "Neovim"},
            {"alias": "克劳德", "term": "Claude"},
            {"alias": "Cloud", "term": "Claude"},
            {"alias": "人物", "term": "Rust"}
        ],
        "protection_phrases": ["Google Cloud"],
        "context": {
            "Neovim": ["插件", "配置", "lua"],
            "Claude": ["模型", "提示词", "anthropic"],
            "Google": ["搜索", "公司", "google.com"],
            "Go": ["golang", "goroutine", "并发", "语言", "编译"],
            "Rust": ["cargo", "rustc", "borrow", "语言", "内存安全", "编译"],
            "Tmux": ["会话", "窗格"]
        }
    })
}

fn install_pack(root: &Path, source_dir: &Path, name: &str, value: &Value) {
    let path = write_pack(source_dir, &format!("{name}.json"), value);
    let output = run_raw(
        &[
            "--packs-dir",
            root.to_str().unwrap(),
            "packs",
            "install",
            "--pack",
            path.to_str().unwrap(),
        ],
        None,
    );
    assert!(
        output.status.success(),
        "install failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_raw(args: &[&str], stdin: Option<&str>) -> Output {
    Command::new(BIN)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            if let Some(text) = stdin {
                let mut handle = child.stdin.take().unwrap();
                handle.write_all(text.as_bytes()).unwrap();
            }
            child.wait_with_output()
        })
        .expect("run memory-suggest")
}

fn suggest_json(
    packs_root: Option<&Path>,
    data_dir: Option<&Path>,
    flags: &[&str],
    text: &str,
) -> Value {
    let mut args: Vec<String> = vec![BIN.to_string()];
    if let Some(root) = packs_root {
        args.push("--packs-dir".to_string());
        args.push(root.to_string_lossy().to_string());
    }
    args.push("suggest".to_string());
    if let Some(data_dir) = data_dir {
        args.push("--data-dir".to_string());
        args.push(data_dir.to_string_lossy().to_string());
    }
    args.extend(flags.iter().map(|flag| flag.to_string()));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_raw(&refs[1..], Some(&json!({"v": 1, "text": text}).to_string()));
    assert!(
        output.status.success(),
        "suggest failed: status={:?} stdout={} stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("suggest json")
}

fn setup_personal(dir: &Path) {
    memory_storage::init(dir, Some("g-suggest")).unwrap();
    let now = memory_storage::parse_time("2026-12-20T02:01:00Z").unwrap();
    let store = memory_storage::open_store(dir, now).unwrap();
    store
        .add_rule("牛维姆", "Neovim", memory_storage::STATE_ACTIVE, false)
        .unwrap();
    store
        .add_rule("克劳德", "Claude", memory_storage::STATE_ACTIVE, false)
        .unwrap();
}

fn top_candidate(value: &Value) -> Option<&Value> {
    value["suggestions"]
        .as_array()?
        .first()?
        .get("candidates")?
        .as_array()?
        .first()
}

#[test]
fn ae6_aliases_and_phonetic_channels_are_independently_switchable() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    setup_personal(&data_dir);
    let packs_root = tmp.path().join("packs");
    let source_dir = tmp.path().join("packs-source");
    fs::create_dir_all(&source_dir).unwrap();
    install_pack(&packs_root, &source_dir, "fixture", &fixture_pack());

    let default_out = suggest_json(
        Some(&packs_root),
        Some(&data_dir),
        &[],
        "首次遇到纽维姆这个写法",
    );
    let top = top_candidate(&default_out).expect("AE6 candidate");
    assert_eq!(top["term"], "Neovim");
    assert_eq!(top["channel"], "alias");
    assert_eq!(top["layer"], "confirmed_alias");
    assert_eq!(top["reason"], "homophone_of_alias");
    assert_eq!(top["matched_form"], "牛维姆");
    assert!(top.get("applied").is_none());

    // Disabling the alias channel leaves the cross-language term pronunciation channel.
    let no_alias = suggest_json(
        Some(&packs_root),
        Some(&data_dir),
        &["--disable-alias"],
        "首次遇到纽维姆这个写法",
    );
    let top = top_candidate(&no_alias).expect("phonetic candidate");
    assert_eq!(top["term"], "Neovim");
    assert_eq!(top["channel"], "phonetic");
    assert_eq!(top["reason"], "term_pronunciation");
    assert_eq!(
        no_alias["suggestions"][0]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Disabling phonetics keeps the confirmed-alias homophone channel.
    let no_phonetic = suggest_json(
        Some(&packs_root),
        Some(&data_dir),
        &["--disable-phonetic"],
        "首次遇到纽维姆这个写法",
    );
    let top = top_candidate(&no_phonetic).expect("alias candidate");
    assert_eq!(top["term"], "Neovim");
    assert_eq!(top["channel"], "alias");
    assert_eq!(top["layer"], "confirmed_alias");

    // The independent experiment tool must not modify production output or storage.
    let bytes_before = fs::read(data_dir.join("memory.sqlite3")).unwrap();
    let _ = suggest_json(
        Some(&packs_root),
        Some(&data_dir),
        &[],
        "首次遇到纽维姆这个写法",
    );
    let bytes_after = fs::read(data_dir.join("memory.sqlite3")).unwrap();
    assert_eq!(bytes_before, bytes_after, "suggest is read-only");
}

#[test]
fn ae7_protected_phrase_and_ordinary_confusables_abstain_without_context() {
    let tmp = TempDir::new().unwrap();
    let packs_root = tmp.path().join("packs");
    let source_dir = tmp.path().join("packs-source");
    fs::create_dir_all(&source_dir).unwrap();
    install_pack(&packs_root, &source_dir, "fixture", &fixture_pack());

    // AE7: Cloud -> Claude is suppressed inside the protected Google Cloud phrase.
    let protected = suggest_json(Some(&packs_root), None, &[], "Google Cloud");
    assert!(
        protected["suggestions"].as_array().unwrap().is_empty(),
        "{protected}"
    );
    let reasons: Vec<&str> = protected["abstentions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["reason"].as_str())
        .collect();
    assert!(
        reasons.contains(&"protected_context"),
        "expected protected_context abstention, got {reasons:?}"
    );

    // Ordinary/confusable words without context abstain.
    for text in ["go", "rust", "rusty", "人物", "任务"] {
        let out = suggest_json(Some(&packs_root), None, &[], text);
        assert!(
            out["suggestions"].as_array().unwrap().is_empty(),
            "{text}: {out}"
        );
        let abstentions = out["abstentions"]
            .as_array()
            .unwrap_or_else(|| panic!("{text}: missing abstentions: {out}"));
        assert!(
            abstentions
                .iter()
                .any(|a| a["reason"] == "ordinary_or_confusable_without_context"),
            "{text}: {out}"
        );
    }

    // Reliable context disambiguates and permits the suggestion.
    let rust_ctx = suggest_json(Some(&packs_root), None, &[], "写Rust语言时讨论 rust");
    let top = top_candidate(&rust_ctx).unwrap_or_else(|| panic!("{rust_ctx}"));
    assert_eq!(top["term"], "Rust");
    assert_eq!(top["context_supported"], true);
    let go_ctx = suggest_json(Some(&packs_root), None, &[], "用go语言和并发写服务");
    let top = top_candidate(&go_ctx).unwrap_or_else(|| panic!("{go_ctx}"));
    assert_eq!(top["term"], "Go");
    assert_eq!(top["context_supported"], true);
}

#[test]
fn variants_edits_ties_and_equal_scores_are_deterministic() {
    let tmp = TempDir::new().unwrap();
    let packs_root = tmp.path().join("packs");
    let source_dir = tmp.path().join("packs-source");
    fs::create_dir_all(&source_dir).unwrap();
    install_pack(&packs_root, &source_dir, "fixture", &fixture_pack());

    let neovmi = suggest_json(Some(&packs_root), None, &[], "Neovmi");
    let top = top_candidate(&neovmi).unwrap_or_else(|| panic!("{neovmi}"));
    assert_eq!(top["term"], "Neovim");
    assert_eq!(top["channel"], "edit_distance");

    let neo_vim = suggest_json(Some(&packs_root), None, &[], "neo vim");
    let top = top_candidate(&neo_vim).unwrap_or_else(|| panic!("{neo_vim}"));
    assert_eq!(top["term"], "Neovim");
    assert_eq!(top["channel"], "variant");

    // Repeated requests are byte-identical and stable.
    let a = suggest_json(Some(&packs_root), None, &[], "Neovmi");
    let b = suggest_json(Some(&packs_root), None, &[], "Neovmi");
    assert_eq!(a, b);
    for suggestion in a["suggestions"].as_array().unwrap() {
        let candidates = suggestion["candidates"].as_array().unwrap();
        assert!(!candidates.is_empty() && candidates.len() <= 3);
        let mut terms = std::collections::BTreeSet::new();
        let mut last_score = f64::INFINITY;
        for candidate in candidates {
            let score = candidate["score"].as_f64().unwrap();
            assert!(score <= last_score + 1e-12);
            last_score = score;
            assert!(terms.insert(candidate["term"].as_str().unwrap().to_string()));
        }
    }

    // Two enabled packs with the same alias and score must abstain, not pick.
    let tie_root = tmp.path().join("tie-packs");
    let tie_source = tmp.path().join("tie-source");
    fs::create_dir_all(&tie_source).unwrap();
    let pack_a = json!({
        "name": "pack-a", "version": "1.0.0", "source": "local:a", "license": "MIT",
        "terms": ["Neovim"], "aliases": [{"alias": "同音", "term": "Neovim"}]
    });
    let pack_b = json!({
        "name": "pack-b", "version": "1.0.0", "source": "local:b", "license": "MIT",
        "terms": ["Claude"], "aliases": [{"alias": "同音", "term": "Claude"}]
    });
    install_pack(&tie_root, &tie_source, "a", &pack_a);
    install_pack(&tie_root, &tie_source, "b", &pack_b);
    let tie = suggest_json(Some(&tie_root), None, &[], "同音");
    assert!(
        tie["suggestions"].as_array().unwrap().is_empty(),
        "equal-score targets must abstain: {tie}"
    );
    let reasons: Vec<&str> = tie["abstentions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["reason"].as_str())
        .collect();
    assert!(reasons.contains(&"ambiguous_equal_score"), "{tie}");
}

#[test]
fn no_dictionary_missing_pronunciation_and_unreadable_snapshot_behaviour() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    setup_personal(&data_dir);
    // No dictionary packs: confirmed alias and personal-target edit still work.
    let no_dict = suggest_json(None, Some(&data_dir), &[], "纽维姆");
    let top = top_candidate(&no_dict).unwrap_or_else(|| panic!("{no_dict}"));
    assert_eq!(top["term"], "Neovim");
    assert_eq!(top["channel"], "alias");
    let edit_no_dict = suggest_json(None, Some(&data_dir), &[], "Neovmi");
    let top = top_candidate(&edit_no_dict).unwrap_or_else(|| panic!("{edit_no_dict}"));
    assert_eq!(top["term"], "Neovim");
    assert_eq!(top["channel"], "edit_distance");

    // A pack term with missing/fallback pronunciation still serves other channels.
    let packs_root = tmp.path().join("packs");
    let source_dir = tmp.path().join("packs-source");
    fs::create_dir_all(&source_dir).unwrap();
    let odd_pack = json!({
        "name": "odd", "version": "1.0.0", "source": "local:odd", "license": "MIT",
        "terms": ["Zyxwv"], "aliases": []
    });
    let odd_pack_cjk = json!({
        "name": "odd-cjk", "version": "1.0.0", "source": "local:odd", "license": "MIT",
        "terms": ["自定义词"], "aliases": []
    });
    install_pack(&packs_root, &source_dir, "odd", &odd_pack);
    install_pack(&packs_root, &source_dir, "odd-cjk", &odd_pack_cjk);
    let fallback = suggest_json(Some(&packs_root), None, &[], "Zyxww");
    let top = top_candidate(&fallback).unwrap_or_else(|| panic!("{fallback}"));
    assert_eq!(top["term"], "Zyxwv");
    assert_eq!(top["channel"], "edit_distance");

    // A corrupt/unreadable personal snapshot refuses suggestions instead of
    // skipping personal vetoes.
    let corrupt_dir = tmp.path().join("corrupt");
    fs::create_dir_all(&corrupt_dir).unwrap();
    fs::write(corrupt_dir.join("memory.sqlite3"), b"not a sqlite database").unwrap();
    let output = run_raw(
        &["suggest", "--data-dir", corrupt_dir.to_str().unwrap()],
        Some(r#"{"v":1,"text":"纽维姆"}"#),
    );
    assert_eq!(output.status.code(), Some(2));
    let err: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(err["error"]["code"], "db_corrupt");

    let missing_dir = tmp.path().join("missing-data");
    let output = run_raw(
        &["suggest", "--data-dir", missing_dir.to_str().unwrap()],
        Some(r#"{"v":1,"text":"纽维姆"}"#),
    );
    assert_eq!(output.status.code(), Some(2));
    let err: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(err["error"]["code"], "not_ready");
}

#[test]
fn snapshot_vetoes_apply_to_non_alias_channels_and_paused_sources() {
    let tmp = TempDir::new().unwrap();
    let packs_root = tmp.path().join("packs");
    let source_dir = tmp.path().join("packs-source");
    fs::create_dir_all(&source_dir).unwrap();
    install_pack(&packs_root, &source_dir, "fixture", &fixture_pack());

    let rejected_dir = tmp.path().join("rejected-data");
    memory_storage::init(&rejected_dir, Some("g-veto-rejected")).unwrap();
    let now = memory_storage::parse_time("2026-12-20T02:01:00Z").unwrap();
    {
        let store = memory_storage::open_store(&rejected_dir, now).unwrap();
        let rule = store
            .add_rule("Neovmi", "Neovim", memory_storage::STATE_PENDING, false)
            .unwrap();
        store.reject_rule(&rule.id).unwrap();
    }
    let rejected = suggest_json(Some(&packs_root), Some(&rejected_dir), &[], "Neovmi");
    assert!(
        rejected["suggestions"].as_array().unwrap().is_empty(),
        "rejected Neovmi -> Neovim must veto edit-distance and other channels: {rejected}"
    );

    let paused_dir = tmp.path().join("paused-data");
    memory_storage::init(&paused_dir, Some("g-veto-paused")).unwrap();
    let generation = memory_storage::open_store(&paused_dir, now)
        .unwrap()
        .db_generation()
        .to_string();
    {
        let store = memory_storage::open_store(&paused_dir, now).unwrap();
        let rule = store
            .add_rule("牛维姆", "Neovim", memory_storage::STATE_ACTIVE, false)
            .unwrap();
        let outcome = store
            .learn(&memory_storage::LearnRequest {
                event_id: "veto-pause-e".into(),
                created_at: "2026-12-20T02:00:00Z".into(),
                utterance_id: "veto-pause-u".into(),
                db_generation: generation,
                segments: vec![memory_storage::LearnSegment {
                    stage: "asr".into(),
                    before: "用Neovim打开".into(),
                    after: "用牛维姆打开".into(),
                    applied: vec![memory_core::AppliedRef {
                        occurrence_id: "occ-veto-pause".into(),
                        rule_id: rule.id,
                        revision: 1,
                        from: "牛维姆".into(),
                        to: "Neovim".into(),
                        source_bytes: memory_core::ByteRange::new(3, 9),
                        display_bytes: memory_core::ByteRange::new(3, 9),
                    }],
                }],
            })
            .unwrap();
        assert_eq!(outcome.paused, 1);
    }
    let paused = suggest_json(Some(&packs_root), Some(&paused_dir), &[], "牛维姆");
    assert!(
        paused["suggestions"].as_array().unwrap().is_empty(),
        "paused source must veto alias and phonetic suggestions: {paused}"
    );
}

#[test]
fn exhaustive_reference_ranges_stable_order_and_production_isolation() {
    let tmp = TempDir::new().unwrap();
    let packs_root = tmp.path().join("packs");
    let source_dir = tmp.path().join("packs-source");
    fs::create_dir_all(&source_dir).unwrap();
    let pack = json!({
        "name": "ref", "version": "1.0.0", "source": "local:ref", "license": "MIT",
        "terms": ["Neovim"], "aliases": [{"alias": "牛维姆", "term": "Neovim"}]
    });
    install_pack(&packs_root, &source_dir, "ref", &pack);
    let text = "甲牛维姆乙牛威姆丙";
    let out = suggest_json(Some(&packs_root), None, &[], text);
    // Brute-force reference for every substring of length 3 that matches the
    // stored alias or its homophone syllables.
    let mut expected_starts = Vec::new();
    for (start, _) in text.match_indices("牛维姆") {
        expected_starts.push(start);
    }
    for (start, _) in text.match_indices("牛威姆") {
        expected_starts.push(start);
    }
    expected_starts.sort();
    let mut actual_ranges: Vec<usize> = out["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["range"][0].as_u64().unwrap() as usize)
        .collect();
    actual_ranges.sort();
    assert_eq!(actual_ranges, expected_starts, "{out}");
    for suggestion in out["suggestions"].as_array().unwrap() {
        let start = suggestion["range"][0].as_u64().unwrap() as usize;
        let end = suggestion["range"][1].as_u64().unwrap() as usize;
        assert_eq!(
            &text[start..end],
            suggestion["source_text"].as_str().unwrap()
        );
        assert_eq!(suggestion["candidates"].as_array().unwrap().len(), 1);
        assert_eq!(suggestion["candidates"][0]["term"], "Neovim");
    }

    // Production workspace does not depend on or reference the experiment tool.
    let root_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root_cargo = fs::read_to_string(root_dir.join("Cargo.toml")).unwrap();
    assert!(!root_cargo.contains("memory-suggest"));
    let cli_cargo = fs::read_to_string(root_dir.join("crates/memory-cli/Cargo.toml")).unwrap();
    assert!(!cli_cargo.contains("memory-suggest"));
    let cli_source =
        fs::read_to_string(root_dir.join("crates/memory-cli/src/commands.rs")).unwrap();
    // The production CLI now has its own built-in read-only suggestions
    // (integrated from the lightweight NLP experiment); this historical
    // experiment must remain independent and never be referenced by it.
    assert!(!cli_source.contains("memory-suggest"));
    assert!(!cli_cargo.contains("experiments/memory-suggest"));
    assert!(!root_cargo.contains("experiments/memory-suggest"));
}
