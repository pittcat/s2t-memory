use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};
use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_memory-suggest");

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .arg("--packs-dir")
        .arg(root)
        .args(args)
        .output()
        .expect("run memory-suggest")
}

fn ok_json(root: &Path, args: &[&str]) -> Value {
    let output = run(root, args);
    assert!(
        output.status.success(),
        "args={args:?} status={:?} stdout={} stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("json stdout")
}

fn run_suggest(root: &Path, text: &str) -> Output {
    let mut child = Command::new(BIN)
        .arg("--packs-dir")
        .arg(root)
        .arg("suggest")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn memory-suggest suggest");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{{\"v\":1,\"text\":{}}}", json!(text)).as_bytes())
        .unwrap();
    child.wait_with_output().expect("wait suggest")
}

fn error_json(root: &Path, args: &[&str], code: &str) -> Value {
    let output = run(root, args);
    assert_eq!(output.status.code(), Some(2), "args={args:?}");
    let value: Value = serde_json::from_slice(&output.stdout).expect("json error stdout");
    assert_eq!(value["error"]["code"], code, "{value}");
    value
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

fn write_pack(dir: &Path, name: &str, value: &Value) -> std::path::PathBuf {
    let path = dir.join(name);
    fs::write(&path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    path
}

fn valid_pack(name: &str, version: &str) -> Value {
    json!({
        "format_version": 1,
        "name": name,
        "version": version,
        "source": "local:synthetic-fixture",
        "license": "MIT",
        "terms": ["Neovim", "Claude"],
        "aliases": [
            {"alias": "牛维姆", "term": "Neovim"},
            {"alias": "克劳德", "term": "Claude"}
        ],
        "protection_phrases": ["Google Cloud"],
        "context": {"Neovim": ["插件", "配置"], "Claude": ["模型", "提示词"]}
    })
}

#[test]
fn pack_install_list_disable_enable_remove_lifecycle_is_private_and_isolated() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("packs");
    let source_dir = tmp.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let pack_file = write_pack(
        &source_dir,
        "demo.json",
        &valid_pack("synthetic-tech", "1.0.0"),
    );

    let installed = ok_json(
        &root,
        &["packs", "install", "--pack", pack_file.to_str().unwrap()],
    );
    assert_eq!(installed["ok"], true);
    assert_eq!(installed["pack"]["name"], "synthetic-tech");
    assert_eq!(installed["pack"]["enabled"], true);
    assert_eq!(installed["pack"]["terms"], 2);
    assert_eq!(installed["pack"]["aliases"], 2);
    assert_eq!(mode(&root), 0o700);
    assert_eq!(
        mode(&root.join("store/synthetic-tech/1.0.0/pack.json")),
        0o600
    );
    assert_eq!(mode(&root.join("state.json")), 0o600);

    let listed = ok_json(&root, &["packs", "list"]);
    assert_eq!(listed["packs"].as_array().unwrap().len(), 1);
    assert_eq!(listed["packs"][0]["version"], "1.0.0");

    let disabled = ok_json(&root, &["packs", "disable", "synthetic-tech"]);
    assert_eq!(disabled["pack"]["enabled"], false);
    let listed = ok_json(&root, &["packs", "list"]);
    assert_eq!(listed["packs"][0]["enabled"], false);
    let enabled = ok_json(&root, &["packs", "enable", "synthetic-tech"]);
    assert_eq!(enabled["pack"]["enabled"], true);

    // Personal memory is independent: install/remove/clear never touch it.
    let data_dir = tmp.path().join("memory-data");
    memory_storage::init(&data_dir, Some("g-test")).unwrap();
    let now = memory_storage::parse_time("2026-12-20T02:01:00Z").unwrap();
    {
        let store = memory_storage::open_store(&data_dir, now).unwrap();
        store
            .add_rule("纽维姆", "Neovim", memory_storage::STATE_ACTIVE, false)
            .unwrap();
    }
    let removed = ok_json(&root, &["packs", "remove", "synthetic-tech"]);
    assert_eq!(removed["removed"]["name"], "synthetic-tech");
    assert_eq!(ok_json(&root, &["packs", "list"])["packs"], json!([]));
    assert!(!root.join("store/synthetic-tech").exists());
    {
        let store = memory_storage::open_store(&data_dir, now).unwrap();
        let rules = store.list_rules(None).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].source, "纽维姆");
        assert_eq!(rules[0].state, "active");
    }

    // Reinstall, then clear personal memory: external pack stays installed.
    ok_json(
        &root,
        &["packs", "install", "--pack", pack_file.to_str().unwrap()],
    );
    {
        let store = memory_storage::open_store(&data_dir, now).unwrap();
        store.clear(true).unwrap();
    }
    assert!(root.join("store/synthetic-tech/1.0.0/pack.json").exists());
    assert_eq!(
        ok_json(&root, &["packs", "list"])["packs"][0]["name"],
        "synthetic-tech"
    );
}

