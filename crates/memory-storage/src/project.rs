use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::db::{format_time, map_sqlite_error, new_rule_id};
use crate::error::StorageError;
use crate::experiment::load_rules_snapshot;
use crate::repository::{
    MemorySnapshot, ReadOnlyStore, RuleRecord, RuleRevisionRef, SnapshotRule, Store, ORIGIN_MANUAL,
    STATE_ACTIVE, STATE_PENDING, STATE_REJECTED,
};

pub type PackTermPairs = BTreeMap<(String, u64), Vec<(String, String)>>;
pub type SuppressedSources = (BTreeSet<(String, String)>, BTreeSet<String>);

pub const PROJECT_PACK_FORMAT_VERSION: u32 = 1;
pub const MAX_PROJECT_PACK_TERMS: usize = 10_000;
pub const MAX_PROJECT_PACK_FILES: usize = 256;
pub const MAX_PROJECT_PACK_FILE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTermInput {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectPackInput {
    #[serde(default = "default_pack_format")]
    pub format_version: u32,
    pub pack_id: String,
    pub version: u64,
    pub license: String,
    #[serde(default)]
    pub source: String,
    pub terms: Vec<ProjectTermInput>,
    #[serde(default)]
    pub files: BTreeMap<String, String>,
}

fn default_pack_format() -> u32 {
    PROJECT_PACK_FORMAT_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTermRecord {
    pub source: String,
    pub target: String,
    pub pack_id: String,
    pub pack_version: u64,
    pub status: String,
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPackRecord {
    pub pack_id: String,
    pub version: u64,
    pub license: String,
    pub source: String,
    pub digest: String,
    pub enabled: bool,
    pub current: bool,
    pub imported_at: String,
    pub terms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub project_id: String,
    pub revision: u64,
    pub packs: Vec<ProjectPackRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProjectSnapshot {
    pub project_id: String,
    pub revision: u64,
    pub terms: Vec<ProjectTermRecord>,
    pub rejections: Vec<(String, String)>,
    pub export_grants: Vec<(String, String, String, u64)>,
}

#[derive(Debug, Clone)]
pub struct ExperienceSnapshot {
    pub memory: MemorySnapshot,
    pub project: Option<ProjectSnapshot>,
    pub dictionaries: Vec<crate::dictionary::DictionarySnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMutationResult {
    pub project_id: String,
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pack: Option<ProjectPackRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pack_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRejectResult {
    pub project_id: String,
    pub revision: u64,
    pub source: String,
    pub target: String,
}

fn safe_identifier(value: &str, max_len: usize, allow_dot: bool) -> bool {
    if value.is_empty() || value.len() > max_len {
        return false;
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphanumeric() || first == '_') {
        return false;
    }
    chars.all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+') || (allow_dot && c == '.')
    })
}

pub fn validate_project_id(project_id: &str) -> Result<(), StorageError> {
    if !safe_identifier(project_id, 128, true) {
        return Err(StorageError::InvalidRequest("invalid_project_id"));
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

fn validate_pair(source: &str, target: &str) -> Result<(), StorageError> {
    validate_term_text(source, "invalid_source")?;
    validate_term_text(target, "invalid_target")?;
    if source == target {
        return Err(StorageError::InvalidRequest("identity_pair"));
    }
    Ok(())
}

fn validate_pack_file_path(path: &str) -> Result<(), StorageError> {
    if path.is_empty() || path.len() > 512 || path.starts_with('/') || path.contains('\\') {
        return Err(StorageError::InvalidExport("pack_path_outside_root"));
    }
    if path.chars().any(|c| c.is_control() || c == '\0') {
        return Err(StorageError::InvalidExport("pack_path_invalid"));
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(StorageError::InvalidExport("pack_path_outside_root"));
        }
    }
    Ok(())
}

fn pack_digest(pack: &ProjectPackInput) -> String {
    let mut material = String::new();
    material.push_str(&pack.pack_id);
    material.push('\0');
    material.push_str(&pack.version.to_string());
    material.push('\0');
    material.push_str(&pack.license);
    material.push('\0');
    material.push_str(&pack.source);
    for term in &pack.terms {
        material.push('\0');
        material.push_str(&term.source);
        material.push('\x1f');
        material.push_str(&term.target);
    }
    for (path, content) in &pack.files {
        material.push('\0');
        material.push_str(path);
        material.push('\x1f');
        material.push_str(content);
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in material.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

pub fn validate_project_pack(pack: &ProjectPackInput) -> Result<(), StorageError> {
    if pack.format_version != PROJECT_PACK_FORMAT_VERSION {
        return Err(StorageError::InvalidExport("unsupported_format"));
    }
    if !safe_identifier(&pack.pack_id, 64, false) {
        return Err(StorageError::InvalidExport("invalid_pack_id"));
    }
    if pack.version == 0 {
        return Err(StorageError::InvalidExport("invalid_version"));
    }
    let license = pack.license.trim();
    if license.is_empty()
        || license.len() > 256
        || pack.license.chars().any(|c| c.is_control())
        || license.eq_ignore_ascii_case("NOASSERTION")
        || license.eq_ignore_ascii_case("unknown")
    {
        return Err(StorageError::InvalidExport("missing_license"));
    }
    if pack.source.trim().is_empty()
        || pack.source.len() > 1024
        || pack.source.chars().any(|c| c.is_control())
    {
        return Err(StorageError::InvalidExport("missing_source"));
    }
    if pack.terms.is_empty() || pack.terms.len() > MAX_PROJECT_PACK_TERMS {
        return Err(StorageError::InvalidExport("invalid_entry"));
    }
    let mut seen = BTreeSet::new();
    for term in &pack.terms {
        validate_pair(&term.source, &term.target)
            .map_err(|_| StorageError::InvalidExport("invalid_entry"))?;
        if !seen.insert((term.source.clone(), term.target.clone())) {
            return Err(StorageError::InvalidExport("duplicate_entry"));
        }
    }
    if pack.files.len() > MAX_PROJECT_PACK_FILES {
        return Err(StorageError::InvalidExport("too_many_files"));
    }
    let mut total_bytes = 0usize;
    for (path, content) in &pack.files {
        validate_pack_file_path(path)?;
        total_bytes = total_bytes.saturating_add(content.len());
        if total_bytes > MAX_PROJECT_PACK_FILE_BYTES {
            return Err(StorageError::InvalidExport("pack_too_large"));
        }
    }
    Ok(())
}

fn begin_immediate(conn: &Connection) -> Result<Transaction<'_>, StorageError> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(map_sqlite_error)
}

fn check_generation(tx: &Connection, expected: &str) -> Result<(), StorageError> {
    let current: Option<String> = tx
        .query_row(
            "SELECT value FROM meta WHERE key = 'db_generation'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sqlite_error)?;
    if current.as_deref() != Some(expected) {
        return Err(StorageError::StaleGeneration);
    }
    Ok(())
}

fn project_revision(conn: &Connection, project_id: &str) -> Result<Option<u64>, StorageError> {
    conn.query_row(
        "SELECT revision FROM projects WHERE project_id = ?1",
        [project_id],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map(|value| value.map(|v| v as u64))
    .map_err(map_sqlite_error)
}

fn require_project_revision(
    conn: &Connection,
    project_id: &str,
    expected: u64,
) -> Result<(), StorageError> {
    validate_project_id(project_id)?;
    let Some(actual) = project_revision(conn, project_id)? else {
        return Err(StorageError::NotFound);
    };
    if actual != expected {
        return Err(StorageError::StaleSuggestion);
    }
    Ok(())
}

fn bump_project_revision(
    tx: &Transaction<'_>,
    project_id: &str,
    now_str: &str,
) -> Result<u64, StorageError> {
    let current = project_revision(tx, project_id)?.ok_or(StorageError::NotFound)?;
    let next = current + 1;
    tx.execute(
        "UPDATE projects SET revision = ?2, updated_at = ?3 WHERE project_id = ?1",
        params![project_id, next as i64, now_str],
    )
    .map_err(map_sqlite_error)?;
    Ok(next)
}

fn load_pack_record(
    conn: &Connection,
    project_id: &str,
    pack_id: &str,
    version: u64,
) -> Result<Option<ProjectPackRecord>, StorageError> {
    let row = conn
        .query_row(
            "SELECT pack_id, version, license, source, digest, enabled, current, imported_at
             FROM project_packs
             WHERE project_id = ?1 AND pack_id = ?2 AND version = ?3",
            params![project_id, pack_id, version as i64],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)? != 0,
                    row.get::<_, i64>(6)? != 0,
                    row.get::<_, String>(7)?,
                ))
            },
        )
        .optional()
        .map_err(map_sqlite_error)?;
    let Some((pack_id, version, license, source, digest, enabled, current, imported_at)) = row
    else {
        return Ok(None);
    };
    let terms: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM project_terms
             WHERE project_id = ?1 AND pack_id = ?2 AND pack_version = ?3",
            params![project_id, pack_id, version as i64],
            |row| row.get(0),
        )
        .map_err(map_sqlite_error)?;
    Ok(Some(ProjectPackRecord {
        pack_id,
        version,
        license,
        source,
        digest,
        enabled,
        current,
        imported_at,
        terms: terms.max(0) as u32,
    }))
}

fn fault_enabled(stage: &str) -> bool {
    std::env::var("S2T_MEMORY_FAULT")
        .map(|value| value.split(',').any(|item| item.trim() == stage))
        .unwrap_or(false)
}

fn load_project_info(
    conn: &Connection,
    project_id: &str,
) -> Result<Option<ProjectInfo>, StorageError> {
    let Some(revision) = project_revision(conn, project_id)? else {
        return Ok(None);
    };
    let mut stmt = conn
        .prepare(
            "SELECT pack_id, version, license, source, digest, enabled, current, imported_at
             FROM project_packs
             WHERE project_id = ?1
             ORDER BY pack_id ASC, version ASC",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map([project_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)? as u64,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)? != 0,
                row.get::<_, i64>(6)? != 0,
                row.get::<_, String>(7)?,
            ))
        })
        .map_err(map_sqlite_error)?;
    let mut packs = Vec::new();
    for row in rows {
        let (pack_id, version, license, source, digest, enabled, current, imported_at) =
            row.map_err(map_sqlite_error)?;
        let terms: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM project_terms
                 WHERE project_id = ?1 AND pack_id = ?2 AND pack_version = ?3",
                params![project_id, pack_id, version as i64],
                |row| row.get(0),
            )
            .map_err(map_sqlite_error)?;
        packs.push(ProjectPackRecord {
            pack_id,
            version,
            license,
            source,
            digest,
            enabled,
            current,
            imported_at,
            terms: terms.max(0) as u32,
        });
    }
    Ok(Some(ProjectInfo {
        project_id: project_id.to_string(),
        revision,
        packs,
    }))
}

