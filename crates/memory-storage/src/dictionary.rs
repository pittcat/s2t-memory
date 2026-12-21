use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::db::{generate_generation, map_sqlite_error};
use crate::error::StorageError;
use crate::project::validate_project_id;
use crate::repository::{ReadOnlyStore, Store};

pub const DICTIONARY_KIND: &str = "s2t-memory-dictionary";
pub const DICTIONARY_FORMAT_VERSION: u32 = 1;
pub const MAX_DICTIONARY_ENTRIES: usize = 10_000;
pub const DICTIONARY_INDEX_VERSION: u32 = 1;

const SOURCE_TYPES: &[&str] = &["project", "document", "user", "inferred"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryTermInput {
    pub target: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub source_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DictionaryIssue {
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_target: Option<String>,
}

impl DictionaryIssue {
    pub fn reason(reason: &str) -> Self {
        Self {
            reason: reason.to_string(),
            ..Self::default()
        }
    }

    pub fn at_line(mut self, line: Option<usize>) -> Self {
        self.line = line;
        self
    }

    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    pub fn with_alias(mut self, alias: impl Into<String>) -> Self {
        self.alias = Some(alias.into());
        self
    }

    pub fn with_existing_target(mut self, target: impl Into<String>) -> Self {
        self.existing_target = Some(target.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryIndexEntryInput {
    pub capability: String,
    pub key: String,
    pub form: String,
    pub target: String,
    pub kind: String,
    pub source_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryIndexRow {
    pub capability: String,
    pub key: String,
    pub form: String,
    pub target: String,
    pub kind: String,
    pub source_type: String,
}

#[derive(Debug, Clone)]
pub struct DictionaryImportInput {
    pub scope: String,
    pub project_id: Option<String>,
    pub name: String,
    pub source: String,
    pub license: String,
    pub terms: Vec<DictionaryTermInput>,
    pub raw_total: usize,
    pub parse_invalid: Vec<DictionaryIssue>,
    pub parse_duplicates: Vec<DictionaryIssue>,
    pub index_capabilities: Vec<String>,
    pub index_entries: Vec<DictionaryIndexEntryInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionaryDiffItem {
    pub target: String,
    pub aliases: Vec<String>,
    pub source_type: String,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionaryPreview {
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dictionary_id: Option<String>,
    pub expected_revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<u64>,
    pub target_version: u64,
    pub total: usize,
    pub terms: usize,
    pub aliases: usize,
    pub valid: usize,
    pub invalid: Vec<DictionaryIssue>,
    pub duplicates: Vec<DictionaryIssue>,
    pub conflicts: Vec<DictionaryIssue>,
    pub pending_add: Vec<DictionaryDiffItem>,
    pub pending_remove: Vec<DictionaryDiffItem>,
    pub unchanged: bool,
    pub preview_token: String,
    pub index_version: u32,
    pub index_capabilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionaryApplyResult {
    pub dictionary_id: String,
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub name: String,
    pub version: u64,
    pub revision: u64,
    pub enabled: bool,
    pub changed: bool,
    pub terms: usize,
    pub aliases: usize,
    pub index_version: u32,
    pub index_capabilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionarySummary {
    pub dictionary_id: String,
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<u64>,
    pub latest_version: u64,
    pub enabled: bool,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
    pub terms: usize,
    pub aliases: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionaryVersionRecord {
    pub version: u64,
    pub digest: String,
    pub source: String,
    pub license: String,
    pub index_version: u32,
    pub index_capabilities: Vec<String>,
    pub terms: usize,
    pub aliases: usize,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionaryTermRecord {
    pub target: String,
    pub aliases: Vec<String>,
    pub source_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionaryDetail {
    pub dictionary: DictionarySummary,
    pub version: DictionaryVersionRecord,
    pub current: bool,
    pub terms: Vec<DictionaryTermRecord>,
    pub export_grants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionaryMutationResult {
    pub dictionary_id: String,
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionaryHotwordExport {
    pub dictionary_id: String,
    pub name: String,
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    pub enabled: bool,
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DictionarySkippedChannel {
    pub channel: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct DictionarySnapshot {
    pub dictionary_id: String,
    pub name: String,
    pub scope: String,
    pub project_id: Option<String>,
    pub version: u64,
    pub revision: u64,
    pub index_version: u32,
    pub index_capabilities: Vec<String>,
    pub rows: Vec<DictionaryIndexRow>,
    pub skipped_channels: Vec<DictionarySkippedChannel>,
}

pub fn validate_dictionary_name(name: &str) -> Result<(), StorageError> {
    if name.is_empty()
        || name.len() > 128
        || name.trim() != name
        || name.chars().any(|c| c.is_control())
        || name.contains('/')
        || name.contains('\\')
    {
        return Err(StorageError::InvalidRequest("invalid_dictionary_name"));
    }
    Ok(())
}

fn validate_term_text(value: &str, field: &'static str) -> Result<(), StorageError> {
    if value.is_empty()
        || value.len() > 256
        || value.trim() != value
        || value.chars().any(|c| c.is_control())
    {
        return Err(StorageError::InvalidRequest(field));
    }
    Ok(())
}

fn validate_source_text(value: &str) -> Result<(), StorageError> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 1024 || value.chars().any(|c| c.is_control()) {
        return Err(StorageError::InvalidExport("missing_source"));
    }
    Ok(())
}

fn validate_license_text(value: &str) -> Result<(), StorageError> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.len() > 256
        || value.chars().any(|c| c.is_control())
        || trimmed.eq_ignore_ascii_case("NOASSERTION")
        || trimmed.eq_ignore_ascii_case("unknown")
    {
        return Err(StorageError::InvalidExport("missing_license"));
    }
    Ok(())
}

fn resolve_scope_key(
    scope: &str,
    project_id: Option<&str>,
) -> Result<(String, String), StorageError> {
    match scope {
        "personal" => {
            if project_id.is_some_and(|value| !value.is_empty()) {
                return Err(StorageError::InvalidRequest("project_id_not_allowed"));
            }
            Ok(("personal".to_string(), String::new()))
        }
        "project" => {
            let id = project_id
                .filter(|value| !value.is_empty())
                .ok_or(StorageError::InvalidRequest("missing_project_id"))?;
            validate_project_id(id)?;
            Ok(("project".to_string(), id.to_string()))
        }
        _ => Err(StorageError::InvalidRequest("invalid_scope")),
    }
}

fn begin_immediate(conn: &Connection) -> Result<Transaction<'_>, StorageError> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(map_sqlite_error)
}

fn fault_enabled(stage: &str) -> bool {
    std::env::var("S2T_MEMORY_FAULT")
        .map(|value| value.split(',').any(|item| item.trim() == stage))
        .unwrap_or(false)
}

fn fnv64(bytes: impl Iterator<Item = u8>, basis: u64) -> u64 {
    let mut hash = basis;
    for byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub(crate) fn hash_hex(parts: &[&str]) -> String {
    let mut bytes: Vec<u8> = Vec::new();
    for part in parts {
        bytes.extend_from_slice(&(part.len() as u64).to_be_bytes());
        bytes.extend_from_slice(part.as_bytes());
    }
    let h1 = fnv64(bytes.iter().copied(), 0xcbf29ce484222325);
    let h2 = fnv64(bytes.iter().rev().copied(), 0x84222325cbf29ce4);
    format!("{h1:016x}{h2:016x}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedTerm {
    target: String,
    aliases: Vec<String>,
    source_type: String,
    line: Option<usize>,
}

#[derive(Debug, Clone, Default)]
struct NormalizedDictionary {
    scope: String,
    project_id: String,
    name: String,
    source: String,
    license: String,
    terms: BTreeMap<String, NormalizedTerm>,
    invalid: Vec<DictionaryIssue>,
    duplicates: Vec<DictionaryIssue>,
    conflicts: Vec<DictionaryIssue>,
}

fn normalize_input(input: &DictionaryImportInput) -> Result<NormalizedDictionary, StorageError> {
    validate_dictionary_name(&input.name)?;
    let (scope, project_id) = resolve_scope_key(&input.scope, input.project_id.as_deref())?;
    let mut out = NormalizedDictionary {
        scope,
        project_id,
        name: input.name.clone(),
        source: input.source.trim().to_string(),
        license: input.license.trim().to_string(),
        invalid: input.parse_invalid.clone(),
        duplicates: input.parse_duplicates.clone(),
        ..NormalizedDictionary::default()
    };
    if let Err(err) = validate_source_text(&input.source) {
        out.invalid
            .push(DictionaryIssue::reason(err.code_for_dictionary()));
    }
    if let Err(err) = validate_license_text(&input.license) {
        out.invalid
            .push(DictionaryIssue::reason(err.code_for_dictionary()));
    }
    if input.terms.is_empty() && out.invalid.is_empty() {
        out.invalid.push(DictionaryIssue::reason("empty_terms"));
    }

    for (entry_index, term) in input.terms.iter().enumerate() {
        let target = term.target.trim().to_string();
        let source_type = term.source_type.trim().to_string();
        let mut term_invalid = false;
        if validate_term_text(&target, "invalid_target").is_err() {
            out.invalid.push(
                DictionaryIssue::reason("invalid_target")
                    .at_line(term.line)
                    .with_target(target.clone()),
            );
            out.invalid.last_mut().unwrap().entry = Some(entry_index);
            term_invalid = true;
        }
        if !SOURCE_TYPES.contains(&source_type.as_str()) {
            let issue = DictionaryIssue::reason("invalid_source_type")
                .at_line(term.line)
                .with_target(target.clone());
            out.invalid.push(issue);
            out.invalid.last_mut().unwrap().entry = Some(entry_index);
            term_invalid = true;
        }
        if term_invalid {
            continue;
        }
        let mut seen_aliases = BTreeSet::new();
        let mut aliases = Vec::new();
        for alias in &term.aliases {
            let alias = alias.trim().to_string();
            if validate_term_text(&alias, "invalid_alias").is_err() {
                let mut issue = DictionaryIssue::reason("invalid_alias")
                    .at_line(term.line)
                    .with_target(target.clone());
                if !alias.is_empty() {
                    issue = issue.with_alias(alias);
                }
                out.invalid.push(issue);
                out.invalid.last_mut().unwrap().entry = Some(entry_index);
                continue;
            }
            if alias == target {
                let issue = DictionaryIssue::reason("identity_alias")
                    .at_line(term.line)
                    .with_target(target.clone())
                    .with_alias(alias);
                out.invalid.push(issue);
                out.invalid.last_mut().unwrap().entry = Some(entry_index);
                continue;
            }
            if !seen_aliases.insert(alias.clone()) {
                let issue = DictionaryIssue::reason("duplicate_alias")
                    .at_line(term.line)
                    .with_target(target.clone())
                    .with_alias(alias);
                out.duplicates.push(issue);
                continue;
            }
            aliases.push(alias);
        }
        if let Some(existing) = out.terms.get_mut(&target) {
            let mut changed = false;
            for alias in aliases {
                if !existing.aliases.contains(&alias) {
                    existing.aliases.push(alias);
                    changed = true;
                }
            }
            existing.aliases.sort();
            if !changed && existing.source_type == source_type {
                out.duplicates.push(
                    DictionaryIssue::reason("duplicate_in_file")
                        .at_line(term.line)
                        .with_target(target),
                );
            }
        } else {
            aliases.sort();
            out.terms.insert(
                target.clone(),
                NormalizedTerm {
                    target,
                    aliases,
                    source_type,
                    line: term.line,
                },
            );
        }
    }

    let alias_total: usize = out.terms.values().map(|term| 1 + term.aliases.len()).sum();
    if alias_total > MAX_DICTIONARY_ENTRIES {
        out.invalid
            .push(DictionaryIssue::reason("term_limit_exceeded"));
    }

    let mut alias_targets: BTreeMap<String, String> = BTreeMap::new();
    for term in out.terms.values() {
        for alias in &term.aliases {
            match alias_targets.get(alias) {
                Some(existing) if existing != &term.target => {
                    out.conflicts.push(
                        DictionaryIssue::reason("alias_multi_target")
                            .at_line(term.line)
                            .with_target(term.target.clone())
                            .with_alias(alias.clone())
                            .with_existing_target(existing.clone()),
                    );
                }
                Some(_) => {}
                None => {
                    alias_targets.insert(alias.clone(), term.target.clone());
                }
            }
        }
    }

    Ok(out)
}

struct ExistingDictionary {
    id: String,
    revision: u64,
    current_version: Option<u64>,
    latest_version: u64,
    enabled: bool,
    created_at: String,
    updated_at: String,
}

fn load_existing(
    conn: &Connection,
    scope: &str,
    project_id: &str,
    name: &str,
) -> Result<Option<ExistingDictionary>, StorageError> {
    let row = conn
        .query_row(
            "SELECT id, revision, current_version, latest_version, enabled, created_at, updated_at
             FROM dictionaries WHERE scope = ?1 AND project_id = ?2 AND name = ?3",
            params![scope, project_id, name],
            |row| {
                Ok(ExistingDictionary {
                    id: row.get(0)?,
                    revision: row.get::<_, i64>(1)? as u64,
                    current_version: row.get::<_, Option<i64>>(2)?.map(|v| v as u64),
                    latest_version: row.get::<_, i64>(3)? as u64,
                    enabled: row.get::<_, i64>(4)? != 0,
                    created_at: row.get(5)?,
                    updated_at: row.get(6)?,
                })
            },
        )
        .optional()
        .map_err(map_sqlite_error)?;
    Ok(row)
}

fn load_version_terms(
    conn: &Connection,
    dictionary_id: &str,
    version: u64,
) -> Result<BTreeMap<String, NormalizedTerm>, StorageError> {
    let mut terms = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT target, source_type FROM dictionary_terms
                 WHERE dictionary_id = ?1 AND version = ?2 ORDER BY ordinal ASC, target ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(params![dictionary_id, version as i64], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            let (target, source_type) = row.map_err(map_sqlite_error)?;
            terms.insert(
                target.clone(),
                NormalizedTerm {
                    target,
                    aliases: Vec::new(),
                    source_type,
                    line: None,
                },
            );
        }
    }
    let mut stmt = conn
        .prepare(
            "SELECT target, alias FROM dictionary_aliases
             WHERE dictionary_id = ?1 AND version = ?2 ORDER BY target ASC, ordinal ASC",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map(params![dictionary_id, version as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(map_sqlite_error)?;
    for row in rows {
        let (target, alias) = row.map_err(map_sqlite_error)?;
        if let Some(term) = terms.get_mut(&target) {
            term.aliases.push(alias);
        }
    }
    for term in terms.values_mut() {
        term.aliases.sort();
    }
    Ok(terms)
}

fn terms_digest(terms: &BTreeMap<String, NormalizedTerm>) -> String {
    let mut parts: Vec<String> = Vec::new();
    for term in terms.values() {
        parts.push(format!(
            "{}|{}|{}",
            term.target,
            term.source_type,
            term.aliases.join("\u{1f}")
        ));
    }
    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    hash_hex(&refs)
}

fn issues_fingerprint(prefix: &str, issues: &[DictionaryIssue]) -> String {
    let rendered: Vec<String> = issues
        .iter()
        .map(|issue| {
            format!(
                "{}|{}|{}|{}|{}|{}|{}",
                issue.reason,
                issue.line.map(|v| v.to_string()).unwrap_or_default(),
                issue.entry.map(|v| v.to_string()).unwrap_or_default(),
                issue.target.as_deref().unwrap_or(""),
                issue.alias.as_deref().unwrap_or(""),
                issue.existing_target.as_deref().unwrap_or(""),
                prefix
            )
        })
        .collect();
    let refs: Vec<&str> = rendered.iter().map(String::as_str).collect();
    hash_hex(&refs)
}

fn compute_plan(
    conn: &Connection,
    input: &DictionaryImportInput,
    generation: &str,
) -> Result<(DictionaryPreview, NormalizedDictionary), StorageError> {
    let mut normalized = normalize_input_with_conn(conn, input)?;
    let existing = load_existing(
        conn,
        &normalized.scope,
        &normalized.project_id,
        &normalized.name,
    )?;
    let expected_revision = existing.as_ref().map(|d| d.revision).unwrap_or(0);
    let dictionary_id = existing.as_ref().map(|d| d.id.clone());
    let current_version = existing.as_ref().and_then(|d| d.current_version);
    let digest = terms_digest(&normalized.terms);

    let mut unchanged = false;
    let mut target_version = match &existing {
        None => 1,
        Some(existing) => {
            if let Some(current) = existing.current_version {
                let current_terms = load_version_terms(conn, &existing.id, current)?;
                if terms_digest(&current_terms) == digest {
                    unchanged = true;
                    current
                } else {
                    existing.latest_version + 1
                }
            } else {
                existing.latest_version + 1
            }
        }
    };
    if target_version == 0 {
        target_version = 1;
    }

    let mut pending_add = Vec::new();
    let mut pending_remove = Vec::new();
    if let (Some(existing), Some(current)) = (&existing, current_version) {
        let old_terms = load_version_terms(conn, &existing.id, current)?;
        if !unchanged {
            for (target, old) in &old_terms {
                match normalized.terms.get(target) {
                    Some(new)
                        if new.aliases == old.aliases && new.source_type == old.source_type => {}
                    _ => pending_remove.push(DictionaryDiffItem {
                        target: old.target.clone(),
                        aliases: old.aliases.clone(),
                        source_type: old.source_type.clone(),
                        action: "remove".to_string(),
                        line: None,
                    }),
                }
            }
            for (target, new) in &normalized.terms {
                match old_terms.get(target) {
                    Some(old)
                        if old.aliases == new.aliases && old.source_type == new.source_type => {}
                    _ => pending_add.push(DictionaryDiffItem {
                        target: new.target.clone(),
                        aliases: new.aliases.clone(),
                        source_type: new.source_type.clone(),
                        action: "add".to_string(),
                        line: new.line,
                    }),
                }
            }
        }
    } else {
        for term in normalized.terms.values() {
            pending_add.push(DictionaryDiffItem {
                target: term.target.clone(),
                aliases: term.aliases.clone(),
                source_type: term.source_type.clone(),
                action: "add".to_string(),
                line: term.line,
            });
        }
    }

    let mut capabilities: Vec<String> = input.index_capabilities.clone();
    capabilities.sort();
    capabilities.dedup();

    let aliases_total: usize = normalized
        .terms
        .values()
        .map(|term| term.aliases.len())
        .sum();
    let token_parts = [
        "dictionary-preview-v1".to_string(),
        generation.to_string(),
        normalized.scope.clone(),
        normalized.project_id.clone(),
        normalized.name.clone(),
        normalized.source.clone(),
        normalized.license.clone(),
        dictionary_id.clone().unwrap_or_default(),
        expected_revision.to_string(),
        target_version.to_string(),
        unchanged.to_string(),
        digest.clone(),
        issues_fingerprint("invalid", &normalized.invalid),
        issues_fingerprint("duplicate", &normalized.duplicates),
        issues_fingerprint("conflict", &normalized.conflicts),
        capabilities.join(","),
        DICTIONARY_INDEX_VERSION.to_string(),
        input.index_entries.len().to_string(),
    ];
    let token_refs: Vec<&str> = token_parts.iter().map(String::as_str).collect();
    let preview_token = format!("dtok-{}", hash_hex(&token_refs));

    let preview = DictionaryPreview {
        scope: normalized.scope.clone(),
        project_id: if normalized.scope == "project" {
            Some(normalized.project_id.clone())
        } else {
            None
        },
        name: normalized.name.clone(),
        dictionary_id,
        expected_revision,
        current_version,
        target_version,
        total: input.raw_total,
        terms: normalized.terms.len(),
        aliases: aliases_total,
        valid: normalized.terms.len(),
        invalid: std::mem::take(&mut normalized.invalid),
        duplicates: std::mem::take(&mut normalized.duplicates),
        conflicts: std::mem::take(&mut normalized.conflicts),
        pending_add,
        pending_remove,
        unchanged,
        preview_token,
        index_version: DICTIONARY_INDEX_VERSION,
        index_capabilities: capabilities,
    };
    Ok((preview, normalized))
}

fn normalize_input_with_conn(
    conn: &Connection,
    input: &DictionaryImportInput,
) -> Result<NormalizedDictionary, StorageError> {
    let mut normalized = normalize_input(input)?;
    if normalized.scope == "project" {
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM project_packs WHERE project_id = ?1 AND pack_id = ?2 LIMIT 1",
                params![normalized.project_id, normalized.name],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if exists.is_some() {
            normalized.conflicts.push(
                DictionaryIssue::reason("project_pack_name_conflict")
                    .with_target(normalized.name.clone()),
            );
        }
    }
    Ok(normalized)
}

impl StorageError {
    fn code_for_dictionary(&self) -> &'static str {
        match self {
            StorageError::InvalidExport(reason) => reason,
            _ => self.code(),
        }
    }
}

fn validate_index_entries(
    normalized: &NormalizedDictionary,
    capabilities: &[String],
    entries: &[DictionaryIndexEntryInput],
) -> Result<(), StorageError> {
    let capability_set: BTreeSet<&str> = capabilities.iter().map(String::as_str).collect();
    for entry in entries {
        if !capability_set.contains(entry.capability.as_str()) {
            return Err(StorageError::InvalidExport("invalid_index"));
        }
        let Some(term) = normalized.terms.get(&entry.target) else {
            return Err(StorageError::InvalidExport("invalid_index"));
        };
        if entry.source_type != term.source_type {
            return Err(StorageError::InvalidExport("invalid_index"));
        }
        match entry.kind.as_str() {
            "target" if entry.form == term.target => {}
            "alias" if term.aliases.iter().any(|alias| alias == &entry.form) => {}
            _ => return Err(StorageError::InvalidExport("invalid_index")),
        }
    }
    Ok(())
}

fn insert_version(
    tx: &Transaction<'_>,
    dictionary_id: &str,
    version: u64,
    input: &DictionaryImportInput,
    normalized: &NormalizedDictionary,
    digest: &str,
    now_str: &str,
) -> Result<(), StorageError> {
    let capabilities: Vec<String> = {
        let mut caps = input.index_capabilities.clone();
        caps.sort();
        caps.dedup();
        caps
    };
    let capabilities_text = capabilities.join(",");
    let alias_total: usize = normalized
        .terms
        .values()
        .map(|term| term.aliases.len())
        .sum();
    tx.execute(
        "INSERT INTO dictionary_versions(dictionary_id, version, digest, source, license, index_version, index_capabilities, term_count, alias_count, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            dictionary_id,
            version as i64,
            digest,
            normalized.source,
            normalized.license,
            DICTIONARY_INDEX_VERSION as i64,
            capabilities_text,
            normalized.terms.len() as i64,
            alias_total as i64,
            now_str
        ],
    )
    .map_err(map_sqlite_error)?;
    {
        let mut term_stmt = tx
            .prepare(
                "INSERT INTO dictionary_terms(dictionary_id, version, ordinal, target, source_type)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(map_sqlite_error)?;
        let mut alias_stmt = tx
            .prepare(
                "INSERT INTO dictionary_aliases(dictionary_id, version, target, alias, ordinal)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(map_sqlite_error)?;
        for (term_index, term) in normalized.terms.values().enumerate() {
            term_stmt
                .execute(params![
                    dictionary_id,
                    version as i64,
                    term_index as i64,
                    term.target,
                    term.source_type
                ])
                .map_err(map_sqlite_error)?;
            for (alias_index, alias) in term.aliases.iter().enumerate() {
                alias_stmt
                    .execute(params![
                        dictionary_id,
                        version as i64,
                        term.target,
                        alias,
                        alias_index as i64
                    ])
                    .map_err(map_sqlite_error)?;
            }
        }
    }
    {
        let mut index_stmt = tx
            .prepare(
                "INSERT OR IGNORE INTO dictionary_index(dictionary_id, version, capability, key, form, target, kind, source_type)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .map_err(map_sqlite_error)?;
        for entry in &input.index_entries {
            index_stmt
                .execute(params![
                    dictionary_id,
                    version as i64,
                    entry.capability,
                    entry.key,
                    entry.form,
                    entry.target,
                    entry.kind,
                    entry.source_type
                ])
                .map_err(map_sqlite_error)?;
        }
    }
    Ok(())
}

fn dictionary_id_from_generation() -> String {
    let generation = generate_generation();
    format!("d-{}", generation.trim_start_matches("g-"))
}

impl ReadOnlyStore {
    pub fn dictionary_preview(
        &self,
        input: &DictionaryImportInput,
    ) -> Result<DictionaryPreview, StorageError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(map_sqlite_error)?;
        let (preview, _) = compute_plan(&tx, input, &self.generation)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(preview)
    }

    pub fn dictionary_list(
        &self,
        scope: &str,
        project_id: Option<&str>,
    ) -> Result<Vec<DictionarySummary>, StorageError> {
        let (scope, project_id) = resolve_scope_key(scope, project_id)?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT d.id, d.scope, d.project_id, d.name, d.current_version,
                        d.latest_version, d.enabled, d.revision, d.created_at, d.updated_at,
                        COALESCE(v.term_count, 0), COALESCE(v.alias_count, 0)
                 FROM dictionaries d
                 LEFT JOIN dictionary_versions v
                   ON v.dictionary_id = d.id AND v.version = d.current_version
                 WHERE d.scope = ?1 AND d.project_id = ?2
                 ORDER BY d.name ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(params![scope, project_id], |row| {
                let scope: String = row.get(1)?;
                let project_id: String = row.get(2)?;
                Ok(DictionarySummary {
                    dictionary_id: row.get(0)?,
                    scope,
                    project_id: if project_id.is_empty() {
                        None
                    } else {
                        Some(project_id)
                    },
                    name: row.get(3)?,
                    current_version: row.get::<_, Option<i64>>(4)?.map(|v| v as u64),
                    latest_version: row.get::<_, i64>(5)? as u64,
                    enabled: row.get::<_, i64>(6)? != 0,
                    revision: row.get::<_, i64>(7)? as u64,
                    created_at: row.get(8)?,
                    updated_at: row.get(9)?,
                    terms: row.get::<_, i64>(10)?.max(0) as usize,
                    aliases: row.get::<_, i64>(11)?.max(0) as usize,
                })
            })
            .map_err(map_sqlite_error)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(map_sqlite_error)?);
        }
        Ok(out)
    }

    pub fn dictionary_show(
        &self,
        scope: &str,
        project_id: Option<&str>,
        name: &str,
        version: Option<u64>,
    ) -> Result<DictionaryDetail, StorageError> {
        validate_dictionary_name(name)?;
        let (scope, project_id) = resolve_scope_key(scope, project_id)?;
        let existing =
            load_existing(&self.conn, &scope, &project_id, name)?.ok_or(StorageError::NotFound)?;
        let chosen = match version {
            Some(version) => {
                if version == 0 {
                    return Err(StorageError::InvalidRequest("invalid_version"));
                }
                version
            }
            None => existing.current_version.ok_or(StorageError::NotFound)?,
        };
        let version_row = self
            .conn
            .query_row(
                "SELECT digest, source, license, index_version, index_capabilities,
                        term_count, alias_count, created_at
                 FROM dictionary_versions WHERE dictionary_id = ?1 AND version = ?2",
                params![existing.id, chosen as i64],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)? as u32,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)?.max(0) as usize,
                        row.get::<_, i64>(6)?.max(0) as usize,
                        row.get::<_, String>(7)?,
                    ))
                },
            )
            .optional()
            .map_err(map_sqlite_error)?
            .ok_or(StorageError::NotFound)?;
        let terms_map = load_version_terms(&self.conn, &existing.id, chosen)?;
        let terms = terms_map
            .into_values()
            .map(|term| DictionaryTermRecord {
                target: term.target,
                aliases: term.aliases,
                source_type: term.source_type,
            })
            .collect();
        let mut grants = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT target FROM dictionary_export_grants
                     WHERE dictionary_id = ?1 AND version = ?2 ORDER BY target ASC",
                )
                .map_err(map_sqlite_error)?;
            let rows = stmt
                .query_map(params![existing.id, chosen as i64], |row| {
                    row.get::<_, String>(0)
                })
                .map_err(map_sqlite_error)?;
            for row in rows {
                grants.push(row.map_err(map_sqlite_error)?);
            }
        }
        let capabilities: Vec<String> = version_row
            .4
            .split(',')
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect();
        Ok(DictionaryDetail {
            dictionary: DictionarySummary {
                dictionary_id: existing.id,
                scope,
                project_id: if project_id.is_empty() {
                    None
                } else {
                    Some(project_id)
                },
                name: name.to_string(),
                current_version: existing.current_version,
                latest_version: existing.latest_version,
                enabled: existing.enabled,
                revision: existing.revision,
                created_at: existing.created_at,
                updated_at: existing.updated_at,
                terms: version_row.5,
                aliases: version_row.6,
            },
            version: DictionaryVersionRecord {
                version: chosen,
                digest: version_row.0,
                source: version_row.1,
                license: version_row.2,
                index_version: version_row.3,
                index_capabilities: capabilities,
                terms: version_row.5,
                aliases: version_row.6,
                created_at: version_row.7,
            },
            current: existing.current_version == Some(chosen),
            terms,
            export_grants: grants,
        })
    }

    pub fn export_hotwords_dictionary(
        &self,
        scope: &str,
        project_id: Option<&str>,
        name: &str,
    ) -> Result<DictionaryHotwordExport, StorageError> {
        validate_dictionary_name(name)?;
        let (scope, project_id) = resolve_scope_key(scope, project_id)?;
        let existing =
            load_existing(&self.conn, &scope, &project_id, name)?.ok_or(StorageError::NotFound)?;
        let current_version = existing.current_version;
        let mut targets = Vec::new();
        if existing.enabled {
            if let Some(version) = current_version {
                let mut stmt = self
                    .conn
                    .prepare(
                        "SELECT g.target
                         FROM dictionary_export_grants g
                         JOIN dictionary_terms t
                           ON t.dictionary_id = g.dictionary_id
                          AND t.version = g.version
                          AND t.target = g.target
                         WHERE g.dictionary_id = ?1 AND g.version = ?2
                         ORDER BY g.target ASC",
                    )
                    .map_err(map_sqlite_error)?;
                let rows = stmt
                    .query_map(params![existing.id, version as i64], |row| {
                        row.get::<_, String>(0)
                    })
                    .map_err(map_sqlite_error)?;
                for row in rows {
                    targets.push(row.map_err(map_sqlite_error)?);
                }
            }
        }
        Ok(DictionaryHotwordExport {
            dictionary_id: existing.id,
            name: name.to_string(),
            scope,
            project_id: if project_id.is_empty() {
                None
            } else {
                Some(project_id)
            },
            version: current_version,
            enabled: existing.enabled,
            targets,
        })
    }
}

fn require_dictionary_revision(
    conn: &Connection,
    dictionary_id: &str,
    expected_revision: u64,
) -> Result<u64, StorageError> {
    let actual: Option<i64> = conn
        .query_row(
            "SELECT revision FROM dictionaries WHERE id = ?1",
            [dictionary_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sqlite_error)?;
    let Some(actual) = actual.map(|v| v as u64) else {
        return Err(StorageError::NotFound);
    };
    if actual != expected_revision {
        return Err(StorageError::StaleSuggestion);
    }
    Ok(actual)
}

fn bump_dictionary_revision(
    tx: &Transaction<'_>,
    dictionary_id: &str,
    now_str: &str,
) -> Result<u64, StorageError> {
    let current: i64 = tx
        .query_row(
            "SELECT revision FROM dictionaries WHERE id = ?1",
            [dictionary_id],
            |row| row.get(0),
        )
        .map_err(map_sqlite_error)?;
    let next = current as u64 + 1;
    tx.execute(
        "UPDATE dictionaries SET revision = ?2, updated_at = ?3 WHERE id = ?1",
        params![dictionary_id, next as i64, now_str],
    )
    .map_err(map_sqlite_error)?;
    Ok(next)
}

fn mutation_base(
    dictionary_id: &str,
    scope: &str,
    project_id: &str,
    name: &str,
) -> DictionaryMutationResult {
    DictionaryMutationResult {
        dictionary_id: dictionary_id.to_string(),
        scope: scope.to_string(),
        project_id: if scope == "project" && !project_id.is_empty() {
            Some(project_id.to_string())
        } else {
            None
        },
        name: name.to_string(),
        revision: None,
        enabled: None,
        current_version: None,
        version: None,
        target: None,
        removed: None,
    }
}

impl Store {
    pub fn dictionary_import(
        &self,
        input: &DictionaryImportInput,
        preview_token: &str,
    ) -> Result<DictionaryApplyResult, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let generation: String = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'db_generation'",
                [],
                |row| row.get(0),
            )
            .map_err(map_sqlite_error)?;
        let (preview, normalized) = compute_plan(&tx, input, &generation)?;
        if preview.preview_token != preview_token {
            return Err(StorageError::StaleSuggestion);
        }
        if !preview.invalid.is_empty() {
            return Err(StorageError::InvalidExport("invalid_entry"));
        }
        if !preview.conflicts.is_empty() {
            return Err(StorageError::Conflict {
                existing_id: preview.conflicts[0].reason.clone(),
                existing_target: preview.conflicts[0]
                    .existing_target
                    .clone()
                    .unwrap_or_default(),
            });
        }
        validate_index_entries(
            &normalized,
            &preview.index_capabilities,
            &input.index_entries,
        )?;

        let existing = load_existing(
            &tx,
            &preview.scope,
            &preview.project_id.clone().unwrap_or_default(),
            &preview.name,
        )?;
        if preview.unchanged {
            let existing = existing.ok_or(StorageError::NotFound)?;
            let version = existing.current_version.ok_or(StorageError::NotFound)?;
            let terms = normalized.terms.len();
            let aliases: usize = normalized
                .terms
                .values()
                .map(|term| term.aliases.len())
                .sum();
            tx.commit().map_err(map_sqlite_error)?;
            return Ok(DictionaryApplyResult {
                dictionary_id: existing.id,
                scope: preview.scope,
                project_id: preview.project_id,
                name: preview.name,
                version,
                revision: existing.revision,
                enabled: existing.enabled,
                changed: false,
                terms,
                aliases,
                index_version: DICTIONARY_INDEX_VERSION,
                index_capabilities: preview.index_capabilities,
            });
        }

        let digest = terms_digest(&normalized.terms);
        let project_id = preview.project_id.clone().unwrap_or_default();
        let (dictionary_id, revision, enabled) = match existing {
            None => {
                let id = dictionary_id_from_generation();
                tx.execute(
                    "INSERT INTO dictionaries(id, scope, project_id, name, current_version, latest_version, enabled, revision, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?5, 1, 1, ?6, ?6)",
                    params![
                        id,
                        preview.scope,
                        project_id,
                        preview.name,
                        preview.target_version as i64,
                        self.now_str
                    ],
                )
                .map_err(map_sqlite_error)?;
                (id, 1, true)
            }
            Some(existing) => {
                tx.execute(
                    "UPDATE dictionaries
                     SET current_version = ?2, latest_version = ?3, revision = ?4, updated_at = ?5
                     WHERE id = ?1",
                    params![
                        existing.id,
                        preview.target_version as i64,
                        preview.target_version as i64,
                        (existing.revision + 1) as i64,
                        self.now_str
                    ],
                )
                .map_err(map_sqlite_error)?;
                // 更新时清除该库旧授权，避免历史授权在新版本复活。
                tx.execute(
                    "DELETE FROM dictionary_export_grants WHERE dictionary_id = ?1",
                    [&existing.id],
                )
                .map_err(map_sqlite_error)?;
                (existing.id, existing.revision + 1, existing.enabled)
            }
        };
        insert_version(
            &tx,
            &dictionary_id,
            preview.target_version,
            input,
            &normalized,
            &digest,
            &self.now_str,
        )?;
        if fault_enabled("dictionary_import_abort") {
            return Err(StorageError::FaultInjected("dictionary_import_abort"));
        }
        tx.commit().map_err(map_sqlite_error)?;
        let terms = normalized.terms.len();
        let aliases: usize = normalized
            .terms
            .values()
            .map(|term| term.aliases.len())
            .sum();
        Ok(DictionaryApplyResult {
            dictionary_id,
            scope: preview.scope,
            project_id: preview.project_id,
            name: preview.name,
            version: preview.target_version,
            revision,
            enabled,
            changed: true,
            terms,
            aliases,
            index_version: DICTIONARY_INDEX_VERSION,
            index_capabilities: preview.index_capabilities,
        })
    }

    fn find_dictionary_for_mutation(
        conn: &Connection,
        scope: &str,
        project_id: Option<&str>,
        name: &str,
    ) -> Result<(String, String, String, ExistingDictionary), StorageError> {
        validate_dictionary_name(name)?;
        let (scope, project_id) = resolve_scope_key(scope, project_id)?;
        let existing =
            load_existing(conn, &scope, &project_id, name)?.ok_or(StorageError::NotFound)?;
        Ok((scope, project_id, existing.id.clone(), existing))
    }

    pub fn dictionary_set_enabled(
        &self,
        scope: &str,
        project_id: Option<&str>,
        name: &str,
        enabled: bool,
        expected_revision: u64,
    ) -> Result<DictionaryMutationResult, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let (scope, project_id, id, existing) =
            Self::find_dictionary_for_mutation(&tx, scope, project_id, name)?;
        require_dictionary_revision(&tx, &id, expected_revision)?;
        let revision = bump_dictionary_revision(&tx, &id, &self.now_str)?;
        tx.execute(
            "UPDATE dictionaries SET enabled = ?2 WHERE id = ?1",
            params![id.as_str(), i64::from(enabled)],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        let mut result = mutation_base(&id, &scope, &project_id, name);
        result.revision = Some(revision);
        result.enabled = Some(enabled);
        result.current_version = existing.current_version;
        Ok(result)
    }

    pub fn dictionary_rollback(
        &self,
        scope: &str,
        project_id: Option<&str>,
        name: &str,
        to_version: Option<u64>,
        expected_revision: u64,
    ) -> Result<DictionaryMutationResult, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let (scope, project_id, id, existing) =
            Self::find_dictionary_for_mutation(&tx, scope, project_id, name)?;
        require_dictionary_revision(&tx, &id, expected_revision)?;
        let current = existing.current_version.ok_or(StorageError::NotFound)?;
        let target_version = match to_version {
            Some(version) => {
                if version == 0 {
                    return Err(StorageError::InvalidRequest("invalid_version"));
                }
                version
            }
            None => tx
                .query_row(
                    "SELECT MAX(version) FROM dictionary_versions
                     WHERE dictionary_id = ?1 AND version < ?2",
                    params![id.as_str(), current as i64],
                    |row| row.get::<_, Option<i64>>(0),
                )
                .map_err(map_sqlite_error)?
                .ok_or(StorageError::NotFound)? as u64,
        };
        if target_version == current {
            return Err(StorageError::InvalidRequest("already_current"));
        }
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM dictionary_versions WHERE dictionary_id = ?1 AND version = ?2",
                params![id, target_version as i64],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if exists.is_none() {
            return Err(StorageError::NotFound);
        }
        tx.execute(
            "UPDATE dictionaries SET current_version = ?2 WHERE id = ?1",
            params![id, target_version as i64],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "DELETE FROM dictionary_export_grants WHERE dictionary_id = ?1",
            [&id],
        )
        .map_err(map_sqlite_error)?;
        if fault_enabled("dictionary_rollback_abort") {
            return Err(StorageError::FaultInjected("dictionary_rollback_abort"));
        }
        let revision = bump_dictionary_revision(&tx, &id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        let mut result = mutation_base(&id, &scope, &project_id, name);
        result.revision = Some(revision);
        result.enabled = Some(existing.enabled);
        result.current_version = Some(target_version);
        result.version = Some(target_version);
        Ok(result)
    }

    pub fn dictionary_delete(
        &self,
        scope: &str,
        project_id: Option<&str>,
        name: &str,
        expected_revision: u64,
        confirm: bool,
    ) -> Result<DictionaryMutationResult, StorageError> {
        if !confirm {
            return Err(StorageError::ConfirmationRequired);
        }
        let tx = begin_immediate(&self.conn)?;
        let (scope, project_id, id, _) =
            Self::find_dictionary_for_mutation(&tx, scope, project_id, name)?;
        require_dictionary_revision(&tx, &id, expected_revision)?;
        tx.execute("DELETE FROM dictionaries WHERE id = ?1", [&id])
            .map_err(map_sqlite_error)?;
        if fault_enabled("dictionary_delete_abort") {
            return Err(StorageError::FaultInjected("dictionary_delete_abort"));
        }
        tx.commit().map_err(map_sqlite_error)?;
        let mut result = mutation_base(&id, &scope, &project_id, name);
        result.removed = Some(true);
        Ok(result)
    }

    pub fn dictionary_allow_export(
        &self,
        scope: &str,
        project_id: Option<&str>,
        name: &str,
        target: &str,
        version: Option<u64>,
        expected_revision: u64,
    ) -> Result<DictionaryMutationResult, StorageError> {
        validate_term_text(target, "invalid_target")?;
        let tx = begin_immediate(&self.conn)?;
        let (scope, project_id, id, existing) =
            Self::find_dictionary_for_mutation(&tx, scope, project_id, name)?;
        require_dictionary_revision(&tx, &id, expected_revision)?;
        let current = existing.current_version.ok_or(StorageError::NotFound)?;
        let chosen = match version {
            Some(version) => {
                if version != current {
                    return Err(StorageError::StaleSuggestion);
                }
                version
            }
            None => current,
        };
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM dictionary_terms
                 WHERE dictionary_id = ?1 AND version = ?2 AND target = ?3",
                params![id.as_str(), chosen as i64, target],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if exists.is_none() {
            return Err(StorageError::NotFound);
        }
        tx.execute(
            "INSERT INTO dictionary_export_grants(dictionary_id, version, target, granted_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(dictionary_id, version, target)
             DO UPDATE SET granted_at = excluded.granted_at",
            params![id, chosen as i64, target, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        let revision = bump_dictionary_revision(&tx, &id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        let mut result = mutation_base(&id, &scope, &project_id, name);
        result.revision = Some(revision);
        result.enabled = Some(existing.enabled);
        result.current_version = Some(current);
        result.version = Some(chosen);
        result.target = Some(target.to_string());
        Ok(result)
    }

    pub fn dictionary_revoke_export(
        &self,
        scope: &str,
        project_id: Option<&str>,
        name: &str,
        target: &str,
        version: Option<u64>,
        expected_revision: u64,
    ) -> Result<DictionaryMutationResult, StorageError> {
        validate_term_text(target, "invalid_target")?;
        let tx = begin_immediate(&self.conn)?;
        let (scope, project_id, id, existing) =
            Self::find_dictionary_for_mutation(&tx, scope, project_id, name)?;
        require_dictionary_revision(&tx, &id, expected_revision)?;
        let chosen = match version {
            Some(version) => version,
            None => existing.current_version.ok_or(StorageError::NotFound)?,
        };
        let removed = tx
            .execute(
                "DELETE FROM dictionary_export_grants
                 WHERE dictionary_id = ?1 AND version = ?2 AND target = ?3",
                params![id.as_str(), chosen as i64, target],
            )
            .map_err(map_sqlite_error)?;
        if removed == 0 {
            return Err(StorageError::NotFound);
        }
        let revision = bump_dictionary_revision(&tx, &id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        let mut result = mutation_base(&id, &scope, &project_id, name);
        result.revision = Some(revision);
        result.enabled = Some(existing.enabled);
        result.current_version = existing.current_version;
        result.version = Some(chosen);
        result.target = Some(target.to_string());
        result.removed = Some(true);
        Ok(result)
    }
}

pub(crate) fn load_dictionary_snapshots(
    conn: &Connection,
    project_id: Option<&str>,
    text: &str,
    channels: &[String],
) -> Result<Vec<DictionarySnapshot>, StorageError> {
    let project_bind = project_id.unwrap_or("");
    let mut stmt = conn
        .prepare(
            "SELECT d.id, d.name, d.scope, d.project_id, d.revision, v.version,
                    v.index_version, v.index_capabilities
             FROM dictionaries d
             JOIN dictionary_versions v
               ON v.dictionary_id = d.id AND v.version = d.current_version
             WHERE d.enabled = 1
               AND (d.scope = 'personal' OR (d.scope = 'project' AND d.project_id = ?1))
             ORDER BY d.scope ASC, d.project_id ASC, d.name ASC",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map([project_bind], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)? as u64,
                row.get::<_, i64>(5)? as u64,
                row.get::<_, i64>(6)? as u32,
                row.get::<_, String>(7)?,
            ))
        })
        .map_err(map_sqlite_error)?;
    let mut meta = Vec::new();
    for row in rows {
        meta.push(row.map_err(map_sqlite_error)?);
    }
    drop(stmt);
    let mut snapshots = Vec::new();
    for (id, name, scope, row_project_id, revision, version, index_version, caps_text) in meta {
        let capabilities: Vec<String> = caps_text
            .split(',')
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect();
        let mut snapshot = DictionarySnapshot {
            dictionary_id: id.clone(),
            name,
            scope,
            project_id: if row_project_id.is_empty() {
                None
            } else {
                Some(row_project_id)
            },
            version,
            revision,
            index_version,
            index_capabilities: capabilities.clone(),
            rows: Vec::new(),
            skipped_channels: Vec::new(),
        };
        if index_version != DICTIONARY_INDEX_VERSION {
            snapshot.skipped_channels.push(DictionarySkippedChannel {
                channel: "all".to_string(),
                reason: "index_version_mismatch".to_string(),
            });
            snapshots.push(snapshot);
            continue;
        }
        if !capabilities.iter().any(|cap| cap == "literal_v1") {
            snapshot.skipped_channels.push(DictionarySkippedChannel {
                channel: "literal_v1".to_string(),
                reason: "capability_unavailable".to_string(),
            });
        } else {
            let mut literal_stmt = conn
                .prepare(
                    "SELECT capability, key, form, target, kind, source_type
                     FROM dictionary_index
                     WHERE dictionary_id = ?1 AND version = ?2
                       AND capability = 'literal_v1'
                       AND instr(?3, form) > 0
                     ORDER BY key ASC, form ASC, target ASC, kind ASC",
                )
                .map_err(map_sqlite_error)?;
            let literal_rows = literal_stmt
                .query_map(params![id, version as i64, text], |row| {
                    Ok(DictionaryIndexRow {
                        capability: row.get(0)?,
                        key: row.get(1)?,
                        form: row.get(2)?,
                        target: row.get(3)?,
                        kind: row.get(4)?,
                        source_type: row.get(5)?,
                    })
                })
                .map_err(map_sqlite_error)?;
            for row in literal_rows {
                snapshot.rows.push(row.map_err(map_sqlite_error)?);
            }
        }
        for channel in channels {
            if !capabilities.iter().any(|cap| cap == channel) {
                snapshot.skipped_channels.push(DictionarySkippedChannel {
                    channel: channel.clone(),
                    reason: "capability_unavailable".to_string(),
                });
                continue;
            }
            let mut channel_stmt = conn
                .prepare(
                    "SELECT capability, key, form, target, kind, source_type
                     FROM dictionary_index
                     WHERE dictionary_id = ?1 AND version = ?2 AND capability = ?3
                     ORDER BY key ASC, form ASC, target ASC, kind ASC",
                )
                .map_err(map_sqlite_error)?;
            let channel_rows = channel_stmt
                .query_map(params![id, version as i64, channel], |row| {
                    Ok(DictionaryIndexRow {
                        capability: row.get(0)?,
                        key: row.get(1)?,
                        form: row.get(2)?,
                        target: row.get(3)?,
                        kind: row.get(4)?,
                        source_type: row.get(5)?,
                    })
                })
                .map_err(map_sqlite_error)?;
            for row in channel_rows {
                snapshot.rows.push(row.map_err(map_sqlite_error)?);
            }
        }
        snapshots.push(snapshot);
    }
    Ok(snapshots)
}

pub(crate) fn dictionary_tables_clear(conn: &Connection) -> Result<(), StorageError> {
    conn.execute_batch(
        "DELETE FROM dictionary_export_grants;
         DELETE FROM dictionary_index;
         DELETE FROM dictionary_aliases;
         DELETE FROM dictionary_terms;
         DELETE FROM dictionary_versions;
         DELETE FROM dictionaries;",
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}