#[test]
fn invalid_pack_install_fails_atomically_without_leaking_entry_body() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("packs");
    let source_dir = tmp.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let good = write_pack(
        &source_dir,
        "good.json",
        &valid_pack("synthetic-tech", "1.0.0"),
    );
    ok_json(
        &root,
        &["packs", "install", "--pack", good.to_str().unwrap()],
    );

    // Missing license.
    let mut missing_license = valid_pack("synthetic-tech", "2.0.0");
    missing_license["license"] = json!("");
    let path = write_pack(&source_dir, "no-license.json", &missing_license);
    error_json(
        &root,
        &["packs", "install", "--pack", path.to_str().unwrap()],
        "missing_license",
    );

    // Path traversal / invalid name never leaves the root.
    let traversal = valid_pack("../escape", "1.0.0");
    let path = write_pack(&source_dir, "traversal.json", &traversal);
    error_json(
        &root,
        &["packs", "install", "--pack", path.to_str().unwrap()],
        "invalid_name",
    );
    assert!(!tmp.path().join("escape").exists());

    // Corrupt entry with a body marker: error must not echo it, old version stays.
    let mut corrupt = valid_pack("synthetic-tech", "2.0.0");
    corrupt["aliases"] = json!([{"alias": "SECRET_ENTRY_TEXT", "term": "MissingTerm"}]);
    let path = write_pack(&source_dir, "corrupt.json", &corrupt);
    let output = run(
        &root,
        &["packs", "install", "--pack", path.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(2));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("invalid_entry"), "{stdout}");
    assert!(
        !stdout.contains("SECRET_ENTRY_TEXT") && !stderr.contains("SECRET_ENTRY_TEXT"),
        "install failure must not echo entry body: stdout={stdout} stderr={stderr}"
    );
    let listed = ok_json(&root, &["packs", "list"]);
    assert_eq!(listed["packs"].as_array().unwrap().len(), 1);
    assert_eq!(listed["packs"][0]["version"], "1.0.0");
    assert_eq!(listed["packs"][0]["enabled"], true);

    // JSON corruption and symlink input are rejected without changing state.
    let bad_json = source_dir.join("bad.json");
    fs::write(&bad_json, b"{not json").unwrap();
    error_json(
        &root,
        &["packs", "install", "--pack", bad_json.to_str().unwrap()],
        "invalid_pack",
    );
    let link = source_dir.join("link.json");
    symlink(&good, &link).unwrap();
    error_json(
        &root,
        &["packs", "install", "--pack", link.to_str().unwrap()],
        "symlink_rejected",
    );
    assert_eq!(
        ok_json(&root, &["packs", "list"])["packs"][0]["version"],
        "1.0.0"
    );

    // A symlinked root is also rejected for list/install.
    let real_root = tmp.path().join("real-root");
    fs::create_dir_all(&real_root).unwrap();
    let link_root = tmp.path().join("link-root");
    symlink(&real_root, &link_root).unwrap();
    let output = run(&link_root, &["packs", "list"]);
    assert_eq!(output.status.code(), Some(2));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "symlink_rejected");
    error_json(&root, &["packs", "remove", "../escape"], "invalid_name");
}