fn load_project_snapshot(
    conn: &Connection,
    project_id: &str,
) -> Result<Option<ProjectSnapshot>, StorageError> {
    validate_project_id(project_id)?;
    let Some(revision) = project_revision(conn, project_id)? else {
        return Ok(None);
    };
    let mut stmt = conn
        .prepare(
            "SELECT pt.source, pt.target, pt.pack_id, pt.pack_version, pt.status, pt.origin
             FROM project_terms pt
             LEFT JOIN project_packs pp
               ON pp.project_id = pt.project_id AND pp.pack_id = pt.pack_id
              AND pp.version = pt.pack_version
             WHERE pt.project_id = ?1
               AND pt.origin = 'manual'
               OR (pt.project_id = ?1 AND pp.current = 1 AND pp.enabled = 1)
             ORDER BY pt.pack_id ASC, pt.pack_version ASC, pt.source ASC, pt.target ASC",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map([project_id], |row| {
            Ok(ProjectTermRecord {
                source: row.get(0)?,
                target: row.get(1)?,
                pack_id: row.get(2)?,
                pack_version: row.get::<_, i64>(3)? as u64,
                status: row.get(4)?,
                origin: row.get(5)?,
            })
        })
        .map_err(map_sqlite_error)?;
    let mut terms = Vec::new();
    for row in rows {
        terms.push(row.map_err(map_sqlite_error)?);
    }
    let mut rejections = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT source, target FROM project_rejections
                 WHERE project_id = ?1 ORDER BY source ASC, target ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map([project_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            rejections.push(row.map_err(map_sqlite_error)?);
        }
    }
    let mut export_grants = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT target, source, pack_id, pack_version FROM project_export_grants
                 WHERE project_id = ?1 ORDER BY target ASC, source ASC, pack_id ASC, pack_version ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map([project_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)? as u64,
                ))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            export_grants.push(row.map_err(map_sqlite_error)?);
        }
    }
    Ok(Some(ProjectSnapshot {
        project_id: project_id.to_string(),
        revision,
        terms,
        rejections,
        export_grants,
    }))
}

