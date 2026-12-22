use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::path::{Component, Path, PathBuf};

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

use memory_core::find_protected_spans;

use crate::protocol::{parse_protocol_stdin, CliError};

pub const MAX_CANDIDATE_PATHS: usize = 7;
pub const MAX_READ_FILES: usize = 5;
pub const FILE_BYTE_LIMIT: usize = 128 * 1024;
pub const TOTAL_BYTE_LIMIT: usize = 384 * 1024;
pub const TERM_MAX_GRAPHEMES: usize = 64;
pub const TERM_MAX_BYTES: usize = 256;
pub const MODULE_KEY_LIMIT: usize = 8192;
pub const DEFAULT_INITIAL_LIMIT: usize = 100;
pub const DEFAULT_BATCH_LIMIT: usize = 10;
pub const DEFAULT_MAX_TABLE: usize = 500;

const VENDOR_DIRS: &[&str] = &[
    "vendor",
    "third_party",
    "third-party",
    "node_modules",
    "target",
    "dist",
    "build",
    "generated",
    ".git",
];

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct PreviewOptions {
    #[serde(default)]
    pub initial_limit: Option<usize>,
    #[serde(default)]
    pub batch_limit: Option<usize>,
    #[serde(default)]
    pub max_table: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct PreviewRequest {
    #[allow(dead_code)]
    pub v: u32,
    pub root: String,
    #[serde(default)]
    pub current_file: Option<String>,
    #[serde(default)]
    pub module: Option<String>,
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default)]
    pub force_refresh: bool,
    #[serde(default)]
    pub saved_path: Option<String>,
    #[serde(default)]
    pub cache: CachedDocs,
    #[serde(default)]
    pub state: Option<PreviewState>,
    #[serde(default)]
    pub options: PreviewOptions,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct CachedDocs {
    #[serde(default)]
    pub docs: BTreeMap<String, CachedDoc>,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CachedTermCount {
    pub display: String,
    pub count: u32,
    #[serde(default)]
    pub glossary: bool,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CachedDoc {
    pub size: u64,
    pub mtime_ns: i64,
    pub dev: u64,
    pub ino: u64,
    #[serde(default)]
    pub counts: BTreeMap<String, CachedTermCount>,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StateTerm {
    pub key: String,
    pub display: String,
    pub count: u32,
    pub docs: u32,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub glossary: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub change: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct PreviewState {
    #[serde(default)]
    pub initialized: bool,
    #[serde(default)]
    pub module: Option<String>,
    #[serde(default)]
    pub terms: Vec<StateTerm>,
    #[serde(default)]
    pub doc_counts: BTreeMap<String, BTreeMap<String, u32>>,
    #[serde(default)]
    pub baseline_counts: BTreeMap<String, u32>,
    #[serde(default)]
    pub options_fingerprint: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinRequest {
    #[allow(dead_code)]
    pub v: u32,
    pub root: String,
    #[serde(default)]
    pub paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForgetRequest {
    #[allow(dead_code)]
    pub v: u32,
}

#[derive(Debug, Clone)]
struct Selection {
    path: String,
    pinned: bool,
}

#[derive(Debug)]
struct OpenFailure {
    code: &'static str,
}

impl OpenFailure {
    fn new(code: &'static str) -> Self {
        Self { code }
    }
}

fn errno_failure(errno: i32) -> OpenFailure {
    let code = match errno {
        libc::ELOOP => "symlink_rejected",
        libc::ENOENT => "missing",
        libc::EACCES | libc::EPERM => "permission_denied",
        libc::ENOTDIR => "not_directory",
        _ => "io_error",
    };
    OpenFailure::new(code)
}

struct OwnedFd(RawFd);

impl OwnedFd {
    fn raw(&self) -> RawFd {
        self.0
    }

    fn open_root(root: &Path) -> Result<Self, OpenFailure> {
        let canonical = std::fs::canonicalize(root).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                OpenFailure::new("root_missing")
            } else if err.kind() == std::io::ErrorKind::PermissionDenied {
                OpenFailure::new("permission_denied")
            } else {
                OpenFailure::new("root_unavailable")
            }
        })?;
        let bytes = canonical.as_os_str().as_encoded_bytes();
        let cpath = CString::new(bytes).map_err(|_| OpenFailure::new("root_unavailable"))?;
        let fd = unsafe {
            libc::open(
                cpath.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(errno_failure(
                std::io::Error::last_os_error().raw_os_error().unwrap_or(0),
            ));
        }
        // Confirm the opened root is a directory.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd, &mut st) } != 0 || (st.st_mode & libc::S_IFMT) != libc::S_IFDIR
        {
            unsafe { libc::close(fd) };
            return Err(OpenFailure::new("root_unavailable"));
        }
        Ok(Self(fd))
    }
}

impl Drop for OwnedFd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe { libc::close(self.0) };
        }
    }
}

fn validate_relative_path(path: &str) -> Result<(), &'static str> {
    if path.is_empty()
        || path.len() > 512
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains('\0')
        || path.chars().any(|c| c.is_control())
    {
        return Err("path_invalid");
    }
    let parsed = Path::new(path);
    for component in parsed.components() {
        match component {
            Component::Normal(part) => {
                let text = part.to_string_lossy();
                if text.is_empty() || text == "." || text == ".." {
                    return Err("path_outside_root");
                }
            }
            Component::CurDir => return Err("path_invalid"),
            _ => return Err("path_outside_root"),
        }
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("path_outside_root");
        }
        if part.starts_with('.') {
            return Err("hidden_rejected");
        }
        if VENDOR_DIRS.contains(&part) {
            return Err("vendor_dir_rejected");
        }
    }
    Ok(())
}

