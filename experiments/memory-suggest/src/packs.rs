use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const PACK_FORMAT_VERSION: u32 = 1;
const STATE_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackError {
    pub code: &'static str,
    pub index: Option<usize>,
}

impl PackError {
    fn new(code: &'static str) -> Self {
        Self { code, index: None }
    }
    fn at(code: &'static str, index: usize) -> Self {
        Self {
            code,
            index: Some(index),
        }
    }
}

impl std::fmt::Display for PackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.index {
            Some(index) => write!(f, "{} (entry {})", self.code, index),
            None => write!(f, "{}", self.code),
        }
    }
}

impl std::error::Error for PackError {}

fn default_format_version() -> u32 {
    PACK_FORMAT_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackAlias {
    pub alias: String,
    pub term: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DictionaryPack {
    #[serde(default = "default_format_version")]
    pub format_version: u32,
    pub name: String,
    pub version: String,
    pub source: String,
    pub license: String,
    pub terms: Vec<String>,
    #[serde(default)]
    pub aliases: Vec<PackAlias>,
    #[serde(default)]
    pub protection_phrases: Vec<String>,
    #[serde(default)]
    pub context: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackMeta {
    pub name: String,
    pub version: String,
    pub source: String,
    pub license: String,
    pub digest: String,
    pub enabled: bool,
    pub terms: u32,
    pub aliases: u32,
    pub protection_phrases: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackState {
    #[serde(default = "default_format_version")]
    format_version: u32,
    #[serde(default)]
    packs: BTreeMap<String, PackMeta>,
}

pub fn default_pack_root() -> PathBuf {
    if let Some(value) = std::env::var_os("S2T_MEMORY_PACKS_DIR") {
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        let home = PathBuf::from(home);
        if cfg!(target_os = "macos") {
            return home
                .join("Library")
                .join("Application Support")
                .join("s2t-memory-suggest")
                .join("packs");
        }
        return home
            .join(".local")
            .join("share")
            .join("s2t-memory-suggest")
            .join("packs");
    }
    PathBuf::from(".s2t-memory-suggest-packs")
}

fn safe_segment(value: &str, max_len: usize) -> bool {
    if value.is_empty()
        || value.len() > max_len
        || value.contains("..")
        || value
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return false;
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
}

fn valid_text(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.len() <= max_len
        && !value.chars().any(|c| c.is_control())
}

pub fn validate_pack(pack: &DictionaryPack) -> Result<(), PackError> {
    if pack.format_version != PACK_FORMAT_VERSION {
        return Err(PackError::new("unsupported_format"));
    }
    if !safe_segment(&pack.name, 64) {
        return Err(PackError::new("invalid_name"));
    }
    if !safe_segment(&pack.version, 64) {
        return Err(PackError::new("invalid_version"));
    }
    if pack.source.trim().is_empty()
        || pack.source.len() > 1024
        || pack.source.chars().any(|c| c.is_control())
    {
        return Err(PackError::new("missing_source"));
    }
    let license = pack.license.trim();
    if license.is_empty()
        || license.len() > 256
        || pack.license.chars().any(|c| c.is_control())
        || license.eq_ignore_ascii_case("NOASSERTION")
        || license.eq_ignore_ascii_case("unknown")
    {
        return Err(PackError::new("missing_license"));
    }
    if pack.terms.is_empty() {
        return Err(PackError::at("invalid_entry", 0));
    }
    let mut terms = BTreeSet::new();
    for (index, term) in pack.terms.iter().enumerate() {
        if !valid_text(term, 256) || !terms.insert(term.clone()) {
            return Err(PackError::at("invalid_entry", index));
        }
    }
    let mut aliases = BTreeMap::new();
    for (index, alias) in pack.aliases.iter().enumerate() {
        if !valid_text(&alias.alias, 256)
            || !valid_text(&alias.term, 256)
            || !terms.contains(&alias.term)
        {
            return Err(PackError::at("invalid_entry", index));
        }
        if let Some(existing) = aliases.insert(alias.alias.clone(), alias.term.clone()) {
            if existing != alias.term {
                return Err(PackError::at("invalid_entry", index));
            }
            return Err(PackError::at("invalid_entry", index));
        }
    }
    let mut protection_phrases = BTreeSet::new();
    for (index, phrase) in pack.protection_phrases.iter().enumerate() {
        if !valid_text(phrase, 256) || !protection_phrases.insert(phrase.clone()) {
            return Err(PackError::at("invalid_entry", index));
        }
    }
    for (term, keywords) in &pack.context {
        if !terms.contains(term) || keywords.is_empty() {
            return Err(PackError::at("invalid_entry", 0));
        }
        for (index, keyword) in keywords.iter().enumerate() {
            if !valid_text(keyword, 128) {
                return Err(PackError::at("invalid_entry", index));
            }
        }
    }
    Ok(())
}

fn digest_pack(bytes: &[u8]) -> String {
    // Deterministic FNV-1a 64-bit digest for idempotent install / conflict
    // detection. No cryptographic property is required here.
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn meta_from_pack(pack: &DictionaryPack, digest: String, enabled: bool) -> PackMeta {
    PackMeta {
        name: pack.name.clone(),
        version: pack.version.clone(),
        source: pack.source.clone(),
        license: pack.license.clone(),
        digest,
        enabled,
        terms: pack.terms.len() as u32,
        aliases: pack.aliases.len() as u32,
        protection_phrases: pack.protection_phrases.len() as u32,
    }
}

fn private_dir(path: &Path) -> Result<(), PackError> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(PackError::new("symlink_rejected"));
        }
        if !meta.is_dir() {
            return Err(PackError::new("invalid_root"));
        }
    } else {
        fs::create_dir_all(path).map_err(|_| PackError::new("io_error"))?;
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|_| PackError::new("io_error"))
}

/// Return whether `root` exists, rejecting symlinks and non-directories. A
/// missing root is valid for read-only operations (empty pack set).
fn existing_root(root: &Path) -> Result<bool, PackError> {
    match fs::symlink_metadata(root) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(PackError::new("io_error")),
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(PackError::new("symlink_rejected"));
            }
            if !meta.is_dir() {
                return Err(PackError::new("invalid_root"));
            }
            Ok(true)
        }
    }
}