impl ReadOnlyStore {
    /// 同一只读事务内读取个人规则快照与可选项目快照，避免跨代次/跨 revision
    /// 混用。项目参数缺失时不读取任何项目表。
    pub fn experience_snapshot(
        &self,
        project_id: Option<&str>,
    ) -> Result<ExperienceSnapshot, StorageError> {
        self.experience_snapshot_for_correct(project_id, "", &[])
    }

    /// 同一只读事务内读取个人规则、可选项目快照及启用词库的索引检索结果，
    /// 确保一次 correct 不会混用跨代次/跨 revision 的数据。
    pub fn experience_snapshot_for_correct(
        &self,
        project_id: Option<&str>,
        text: &str,
        channels: &[String],
    ) -> Result<ExperienceSnapshot, StorageError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(map_sqlite_error)?;
        let snapshot = load_rules_snapshot(&tx)?;
        let rules = snapshot
            .entries
            .into_iter()
            .map(|entry| SnapshotRule {
                id: entry.id,
                scope: entry.scope,
                source: entry.source,
                target: entry.target,
                state: entry.state,
                origin: entry.origin,
                revision: entry.revision,
                confirmed_revision: entry.confirmed_revision,
                experiment_policy_version: entry.experiment_policy_version,
                auto_policy_version: entry.auto_policy_version,
                auto_revision: entry.auto_revision,
                match_mode: entry.match_mode,
            })
            .collect();
        let project = match project_id {
            Some(id) => load_project_snapshot(&tx, id)?,
            None => None,
        };
        let dictionaries =
            crate::dictionary::load_dictionary_snapshots(&tx, project_id, text, channels)?;
        let memory = MemorySnapshot {
            generation: self.generation.clone(),
            rules,
        };
        tx.commit().map_err(map_sqlite_error)?;
        Ok(ExperienceSnapshot {
            memory,
            project,
            dictionaries,
        })
    }

    pub fn project_snapshot(
        &self,
        project_id: &str,
    ) -> Result<Option<ProjectSnapshot>, StorageError> {
        load_project_snapshot(&self.conn, project_id)
    }
}

impl Store {
    pub fn project_info(&self, project_id: &str) -> Result<Option<ProjectInfo>, StorageError> {
        load_project_info(&self.conn, project_id)
    }