/// 从已打开根目录句柄逐层 `openat` 打开相对路径，任一层段拒绝符号链接。
fn open_relative(root_fd: &OwnedFd, rel: &str) -> Result<(File, libc::stat), OpenFailure> {
    let parts: Vec<&str> = rel.split('/').collect();
    let mut current = unsafe { libc::fcntl(root_fd.raw(), libc::F_DUPFD_CLOEXEC, 3) };
    if current < 0 {
        return Err(OpenFailure::new("io_error"));
    }
    for (index, part) in parts.iter().enumerate() {
        let cpart = CString::new(*part).map_err(|_| OpenFailure::new("path_invalid"))?;
        let last = index + 1 == parts.len();
        let flags = if last {
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC
        } else {
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC
        };
        let next = unsafe { libc::openat(current, cpart.as_ptr(), flags) };
        if next < 0 {
            let failure =
                errno_failure(std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
            unsafe { libc::close(current) };
            return Err(failure);
        }
        unsafe { libc::close(current) };
        current = next;
    }
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(current, &mut st) } != 0 {
        unsafe { libc::close(current) };
        return Err(OpenFailure::new("io_error"));
    }
    if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
        unsafe { libc::close(current) };
        return Err(OpenFailure::new("not_regular_file"));
    }
    let file = unsafe { File::from_raw_fd(current) };
    Ok((file, st))
}

#[allow(clippy::unnecessary_cast)]
fn stat_size_mtime(st: &libc::stat) -> (u64, i64, u64, u64) {
    let mtime_ns = st.st_mtime * 1_000_000_000 + st.st_mtime_nsec;
    (
        st.st_size.max(0) as u64,
        mtime_ns,
        st.st_dev as u64,
        st.st_ino as u64,
    )
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = text.chars().collect();
    let n = pat.len();
    let m = txt.len();
    let mut dp = vec![vec![false; m + 1]; n + 1];
    dp[0][0] = true;
    for i in 1..=n {
        if pat[i - 1] == '*' {
            dp[i][0] = dp[i - 1][0];
        }
    }
    for i in 1..=n {
        for j in 1..=m {
            match pat[i - 1] {
                '*' => dp[i][j] = dp[i - 1][j] || dp[i][j - 1],
                '?' => dp[i][j] = dp[i - 1][j - 1],
                c => dp[i][j] = dp[i - 1][j - 1] && c == txt[j - 1],
            }
        }
    }
    dp[n][m]
}

fn gitignore_pattern_matches(pattern: &str, rel_from_dir: &str, is_dir: bool) -> bool {
    let mut pat = pattern.trim();
    if pat.is_empty() || pat.starts_with('#') {
        return false;
    }
    pat = pat.strip_prefix('\\').unwrap_or(pat);
    let dir_only = pat.ends_with('/');
    if dir_only && !is_dir {
        return false;
    }
    let pat = pat.trim_end_matches('/');
    if pat.is_empty() {
        return false;
    }
    let anchored = pat.starts_with('/');
    let pat = pat.trim_start_matches('/');
    if pat.contains('/') || anchored {
        glob_match(pat, rel_from_dir)
    } else {
        rel_from_dir
            .split('/')
            .any(|component| glob_match(pat, component))
    }
}

fn load_gitignore_rules(
    root_fd: &OwnedFd,
    rel: &str,
) -> Result<Vec<(String, String, bool)>, OpenFailure> {
    // 读取根目录及目标路径各级目录中的 .gitignore；只读固定路径，不枚举目录。
    let mut dirs = vec![".".to_string()];
    let parts: Vec<&str> = rel.split('/').collect();
    for depth in 0..parts.len().saturating_sub(1) {
        dirs.push(parts[..=depth].join("/"));
    }
    let mut rules = Vec::new();
    for dir in dirs {
        let gitignore_rel = if dir == "." {
            ".gitignore".to_string()
        } else {
            format!("{dir}/.gitignore")
        };
        let gitignore_parts: Vec<&str> = gitignore_rel.split('/').collect();
        let mut current = unsafe { libc::fcntl(root_fd.raw(), libc::F_DUPFD_CLOEXEC, 3) };
        if current < 0 {
            return Err(OpenFailure::new("ignore_uncertain"));
        }
        let mut opened: Option<File> = None;
        for part in &gitignore_parts {
            let cpart = CString::new(*part).map_err(|_| OpenFailure::new("ignore_uncertain"))?;
            let next = unsafe {
                libc::openat(
                    current,
                    cpart.as_ptr(),
                    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if next < 0 {
                let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                unsafe { libc::close(current) };
                if errno == libc::ENOENT {
                    current = -1;
                    break;
                }
                if errno == libc::ELOOP {
                    return Err(OpenFailure::new("symlink_rejected"));
                }
                return Err(OpenFailure::new("ignore_uncertain"));
            }
            unsafe { libc::close(current) };
            current = next;
            if part == gitignore_parts.last().unwrap() {
                opened = Some(unsafe { File::from_raw_fd(next) });
                current = -1;
            }
        }
        if current >= 0 {
            unsafe { libc::close(current) };
        }
        if let Some(mut file) = opened {
            let mut text = String::new();
            if file.read_to_string(&mut text).is_err() || text.len() > 1024 * 1024 {
                return Err(OpenFailure::new("ignore_uncertain"));
            }
            let base = if dir == "." {
                String::new()
            } else {
                format!("{dir}/")
            };
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let (negated, pattern) = if let Some(rest) = line.strip_prefix('!') {
                    (true, rest.trim())
                } else if let Some(rest) = line.strip_prefix("\\!") {
                    (false, rest)
                } else {
                    (false, line)
                };
                if pattern.is_empty() {
                    continue;
                }
                rules.push((base.clone(), pattern.to_string(), negated));
            }
        }
    }
    Ok(rules)
}

fn path_allowed(root_fd: &OwnedFd, rel: &str) -> Result<(), &'static str> {
    validate_relative_path(rel)?;
    let rules = match load_gitignore_rules(root_fd, rel) {
        Ok(rules) => rules,
        Err(failure) => return Err(failure.code),
    };
    let mut ignored = false;
    for (base, pattern, negated) in &rules {
        let sub = if base.is_empty() {
            rel
        } else {
            rel.strip_prefix(base).unwrap_or(rel)
        };
        let mut matched = gitignore_pattern_matches(pattern, sub, false);
        if !matched {
            let parts: Vec<&str> = rel.split('/').collect();
            for depth in 1..parts.len() {
                let dir_path = parts[..depth].join("/");
                let dir_sub = if base.is_empty() {
                    dir_path.as_str()
                } else {
                    dir_path.strip_prefix(base).unwrap_or(dir_path.as_str())
                };
                if gitignore_pattern_matches(pattern, dir_sub, true) {
                    matched = true;
                    break;
                }
            }
        }
        if matched {
            ignored = !*negated;
        }
    }
    if ignored {
        return Err("ignored_rejected");
    }
    Ok(())
}