fn acquire_state_lock(root: &Path) -> Result<fs::File, PackError> {
    private_dir(root)?;
    let lock_path = root.join(".state.lock");
    if let Ok(meta) = fs::symlink_metadata(&lock_path) {
        if meta.file_type().is_symlink() {
            return Err(PackError::new("symlink_rejected"));
        }
        if !meta.is_file() {
            return Err(PackError::new("invalid_root"));
        }
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).mode(0o600);
    let file = options
        .open(&lock_path)
        .map_err(|_| PackError::new("io_error"))?;
    fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600))
        .map_err(|_| PackError::new("io_error"))?;
    file.lock().map_err(|_| PackError::new("io_error"))?;
    Ok(file)
}

fn validate_store_dir(root: &Path) -> Result<(), PackError> {
    let store = root.join("store");
    match fs::symlink_metadata(&store) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(PackError::new("io_error")),
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(PackError::new("symlink_rejected"));
            }
            if !meta.is_dir() {
                return Err(PackError::new("invalid_root"));
            }
            Ok(())
        }
    }
}

fn validate_pack_dirs(root: &Path, name: &str, version: &str) -> Result<(), PackError> {
    validate_store_dir(root)?;
    let name_dir = root.join("store").join(name);
    let version_dir = name_dir.join(version);
    for dir in [&name_dir, &version_dir] {
        match fs::symlink_metadata(dir) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(PackError::new("io_error")),
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(PackError::new("symlink_rejected"));
                }
                if !meta.is_dir() {
                    return Err(PackError::new("pack_corrupt"));
                }
            }
        }
    }
    Ok(())
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), PackError> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(PackError::new("symlink_rejected"));
        }
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = options.open(path).map_err(|_| PackError::new("io_error"))?;
    file.write_all(bytes)
        .map_err(|_| PackError::new("io_error"))?;
    file.sync_all().map_err(|_| PackError::new("io_error"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| PackError::new("io_error"))?;
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), PackError> {
    let parent = path.parent().ok_or(PackError::new("invalid_root"))?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp = parent.join(format!(
        ".tmp-{}-{}-{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file"),
        std::process::id(),
        nonce
    ));
    write_private_file(&temp, bytes)?;
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(PackError::new("io_error"));
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| PackError::new("io_error"))?;
    Ok(())
}