    pub fn project_import(
        &self,
        project_id: &str,
        expected_revision: u64,
        db_generation: &str,
        pack: &ProjectPackInput,
    ) -> Result<ProjectMutationResult, StorageError> {
        validate_project_id(project_id)?;
        validate_project_pack(pack)?;
        let digest = pack_digest(pack);
        let tx = begin_immediate(&self.conn)?;
        check_generation(&tx, db_generation)?;
        let existing_revision = project_revision(&tx, project_id)?;
        match existing_revision {
            None => {
                if expected_revision != 0 {
                    return Err(StorageError::StaleSuggestion);
                }
                tx.execute(
                    "INSERT INTO projects(project_id, revision, created_at, updated_at)
                     VALUES (?1, 1, ?2, ?2)",
                    params![project_id, self.now_str],
                )
                .map_err(map_sqlite_error)?;
            }
            Some(actual) => {
                if actual != expected_revision {
                    return Err(StorageError::StaleSuggestion);
                }
            }
        }
        if let Some(existing) = load_pack_record(&tx, project_id, &pack.pack_id, pack.version)? {
            if existing.digest != digest {
                return Err(StorageError::Conflict {
                    existing_id: format!("{}@{}", pack.pack_id, pack.version),
                    existing_target: existing.digest,
                });
            }
            let revision = existing_revision.unwrap_or(1);
            tx.commit().map_err(map_sqlite_error)?;
            return Ok(ProjectMutationResult {
                project_id: project_id.to_string(),
                revision,
                pack: Some(existing),
                pack_id: Some(pack.pack_id.clone()),
                enabled: Some(true),
            });
        }
        tx.execute(
            "UPDATE project_packs SET current = 0
             WHERE project_id = ?1 AND pack_id = ?2 AND current = 1",
            params![project_id, pack.pack_id],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "INSERT INTO project_packs(project_id, pack_id, version, license, source, digest, enabled, current, imported_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, 1, ?7)",
            params![
                project_id,
                pack.pack_id,
                pack.version as i64,
                pack.license.trim(),
                pack.source.trim(),
                digest,
                self.now_str
            ],
        )
        .map_err(map_sqlite_error)?;
        for term in &pack.terms {
            tx.execute(
                "INSERT INTO project_terms(project_id, pack_id, pack_version, source, target, status, origin, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'candidate', 'pack', ?6)",
                params![
                    project_id,
                    pack.pack_id,
                    pack.version as i64,
                    term.source,
                    term.target,
                    self.now_str
                ],
            )
            .map_err(map_sqlite_error)?;
        }
        if fault_enabled("project_import_abort") {
            return Err(StorageError::FaultInjected("project_import_abort"));
        }
        let revision = if existing_revision.is_none() {
            1
        } else {
            bump_project_revision(&tx, project_id, &self.now_str)?
        };
        tx.commit().map_err(map_sqlite_error)?;
        let pack_record = load_pack_record(&self.conn, project_id, &pack.pack_id, pack.version)?;
        Ok(ProjectMutationResult {
            project_id: project_id.to_string(),
            revision,
            pack: pack_record,
            pack_id: Some(pack.pack_id.clone()),
            enabled: Some(true),
        })
    }