fn validate_request_path_syntax(path: &str) -> Result<(), &'static str> {
    if path.is_empty()
        || path.len() > 512
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains('\0')
        || path.chars().any(|c| c.is_control())
    {
        return Err("path_invalid");
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("path_outside_root");
        }
    }
    Ok(())
}

fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir == "." {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn dirname(rel: &str) -> String {
    match rel.rsplit_once('/') {
        Some((dir, _)) => {
            if dir.is_empty() {
                ".".to_string()
            } else {
                dir.to_string()
            }
        }
        None => ".".to_string(),
    }
}

fn parent_dir(rel_dir: &str) -> Option<String> {
    if rel_dir.is_empty() || rel_dir == "." {
        return None;
    }
    match rel_dir.rsplit_once('/') {
        Some((parent, _)) if !parent.is_empty() => Some(parent.to_string()),
        _ => None,
    }
}

struct SelectionResult {
    selections: Vec<Selection>,
    probes: usize,
    reasons: Vec<Value>,
}

fn probe_available(
    root_fd: &OwnedFd,
    rel: &str,
    probes: &mut usize,
    reasons: &mut Vec<Value>,
) -> bool {
    *probes += 1;
    if *probes > MAX_CANDIDATE_PATHS {
        reasons.push(json!({"code": "candidate_path_budget_exceeded", "path": rel}));
        return false;
    }
    if let Err(code) = path_allowed(root_fd, rel) {
        reasons.push(json!({"code": code, "path": rel}));
        return false;
    }
    match open_relative(root_fd, rel) {
        Ok(_) => true,
        Err(failure) => {
            if failure.code != "missing" {
                reasons.push(json!({"code": failure.code, "path": rel}));
            }
            false
        }
    }
}

fn select_documents(root_fd: &OwnedFd, request: &PreviewRequest) -> SelectionResult {
    let mut selections: Vec<Selection> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut probes = 0usize;
    let mut reasons = Vec::new();

    // 1. 用户固定的术语表或模块文档，最多两份。
    for pinned in &request.pinned {
        if seen.contains(pinned) {
            continue;
        }
        if !pinned.ends_with(".md") {
            reasons.push(json!({"code": "pinned_not_markdown", "path": pinned}));
            continue;
        }
        if probes >= MAX_CANDIDATE_PATHS {
            reasons.push(json!({"code": "candidate_path_budget_exceeded", "path": pinned}));
            break;
        }
        if probe_available(root_fd, pinned, &mut probes, &mut reasons) {
            seen.insert(pinned.clone());
            selections.push(Selection {
                path: pinned.clone(),
                pinned: true,
            });
        }
    }

    let current_rel = request.current_file.as_deref();
    let current_dir = current_rel.map(dirname).unwrap_or_else(|| ".".to_string());
    // 2. 当前正在编辑的 Markdown（已保存版本）。
    if let Some(current) = current_rel {
        if current.ends_with(".md")
            && !seen.contains(current)
            && probes < MAX_CANDIDATE_PATHS
            && probe_available(root_fd, current, &mut probes, &mut reasons)
        {
            seen.insert(current.to_string());
            selections.push(Selection {
                path: current.to_string(),
                pinned: false,
            });
        }
    }

    // 3. 最近的模块 README.md：最多向上三级目录，遇到第一份可用即停止。
    if current_rel.is_some() || request.module.is_some() {
        let mut dir = current_dir.clone();
        let mut levels = 0usize;
        while levels < 3 && probes < MAX_CANDIDATE_PATHS {
            levels += 1;
            if dir != "." && !dir.is_empty() {
                let candidate = join_rel(&dir, "README.md");
                if seen.contains(&candidate) {
                    break;
                }
                let mut local_reasons = Vec::new();
                let before = probes;
                let available =
                    probe_available(root_fd, &candidate, &mut probes, &mut local_reasons);
                if available {
                    seen.insert(candidate.clone());
                    selections.push(Selection {
                        path: candidate,
                        pinned: false,
                    });
                    break;
                } else if probes > before {
                    // 文件不存在属于正常向上查找，不把 missing 当作显著原因。
                    for reason in local_reasons {
                        if reason["code"] != "missing" && reason["code"] != "hidden_rejected" {
                            reasons.push(reason);
                        }
                    }
                }
            }
            match parent_dir(&dir) {
                Some(parent) => dir = parent,
                None => break,
            }
        }
    }

    // 4. 项目根 README.md。
    if probes < MAX_CANDIDATE_PATHS
        && !seen.contains("README.md")
        && probe_available(root_fd, "README.md", &mut probes, &mut reasons)
    {
        seen.insert("README.md".to_string());
        selections.push(Selection {
            path: "README.md".to_string(),
            pinned: false,
        });
    }
    SelectionResult {
        selections,
        probes,
        reasons,
    }
}

#[derive(Debug, Clone, Default)]
struct DocExtraction {
    counts: BTreeMap<String, CachedTermCount>,
    key_count: usize,
}

fn fold_width(text: &str) -> String {
    text.chars()
        .map(|c| {
            let code = c as u32;
            match code {
                0xFF10..=0xFF19 | 0xFF21..=0xFF3A | 0xFF41..=0xFF5A => {
                    char::from_u32(code - 0xFEE0).unwrap_or(c)
                }
                _ => c,
            }
        })
        .collect()
}

fn valid_term_shape(term: &str) -> bool {
    if term.is_empty() || term.len() > TERM_MAX_BYTES {
        return false;
    }
    if term.graphemes(true).count() > TERM_MAX_GRAPHEMES {
        return false;
    }
    term.chars().all(|c| !c.is_control() && !c.is_whitespace())
}

fn technical_like(term: &str) -> bool {
    if !term.chars().any(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let has_upper = term.chars().any(|c| c.is_ascii_uppercase());
    let upper_count = term.chars().filter(|c| c.is_ascii_uppercase()).count();
    let has_lower = term.chars().any(|c| c.is_ascii_lowercase());
    let has_digit = term.chars().any(|c| c.is_ascii_digit());
    let has_special = term.chars().any(|c| matches!(c, '+' | '#' | '_' | '.'));
    if has_special
        && !term
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '.'))
    {
        return false;
    }
    if term.starts_with('.') {
        return has_upper;
    }
    if term.contains("__") || term.ends_with('_') {
        return false;
    }
    if term.chars().filter(|c| *c == '?').count() > 0 {
        return false;
    }
    (has_upper && upper_count >= 2)
        || (has_upper && has_lower && term.chars().skip(1).any(|c| c.is_ascii_uppercase()))
        || has_digit
        || has_special
}

