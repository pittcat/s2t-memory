use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use memory_core::{analyze, ActiveRule, AppliedRef, DecisionKind, PROTOCOL_VERSION};

use crate::db::{
    accept_cutoff, cutoff_time, format_time, map_sqlite_error, new_rule_id, parse_time,
};
use crate::error::StorageError;

pub const SCOPE_PERSONAL: &str = "personal";
pub const STATE_PENDING: &str = "pending";
pub const STATE_ACTIVE: &str = "active";
pub const STATE_PAUSED: &str = "paused";
pub const STATE_REJECTED: &str = "rejected";
pub const STATE_DISABLED: &str = "disabled";
pub const ORIGIN_LEARNED: &str = "learned";
pub const ORIGIN_MANUAL: &str = "manual";
pub const ORIGIN_IMPORTED: &str = "imported";

pub const EXPORT_KIND: &str = "s2t-memory-export";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleRecord {
    pub id: String,
    pub scope: String,
    pub source: String,
    pub target: String,
    pub state: String,
    pub origin: String,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnSegment {
    pub stage: String,
    pub before: String,
    pub after: String,
    #[serde(default)]
    pub applied: Vec<AppliedRef>,
}

#[derive(Debug, Clone)]
pub struct LearnRequest {
    pub event_id: String,
    pub created_at: String,
    pub utterance_id: String,
    pub db_generation: String,
    pub segments: Vec<LearnSegment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LearnOutcome {
    pub duplicate: bool,
    pub stale_generation: bool,
    pub stale_event: bool,
    pub candidates: u32,
    pub paused: u32,
    pub skipped: BTreeMap<String, u32>,
}

impl LearnOutcome {
    fn empty() -> Self {
        Self {
            duplicate: false,
            stale_generation: false,
            stale_event: false,
            candidates: 0,
            paused: 0,
            skipped: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CleanupReport {
    pub removed_pending: usize,
    pub removed_evidence: usize,
    pub removed_commits: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportRule {
    pub scope: String,
    pub source: String,
    pub target: String,
    pub state: String,
    pub origin: String,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportDocument {
    pub v: u32,
    pub kind: String,
    pub exported_at: String,
    pub rules: Vec<ExportRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportIssue {
    pub source: String,
    pub target: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    pub applied: bool,
    pub total: usize,
    pub valid: usize,
    pub to_import: usize,
    pub imported: usize,
    pub duplicates: Vec<ImportIssue>,
    pub conflicts: Vec<ImportIssue>,
}

const RULE_COLUMNS: &str =
    "id, scope, source, target, state, origin, revision, created_at, updated_at";

fn begin_immediate(conn: &Connection) -> Result<Transaction<'_>, StorageError> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(map_sqlite_error)
}

fn map_rule_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RuleRecord> {
    Ok(RuleRecord {
        id: row.get(0)?,
        scope: row.get(1)?,
        source: row.get(2)?,
        target: row.get(3)?,
        state: row.get(4)?,
        origin: row.get(5)?,
        revision: row.get::<_, i64>(6)? as u64,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn validate_rule_text(source: &str, target: &str) -> Result<(), StorageError> {
    if source.trim().is_empty() || target.trim().is_empty() {
        return Err(StorageError::InvalidRule("empty_text"));
    }
    if source == target {
        return Err(StorageError::InvalidRule("identity"));
    }
    Ok(())
}

fn validate_state(state: &str) -> Result<(), StorageError> {
    match state {
        STATE_PENDING | STATE_ACTIVE | STATE_PAUSED | STATE_REJECTED | STATE_DISABLED => Ok(()),
        _ => Err(StorageError::InvalidRule("invalid_state")),
    }
}

fn validate_origin(origin: &str) -> Result<(), StorageError> {
    match origin {
        ORIGIN_LEARNED | ORIGIN_MANUAL | ORIGIN_IMPORTED => Ok(()),
        _ => Err(StorageError::InvalidRule("invalid_origin")),
    }
}

fn find_rule_by_id(conn: &Connection, id: &str) -> Result<Option<RuleRecord>, StorageError> {
    let sql = format!("SELECT {RULE_COLUMNS} FROM rules WHERE id = ?1");
    conn.query_row(&sql, [id], map_rule_row)
        .optional()
        .map_err(map_sqlite_error)
}

fn find_rule_by_key(
    conn: &Connection,
    scope: &str,
    source: &str,
    target: &str,
) -> Result<Option<RuleRecord>, StorageError> {
    let sql = format!(
        "SELECT {RULE_COLUMNS} FROM rules WHERE scope = ?1 AND source = ?2 AND target = ?3"
    );
    conn.query_row(&sql, params![scope, source, target], map_rule_row)
        .optional()
        .map_err(map_sqlite_error)
}

fn find_active_conflict(
    conn: &Connection,
    scope: &str,
    source: &str,
    exclude_id: Option<&str>,
) -> Result<Option<RuleRecord>, StorageError> {
    let sql = if exclude_id.is_some() {
        format!(
            "SELECT {RULE_COLUMNS} FROM rules
             WHERE scope = ?1 AND source = ?2 AND state = 'active' AND id <> ?3
             LIMIT 1"
        )
    } else {
        format!(
            "SELECT {RULE_COLUMNS} FROM rules
             WHERE scope = ?1 AND source = ?2 AND state = 'active'
             LIMIT 1"
        )
    };
    let result = match exclude_id {
        Some(exclude) => conn
            .query_row(&sql, params![scope, source, exclude], map_rule_row)
            .optional(),
        None => conn
            .query_row(&sql, params![scope, source], map_rule_row)
            .optional(),
    };
    result.map_err(map_sqlite_error)
}

fn resolve_active_conflict(
    conn: &Connection,
    scope: &str,
    source: &str,
    exclude_id: Option<&str>,
    confirm_conflict: bool,
    now_str: &str,
) -> Result<(), StorageError> {
    let Some(existing) = find_active_conflict(conn, scope, source, exclude_id)? else {
        return Ok(());
    };
    if !confirm_conflict {
        return Err(StorageError::Conflict {
            existing_id: existing.id,
            existing_target: existing.target,
        });
    }
    conn.execute(
        "UPDATE rules SET state = 'disabled', revision = revision + 1, updated_at = ?2 WHERE id = ?1",
        params![existing.id, now_str],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

pub struct ReadOnlyStore {
    conn: Connection,
    generation: String,
}

impl ReadOnlyStore {
    pub(crate) fn new(conn: Connection, generation: String) -> Self {
        Self { conn, generation }
    }

    pub fn db_generation(&self) -> &str {
        &self.generation
    }

    pub fn active_rules(&self) -> Result<Vec<ActiveRule>, StorageError> {
        load_active_rules(&self.conn)
    }

    /// Read the generation and active rules inside one read transaction so a
    /// concurrent clear/approval cannot produce a mismatched pair.
    pub fn active_snapshot(&self) -> Result<(String, Vec<ActiveRule>), StorageError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(map_sqlite_error)?;
        let generation: String = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'db_generation'",
                [],
                |row| row.get(0),
            )
            .map_err(map_sqlite_error)?;
        let rules = load_active_rules(&tx)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok((generation, rules))
    }
}

fn load_active_rules(conn: &Connection) -> Result<Vec<ActiveRule>, StorageError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, revision, source, target FROM rules
             WHERE state = 'active' ORDER BY id ASC",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ActiveRule {
                rule_id: row.get(0)?,
                revision: row.get::<_, i64>(1)? as u64,
                source: row.get(2)?,
                target: row.get(3)?,
            })
        })
        .map_err(map_sqlite_error)?;
    let mut rules = Vec::new();
    for row in rows {
        rules.push(row.map_err(map_sqlite_error)?);
    }
    Ok(rules)
}

pub struct Store {
    conn: Connection,
    data_dir: PathBuf,
    db_path: PathBuf,
    now: OffsetDateTime,
    now_str: String,
    generation: String,
}

impl Store {
    pub(crate) fn new(
        conn: Connection,
        data_dir: PathBuf,
        db_path: PathBuf,
        now: OffsetDateTime,
        generation: String,
    ) -> Self {
        let now_str = format_time(now);
        Self {
            conn,
            data_dir,
            db_path,
            now,
            now_str,
            generation,
        }
    }

    pub fn db_generation(&self) -> &str {
        &self.generation
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn active_rules(&self) -> Result<Vec<ActiveRule>, StorageError> {
        load_active_rules(&self.conn)
    }

    pub fn list_rules(&self, state_filter: Option<&str>) -> Result<Vec<RuleRecord>, StorageError> {
        let rules = match state_filter {
            Some(state) => {
                validate_state(state)?;
                let sql = format!(
                    "SELECT {RULE_COLUMNS} FROM rules WHERE state = ?1 ORDER BY created_at ASC, id ASC"
                );
                let mut stmt = self.conn.prepare(&sql).map_err(map_sqlite_error)?;
                let rows = stmt
                    .query_map([state], map_rule_row)
                    .map_err(map_sqlite_error)?;
                let mut out = Vec::new();
                for row in rows {
                    out.push(row.map_err(map_sqlite_error)?);
                }
                out
            }
            None => {
                let sql =
                    format!("SELECT {RULE_COLUMNS} FROM rules ORDER BY created_at ASC, id ASC");
                let mut stmt = self.conn.prepare(&sql).map_err(map_sqlite_error)?;
                let rows = stmt.query_map([], map_rule_row).map_err(map_sqlite_error)?;
                let mut out = Vec::new();
                for row in rows {
                    out.push(row.map_err(map_sqlite_error)?);
                }
                out
            }
        };
        Ok(rules)
    }

    pub fn review_rules(&self) -> Result<Vec<RuleRecord>, StorageError> {
        let sql = format!(
            "SELECT {RULE_COLUMNS} FROM rules
             WHERE state IN ('pending', 'paused')
             ORDER BY created_at ASC, id ASC"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(map_sqlite_error)?;
        let rows = stmt.query_map([], map_rule_row).map_err(map_sqlite_error)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(map_sqlite_error)?);
        }
        Ok(out)
    }

    pub fn add_rule(
        &self,
        source: &str,
        target: &str,
        state: &str,
        confirm_conflict: bool,
    ) -> Result<RuleRecord, StorageError> {
        validate_rule_text(source, target)?;
        if state != STATE_PENDING && state != STATE_ACTIVE {
            return Err(StorageError::InvalidRule("invalid_state"));
        }
        let tx = begin_immediate(&self.conn)?;
        if find_rule_by_key(&tx, SCOPE_PERSONAL, source, target)?.is_some() {
            return Err(StorageError::Duplicate);
        }
        if state == STATE_ACTIVE {
            resolve_active_conflict(
                &tx,
                SCOPE_PERSONAL,
                source,
                None,
                confirm_conflict,
                &self.now_str,
            )?;
        }
        let id = new_rule_id();
        tx.execute(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'manual', 1, ?6, ?6)",
            params![id, SCOPE_PERSONAL, source, target, state, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        let rule = find_rule_by_id(&tx, &id)?.ok_or(StorageError::NotFound)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(rule)
    }

    pub fn edit_rule(
        &self,
        id: &str,
        new_source: Option<&str>,
        new_target: Option<&str>,
        confirm_conflict: bool,
    ) -> Result<RuleRecord, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let current = find_rule_by_id(&tx, id)?.ok_or(StorageError::NotFound)?;
        let source = new_source.unwrap_or(&current.source);
        let target = new_target.unwrap_or(&current.target);
        validate_rule_text(source, target)?;

        if let Some(other) = find_rule_by_key(&tx, &current.scope, source, target)? {
            if other.id != current.id {
                return Err(StorageError::Duplicate);
            }
        }
        if current.state == STATE_ACTIVE {
            resolve_active_conflict(
                &tx,
                &current.scope,
                source,
                Some(&current.id),
                confirm_conflict,
                &self.now_str,
            )?;
        }
        tx.execute(
            "UPDATE rules
             SET source = ?2, target = ?3, revision = revision + 1, updated_at = ?4
             WHERE id = ?1",
            params![current.id, source, target, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        let updated = find_rule_by_id(&tx, &current.id)?.ok_or(StorageError::NotFound)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(updated)
    }

    pub fn approve_rule(
        &self,
        id: &str,
        confirm_conflict: bool,
    ) -> Result<RuleRecord, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let current = find_rule_by_id(&tx, id)?.ok_or(StorageError::NotFound)?;
        if current.state == STATE_ACTIVE {
            tx.commit().map_err(map_sqlite_error)?;
            return Ok(current);
        }
        resolve_active_conflict(
            &tx,
            &current.scope,
            &current.source,
            Some(&current.id),
            confirm_conflict,
            &self.now_str,
        )?;
        tx.execute(
            "UPDATE rules
             SET state = 'active', revision = revision + 1, updated_at = ?2
             WHERE id = ?1",
            params![current.id, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        let updated = find_rule_by_id(&tx, &current.id)?.ok_or(StorageError::NotFound)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(updated)
    }

    pub fn reject_rule(&self, id: &str) -> Result<RuleRecord, StorageError> {
        self.set_state(id, STATE_REJECTED)
    }

    pub fn disable_rule(&self, id: &str) -> Result<RuleRecord, StorageError> {
        self.set_state(id, STATE_DISABLED)
    }

    fn set_state(&self, id: &str, state: &str) -> Result<RuleRecord, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let current = find_rule_by_id(&tx, id)?.ok_or(StorageError::NotFound)?;
        if current.state == state {
            tx.commit().map_err(map_sqlite_error)?;
            return Ok(current);
        }
        tx.execute(
            "UPDATE rules SET state = ?2, revision = revision + 1, updated_at = ?3 WHERE id = ?1",
            params![current.id, state, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        let updated = find_rule_by_id(&tx, &current.id)?.ok_or(StorageError::NotFound)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(updated)
    }

    pub fn delete_rule(&self, id: &str, confirm: bool) -> Result<RuleRecord, StorageError> {
        if !confirm {
            return Err(StorageError::ConfirmationRequired);
        }
        let tx = begin_immediate(&self.conn)?;
        let current = find_rule_by_id(&tx, id)?.ok_or(StorageError::NotFound)?;
        tx.execute("DELETE FROM rules WHERE id = ?1", [&current.id])
            .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(current)
    }

    pub fn clear(&self, confirm: bool) -> Result<String, StorageError> {
        if !confirm {
            return Err(StorageError::ConfirmationRequired);
        }
        let tx = begin_immediate(&self.conn)?;
        tx.execute("DELETE FROM evidence", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM commits", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM rules", [])
            .map_err(map_sqlite_error)?;
        let mut new_generation = crate::db::generate_generation();
        while new_generation == self.generation {
            new_generation = crate::db::generate_generation();
        }
        tx.execute(
            "INSERT INTO meta(key, value) VALUES ('db_generation', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [&new_generation],
        )
        .map_err(map_sqlite_error)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(new_generation)
    }

    pub fn cleanup(&self) -> Result<CleanupReport, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let report = cleanup_in_tx(&tx, self.now)?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(report)
    }

    pub fn learn(&self, request: &LearnRequest) -> Result<LearnOutcome, StorageError> {
        if request.event_id.trim().is_empty() || request.utterance_id.trim().is_empty() {
            return Err(StorageError::InvalidRequest("empty_event_id"));
        }
        if request.segments.is_empty() {
            return Err(StorageError::InvalidRequest("no_stages"));
        }
        if request.segments.len() > memory_core::model::MAX_STAGES {
            return Err(StorageError::InvalidRequest("too_many_stages"));
        }
        let created_at = parse_time(&request.created_at)?;

        let tx = begin_immediate(&self.conn)?;

        // 1. Generation check inside the write transaction.
        let current_generation: Option<String> = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'db_generation'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if current_generation.as_deref() != Some(request.db_generation.as_str()) {
            let mut outcome = LearnOutcome::empty();
            outcome.stale_generation = true;
            outcome.skipped.insert("stale_generation".to_string(), 1);
            return Ok(outcome);
        }

        // 2. Event acceptance window.
        let earliest = accept_cutoff(self.now);
        let latest = self.now + time::Duration::minutes(5);
        if created_at < earliest || created_at > latest {
            let mut outcome = LearnOutcome::empty();
            outcome.stale_event = true;
            outcome.skipped.insert("stale_event".to_string(), 1);
            return Ok(outcome);
        }

        // 3. Event/utterance idempotency.
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM commits WHERE event_id = ?1 OR utterance_id = ?2 LIMIT 1",
                params![request.event_id, request.utterance_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if exists.is_some() {
            let mut outcome = LearnOutcome::empty();
            outcome.duplicate = true;
            return Ok(outcome);
        }

        // 4. Analyze all stages in memory.
        let mut skipped: BTreeMap<String, u32> = BTreeMap::new();
        let mut asr_candidates: Vec<(usize, String, String)> = Vec::new();
        let mut reverts: Vec<(String, u64)> = Vec::new();
        for (idx, segment) in request.segments.iter().enumerate() {
            if segment.stage.is_empty() || segment.stage.len() > 64 {
                return Err(StorageError::InvalidRequest("invalid_stage"));
            }
            let analysis = analyze(&segment.before, &segment.after, &segment.applied)?;
            let is_asr = segment.stage == "asr";
            for decision in analysis.decisions {
                match decision.kind {
                    DecisionKind::Candidate => {
                        if is_asr {
                            let from = decision.from.unwrap_or_default();
                            let to = decision.to.unwrap_or_default();
                            if from.is_empty() || to.is_empty() || from == to {
                                continue;
                            }
                            asr_candidates.push((idx, from, to));
                        } else {
                            bump(&mut skipped, "polish_stage_diagnostic");
                        }
                    }
                    DecisionKind::Reverted => {
                        if is_asr {
                            match (decision.rule_id, decision.revision) {
                                (Some(rule_id), Some(revision)) => {
                                    reverts.push((rule_id, revision));
                                }
                                _ => bump(&mut skipped, "invalid_revert_ref"),
                            }
                        } else {
                            bump(&mut skipped, "polish_revert_diagnostic");
                        }
                    }
                    DecisionKind::Skip | DecisionKind::Uncertain | DecisionKind::Ambiguous => {
                        bump(&mut skipped, &decision.reason);
                    }
                }
            }
        }

        // 5. Collect candidates, conservatively dropping those overturned by a
        // later stage or missing from the final text.
        let final_text = request
            .segments
            .last()
            .map(|segment| segment.after.as_str())
            .unwrap_or("");
        let mut candidates: BTreeMap<(String, String), u32> = BTreeMap::new();
        for (idx, from, to) in asr_candidates {
            let mut overturned = !final_text.contains(&to);
            if !overturned {
                for later in request.segments.iter().skip(idx + 1) {
                    if later.before.contains(&to) && !later.after.contains(&to) {
                        overturned = true;
                        break;
                    }
                }
            }
            if overturned {
                bump(&mut skipped, "overturned");
                continue;
            }
            *candidates.entry((from, to)).or_insert(0) += 1;
        }

        // 6. Persist commit marker and evidence in this single transaction.
        tx.execute(
            "INSERT INTO commits(event_id, utterance_id, committed_at) VALUES (?1, ?2, ?3)",
            params![request.event_id, request.utterance_id, self.now_str],
        )
        .map_err(map_sqlite_error)?;

        let mut candidate_count: u32 = 0;
        for ((from, to), occurrences) in candidates {
            if validate_rule_text(&from, &to).is_err() {
                bump(&mut skipped, "invalid_rule");
                continue;
            }
            if let Some(rule) = find_rule_by_key(&tx, SCOPE_PERSONAL, &from, &to)? {
                match rule.state.as_str() {
                    STATE_REJECTED => {
                        bump(&mut skipped, "rejected_suppressed");
                        continue;
                    }
                    STATE_DISABLED => {
                        bump(&mut skipped, "disabled_suppressed");
                        continue;
                    }
                    _ => {
                        insert_evidence(
                            &tx,
                            &rule.id,
                            &request.utterance_id,
                            "correction",
                            occurrences,
                            "asr",
                            &self.now_str,
                        )?;
                        tx.execute(
                            "UPDATE rules SET updated_at = ?2 WHERE id = ?1",
                            params![rule.id, self.now_str],
                        )
                        .map_err(map_sqlite_error)?;
                        candidate_count += 1;
                    }
                }
            } else {
                let id = new_rule_id();
                tx.execute(
                    "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'pending', 'learned', 1, ?5, ?5)",
                    params![id, SCOPE_PERSONAL, from, to, self.now_str],
                )
                .map_err(map_sqlite_error)?;
                insert_evidence(
                    &tx,
                    &id,
                    &request.utterance_id,
                    "correction",
                    occurrences,
                    "asr",
                    &self.now_str,
                )?;
                candidate_count += 1;
            }
        }

        let mut paused_count: u32 = 0;
        for (rule_id, revision) in reverts {
            let Some(rule) = find_rule_by_id(&tx, &rule_id)? else {
                bump(&mut skipped, "stale_rule");
                continue;
            };
            if rule.state != STATE_ACTIVE {
                bump(&mut skipped, "not_active");
                continue;
            }
            if rule.revision != revision {
                bump(&mut skipped, "stale_revision");
                continue;
            }
            tx.execute(
                "UPDATE rules
                 SET state = 'paused', revision = revision + 1, updated_at = ?2
                 WHERE id = ?1",
                params![rule.id, self.now_str],
            )
            .map_err(map_sqlite_error)?;
            insert_evidence(
                &tx,
                &rule.id,
                &request.utterance_id,
                "reverted",
                1,
                "asr",
                &self.now_str,
            )?;
            paused_count += 1;
        }

        cleanup_in_tx(&tx, self.now)?;
        tx.commit().map_err(map_sqlite_error)?;

        Ok(LearnOutcome {
            duplicate: false,
            stale_generation: false,
            stale_event: false,
            candidates: candidate_count,
            paused: paused_count,
            skipped,
        })
    }

    pub fn export_document(&self) -> Result<ExportDocument, StorageError> {
        let rules = self.list_rules(None)?;
        let rules = rules
            .into_iter()
            .map(|rule| ExportRule {
                scope: rule.scope,
                source: rule.source,
                target: rule.target,
                state: rule.state,
                origin: rule.origin,
                revision: rule.revision,
                created_at: rule.created_at,
                updated_at: rule.updated_at,
            })
            .collect();
        Ok(ExportDocument {
            v: PROTOCOL_VERSION,
            kind: EXPORT_KIND.to_string(),
            exported_at: self.now_str.clone(),
            rules,
        })
    }

    pub fn import_document(
        &self,
        document: &ExportDocument,
        apply: bool,
    ) -> Result<ImportReport, StorageError> {
        validate_export(document)?;

        let tx = if apply {
            Some(begin_immediate(&self.conn)?)
        } else {
            None
        };
        let conn: &Connection = match &tx {
            Some(tx) => tx,
            None => &self.conn,
        };

        let mut duplicates = Vec::new();
        let mut conflicts = Vec::new();
        let mut seen: std::collections::BTreeSet<(String, String, String)> =
            std::collections::BTreeSet::new();
        let mut unique_new: Vec<&ExportRule> = Vec::new();

        for rule in &document.rules {
            let key = (rule.scope.clone(), rule.source.clone(), rule.target.clone());
            if !seen.insert(key) {
                duplicates.push(ImportIssue {
                    source: rule.source.clone(),
                    target: rule.target.clone(),
                    reason: "duplicate_in_file".to_string(),
                    existing_id: None,
                    existing_target: None,
                    existing_state: None,
                });
                continue;
            }
            if let Some(existing) = find_rule_by_key(conn, &rule.scope, &rule.source, &rule.target)?
            {
                duplicates.push(ImportIssue {
                    source: rule.source.clone(),
                    target: rule.target.clone(),
                    reason: "already_exists".to_string(),
                    existing_id: Some(existing.id),
                    existing_target: Some(existing.target),
                    existing_state: Some(existing.state),
                });
                continue;
            }
            let conflicts_for_rule = find_source_conflicts(conn, &rule.scope, &rule.source)?;
            for existing in conflicts_for_rule {
                conflicts.push(ImportIssue {
                    source: rule.source.clone(),
                    target: rule.target.clone(),
                    reason: format!("{}_conflict", existing.state),
                    existing_id: Some(existing.id),
                    existing_target: Some(existing.target),
                    existing_state: Some(existing.state),
                });
            }
            unique_new.push(rule);
        }

        let to_import = unique_new.len();
        let mut imported = 0usize;
        if let Some(tx) = tx {
            for rule in unique_new {
                let id = new_rule_id();
                tx.execute(
                    "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7, ?7)",
                    params![
                        id,
                        SCOPE_PERSONAL,
                        rule.source,
                        rule.target,
                        ORIGIN_IMPORTED,
                        rule.revision.max(1) as i64,
                        self.now_str,
                    ],
                )
                .map_err(map_sqlite_error)?;
                imported += 1;
            }
            tx.commit().map_err(map_sqlite_error)?;
        }

        Ok(ImportReport {
            applied: apply,
            total: document.rules.len(),
            valid: document.rules.len(),
            to_import,
            imported,
            duplicates,
            conflicts,
        })
    }
}

fn find_source_conflicts(
    conn: &Connection,
    scope: &str,
    source: &str,
) -> Result<Vec<RuleRecord>, StorageError> {
    let sql = format!(
        "SELECT {RULE_COLUMNS} FROM rules WHERE scope = ?1 AND source = ?2 ORDER BY id ASC"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map(params![scope, source], map_rule_row)
        .map_err(map_sqlite_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(map_sqlite_error)?);
    }
    Ok(out)
}

fn validate_export(document: &ExportDocument) -> Result<(), StorageError> {
    if document.v != PROTOCOL_VERSION {
        return Err(StorageError::InvalidExport("unsupported_version"));
    }
    if document.kind != EXPORT_KIND {
        return Err(StorageError::InvalidExport("invalid_kind"));
    }
    parse_time(&document.exported_at).map_err(|_| StorageError::InvalidExport("invalid_time"))?;
    for rule in &document.rules {
        if rule.scope != SCOPE_PERSONAL {
            return Err(StorageError::InvalidExport("invalid_scope"));
        }
        if rule.source.trim().is_empty() || rule.target.trim().is_empty() {
            return Err(StorageError::InvalidExport("empty_text"));
        }
        if rule.source == rule.target {
            return Err(StorageError::InvalidExport("identity"));
        }
        if validate_state(&rule.state).is_err() {
            return Err(StorageError::InvalidExport("invalid_state"));
        }
        if validate_origin(&rule.origin).is_err() {
            return Err(StorageError::InvalidExport("invalid_origin"));
        }
        if rule.revision == 0 {
            return Err(StorageError::InvalidExport("invalid_revision"));
        }
        parse_time(&rule.created_at).map_err(|_| StorageError::InvalidExport("invalid_time"))?;
        parse_time(&rule.updated_at).map_err(|_| StorageError::InvalidExport("invalid_time"))?;
    }
    Ok(())
}

fn insert_evidence(
    conn: &Connection,
    rule_id: &str,
    utterance_id: &str,
    kind: &str,
    occurrences: u32,
    stage: &str,
    created_at: &str,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO evidence(rule_id, utterance_id, kind, occurrences, stage, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            rule_id,
            utterance_id,
            kind,
            occurrences as i64,
            stage,
            created_at
        ],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

fn bump(map: &mut BTreeMap<String, u32>, reason: &str) {
    *map.entry(reason.to_string()).or_insert(0) += 1;
}

fn cleanup_in_tx(conn: &Connection, now: OffsetDateTime) -> Result<CleanupReport, StorageError> {
    let cutoff = cutoff_time(now, crate::db::RETENTION_DAYS);
    let removed_pending = conn
        .execute(
            "DELETE FROM rules WHERE state IN ('pending', 'paused') AND updated_at < ?1",
            [&cutoff],
        )
        .map_err(map_sqlite_error)?;
    let removed_evidence = conn
        .execute(
            "DELETE FROM evidence
             WHERE created_at < ?1
               AND rule_id IN (SELECT id FROM rules WHERE state <> 'active')",
            [&cutoff],
        )
        .map_err(map_sqlite_error)?;
    let removed_commits = conn
        .execute(
            "DELETE FROM commits
             WHERE committed_at < ?1
               AND utterance_id NOT IN (SELECT utterance_id FROM evidence)",
            [&cutoff],
        )
        .map_err(map_sqlite_error)?;
    Ok(CleanupReport {
        removed_pending,
        removed_evidence,
        removed_commits,
    })
}

/// Run cleanup against a freshly opened connection (used when opening stores).
pub(crate) fn run_cleanup_on_connection(
    conn: &Connection,
    now: OffsetDateTime,
) -> Result<CleanupReport, StorageError> {
    let tx: Transaction<'_> = begin_immediate(conn)?;
    let report = cleanup_in_tx(&tx, now)?;
    tx.commit().map_err(map_sqlite_error)?;
    Ok(report)
}