    pub fn project_set_enabled(
        &self,
        project_id: &str,
        pack_id: Option<&str>,
        enabled: bool,
        expected_revision: u64,
        db_generation: &str,
    ) -> Result<ProjectMutationResult, StorageError> {
        validate_project_id(project_id)?;
        if let Some(pack_id) = pack_id {
            if !safe_identifier(pack_id, 64, false) {
                return Err(StorageError::InvalidRequest("invalid_pack_id"));
            }
        }
        let tx = begin_immediate(&self.conn)?;
        check_generation(&tx, db_generation)?;
        require_project_revision(&tx, project_id, expected_revision)?;
        let changed = match pack_id {
            Some(pack_id) => {
                let count = tx
                    .execute(
                        "UPDATE project_packs SET enabled = ?3
                         WHERE project_id = ?1 AND pack_id = ?2 AND current = 1",
                        params![project_id, pack_id, i64::from(enabled)],
                    )
                    .map_err(map_sqlite_error)?;
                if count == 0 {
                    return Err(StorageError::NotFound);
                }
                count
            }
            None => tx
                .execute(
                    "UPDATE project_packs SET enabled = ?2
                     WHERE project_id = ?1 AND current = 1",
                    params![project_id, i64::from(enabled)],
                )
                .map_err(map_sqlite_error)?,
        };
        if changed == 0 {
            return Err(StorageError::NotFound);
        }
        let revision = bump_project_revision(&tx, project_id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(ProjectMutationResult {
            project_id: project_id.to_string(),
            revision,
            pack: None,
            pack_id: pack_id.map(str::to_string),
            enabled: Some(enabled),
        })
    }

    pub fn project_rollback(
        &self,
        project_id: &str,
        pack_id: &str,
        to_version: Option<u64>,
        expected_revision: u64,
        db_generation: &str,
    ) -> Result<ProjectMutationResult, StorageError> {
        validate_project_id(project_id)?;
        if !safe_identifier(pack_id, 64, false) {
            return Err(StorageError::InvalidRequest("invalid_pack_id"));
        }
        let tx = begin_immediate(&self.conn)?;
        check_generation(&tx, db_generation)?;
        require_project_revision(&tx, project_id, expected_revision)?;
        let current_version: Option<i64> = tx
            .query_row(
                "SELECT version FROM project_packs
                 WHERE project_id = ?1 AND pack_id = ?2 AND current = 1",
                params![project_id, pack_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        let Some(current_version) = current_version else {
            return Err(StorageError::NotFound);
        };
        let target_version: i64 = match to_version {
            Some(version) => {
                if version == 0 {
                    return Err(StorageError::InvalidRequest("invalid_version"));
                }
                version as i64
            }
            None => tx
                .query_row(
                    "SELECT MAX(version) FROM project_packs
                     WHERE project_id = ?1 AND pack_id = ?2 AND version < ?3",
                    params![project_id, pack_id, current_version],
                    |row| row.get::<_, Option<i64>>(0),
                )
                .map_err(map_sqlite_error)?
                .ok_or(StorageError::NotFound)?,
        };
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM project_packs
                 WHERE project_id = ?1 AND pack_id = ?2 AND version = ?3",
                params![project_id, pack_id, target_version],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if exists.is_none() {
            return Err(StorageError::NotFound);
        }
        if target_version == current_version {
            return Err(StorageError::InvalidRequest("already_current"));
        }
        tx.execute(
            "UPDATE project_packs SET current = 0
             WHERE project_id = ?1 AND pack_id = ?2 AND current = 1",
            params![project_id, pack_id],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "UPDATE project_packs SET current = 1, enabled = 1
             WHERE project_id = ?1 AND pack_id = ?2 AND version = ?3",
            params![project_id, pack_id, target_version],
        )
        .map_err(map_sqlite_error)?;
        if fault_enabled("project_rollback_abort") {
            return Err(StorageError::FaultInjected("project_rollback_abort"));
        }
        let revision = bump_project_revision(&tx, project_id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        let pack = load_pack_record(&self.conn, project_id, pack_id, target_version as u64)?;
        Ok(ProjectMutationResult {
            project_id: project_id.to_string(),
            revision,
            pack,
            pack_id: Some(pack_id.to_string()),
            enabled: Some(true),
        })
    }

    pub fn project_save_term(
        &self,
        project_id: &str,
        source: &str,
        target: &str,
        state: Option<&str>,
        expected_revision: u64,
        db_generation: &str,
    ) -> Result<ProjectMutationResult, StorageError> {
        validate_project_id(project_id)?;
        validate_pair(source, target)?;
        if state.is_some_and(|value| value != "candidate") {
            return Err(StorageError::InvalidRule("project_terms_candidate_only"));
        }
        let tx = begin_immediate(&self.conn)?;
        check_generation(&tx, db_generation)?;
        require_project_revision(&tx, project_id, expected_revision)?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM project_terms
                 WHERE project_id = ?1 AND pack_id = 'manual' AND pack_version = 0
                   AND source = ?2 AND target = ?3",
                params![project_id, source, target],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if exists.is_some() {
            return Err(StorageError::Duplicate);
        }
        tx.execute(
            "INSERT INTO project_terms(project_id, pack_id, pack_version, source, target, status, origin, created_at)
             VALUES (?1, 'manual', 0, ?2, ?3, 'candidate', 'manual', ?4)",
            params![project_id, source, target, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        let revision = bump_project_revision(&tx, project_id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(ProjectMutationResult {
            project_id: project_id.to_string(),
            revision,
            pack: None,
            pack_id: Some("manual".to_string()),
            enabled: None,
        })
    }

    pub fn project_reject(
        &self,
        project_id: &str,
        source: &str,
        target: &str,
        expected_revision: u64,
        db_generation: &str,
    ) -> Result<ProjectRejectResult, StorageError> {
        validate_project_id(project_id)?;
        validate_pair(source, target)?;
        let tx = begin_immediate(&self.conn)?;
        check_generation(&tx, db_generation)?;
        require_project_revision(&tx, project_id, expected_revision)?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM project_rejections
                 WHERE project_id = ?1 AND source = ?2 AND target = ?3",
                params![project_id, source, target],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if exists.is_some() {
            return Err(StorageError::StaleSuggestion);
        }
        tx.execute(
            "INSERT INTO project_rejections(project_id, source, target, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![project_id, source, target, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        let revision = bump_project_revision(&tx, project_id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(ProjectRejectResult {
            project_id: project_id.to_string(),
            revision,
            source: source.to_string(),
            target: target.to_string(),
        })
    }

    pub fn project_unreject(
        &self,
        project_id: &str,
        source: &str,
        target: &str,
        expected_revision: u64,
        db_generation: &str,
    ) -> Result<ProjectRejectResult, StorageError> {
        validate_project_id(project_id)?;
        validate_pair(source, target)?;
        let tx = begin_immediate(&self.conn)?;
        check_generation(&tx, db_generation)?;
        require_project_revision(&tx, project_id, expected_revision)?;
        let removed = tx
            .execute(
                "DELETE FROM project_rejections
                 WHERE project_id = ?1 AND source = ?2 AND target = ?3",
                params![project_id, source, target],
            )
            .map_err(map_sqlite_error)?;
        if removed == 0 {
            return Err(StorageError::NotFound);
        }
        let revision = bump_project_revision(&tx, project_id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(ProjectRejectResult {
            project_id: project_id.to_string(),
            revision,
            source: source.to_string(),
            target: target.to_string(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn project_allow_export(
        &self,
        project_id: &str,
        target: &str,
        source: &str,
        pack_id: Option<&str>,
        pack_version: Option<u64>,
        expected_revision: u64,
        db_generation: &str,
    ) -> Result<ProjectMutationResult, StorageError> {
        validate_project_id(project_id)?;
        validate_pair(source, target)?;
        let tx = begin_immediate(&self.conn)?;
        check_generation(&tx, db_generation)?;
        require_project_revision(&tx, project_id, expected_revision)?;
        let rejected: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM project_rejections
                 WHERE project_id = ?1 AND source = ?2 AND target = ?3",
                params![project_id, source, target],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if rejected.is_some() {
            return Err(StorageError::Suppressed);
        }
        let mut candidates: Vec<(String, u64)> = Vec::new();
        if let Some(pack_id) = pack_id {
            if !safe_identifier(pack_id, 64, false) {
                return Err(StorageError::InvalidRequest("invalid_pack_id"));
            }
            let version = match pack_version {
                Some(version) => {
                    let exists: Option<i64> = tx
                        .query_row(
                            "SELECT 1 FROM project_packs
                             WHERE project_id = ?1 AND pack_id = ?2 AND version = ?3
                               AND current = 1 AND enabled = 1",
                            params![project_id, pack_id, version as i64],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(map_sqlite_error)?;
                    if exists.is_none() {
                        return Err(StorageError::StaleSuggestion);
                    }
                    version
                }
                None => tx
                    .query_row(
                        "SELECT version FROM project_packs
                         WHERE project_id = ?1 AND pack_id = ?2 AND current = 1 AND enabled = 1",
                        params![project_id, pack_id],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()
                    .map_err(map_sqlite_error)?
                    .ok_or(StorageError::StaleSuggestion)? as u64,
            };
            candidates.push((pack_id.to_string(), version));
        } else {
            // 人工保存词 + 所有启用包中提供该词对的当前版本。
            let mut stmt = tx
                .prepare(
                    "SELECT pt.pack_id, pt.pack_version
                     FROM project_terms pt
                     LEFT JOIN project_packs pp
                       ON pp.project_id = pt.project_id AND pp.pack_id = pt.pack_id
                      AND pp.version = pt.pack_version
                     WHERE pt.project_id = ?1 AND pt.source = ?2 AND pt.target = ?3
                       AND (pt.origin = 'manual' OR (pp.current = 1 AND pp.enabled = 1))
                     ORDER BY pt.pack_id ASC, pt.pack_version ASC",
                )
                .map_err(map_sqlite_error)?;
            let rows = stmt
                .query_map(params![project_id, source, target], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64))
                })
                .map_err(map_sqlite_error)?;
            for row in rows {
                candidates.push(row.map_err(map_sqlite_error)?);
            }
        }
        if candidates.is_empty() {
            return Err(StorageError::StaleSuggestion);
        }
        // 显式指定包版本时仍需确认该版本当前提供该词对。
        if pack_id.is_some() {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM project_terms pt
                     LEFT JOIN project_packs pp
                       ON pp.project_id = pt.project_id AND pp.pack_id = pt.pack_id
                      AND pp.version = pt.pack_version
                     WHERE pt.project_id = ?1 AND pt.pack_id = ?2 AND pt.pack_version = ?3
                       AND pt.source = ?4 AND pt.target = ?5
                       AND (pt.origin = 'manual' OR (pp.current = 1 AND pp.enabled = 1))",
                    params![
                        project_id,
                        candidates[0].0,
                        candidates[0].1 as i64,
                        source,
                        target
                    ],
                    |row| row.get(0),
                )
                .optional()
                .map_err(map_sqlite_error)?;
            if exists.is_none() {
                return Err(StorageError::StaleSuggestion);
            }
        }
        for (pack_id, version) in &candidates {
            tx.execute(
                "INSERT INTO project_export_grants(project_id, target, source, pack_id, pack_version, granted_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(project_id, target, source, pack_id, pack_version)
                 DO UPDATE SET granted_at = excluded.granted_at",
                params![project_id, target, source, pack_id, *version as i64, self.now_str],
            )
            .map_err(map_sqlite_error)?;
        }
        let revision = bump_project_revision(&tx, project_id, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(ProjectMutationResult {
            project_id: project_id.to_string(),
            revision,
            pack: None,
            pack_id: pack_id.map(str::to_string),
            enabled: None,
        })
    }

    /// 个人拒绝未入库词对：同一立即写事务中校验代次、关联规则 revision、
    /// 词对合法性与“尚未存在”，失败零写入，不产生正证据。
    pub fn reject_personal_pair(
        &self,
        db_generation: &str,
        source: &str,
        target: &str,
        related_rules: &[RuleRevisionRef],
    ) -> Result<RuleRecord, StorageError> {
        validate_pair(source, target)?;
        let tx = begin_immediate(&self.conn)?;
        check_generation(&tx, db_generation)?;
        for related in related_rules {
            if related.id.trim().is_empty() {
                return Err(StorageError::StaleSuggestion);
            }
            let actual: Option<i64> = tx
                .query_row(
                    "SELECT revision FROM rules WHERE id = ?1",
                    [&related.id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(map_sqlite_error)?;
            match actual {
                Some(actual) if actual as u64 == related.revision => {}
                _ => return Err(StorageError::StaleSuggestion),
            }
        }
        let existing: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM rules WHERE scope = 'personal' AND source = ?1 AND target = ?2",
                params![source, target],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if existing.is_some() {
            return Err(StorageError::StaleSuggestion);
        }
        let id = new_rule_id();
        tx.execute(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
             VALUES (?1, 'personal', ?2, ?3, 'rejected', 'manual', 1, ?4, ?4)",
            params![id, source, target, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        if fault_enabled("reject_abort") {
            return Err(StorageError::FaultInjected("reject_abort"));
        }
        tx.commit().map_err(map_sqlite_error)?;
        let record = self
            .list_rules(None)?
            .into_iter()
            .find(|rule| rule.id == id)
            .ok_or(StorageError::NotFound)?;
        Ok(record)
    }

    /// 确认请求的项目作用域校验：项目 revision 必须与当前一致，显式 scope
    /// 仅允许 personal；scope=project 必须走 project save。
    pub fn confirm_project_guard(
        &self,
        project_id: Option<&str>,
        project_revision: Option<u64>,
        scope: Option<&str>,
        db_generation: &str,
    ) -> Result<(), StorageError> {
        if let Some(scope) = scope {
            if scope == "project" {
                return Err(StorageError::InvalidRequest("project_scope_not_allowed"));
            }
            if scope != "personal" {
                return Err(StorageError::InvalidRequest("invalid_scope"));
            }
        }
        if let Some(project_id) = project_id {
            validate_project_id(project_id)?;
            let Some(expected) = project_revision else {
                return Err(StorageError::InvalidRequest("missing_project_revision"));
            };
            check_generation(&self.conn, db_generation)?;
            require_project_revision(&self.conn, project_id, expected)?;
        }
        Ok(())
    }

    /// 清理 --yes 时显式删除项目数据（不删除数据库外的包文件）。
    pub(crate) fn clear_project_tables(conn: &Connection) -> Result<(), StorageError> {
        conn.execute_batch(
            "DELETE FROM project_export_grants;
             DELETE FROM project_rejections;
             DELETE FROM project_terms;
             DELETE FROM project_packs;
             DELETE FROM projects;",
        )
        .map_err(map_sqlite_error)
    }

    pub fn project_export_grants_valid(
        &self,
        project_id: &str,
    ) -> Result<Vec<(String, String, String, u64)>, StorageError> {
        let Some(snapshot) = load_project_snapshot(&self.conn, project_id)? else {
            return Ok(Vec::new());
        };
        Ok(snapshot.export_grants)
    }

    pub fn project_info_or_error(&self, project_id: &str) -> Result<ProjectInfo, StorageError> {
        validate_project_id(project_id)?;
        load_project_info(&self.conn, project_id)?.ok_or(StorageError::NotFound)
    }

    pub fn project_terms_all(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProjectTermRecord>, StorageError> {
        let Some(snapshot) = load_project_snapshot(&self.conn, project_id)? else {
            return Ok(Vec::new());
        };
        let _ = snapshot.revision;
        Ok(snapshot.terms)
    }

    pub fn project_rejected_pairs(
        &self,
        project_id: &str,
    ) -> Result<BTreeSet<(String, String)>, StorageError> {
        let Some(snapshot) = load_project_snapshot(&self.conn, project_id)? else {
            return Ok(BTreeSet::new());
        };
        Ok(snapshot.rejections.into_iter().collect())
    }

    pub fn ensure_project_exists(&self, project_id: &str) -> Result<(), StorageError> {
        validate_project_id(project_id)?;
        if project_revision(&self.conn, project_id)?.is_none() {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }

    pub fn current_time_string(&self) -> String {
        self.now_str.clone()
    }

    pub fn project_terms_by_pack(&self, project_id: &str) -> Result<PackTermPairs, StorageError> {
        let Some(snapshot) = load_project_snapshot(&self.conn, project_id)? else {
            return Ok(BTreeMap::new());
        };
        let mut out: BTreeMap<(String, u64), Vec<(String, String)>> = BTreeMap::new();
        for term in snapshot.terms {
            out.entry((term.pack_id, term.pack_version))
                .or_default()
                .push((term.source, term.target));
        }
        Ok(out)
    }

    pub fn stamp_now(&self) -> String {
        format_time(self.now)
    }

    pub fn active_personal_names(
        &self,
    ) -> Result<Vec<(String, String, String, u64)>, StorageError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT r.source, r.target, r.updated_at, r.revision
                 FROM rules r LEFT JOIN rule_meta m ON m.rule_id = r.id
                 WHERE r.scope = 'personal' AND r.state = 'active'
                   AND m.confirmed_revision = r.revision
                 ORDER BY r.id ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)? as u64,
                ))
            })
            .map_err(map_sqlite_error)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(map_sqlite_error)?);
        }
        Ok(out)
    }

    pub fn personal_suppressed_sources(&self) -> Result<SuppressedSources, StorageError> {
        let mut pairs = BTreeSet::new();
        let mut paused = BTreeSet::new();
        let mut stmt = self
            .conn
            .prepare("SELECT source, target, state FROM rules WHERE scope = 'personal'")
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            let (source, target, state) = row.map_err(map_sqlite_error)?;
            if state == "rejected" || state == "disabled" {
                pairs.insert((source, target));
            } else if state == "paused" {
                paused.insert(source);
            }
        }
        Ok((pairs, paused))
    }

    /// 显式排序的热词导出。默认导出仍走旧 `export_hotwords`，此入口只在
    /// 请求 `--sort relevance`（可选 `--limit` / `--project-id`）时使用。
    pub fn export_hotwords_ranked(
        &self,
        project_id: Option<&str>,
        limit: Option<usize>,
    ) -> Result<crate::repository::HotwordExport, StorageError> {
        let cutoff = crate::db::cutoff_time(self.now, crate::db::RETENTION_DAYS);
        let mut aggregates: BTreeMap<String, (bool, String, u64, u64)> = BTreeMap::new();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT r.id, r.source, r.target, r.revision, r.updated_at, m.confirmed_revision
                 FROM rules r LEFT JOIN rule_meta m ON m.rule_id = r.id
                 WHERE r.scope = 'personal' AND r.state = 'active'
                 ORDER BY r.id ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)? as u64,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                ))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            let (rule_id, source, target, revision, updated_at, confirmed_revision) =
                row.map_err(map_sqlite_error)?;
            if confirmed_revision != Some(revision)
                || target.is_empty()
                || target.contains(['\n', '\r'])
            {
                continue;
            }
            let votes: i64 = self
                .conn
                .query_row(
                    "SELECT COALESCE(SUM(occurrences), 0) FROM observations
                     WHERE scope = 'personal' AND source = ?1 AND target = ?2
                       AND received_at >= ?3 AND feature_version = ?4",
                    params![
                        source,
                        target,
                        cutoff,
                        memory_core::features::FEATURE_VERSION
                    ],
                    |row| row.get(0),
                )
                .map_err(map_sqlite_error)?;
            let evidence: i64 = self
                .conn
                .query_row(
                    "SELECT COALESCE(SUM(occurrences), 0) FROM evidence WHERE rule_id = ?1",
                    [&rule_id],
                    |row| row.get(0),
                )
                .map_err(map_sqlite_error)?;
            let last_observation: Option<String> = self
                .conn
                .query_row(
                    "SELECT MAX(received_at) FROM observations
                     WHERE scope = 'personal' AND source = ?1 AND target = ?2
                       AND feature_version = ?3",
                    params![source, target, memory_core::features::FEATURE_VERSION],
                    |row| row.get(0),
                )
                .map_err(map_sqlite_error)?;
            let last_evidence: Option<String> = self
                .conn
                .query_row(
                    "SELECT MAX(created_at) FROM evidence WHERE rule_id = ?1",
                    [&rule_id],
                    |row| row.get(0),
                )
                .map_err(map_sqlite_error)?;
            let last_recent = [Some(updated_at), last_observation, last_evidence]
                .into_iter()
                .flatten()
                .max()
                .unwrap_or_default();
            let entry = aggregates
                .entry(target)
                .or_insert((false, String::new(), 0, 0));
            entry.1 = entry.1.clone().max(last_recent);
            entry.2 = entry.2.max(votes.max(0) as u64);
            entry.3 = entry.3.max(evidence.max(0) as u64);
        }
        if let Some(project_id) = project_id {
            validate_project_id(project_id)?;
            let Some(info) = load_project_info(&self.conn, project_id)? else {
                return Err(StorageError::NotFound);
            };
            let Some(snapshot) = load_project_snapshot(&self.conn, project_id)? else {
                return Err(StorageError::NotFound);
            };
            let enabled: BTreeSet<(String, u64)> = info
                .packs
                .iter()
                .filter(|pack| pack.current && pack.enabled)
                .map(|pack| (pack.pack_id.clone(), pack.version))
                .collect();
            let mut term_keys: BTreeSet<(String, String, String, u64)> = BTreeSet::new();
            for term in &snapshot.terms {
                let allowed = term.origin == "manual"
                    || enabled.contains(&(term.pack_id.clone(), term.pack_version));
                if allowed {
                    term_keys.insert((
                        term.source.clone(),
                        term.target.clone(),
                        term.pack_id.clone(),
                        term.pack_version,
                    ));
                }
            }
            let rejections: BTreeSet<(String, String)> =
                snapshot.rejections.iter().cloned().collect();
            let mut grant_rows = self
                .conn
                .prepare(
                    "SELECT target, source, pack_id, pack_version, granted_at
                     FROM project_export_grants
                     WHERE project_id = ?1
                     ORDER BY target ASC, source ASC, pack_id ASC, pack_version ASC",
                )
                .map_err(map_sqlite_error)?;
            let grants = grant_rows
                .query_map([project_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)? as u64,
                        row.get::<_, String>(4)?,
                    ))
                })
                .map_err(map_sqlite_error)?;
            let mut grant_list = Vec::new();
            for row in grants {
                grant_list.push(row.map_err(map_sqlite_error)?);
            }
            for (target, source, pack_id, version, granted_at) in grant_list {
                let key = (source.clone(), target.clone(), pack_id.clone(), version);
                if !term_keys.contains(&key) {
                    continue;
                }
                if rejections.contains(&(source.clone(), target.clone())) {
                    continue;
                }
                let entry =
                    aggregates
                        .entry(target.clone())
                        .or_insert((false, String::new(), 0, 0));
                entry.0 = true;
                entry.1 = entry.1.clone().max(granted_at);
                entry.2 = entry.2.saturating_add(1);
                entry.3 = entry.3.saturating_add(1);
            }
        }
        let mut entries: Vec<(String, bool, String, u64, u64)> = aggregates
            .into_iter()
            .map(|(target, (relevant, recent, freq, corrections))| {
                (target, relevant, recent, freq, corrections)
            })
            .collect();
        entries.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| b.3.cmp(&a.3))
                .then_with(|| b.4.cmp(&a.4))
                .then_with(|| a.0.cmp(&b.0))
        });
        if let Some(limit) = limit {
            entries.truncate(limit);
        }
        Ok(crate::repository::HotwordExport {
            targets: entries.into_iter().map(|(target, ..)| target).collect(),
        })
    }

    /// 供单元测试与故障夹具直接验证的常量占位，避免未使用导入告警。
    #[allow(dead_code)]
    pub(crate) fn _states_referenced() -> (&'static str, &'static str, &'static str, &'static str) {
        (STATE_ACTIVE, STATE_PENDING, STATE_REJECTED, ORIGIN_MANUAL)
    }
}