fn scan_terms_in_text(
    text: &str,
    base_offset: usize,
    glossary_ranges: &[(usize, usize)],
    inline_code_only: bool,
    out: &mut DocExtraction,
) {
    let protected = if inline_code_only {
        Vec::new()
    } else {
        find_protected_spans(text)
    };
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = text[i..].chars().next().unwrap_or(' ');
        let allowed_start = ch.is_ascii_alphabetic()
            || (ch == '.' && {
                text[i + 1..]
                    .chars()
                    .next()
                    .map(|n| n.is_ascii_alphabetic())
                    .unwrap_or(false)
            });
        if !allowed_start {
            i += ch.len_utf8();
            continue;
        }
        if i > 0 {
            let prev = text[..i].chars().next_back().unwrap_or(' ');
            if prev.is_ascii_alphanumeric() || matches!(prev, '.' | '_' | '+' | '#') {
                i += ch.len_utf8();
                continue;
            }
        }
        let mut j = i;
        while j < bytes.len() {
            let c = text[j..].chars().next().unwrap_or(' ');
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '#' | '-' | '_') {
                j += c.len_utf8();
            } else {
                break;
            }
        }
        let raw = &text[i..j];
        let trimmed = raw.trim_end_matches(['.', '-', '_']);
        let token_end = i + trimmed.len();
        let token = trimmed;
        if inline_code_only && !valid_term_shape(token) {
            i = j;
            continue;
        }
        if token.len() >= 2
            && technical_like(token)
            && valid_term_shape(token)
            && !(token.chars().all(|c| c.is_ascii_digit()))
        {
            let abs_start = base_offset + i;
            let abs_end = base_offset + token_end;
            let is_glossary = glossary_ranges
                .iter()
                .any(|(s, e)| *s <= abs_start && abs_end <= *e);
            let next_char = text[token_end..].chars().next();
            let before_char = text[..i].chars().next_back();
            let function_call = next_char == Some('(') || next_char == Some('（');
            let identifier_embedded = before_char.is_some_and(|c| c.is_ascii_alphanumeric())
                || next_char.is_some_and(|c| c.is_ascii_alphanumeric());
            let protected_overlap = protected
                .iter()
                .any(|span| span.range.start < i + token_end && i < span.range.end);
            let hex_like =
                token.len() >= 16 && token.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
            if !function_call && !identifier_embedded && !protected_overlap && !hex_like {
                let key = fold_width(token);
                if valid_term_shape(&key) {
                    let entry = out
                        .counts
                        .entry(key.clone())
                        .or_insert_with(|| CachedTermCount {
                            display: key.clone(),
                            count: 0,
                            glossary: false,
                        });
                    entry.count += 1;
                    if is_glossary {
                        entry.glossary = true;
                    }
                }
            }
        }
        i = j.max(i + 1);
    }
}