fn state_path(root: &Path) -> PathBuf {
    root.join("state.json")
}

fn load_state(root: &Path) -> Result<PackState, PackError> {
    if !existing_root(root)? {
        return Ok(PackState {
            format_version: STATE_FORMAT_VERSION,
            packs: BTreeMap::new(),
        });
    }
    let path = state_path(root);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(PackError::new("symlink_rejected"));
            }
            if !meta.is_file() {
                return Err(PackError::new("state_corrupt"));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(PackState {
                format_version: STATE_FORMAT_VERSION,
                packs: BTreeMap::new(),
            });
        }
        Err(_) => return Err(PackError::new("io_error")),
    }
    let bytes = fs::read(&path).map_err(|_| PackError::new("io_error"))?;
    let state: PackState =
        serde_json::from_slice(&bytes).map_err(|_| PackError::new("state_corrupt"))?;
    if state.format_version != STATE_FORMAT_VERSION {
        return Err(PackError::new("unsupported_format"));
    }
    for (name, meta) in &state.packs {
        if !safe_segment(name, 64) || meta.name != *name || !safe_segment(&meta.version, 64) {
            return Err(PackError::new("state_corrupt"));
        }
    }
    Ok(state)
}

fn write_state(root: &Path, state: &PackState) -> Result<(), PackError> {
    let bytes = serde_json::to_vec_pretty(state).map_err(|_| PackError::new("io_error"))?;
    atomic_write(&state_path(root), &bytes)
}

fn ensure_store_paths(root: &Path, name: &str) -> Result<PathBuf, PackError> {
    private_dir(root)?;
    let store = root.join("store");
    private_dir(&store)?;
    let name_dir = store.join(name);
    private_dir(&name_dir)?;
    Ok(name_dir)
}

fn pack_file_path(root: &Path, name: &str, version: &str) -> PathBuf {
    root.join("store")
        .join(name)
        .join(version)
        .join("pack.json")
}

pub fn list_packs(root: &Path) -> Result<Vec<PackMeta>, PackError> {
    if !existing_root(root)? {
        return Ok(Vec::new());
    }
    let state = load_state(root)?;
    Ok(state.packs.into_values().collect())
}