#[test]
fn pack_symlink_tamper_and_concurrent_install_regressions() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("packs");
    let source_dir = tmp.path().join("source");
    fs::create_dir_all(&source_dir).unwrap();
    let demo = write_pack(
        &source_dir,
        "demo.json",
        &valid_pack("synthetic-demo", "1.0.0"),
    );
    ok_json(
        &root,
        &["packs", "install", "--pack", demo.to_str().unwrap()],
    );

    // Every pack root operation rejects a symlinked root, not only list/install.
    let link_root = tmp.path().join("link-root");
    symlink(&root, &link_root).unwrap();
    error_json(
        &link_root,
        &["packs", "disable", "synthetic-demo"],
        "symlink_rejected",
    );
    error_json(
        &link_root,
        &["packs", "enable", "synthetic-demo"],
        "symlink_rejected",
    );
    error_json(
        &link_root,
        &["packs", "remove", "synthetic-demo"],
        "symlink_rejected",
    );
    let suggest_link = run_suggest(&link_root, "牛维姆");
    assert_eq!(suggest_link.status.code(), Some(2));
    let link_error: Value = serde_json::from_slice(&suggest_link.stdout).unwrap();
    assert_eq!(link_error["error"]["code"], "symlink_rejected");

    // Tampered installed bytes are detected by digest verification on load.
    let stored = root.join("store/synthetic-demo/1.0.0/pack.json");
    fs::write(
        &stored,
        serde_json::to_vec_pretty(&valid_pack("synthetic-demo", "1.0.0")).unwrap(),
    )
    .unwrap();
    let mut tampered = valid_pack("synthetic-demo", "1.0.0");
    tampered["terms"] = json!(["Evil"]);
    tampered["aliases"] = json!([]);
    fs::write(&stored, serde_json::to_vec_pretty(&tampered).unwrap()).unwrap();
    let tamper_out = run_suggest(&root, "牛维姆");
    assert_eq!(tamper_out.status.code(), Some(2));
    let tamper_error: Value = serde_json::from_slice(&tamper_out.stdout).unwrap();
    assert_eq!(tamper_error["error"]["code"], "pack_corrupt");

    // Replacing store/<name> with a symlink fails before state is mutated.
    let metadir = tmp.path().join("outside-store-demo");
    fs::create_dir_all(&metadir).unwrap();
    fs::write(metadir.join("KEEP"), b"keep").unwrap();
    let store_dir = root.join("store/synthetic-demo");
    fs::remove_dir_all(&store_dir).unwrap();
    symlink(&metadir, &store_dir).unwrap();
    error_json(
        &root,
        &["packs", "remove", "synthetic-demo"],
        "symlink_rejected",
    );
    assert_eq!(fs::read(metadir.join("KEEP")).unwrap(), b"keep");
    let listed = ok_json(&root, &["packs", "list"]);
    assert_eq!(listed["packs"].as_array().unwrap().len(), 1);

    // Concurrent installs serialize state updates without losing acknowledged packs.
    let concurrent_root = tmp.path().join("concurrent-packs");
    let mut children = Vec::new();
    for idx in 0..4 {
        let name = format!("pack-{idx}");
        let path = write_pack(
            &source_dir,
            &format!("{name}.json"),
            &valid_pack(&name, "1.0.0"),
        );
        let child = Command::new(BIN)
            .arg("--packs-dir")
            .arg(&concurrent_root)
            .args(["packs", "install", "--pack", path.to_str().unwrap()])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn concurrent install");
        children.push(child);
    }
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "concurrent install failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let listed = ok_json(&concurrent_root, &["packs", "list"]);
    assert_eq!(listed["packs"].as_array().unwrap().len(), 4);
}