fn extract_markdown(content: &str) -> DocExtraction {
    let mut segments: Vec<(String, bool, bool, bool)> = Vec::new(); // text, glossary, heading, inline_code
    let parser = Parser::new_ext(content, pulldown_cmark::Options::ENABLE_TABLES);
    let mut skip_code_block = false;
    let mut skip_html = false;
    let mut skip_image = false;
    let mut heading_buf = String::new();
    let mut in_heading = false;
    let mut table_cell_buf = String::new();
    let mut in_table_cell = false;
    let mut cell_index = 0usize;
    let mut in_table_row = false;
    let mut normal_buf = String::new();
    let flush_normal = |buf: &mut String, segments: &mut Vec<(String, bool, bool, bool)>| {
        if !buf.is_empty() {
            segments.push((std::mem::take(buf), false, false, false));
        }
    };
    for event in parser {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let _ = matches!(kind, CodeBlockKind::Fenced(_));
                skip_code_block = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                skip_code_block = false;
            }
            Event::Start(Tag::HtmlBlock) => {
                skip_html = true;
            }
            Event::End(TagEnd::HtmlBlock) => {
                skip_html = false;
            }
            Event::Start(Tag::Image { .. }) => {
                skip_image = true;
            }
            Event::End(TagEnd::Image) => {
                skip_image = false;
            }
            Event::Html(_) | Event::InlineHtml(_) => {}
            Event::Start(Tag::Heading { .. }) => {
                flush_normal(&mut normal_buf, &mut segments);
                in_heading = true;
                heading_buf.clear();
            }
            Event::End(TagEnd::Heading(_)) => {
                if in_heading {
                    if !heading_buf.trim().is_empty() {
                        segments.push((std::mem::take(&mut heading_buf), false, true, false));
                    }
                    in_heading = false;
                }
            }
            Event::Start(Tag::Table(_)) => {
                flush_normal(&mut normal_buf, &mut segments);
            }
            Event::Start(Tag::TableHead) | Event::Start(Tag::TableRow) => {
                in_table_row = true;
                cell_index = 0;
            }
            Event::End(TagEnd::TableHead) | Event::End(TagEnd::TableRow) => {
                in_table_row = false;
                in_table_cell = false;
            }
            Event::Start(Tag::TableCell) => {
                if in_table_row {
                    in_table_cell = true;
                    table_cell_buf.clear();
                }
            }
            Event::End(TagEnd::TableCell) => {
                if in_table_cell {
                    let text = std::mem::take(&mut table_cell_buf);
                    if !text.trim().is_empty() {
                        let glossary = cell_index == 0;
                        segments.push((text, glossary, false, false));
                    }
                    cell_index += 1;
                    in_table_cell = false;
                }
            }
            Event::Code(code) => {
                if !skip_code_block && !skip_html && !skip_image {
                    if in_heading {
                        heading_buf.push_str(&code);
                    } else if in_table_cell {
                        table_cell_buf.push_str(&code);
                    } else {
                        flush_normal(&mut normal_buf, &mut segments);
                        segments.push((code.to_string(), false, false, true));
                    }
                }
            }
            Event::Text(text) => {
                if skip_code_block || skip_html || skip_image {
                    continue;
                }
                if in_heading {
                    heading_buf.push_str(&text);
                } else if in_table_cell {
                    table_cell_buf.push_str(&text);
                } else {
                    normal_buf.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if in_heading {
                    heading_buf.push(' ');
                } else if in_table_cell {
                    table_cell_buf.push(' ');
                } else {
                    normal_buf.push('\n');
                }
            }
            Event::End(TagEnd::Link)
            | Event::Start(Tag::Link { .. })
            | Event::End(TagEnd::Paragraph)
            | Event::End(TagEnd::Item)
            | Event::End(TagEnd::Table)
            | Event::End(TagEnd::Strong)
            | Event::End(TagEnd::Emphasis)
            | Event::Start(Tag::Paragraph)
            | Event::Start(Tag::Item)
            | Event::Start(Tag::Strong)
            | Event::Start(Tag::Emphasis)
            | Event::Start(Tag::List(_))
            | Event::End(TagEnd::List(_))
            | Event::Rule
            | Event::TaskListMarker(_)
            | Event::FootnoteReference(_)
            | Event::Start(Tag::FootnoteDefinition(_))
            | Event::End(TagEnd::FootnoteDefinition) => {
                if matches!(
                    event,
                    Event::End(TagEnd::Paragraph) | Event::End(TagEnd::Item)
                ) {
                    flush_normal(&mut normal_buf, &mut segments);
                }
            }
            _ => {}
        }
    }
    flush_normal(&mut normal_buf, &mut segments);
    // Build combined text with glossary byte ranges so protected spans work across lines.
    // Inline code is excluded from combined text and only accepted as one short term.
    let mut combined = String::new();
    let mut glossary_ranges: Vec<(usize, usize)> = Vec::new();
    for (text, glossary, _heading, inline_code) in &segments {
        if combined.len() > 1024 * 1024 {
            break;
        }
        if *inline_code {
            continue;
        }
        let start = combined.len();
        combined.push_str(text);
        let end = combined.len();
        if *glossary {
            glossary_ranges.push((start, end));
        }
        combined.push('\n');
    }
    let mut out = DocExtraction::default();
    scan_terms_in_text(&combined, 0, &glossary_ranges, false, &mut out);
    for (text, _glossary, _heading, inline_code) in &segments {
        if *inline_code {
            let trimmed = text.trim();
            if valid_term_shape(trimmed)
                && technical_like(trimmed)
                && !trimmed.chars().any(|c| c.is_whitespace())
            {
                let key = fold_width(trimmed);
                let entry = out
                    .counts
                    .entry(key.clone())
                    .or_insert_with(|| CachedTermCount {
                        display: key.clone(),
                        count: 0,
                        glossary: false,
                    });
                entry.count += 1;
                entry.glossary = true;
            }
        }
    }
    out.key_count = out.counts.len();
    out
}