pub fn install_pack(root: &Path, source_path: &Path) -> Result<PackMeta, PackError> {
    let meta = fs::symlink_metadata(source_path).map_err(|_| PackError::new("missing_pack"))?;
    if meta.file_type().is_symlink() {
        return Err(PackError::new("symlink_rejected"));
    }
    if !meta.is_file() {
        return Err(PackError::new("missing_pack"));
    }
    let mut file = fs::File::open(source_path).map_err(|_| PackError::new("missing_pack"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|_| PackError::new("io_error"))?;
    let pack: DictionaryPack =
        serde_json::from_slice(&bytes).map_err(|_| PackError::new("invalid_pack"))?;
    validate_pack(&pack)?;
    // Store canonical bytes so the on-disk snapshot is deterministic.
    let stored_bytes =
        serde_json::to_vec_pretty(&pack).map_err(|_| PackError::new("invalid_pack"))?;
    let digest = digest_pack(&stored_bytes);
    private_dir(root)?;
    let _lock = acquire_state_lock(root)?;
    let mut state = load_state(root)?;
    if let Some(existing) = state.packs.get(&pack.name) {
        if existing.version == pack.version {
            if existing.digest == digest {
                return Ok(existing.clone());
            }
            return Err(PackError::new("version_conflict"));
        }
    }
    let name_dir = ensure_store_paths(root, &pack.name)?;
    let target_dir = name_dir.join(&pack.version);
    if let Ok(existing) = fs::symlink_metadata(&target_dir) {
        if existing.file_type().is_symlink() {
            return Err(PackError::new("symlink_rejected"));
        }
        if !existing.is_dir() {
            return Err(PackError::new("invalid_root"));
        }
        let existing_path = target_dir.join("pack.json");
        let existing_bytes = fs::read(&existing_path).map_err(|_| PackError::new("io_error"))?;
        if digest_pack(&existing_bytes) != digest {
            return Err(PackError::new("version_conflict"));
        }
    } else {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let staging = name_dir.join(format!(".staging-{}-{nonce}", std::process::id()));
        private_dir(&staging)?;
        write_private_file(&staging.join("pack.json"), &stored_bytes)?;
        if fs::rename(&staging, &target_dir).is_err() {
            let _ = fs::remove_dir_all(&staging);
            return Err(PackError::new("io_error"));
        }
    }
    let meta = meta_from_pack(&pack, digest, true);
    state.packs.insert(pack.name.clone(), meta.clone());
    write_state(root, &state)?;
    Ok(meta)
}

pub fn set_pack_enabled(root: &Path, name: &str, enabled: bool) -> Result<PackMeta, PackError> {
    if !safe_segment(name, 64) {
        return Err(PackError::new("invalid_name"));
    }
    if !existing_root(root)? {
        return Err(PackError::new("pack_not_found"));
    }
    let _lock = acquire_state_lock(root)?;
    let mut state = load_state(root)?;
    let Some(meta) = state.packs.get_mut(name) else {
        return Err(PackError::new("pack_not_found"));
    };
    meta.enabled = enabled;
    let result = meta.clone();
    write_state(root, &state)?;
    Ok(result)
}

pub fn remove_pack(root: &Path, name: &str) -> Result<PackMeta, PackError> {
    if !safe_segment(name, 64) {
        return Err(PackError::new("invalid_name"));
    }
    if !existing_root(root)? {
        return Err(PackError::new("pack_not_found"));
    }
    let _lock = acquire_state_lock(root)?;
    let mut state = load_state(root)?;
    let Some(meta) = state.packs.get(name).cloned() else {
        return Err(PackError::new("pack_not_found"));
    };
    validate_store_dir(root)?;
    let name_dir = root.join("store").join(name);
    match fs::symlink_metadata(&name_dir) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(PackError::new("io_error")),
        Ok(existing) => {
            if existing.file_type().is_symlink() {
                return Err(PackError::new("symlink_rejected"));
            }
            if !existing.is_dir() {
                return Err(PackError::new("pack_corrupt"));
            }
            fs::remove_dir_all(&name_dir).map_err(|_| PackError::new("io_error"))?;
        }
    }
    state.packs.remove(name);
    write_state(root, &state)?;
    Ok(meta)
}

pub fn load_enabled_packs(root: &Path) -> Result<Vec<(DictionaryPack, PackMeta)>, PackError> {
    if !existing_root(root)? {
        return Ok(Vec::new());
    }
    validate_store_dir(root)?;
    let state = load_state(root)?;
    let mut out = Vec::new();
    for meta in state.packs.values().filter(|meta| meta.enabled) {
        validate_pack_dirs(root, &meta.name, &meta.version)?;
        let path = pack_file_path(root, &meta.name, &meta.version);
        let file_meta = fs::symlink_metadata(&path).map_err(|_| PackError::new("pack_corrupt"))?;
        if file_meta.file_type().is_symlink() {
            return Err(PackError::new("symlink_rejected"));
        }
        if !file_meta.is_file() {
            return Err(PackError::new("pack_corrupt"));
        }
        let bytes = fs::read(&path).map_err(|_| PackError::new("pack_corrupt"))?;
        if digest_pack(&bytes) != meta.digest {
            return Err(PackError::new("pack_corrupt"));
        }
        let pack: DictionaryPack =
            serde_json::from_slice(&bytes).map_err(|_| PackError::new("pack_corrupt"))?;
        validate_pack(&pack).map_err(|_| PackError::new("pack_corrupt"))?;
        if pack.name != meta.name || pack.version != meta.version {
            return Err(PackError::new("pack_corrupt"));
        }
        out.push((pack, meta.clone()));
    }
    out.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    Ok(out)
}