#[derive(Debug, Clone)]
struct ReadOutcome {
    doc: CachedDoc,
    content_read: bool,
    bytes_read: usize,
}

fn read_document(
    root_fd: &OwnedFd,
    rel: &str,
    cached: Option<&CachedDoc>,
    force_refresh: bool,
    saved_path: Option<&str>,
    remaining_bytes: usize,
    reasons: &mut Vec<Value>,
) -> Option<ReadOutcome> {
    let (mut file, st_before) = match open_relative(root_fd, rel) {
        Ok(value) => value,
        Err(failure) => {
            reasons.push(json!({"code": failure.code, "path": rel}));
            return None;
        }
    };
    let (size, mtime_ns, dev, ino) = stat_size_mtime(&st_before);
    if size > FILE_BYTE_LIMIT as u64 {
        reasons.push(json!({"code": "too_large", "path": rel, "size": size}));
        return None;
    }
    let saved_hit = saved_path.is_some_and(|saved| saved == rel);
    if !force_refresh && !saved_hit {
        if let Some(previous) = cached {
            if previous.size == size
                && previous.mtime_ns == mtime_ns
                && previous.dev == dev
                && previous.ino == ino
            {
                return Some(ReadOutcome {
                    doc: previous.clone(),
                    content_read: false,
                    bytes_read: 0,
                });
            }
        }
    }
    if size as usize > remaining_bytes {
        reasons.push(json!({"code": "budget_total_exceeded", "path": rel, "size": size}));
        return None;
    }
    let mut buffer = Vec::with_capacity(size as usize + 1);
    {
        let mut limited = (&mut file).take(size + 1);
        if limited.read_to_end(&mut buffer).is_err() {
            reasons.push(json!({"code": "io_error", "path": rel}));
            return None;
        }
    }
    if buffer.len() as u64 != size {
        reasons.push(json!({"code": "changed_during_read", "path": rel}));
        return None;
    }
    let mut st_after: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(file.as_raw_fd(), &mut st_after) } != 0 {
        reasons.push(json!({"code": "io_error", "path": rel}));
        return None;
    }
    let after = stat_size_mtime(&st_after);
    if after != (size, mtime_ns, dev, ino) {
        reasons.push(json!({"code": "changed_during_read", "path": rel}));
        return None;
    }
    let text = match String::from_utf8(buffer) {
        Ok(text) => text,
        Err(_) => {
            reasons.push(json!({"code": "bad_utf8", "path": rel}));
            return None;
        }
    };
    let extraction = extract_markdown(&text);
    let bytes_read = size as usize;
    Some(ReadOutcome {
        doc: CachedDoc {
            size,
            mtime_ns,
            dev,
            ino,
            counts: extraction.counts,
        },
        content_read: true,
        bytes_read,
    })
}

#[derive(Debug, Clone)]
struct AggregateTerm {
    display: String,
    count: u32,
    docs: u32,
    pinned: bool,
    glossary: bool,
}

fn aggregate_documents(
    selected: &[Selection],
    docs: &BTreeMap<String, CachedDoc>,
) -> (
    BTreeMap<String, AggregateTerm>,
    BTreeMap<String, BTreeMap<String, u32>>,
) {
    let mut display_counts: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
    let mut aggregates: BTreeMap<String, AggregateTerm> = BTreeMap::new();
    let mut doc_counts: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
    for selection in selected {
        let Some(doc) = docs.get(&selection.path) else {
            continue;
        };
        let mut per_doc = BTreeMap::new();
        for (key, count) in &doc.counts {
            per_doc.insert(key.clone(), count.count);
            *display_counts
                .entry(key.clone())
                .or_default()
                .entry(count.display.clone())
                .or_insert(0) += count.count;
            let entry = aggregates
                .entry(key.clone())
                .or_insert_with(|| AggregateTerm {
                    display: count.display.clone(),
                    count: 0,
                    docs: 0,
                    pinned: false,
                    glossary: false,
                });
            entry.count += count.count;
            entry.docs += 1;
            entry.pinned |= selection.pinned;
            entry.glossary |= count.glossary;
        }
        doc_counts.insert(selection.path.clone(), per_doc);
    }
    for (key, entry) in aggregates.iter_mut() {
        if let Some(displays) = display_counts.get(key) {
            if let Some((display, _)) = displays
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
            {
                entry.display = display.clone();
            }
        }
    }
    (aggregates, doc_counts)
}

fn rank_cmp(a: (&String, &AggregateTerm), b: (&String, &AggregateTerm)) -> std::cmp::Ordering {
    b.1.count
        .cmp(&a.1.count)
        .then_with(|| b.1.docs.cmp(&a.1.docs))
        .then_with(|| b.1.pinned.cmp(&a.1.pinned))
        .then_with(|| b.1.glossary.cmp(&a.1.glossary))
        .then_with(|| a.0.cmp(b.0))
}

fn state_term_from_aggregate(key: &str, agg: &AggregateTerm) -> StateTerm {
    StateTerm {
        key: key.to_string(),
        display: agg.display.clone(),
        count: agg.count,
        docs: agg.docs,
        pinned: agg.pinned,
        glossary: agg.glossary,
        change: None,
    }
}

fn sort_state_terms(terms: &mut [StateTerm], aggregates: &BTreeMap<String, AggregateTerm>) {
    terms.sort_by(|a, b| {
        let default = AggregateTerm {
            display: String::new(),
            count: 0,
            docs: 0,
            pinned: false,
            glossary: false,
        };
        let aa = aggregates.get(&a.key).unwrap_or(&default);
        let bb = aggregates.get(&b.key).unwrap_or(&default);
        b.count
            .cmp(&a.count)
            .then_with(|| b.docs.cmp(&a.docs))
            .then_with(|| b.pinned.cmp(&a.pinned))
            .then_with(|| b.glossary.cmp(&a.glossary))
            .then_with(|| a.key.cmp(&b.key))
            .then_with(|| rank_cmp((&a.key, aa), (&b.key, bb)))
    });
}

pub fn preview_command(refresh: bool) -> Result<Value, CliError> {
    let request: PreviewRequest = parse_protocol_stdin()?;
    if request.pinned.len() > 2 {
        return Err(CliError::Protocol("invalid_request"));
    }
    for pinned in &request.pinned {
        if validate_request_path_syntax(pinned).is_err() || !pinned.ends_with(".md") {
            return Err(CliError::Protocol("invalid_request"));
        }
    }
    if let Some(current) = &request.current_file {
        if validate_request_path_syntax(current).is_err() {
            return Err(CliError::Protocol("invalid_request"));
        }
    }
    if request.force_refresh && refresh {
        // refresh 强制重读选中文档内容，但交互式 preview 不强制。
    }
    let initial_limit = request
        .options
        .initial_limit
        .unwrap_or(DEFAULT_INITIAL_LIMIT)
        .min(DEFAULT_MAX_TABLE);
    let batch_limit = request.options.batch_limit.unwrap_or(DEFAULT_BATCH_LIMIT);
    let max_table = request
        .options
        .max_table
        .unwrap_or(DEFAULT_MAX_TABLE)
        .min(DEFAULT_MAX_TABLE);
    let options_fingerprint = format!("{initial_limit}:{batch_limit}:{max_table}");
    let module = request.module.clone().unwrap_or_else(|| {
        request
            .current_file
            .as_deref()
            .map(dirname)
            .unwrap_or_else(|| ".".to_string())
    });
    let force_refresh = refresh || request.force_refresh;
    let root = PathBuf::from(&request.root);
    let root_fd = match OwnedFd::open_root(&root) {
        Ok(fd) => fd,
        Err(failure) => {
            return Ok(json!({
                "v": 1,
                "ok": true,
                "status": "baseline",
                "module": module,
                "terms": [],
                "removed": [],
                "reasons": [{"code": failure.code}],
                "stats": {
                    "candidate_paths": 0, "files_read": 0, "bytes_read": 0,
                    "cache_hits": 0, "content_reads": 0, "module_keys": 0
                },
                "next_state": {
                    "initialized": false, "module": module, "terms": [],
                    "doc_counts": {}, "baseline_counts": {}, "options_fingerprint": options_fingerprint
                },
                "next_cache": {"docs": {}},
            }));
        }
    };
    let selection = select_documents(&root_fd, &request);
    let mut reasons = selection.reasons;
    let mut next_cache_docs: BTreeMap<String, CachedDoc> = BTreeMap::new();
    let mut files_read = 0usize;
    let mut bytes_read = 0usize;
    let mut cache_hits = 0usize;
    let mut remaining_bytes = TOTAL_BYTE_LIMIT;
    let mut selected_readable: Vec<Selection> = Vec::new();
    for selection_item in &selection.selections {
        if files_read >= MAX_READ_FILES {
            reasons.push(json!({
                "code": "read_file_budget_exceeded",
                "path": selection_item.path
            }));
            continue;
        }
        let cached = request.cache.docs.get(&selection_item.path);
        // 预算基于 stat 大小在读取前判断，由 read_document 内部完成。
        let outcome = read_document(
            &root_fd,
            &selection_item.path,
            cached,
            force_refresh,
            request.saved_path.as_deref(),
            remaining_bytes,
            &mut reasons,
        );
        if let Some(outcome) = outcome {
            if outcome.content_read {
                files_read += 1;
                bytes_read += outcome.bytes_read;
                remaining_bytes = remaining_bytes.saturating_sub(outcome.bytes_read);
            } else {
                cache_hits += 1;
            }
            next_cache_docs.insert(selection_item.path.clone(), outcome.doc);
            let mut readable = selection_item.clone();
            readable.pinned = selection_item.pinned;
            selected_readable.push(readable);
        }
    }
    let (aggregates, doc_counts) = aggregate_documents(&selected_readable, &next_cache_docs);
    let module_keys = aggregates.len();
    let mut next_state = PreviewState {
        initialized: true,
        module: Some(module.clone()),
        terms: Vec::new(),
        doc_counts,
        baseline_counts: BTreeMap::new(),
        options_fingerprint: Some(options_fingerprint.clone()),
    };
    let mut status = "ok";
    let mut response_terms: Vec<StateTerm> = Vec::new();
    let mut removed_keys: Vec<String> = Vec::new();
    if module_keys > MODULE_KEY_LIMIT {
        reasons.push(json!({"code": "module_key_limit_exceeded", "count": module_keys}));
        status = "baseline";
        next_state.initialized = false;
    } else {
        let previous_valid = request
            .state
            .as_ref()
            .filter(|state| {
                state.initialized
                    && state.module.as_deref() == Some(module.as_str())
                    && state.options_fingerprint.as_deref() == Some(options_fingerprint.as_str())
            })
            .cloned();
        if let Some(previous) = previous_valid {
            let old_table: BTreeMap<String, StateTerm> = previous
                .terms
                .iter()
                .map(|term| (term.key.clone(), term.clone()))
                .collect();
            let old_baseline = &previous.baseline_counts;
            let mut table: Vec<StateTerm> = Vec::new();
            for mut old in previous.terms {
                if let Some(agg) = aggregates.get(&old.key) {
                    let mut updated = state_term_from_aggregate(&old.key, agg);
                    updated.change = if updated.count != old.count
                        || updated.display != old.display
                        || updated.docs != old.docs
                    {
                        Some("updated".to_string())
                    } else {
                        Some("kept".to_string())
                    };
                    table.push(updated);
                } else {
                    removed_keys.push(old.key.clone());
                    old.change = None;
                    let _ = old;
                }
            }
            let mut table_keys: BTreeSet<String> =
                table.iter().map(|term| term.key.clone()).collect();
            let mut eligible: Vec<(&String, &AggregateTerm)> = aggregates
                .iter()
                .filter(|(key, agg)| {
                    !table_keys.contains(*key)
                        && agg.count > old_baseline.get(*key).copied().unwrap_or(0)
                })
                .collect();
            eligible.sort_by(|a, b| rank_cmp(*a, *b));
            let mut slots = batch_limit;
            for (key, agg) in eligible {
                if slots == 0 {
                    break;
                }
                if table.len() < max_table {
                    let mut term = state_term_from_aggregate(key, agg);
                    term.change = Some("added".to_string());
                    table.push(term);
                    table_keys.insert(key.clone());
                    slots -= 1;
                } else {
                    // 满表时仅当频次严格高于当前末位时替换末位，同频保留原词。
                    table.sort_by(|a, b| {
                        b.count
                            .cmp(&a.count)
                            .then_with(|| b.docs.cmp(&a.docs))
                            .then_with(|| b.pinned.cmp(&a.pinned))
                            .then_with(|| b.glossary.cmp(&a.glossary))
                            .then_with(|| a.key.cmp(&b.key))
                    });
                    let Some(last) = table.last() else {
                        break;
                    };
                    if agg.count > last.count {
                        let removed = table.pop().unwrap();
                        removed_keys.push(removed.key.clone());
                        let mut term = state_term_from_aggregate(key, agg);
                        term.change = Some("replaced".to_string());
                        table.push(term);
                        table_keys.insert(key.clone());
                        slots -= 1;
                    } else {
                        // 后续候选排名不高于当前项，继续尝试也无意义；停止本批。
                        break;
                    }
                }
            }
            table.sort_by(|a, b| {
                b.count
                    .cmp(&a.count)
                    .then_with(|| b.docs.cmp(&a.docs))
                    .then_with(|| b.pinned.cmp(&a.pinned))
                    .then_with(|| b.glossary.cmp(&a.glossary))
                    .then_with(|| a.key.cmp(&b.key))
            });
            let _ = old_table;
            response_terms = table.clone();
            next_state.terms = table
                .into_iter()
                .map(|mut term| {
                    term.change = None;
                    term
                })
                .collect();
        } else {
            let mut ranked: Vec<(&String, &AggregateTerm)> = aggregates.iter().collect();
            ranked.sort_by(|a, b| rank_cmp(*a, *b));
            let mut table: Vec<StateTerm> = ranked
                .into_iter()
                .take(initial_limit.min(max_table))
                .map(|(key, agg)| {
                    let mut term = state_term_from_aggregate(key, agg);
                    term.change = Some("initial".to_string());
                    term
                })
                .collect();
            sort_state_terms(&mut table, &aggregates);
            response_terms = table.clone();
            next_state.terms = table
                .into_iter()
                .map(|mut term| {
                    term.change = None;
                    term
                })
                .collect();
        }
        next_state.baseline_counts = aggregates
            .iter()
            .map(|(key, agg)| (key.clone(), agg.count))
            .collect();
        sort_state_terms(&mut next_state.terms, &aggregates);
    }
    let content_reads = files_read;
    Ok(json!({
        "v": 1,
        "ok": true,
        "status": status,
        "module": module,
        "terms": response_terms,
        "removed": removed_keys,
        "reasons": reasons,
        "stats": {
            "candidate_paths": selection.probes,
            "selected_docs": selection.selections.len(),
            "readable_docs": selected_readable.len(),
            "files_read": files_read,
            "bytes_read": bytes_read,
            "cache_hits": cache_hits,
            "content_reads": content_reads,
            "module_keys": module_keys,
        },
        "next_state": next_state,
        "next_cache": {"docs": next_cache_docs},
    }))
}

pub fn pin_command() -> Result<Value, CliError> {
    let request: PinRequest = parse_protocol_stdin()?;
    if request.paths.len() > 2 {
        return Err(CliError::Protocol("invalid_request"));
    }
    for path in &request.paths {
        if validate_request_path_syntax(path).is_err() || !path.ends_with(".md") {
            return Err(CliError::Protocol("invalid_request"));
        }
    }
    let root = PathBuf::from(&request.root);
    let root_fd = OwnedFd::open_root(&root)
        .map_err(|_| CliError::Storage(memory_storage::StorageError::NotFound))?;
    for path in &request.paths {
        path_allowed(&root_fd, path).map_err(|_| CliError::Protocol("invalid_request"))?;
    }
    Ok(json!({
        "v": 1,
        "ok": true,
        "pinned": request.paths,
        "root": request.root,
    }))
}

pub fn forget_command() -> Result<Value, CliError> {
    let _request: ForgetRequest = parse_protocol_stdin()?;
    Ok(json!({
        "v": 1,
        "ok": true,
        "forgotten": true,
        "next_state": null,
        "next_cache": {"docs": {}},
    }))
}
