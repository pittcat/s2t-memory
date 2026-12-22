use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use memory_core::features::{extract_candidates, Category};
use memory_core::policy::{all_strategies, target_eligible, Outcome, CURRENT_POLICY_VERSION};
use memory_core::{
    analyze, analyze_detailed, correct, find_protected_spans, is_short_ascii_word,
    protected_reason_for_ranges, recommend_match_mode, rule_matches_completely,
    suggest_rules_from_analysis, validate_match_mode_source, ActiveRule, AppliedRef, ByteRange,
    DecisionKind, MatchMode, RuleSuggestion, PROTOCOL_VERSION,
};

use crate::db::{
    accept_cutoff, cutoff_time, format_date, format_time, map_sqlite_error, new_rule_id, parse_time,
};
use crate::error::StorageError;
use crate::experiment::{
    bump_daily_outcome, bump_skip_daily, bump_strategy_coverage, bump_telemetry, feedback_for_rule,
    insert_competition, insert_observation, load_policy_state, load_prior_aggregates,
    load_qualifications, load_rules_snapshot, load_window_competitions,
    load_window_targets_by_source, pair_has_extra_hits, pair_stats, strategy_candidates,
    window_info, PolicyState, MODE_AUTO, MODE_LEGACY,
};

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
    #[serde(default)]
    pub match_mode: MatchMode,
}

/// One rule in a consistent memory snapshot, including the metadata needed to
/// tell explicitly confirmed/manual evidence apart from unconfirmed, imported,
/// or automatically promoted rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRule {
    pub id: String,
    pub scope: String,
    pub source: String,
    pub target: String,
    pub state: String,
    pub origin: String,
    pub revision: u64,
    pub confirmed_revision: Option<u64>,
    pub experiment_policy_version: Option<String>,
    pub auto_policy_version: Option<String>,
    pub auto_revision: Option<u64>,
    #[serde(default)]
    pub match_mode: MatchMode,
}

impl SnapshotRule {
    pub fn is_confirmed_at_current_revision(&self) -> bool {
        self.confirmed_revision == Some(self.revision)
    }

    pub fn is_auto_at_current_revision(&self) -> bool {
        self.auto_policy_version.is_some() && self.auto_revision == Some(self.revision)
    }

    /// Positive personal evidence: active, explicitly confirmed at this
    /// revision, and not an automatic promotion. Rejected/disabled/paused rules
    /// remain in the snapshot for pair- or source-level suppression.
    pub fn is_positive_evidence(&self) -> bool {
        self.scope == SCOPE_PERSONAL
            && self.state == STATE_ACTIVE
            && self.is_confirmed_at_current_revision()
            && !self.is_auto_at_current_revision()
    }
}

/// Single-read-transaction snapshot of the database generation and every rule
/// with its review/auto metadata. Callers must not mix rules from separate
/// transactions with another generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySnapshot {
    pub generation: String,
    pub rules: Vec<SnapshotRule>,
}

/// A rule identity + revision captured when a v2 suggestion was produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleRevisionRef {
    pub id: String,
    pub revision: u64,
}

/// v2 confirmation action. Both actions re-read generation, suppression and
/// conflicts inside the same immediate transaction that writes the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmAction {
    Add {
        source: String,
        target: String,
        state: String,
        match_mode: Option<MatchMode>,
        preview_token: Option<String>,
    },
    Approve {
        rule_id: String,
        expected_revision: u64,
        expected_source: String,
        expected_target: String,
        match_mode: Option<MatchMode>,
        preview_token: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmRequest {
    pub db_generation: String,
    pub action: ConfirmAction,
    pub confirm_conflict: bool,
    pub related_rules: Vec<RuleRevisionRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApproveBatchItem {
    pub id: String,
    pub expected_revision: u64,
    pub match_mode: Option<MatchMode>,
    pub preview_token: Option<String>,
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
    pub conflicts: u32,
    pub feedback: FeedbackEventCounts,
    pub skipped: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guard_hints: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rule_suggestions: Vec<LearnRuleSuggestion>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub split_suggestions: Vec<LearnSplitSuggestion>,
}

/// Rule suggestion recovered from a manual ASR edit, with its segment index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LearnRuleSuggestion {
    pub source: String,
    pub target: String,
    pub recommended_match_mode: MatchMode,
    pub matched_match_mode: MatchMode,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    pub before_bytes: ByteRange,
    pub after_bytes: ByteRange,
    pub segment: usize,
}

impl From<(usize, RuleSuggestion)> for LearnRuleSuggestion {
    fn from((segment, value): (usize, RuleSuggestion)) -> Self {
        Self {
            source: value.source,
            target: value.target,
            recommended_match_mode: value.recommended_match_mode,
            matched_match_mode: value.matched_match_mode,
            reason: value.reason,
            risk: value.risk,
            before_bytes: value.before_bytes,
            after_bytes: value.after_bytes,
            segment,
        }
    }
}

/// Read-only association of a manual split-first-letter ASR correction with an
/// already confirmed active personal rule (R2, KTD2). Never applies itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LearnSplitSuggestion {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<u64>,
    pub candidate_rule_ids: Vec<String>,
    pub source: String,
    pub proposed_source: String,
    pub rule_source: String,
    pub target: String,
    pub old_match_mode: MatchMode,
    pub proposed_match_mode: MatchMode,
    pub reason: String,
    pub applicable: bool,
    pub before_bytes: ByteRange,
    pub after_bytes: ByteRange,
    pub segment: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LearnOptions {
    pub learning_guard: bool,
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FeedbackEventCounts {
    pub kept: u32,
    pub reverted: u32,
    pub competing: u32,
    pub unknown: u32,
}

impl LearnOutcome {
    fn empty() -> Self {
        Self {
            duplicate: false,
            stale_generation: false,
            stale_event: false,
            candidates: 0,
            paused: 0,
            conflicts: 0,
            feedback: FeedbackEventCounts::default(),
            skipped: BTreeMap::new(),
            guard_hints: Vec::new(),
            rule_suggestions: Vec::new(),
            split_suggestions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CleanupReport {
    pub removed_pending: usize,
    pub removed_evidence: usize,
    pub removed_observations: usize,
    pub removed_competitions: usize,
    pub removed_feedback: usize,
    pub removed_commits: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestionAlias {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestionSnapshot {
    pub db_generation: String,
    pub active_rules: Vec<ActiveRule>,
    pub confirmed_aliases: Vec<SuggestionAlias>,
    pub personal_targets: Vec<String>,
    pub banned_pairs: Vec<(String, String)>,
    pub paused_sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HotwordExport {
    pub targets: Vec<String>,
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
    #[serde(default)]
    pub match_mode: MatchMode,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CsvImportPreview {
    pub applied: bool,
    pub total: usize,
    pub valid: usize,
    pub to_import: usize,
    pub imported: usize,
    pub duplicates: Vec<ImportIssue>,
    pub conflicts: Vec<ImportIssue>,
    pub invalid: Vec<ImportIssue>,
    pub preview_token: String,
}

pub(crate) const RULE_COLUMNS: &str =
    "id, scope, source, target, state, origin, revision, created_at, updated_at, match_mode";

pub(crate) fn begin_immediate(conn: &Connection) -> Result<Transaction<'_>, StorageError> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(map_sqlite_error)
}

fn parse_row_match_mode(value: &str) -> rusqlite::Result<MatchMode> {
    MatchMode::parse(value).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "unknown match_mode",
            )),
        )
    })
}

pub(crate) fn map_rule_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RuleRecord> {
    let mode: String = row.get(9)?;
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
        match_mode: parse_row_match_mode(&mode)?,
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

pub(crate) fn validate_rule_mode(
    source: &str,
    target: &str,
    mode: MatchMode,
) -> Result<(), StorageError> {
    validate_match_mode_source(source, target, mode).map_err(StorageError::InvalidRule)
}

pub(crate) fn preview_required_for(source: &str, mode: MatchMode) -> bool {
    mode != MatchMode::Exact && is_short_ascii_word(source)
}

pub(crate) fn read_generation(conn: &Connection) -> Result<String, StorageError> {
    conn.query_row(
        "SELECT value FROM meta WHERE key = 'db_generation'",
        [],
        |row| row.get(0),
    )
    .map_err(map_sqlite_error)
}

pub(crate) fn compute_mode_preview_token(
    conn: &Connection,
    generation: &str,
    source: &str,
    target: &str,
    mode: MatchMode,
    rule_id: Option<&str>,
) -> Result<String, StorageError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, source, target, state, revision, match_mode FROM rules
             WHERE source = ?1 OR id = ?2
             ORDER BY id ASC",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map(params![source, rule_id.unwrap_or("")], |row| {
            Ok(format!(
                "{}|{}|{}|{}|{}|{}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?
            ))
        })
        .map_err(map_sqlite_error)?;
    let mut related = Vec::new();
    for row in rows {
        related.push(row.map_err(map_sqlite_error)?);
    }
    let related = related.join("\n");
    let parts = [
        "mode-preview-v1",
        generation,
        source,
        target,
        mode.as_str(),
        rule_id.unwrap_or(""),
        related.as_str(),
    ];
    let refs: Vec<&str> = parts.to_vec();
    Ok(format!("ptok-{}", crate::dictionary::hash_hex(&refs)))
}

pub(crate) fn validate_mode_preview_token(
    conn: &Connection,
    generation: &str,
    source: &str,
    target: &str,
    mode: MatchMode,
    rule_id: Option<&str>,
    preview_token: Option<&str>,
) -> Result<(), StorageError> {
    if !preview_required_for(source, mode) {
        return Ok(());
    }
    let Some(token) = preview_token.filter(|value| !value.is_empty()) else {
        return Err(StorageError::PreviewRequired);
    };
    let expected = compute_mode_preview_token(conn, generation, source, target, mode, rule_id)?;
    if expected != token {
        return Err(StorageError::StaleSuggestion);
    }
    Ok(())
}

pub(crate) fn set_confirmed_revision(
    conn: &Connection,
    rule_id: &str,
    revision: u64,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO rule_meta(rule_id, confirmed_revision) VALUES (?1, ?2)
         ON CONFLICT(rule_id) DO UPDATE SET confirmed_revision = excluded.confirmed_revision",
        params![rule_id, revision as i64],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

fn set_experiment_policy_version(
    conn: &Connection,
    rule_id: &str,
    policy_version: &str,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO rule_meta(rule_id, experiment_policy_version) VALUES (?1, ?2)
         ON CONFLICT(rule_id) DO UPDATE SET experiment_policy_version = excluded.experiment_policy_version",
        params![rule_id, policy_version],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

fn set_auto_attribution(
    conn: &Connection,
    rule_id: &str,
    policy_version: &str,
    revision: u64,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO rule_meta(rule_id, auto_policy_version, auto_revision) VALUES (?1, ?2, ?3)
         ON CONFLICT(rule_id) DO UPDATE SET
           auto_policy_version = excluded.auto_policy_version,
           auto_revision = excluded.auto_revision",
        params![rule_id, policy_version, revision as i64],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

pub(crate) fn clear_experiment_and_auto(
    conn: &Connection,
    rule_id: &str,
) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE rule_meta
         SET experiment_policy_version = NULL, auto_policy_version = NULL, auto_revision = NULL
         WHERE rule_id = ?1",
        [rule_id],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

fn clear_observations_for_source(conn: &Connection, source: &str) -> Result<usize, StorageError> {
    conn.execute(
        "DELETE FROM observations WHERE scope = 'personal' AND source = ?1",
        [source],
    )
    .map_err(map_sqlite_error)
}

fn find_rule_meta_flags(
    conn: &Connection,
    rule_id: &str,
) -> Result<(Option<u64>, Option<u64>), StorageError> {
    let row = conn
        .query_row(
            "SELECT confirmed_revision, auto_revision FROM rule_meta WHERE rule_id = ?1",
            [rule_id],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?.map(|v| v as u64),
                    row.get::<_, Option<i64>>(1)?.map(|v| v as u64),
                ))
            },
        )
        .optional()
        .map_err(map_sqlite_error)?;
    Ok(row.unwrap_or((None, None)))
}

pub(crate) fn find_rule_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<RuleRecord>, StorageError> {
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
    clear_experiment_and_auto(conn, &existing.id)?;
    Ok(())
}

fn approve_rule_in_tx(
    tx: &Transaction<'_>,
    id: &str,
    confirm_conflict: bool,
    now_str: &str,
    match_mode: Option<MatchMode>,
    preview_token: Option<&str>,
    generation: &str,
) -> Result<RuleRecord, StorageError> {
    let current = find_rule_by_id(tx, id)?.ok_or(StorageError::NotFound)?;
    let new_mode = match_mode.unwrap_or(current.match_mode);
    validate_rule_mode(&current.source, &current.target, new_mode)?;
    validate_mode_preview_token(
        tx,
        generation,
        &current.source,
        &current.target,
        new_mode,
        Some(&current.id),
        preview_token,
    )?;
    let mode_changed = new_mode != current.match_mode;
    if current.state == STATE_ACTIVE {
        let (confirmed, auto) = find_rule_meta_flags(tx, &current.id)?;
        let needs_explicit_confirmation =
            auto == Some(current.revision) || confirmed != Some(current.revision) || mode_changed;
        if !needs_explicit_confirmation {
            return Ok(current);
        }
        let new_revision = current.revision + 1;
        tx.execute(
            "UPDATE rules
             SET state = 'active', revision = ?2, updated_at = ?3, match_mode = ?4
             WHERE id = ?1",
            params![current.id, new_revision as i64, now_str, new_mode.as_str()],
        )
        .map_err(map_sqlite_error)?;
        clear_experiment_and_auto(tx, &current.id)?;
        set_confirmed_revision(tx, &current.id, new_revision)?;
        return find_rule_by_id(tx, &current.id)?.ok_or(StorageError::NotFound);
    }
    resolve_active_conflict(
        tx,
        &current.scope,
        &current.source,
        Some(&current.id),
        confirm_conflict,
        now_str,
    )?;
    let new_revision = current.revision + 1;
    tx.execute(
        "UPDATE rules
         SET state = 'active', revision = ?2, updated_at = ?3, match_mode = ?4
         WHERE id = ?1",
        params![current.id, new_revision as i64, now_str, new_mode.as_str()],
    )
    .map_err(map_sqlite_error)?;
    clear_experiment_and_auto(tx, &current.id)?;
    set_confirmed_revision(tx, &current.id, new_revision)?;
    find_rule_by_id(tx, &current.id)?.ok_or(StorageError::NotFound)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn edit_rule_in_tx(
    tx: &Transaction<'_>,
    now_str: &str,
    id: &str,
    new_source: Option<&str>,
    new_target: Option<&str>,
    new_match_mode: Option<MatchMode>,
    confirm_conflict: bool,
    preview_token: Option<&str>,
    expected_revision: Option<u64>,
) -> Result<RuleRecord, StorageError> {
    let current = find_rule_by_id(tx, id)?.ok_or(StorageError::NotFound)?;
    if let Some(expected) = expected_revision {
        if current.revision != expected {
            return Err(StorageError::RevisionMismatch {
                id: current.id.clone(),
                expected,
                actual: current.revision,
            });
        }
    }
    let source = new_source.unwrap_or(&current.source);
    let target = new_target.unwrap_or(&current.target);
    let match_mode = new_match_mode.unwrap_or(current.match_mode);
    validate_rule_text(source, target)?;
    validate_rule_mode(source, target, match_mode)?;
    if new_source.is_none() && new_target.is_none() && new_match_mode == Some(current.match_mode) {
        return Ok(current);
    }
    let generation = read_generation(tx)?;
    validate_mode_preview_token(
        tx,
        &generation,
        source,
        target,
        match_mode,
        Some(&current.id),
        preview_token,
    )?;
    if let Some(other) = find_rule_by_key(tx, &current.scope, source, target)? {
        if other.id != current.id {
            return Err(StorageError::Duplicate);
        }
    }
    if current.state == STATE_ACTIVE {
        resolve_active_conflict(
            tx,
            &current.scope,
            source,
            Some(&current.id),
            confirm_conflict,
            now_str,
        )?;
    }
    tx.execute(
        "UPDATE rules
         SET source = ?2, target = ?3, revision = revision + 1, updated_at = ?4, match_mode = ?5
         WHERE id = ?1",
        params![current.id, source, target, now_str, match_mode.as_str()],
    )
    .map_err(map_sqlite_error)?;
    clear_experiment_and_auto(tx, &current.id)?;
    if current.state == STATE_ACTIVE {
        set_confirmed_revision(tx, &current.id, current.revision + 1)?;
    }
    find_rule_by_id(tx, &current.id)?.ok_or(StorageError::NotFound)
}

pub struct ReadOnlyStore {
    pub(crate) conn: Connection,
    pub(crate) generation: String,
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

    /// One consistent read-only snapshot for the independent suggestion tool.
    /// Rejected/disabled pairs are banned, paused rules suppress their source,
    /// and only explicitly confirmed active rules become personal aliases.
    pub fn suggestion_snapshot(&self) -> Result<SuggestionSnapshot, StorageError> {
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
        let mut stmt = tx
            .prepare(
                "SELECT r.id, r.source, r.target, r.state, r.revision, m.confirmed_revision, r.match_mode
                 FROM rules r LEFT JOIN rule_meta m ON m.rule_id = r.id
                 WHERE r.scope = 'personal'
                 ORDER BY r.id ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)? as u64,
                    row.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                    row.get::<_, String>(6)?,
                ))
            })
            .map_err(map_sqlite_error)?;
        let mut active_rules = Vec::new();
        let mut confirmed_aliases = Vec::new();
        let mut personal_targets: BTreeSet<String> = BTreeSet::new();
        let mut banned_pairs = Vec::new();
        let mut paused_sources: BTreeSet<String> = BTreeSet::new();
        for row in rows {
            let (rule_id, source, target, state, revision, confirmed_revision, mode) =
                row.map_err(map_sqlite_error)?;
            let match_mode = MatchMode::parse(&mode).unwrap_or(MatchMode::Exact);
            match state.as_str() {
                "active" => {
                    active_rules.push(ActiveRule {
                        rule_id: rule_id.clone(),
                        revision,
                        source: source.clone(),
                        target: target.clone(),
                        match_mode,
                    });
                    if confirmed_revision == Some(revision) {
                        confirmed_aliases.push(SuggestionAlias {
                            source: source.clone(),
                            target: target.clone(),
                        });
                        personal_targets.insert(target.clone());
                    }
                }
                "rejected" | "disabled" => {
                    banned_pairs.push((source, target));
                }
                "paused" => {
                    paused_sources.insert(source);
                }
                _ => {}
            }
        }
        drop(stmt);
        tx.commit().map_err(map_sqlite_error)?;
        confirmed_aliases.sort_by(|a, b| {
            a.source
                .cmp(&b.source)
                .then_with(|| a.target.cmp(&b.target))
        });
        confirmed_aliases.dedup();
        banned_pairs.sort();
        banned_pairs.dedup();
        Ok(SuggestionSnapshot {
            db_generation: generation,
            active_rules,
            confirmed_aliases,
            personal_targets: personal_targets.into_iter().collect(),
            banned_pairs,
            paused_sources: paused_sources.into_iter().collect(),
        })
    }

    /// Consistent generation + rule/review metadata snapshot used by personal
    /// lexicon and confusion experiments (and later read-only suggestions).
    pub fn memory_snapshot(&self) -> Result<MemorySnapshot, StorageError> {
        load_memory_snapshot(&self.conn)
    }

    pub fn policy_state(&self) -> Result<PolicyState, StorageError> {
        load_policy_state(&self.conn)
    }

    pub fn stats(
        &self,
        now: OffsetDateTime,
    ) -> Result<crate::experiment::StatsReport, StorageError> {
        crate::experiment::stats_report(&self.conn, now)
    }

    pub fn observations(
        &self,
        now: OffsetDateTime,
        show_words: bool,
        category: Option<&str>,
        limit: Option<u32>,
    ) -> Result<crate::experiment::ObservationsReport, StorageError> {
        crate::experiment::observations_report(&self.conn, now, show_words, category, limit)
    }

    pub fn evaluate(
        &self,
        now: OffsetDateTime,
    ) -> Result<crate::experiment::EvaluateReport, StorageError> {
        crate::experiment::evaluate_report(&self.conn, now)
    }

    pub fn explain(
        &self,
        now: OffsetDateTime,
        source: &str,
    ) -> Result<crate::experiment::ExplainReport, StorageError> {
        crate::experiment::explain_report(&self.conn, now, source)
    }
}

fn load_memory_snapshot(conn: &Connection) -> Result<MemorySnapshot, StorageError> {
    let tx = conn.unchecked_transaction().map_err(map_sqlite_error)?;
    let generation: String = tx
        .query_row(
            "SELECT value FROM meta WHERE key = 'db_generation'",
            [],
            |row| row.get(0),
        )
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
    tx.commit().map_err(map_sqlite_error)?;
    Ok(MemorySnapshot { generation, rules })
}

pub(crate) fn load_active_rules(conn: &Connection) -> Result<Vec<ActiveRule>, StorageError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, revision, source, target, match_mode FROM rules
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
                match_mode: match row.get_ref(4)?.as_bytes()? {
                    b"exact" => MatchMode::Exact,
                    b"case_insensitive" => MatchMode::CaseInsensitive,
                    b"normalized" => MatchMode::Normalized,
                    _ => {
                        return Err(rusqlite::Error::InvalidColumnType(
                            4,
                            "match_mode".to_string(),
                            rusqlite::types::Type::Text,
                        ))
                    }
                },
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
    pub(crate) conn: Connection,
    pub(crate) data_dir: PathBuf,
    pub(crate) db_path: PathBuf,
    pub(crate) now: OffsetDateTime,
    pub(crate) now_str: String,
    pub(crate) generation: String,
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

    pub fn memory_snapshot(&self) -> Result<MemorySnapshot, StorageError> {
        load_memory_snapshot(&self.conn)
    }

    /// Atomically confirm a v2 suggestion in one immediate write transaction.
    /// Generation, related rule revisions, suppression and active conflicts are
    /// all re-read inside this transaction; any mismatch rolls back with zero
    /// writes.
    pub fn confirm_suggestion(&self, request: &ConfirmRequest) -> Result<RuleRecord, StorageError> {
        self.confirm_suggestion_scoped(request, None, None, None)
    }

    pub fn confirm_suggestion_scoped(
        &self,
        request: &ConfirmRequest,
        project_id: Option<&str>,
        project_revision: Option<u64>,
        scope: Option<&str>,
    ) -> Result<RuleRecord, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        if let Some(scope) = scope {
            if scope == "project" {
                return Err(StorageError::InvalidRequest("project_scope_not_allowed"));
            }
            if scope != "personal" {
                return Err(StorageError::InvalidRequest("invalid_scope"));
            }
        }
        if project_id.is_none() && project_revision.is_some() {
            return Err(StorageError::InvalidRequest(
                "project_revision_without_project",
            ));
        }
        if let Some(project_id) = project_id {
            crate::project::validate_project_id(project_id)?;
            if scope.is_none() {
                return Err(StorageError::InvalidRequest("missing_scope"));
            }
            let Some(expected) = project_revision else {
                return Err(StorageError::InvalidRequest("missing_project_revision"));
            };
            let actual: Option<i64> = tx
                .query_row(
                    "SELECT revision FROM projects WHERE project_id = ?1",
                    [project_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(map_sqlite_error)?;
            if actual.map(|v| v as u64) != Some(expected) {
                return Err(StorageError::StaleSuggestion);
            }
        }
        let current_generation: Option<String> = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'db_generation'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sqlite_error)?;
        if current_generation.as_deref() != Some(request.db_generation.as_str()) {
            return Err(StorageError::StaleGeneration);
        }
        for related in &request.related_rules {
            let Some(rule) = find_rule_by_id(&tx, &related.id)? else {
                return Err(StorageError::StaleSuggestion);
            };
            if rule.revision != related.revision {
                return Err(StorageError::StaleSuggestion);
            }
        }
        let rule = match &request.action {
            ConfirmAction::Add {
                source,
                target,
                state,
                match_mode,
                preview_token,
            } => {
                validate_rule_text(source, target)?;
                let match_mode = match_mode.unwrap_or(MatchMode::Exact);
                validate_rule_mode(source, target, match_mode)?;
                if state != STATE_PENDING && state != STATE_ACTIVE {
                    return Err(StorageError::InvalidRule("invalid_state"));
                }
                validate_mode_preview_token(
                    &tx,
                    &request.db_generation,
                    source,
                    target,
                    match_mode,
                    None,
                    preview_token.as_deref(),
                )?;
                if let Some(existing) = find_rule_by_key(&tx, SCOPE_PERSONAL, source, target)? {
                    if matches!(
                        existing.state.as_str(),
                        STATE_REJECTED | STATE_DISABLED | STATE_PAUSED
                    ) {
                        return Err(StorageError::Suppressed);
                    }
                    return Err(StorageError::Duplicate);
                }
                let paused_source: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM rules
                         WHERE scope = ?1 AND source = ?2 AND state = 'paused'
                         LIMIT 1",
                        params![SCOPE_PERSONAL, source],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(map_sqlite_error)?;
                if paused_source.is_some() {
                    return Err(StorageError::Suppressed);
                }
                if state == STATE_ACTIVE {
                    resolve_active_conflict(
                        &tx,
                        SCOPE_PERSONAL,
                        source,
                        None,
                        request.confirm_conflict,
                        &self.now_str,
                    )?;
                }
                let id = new_rule_id();
                tx.execute(
                    "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at, match_mode)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'manual', 1, ?6, ?6, ?7)",
                    params![
                        id,
                        SCOPE_PERSONAL,
                        source,
                        target,
                        state,
                        self.now_str,
                        match_mode.as_str()
                    ],
                )
                .map_err(map_sqlite_error)?;
                set_confirmed_revision(&tx, &id, 1)?;
                find_rule_by_id(&tx, &id)?.ok_or(StorageError::NotFound)?
            }
            ConfirmAction::Approve {
                rule_id,
                expected_revision,
                expected_source,
                expected_target,
                match_mode,
                preview_token,
            } => {
                let current =
                    find_rule_by_id(&tx, rule_id)?.ok_or(StorageError::StaleSuggestion)?;
                if current.revision != *expected_revision {
                    return Err(StorageError::RevisionMismatch {
                        id: rule_id.clone(),
                        expected: *expected_revision,
                        actual: current.revision,
                    });
                }
                if current.source != *expected_source || current.target != *expected_target {
                    return Err(StorageError::StaleSuggestion);
                }
                if matches!(
                    current.state.as_str(),
                    STATE_REJECTED | STATE_DISABLED | STATE_PAUSED
                ) {
                    return Err(StorageError::Suppressed);
                }
                approve_rule_in_tx(
                    &tx,
                    rule_id,
                    request.confirm_conflict,
                    &self.now_str,
                    *match_mode,
                    preview_token.as_deref(),
                    &request.db_generation,
                )?
            }
        };
        tx.commit().map_err(map_sqlite_error)?;
        Ok(rule)
    }

    pub fn policy_state(&self) -> Result<PolicyState, StorageError> {
        load_policy_state(&self.conn)
    }

    pub fn set_policy_mode(
        &self,
        mode: &str,
        confirm_version: Option<&str>,
    ) -> Result<crate::experiment::PolicyChange, StorageError> {
        crate::experiment::set_policy_mode(
            &self.conn,
            mode,
            confirm_version,
            self.now,
            &self.now_str,
        )
    }

    pub fn stats(
        &self,
        now: OffsetDateTime,
    ) -> Result<crate::experiment::StatsReport, StorageError> {
        crate::experiment::stats_report(&self.conn, now)
    }

    pub fn observations(
        &self,
        now: OffsetDateTime,
        show_words: bool,
        category: Option<&str>,
        limit: Option<u32>,
    ) -> Result<crate::experiment::ObservationsReport, StorageError> {
        crate::experiment::observations_report(&self.conn, now, show_words, category, limit)
    }

    pub fn evaluate(
        &self,
        now: OffsetDateTime,
    ) -> Result<crate::experiment::EvaluateReport, StorageError> {
        crate::experiment::evaluate_report(&self.conn, now)
    }

    pub fn explain(
        &self,
        now: OffsetDateTime,
        source: &str,
    ) -> Result<crate::experiment::ExplainReport, StorageError> {
        crate::experiment::explain_report(&self.conn, now, source)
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
        self.add_rule_with_mode(
            source,
            target,
            state,
            confirm_conflict,
            MatchMode::Exact,
            None,
        )
    }

    pub fn add_rule_with_mode(
        &self,
        source: &str,
        target: &str,
        state: &str,
        confirm_conflict: bool,
        match_mode: MatchMode,
        preview_token: Option<&str>,
    ) -> Result<RuleRecord, StorageError> {
        validate_rule_text(source, target)?;
        validate_rule_mode(source, target, match_mode)?;
        if state != STATE_PENDING && state != STATE_ACTIVE {
            return Err(StorageError::InvalidRule("invalid_state"));
        }
        let tx = begin_immediate(&self.conn)?;
        let generation = read_generation(&tx)?;
        validate_mode_preview_token(
            &tx,
            &generation,
            source,
            target,
            match_mode,
            None,
            preview_token,
        )?;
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
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at, match_mode)
             VALUES (?1, ?2, ?3, ?4, ?5, 'manual', 1, ?6, ?6, ?7)",
            params![
                id,
                SCOPE_PERSONAL,
                source,
                target,
                state,
                self.now_str,
                match_mode.as_str()
            ],
        )
        .map_err(map_sqlite_error)?;
        set_confirmed_revision(&tx, &id, 1)?;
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
        self.edit_rule_with_mode(id, new_source, new_target, None, confirm_conflict, None)
    }

    pub fn edit_rule_with_mode(
        &self,
        id: &str,
        new_source: Option<&str>,
        new_target: Option<&str>,
        new_match_mode: Option<MatchMode>,
        confirm_conflict: bool,
        preview_token: Option<&str>,
    ) -> Result<RuleRecord, StorageError> {
        self.edit_rule_with_mode_checked(
            id,
            new_source,
            new_target,
            new_match_mode,
            confirm_conflict,
            preview_token,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn edit_rule_with_mode_checked(
        &self,
        id: &str,
        new_source: Option<&str>,
        new_target: Option<&str>,
        new_match_mode: Option<MatchMode>,
        confirm_conflict: bool,
        preview_token: Option<&str>,
        expected_revision: Option<u64>,
    ) -> Result<RuleRecord, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let updated = edit_rule_in_tx(
            &tx,
            &self.now_str,
            id,
            new_source,
            new_target,
            new_match_mode,
            confirm_conflict,
            preview_token,
            expected_revision,
        )?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(updated)
    }

    pub fn approve_rule(
        &self,
        id: &str,
        confirm_conflict: bool,
    ) -> Result<RuleRecord, StorageError> {
        self.approve_rule_with_mode(id, None, confirm_conflict, None)
    }

    pub fn approve_rule_with_mode(
        &self,
        id: &str,
        match_mode: Option<MatchMode>,
        confirm_conflict: bool,
        preview_token: Option<&str>,
    ) -> Result<RuleRecord, StorageError> {
        let tx = begin_immediate(&self.conn)?;
        let generation = read_generation(&tx)?;
        let updated = approve_rule_in_tx(
            &tx,
            id,
            confirm_conflict,
            &self.now_str,
            match_mode,
            preview_token,
            &generation,
        )?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(updated)
    }

    /// Atomically approve a selected list of rules, each with the revision the
    /// caller reviewed. Any stale revision, duplicate id, same-batch source
    /// conflict, or unconfirmed active conflict rolls back the whole batch.
    pub fn approve_rules_batch(
        &self,
        items: &[(String, u64)],
        confirm_conflict: bool,
    ) -> Result<Vec<RuleRecord>, StorageError> {
        let items: Vec<ApproveBatchItem> = items
            .iter()
            .map(|(id, expected_revision)| ApproveBatchItem {
                id: id.clone(),
                expected_revision: *expected_revision,
                match_mode: None,
                preview_token: None,
            })
            .collect();
        self.approve_rules_batch_with_modes(&items, confirm_conflict)
    }

    pub fn approve_rules_batch_with_modes(
        &self,
        items: &[ApproveBatchItem],
        confirm_conflict: bool,
    ) -> Result<Vec<RuleRecord>, StorageError> {
        if items.is_empty() {
            return Err(StorageError::InvalidRequest("empty_batch"));
        }
        let tx = begin_immediate(&self.conn)?;
        let generation = read_generation(&tx)?;
        let mut seen_ids: BTreeSet<String> = BTreeSet::new();
        let mut selected: Vec<RuleRecord> = Vec::with_capacity(items.len());
        for item in items {
            if !seen_ids.insert(item.id.clone()) {
                return Err(StorageError::InvalidRequest("duplicate_batch_id"));
            }
            let current = find_rule_by_id(&tx, &item.id)?.ok_or(StorageError::NotFound)?;
            if current.revision != item.expected_revision {
                return Err(StorageError::RevisionMismatch {
                    id: item.id.clone(),
                    expected: item.expected_revision,
                    actual: current.revision,
                });
            }
            selected.push(current);
        }
        let mut source_owner: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
        for rule in &selected {
            let key = (rule.scope.clone(), rule.source.clone());
            if let Some((existing_id, existing_target)) = source_owner.get(&key) {
                if existing_target != &rule.target {
                    return Err(StorageError::Conflict {
                        existing_id: existing_id.clone(),
                        existing_target: existing_target.clone(),
                    });
                }
            } else {
                source_owner.insert(key, (rule.id.clone(), rule.target.clone()));
            }
        }
        let mut approved = Vec::with_capacity(selected.len());
        for (rule, item) in selected.iter().zip(items.iter()) {
            approved.push(approve_rule_in_tx(
                &tx,
                &rule.id,
                confirm_conflict,
                &self.now_str,
                item.match_mode,
                item.preview_token.as_deref(),
                &generation,
            )?);
        }
        tx.commit().map_err(map_sqlite_error)?;
        Ok(approved)
    }

    /// Explicit term-grouped review view. Default review order is unchanged;
    /// this ordering puts paused/conflict groups first, then votes/days desc
    /// with stable IDs.
    pub fn review_rules_grouped(
        &self,
        now: OffsetDateTime,
    ) -> Result<Vec<ReviewTermGroup>, StorageError> {
        let rules = self.review_rules()?;
        let window = window_info(now);
        let aggregates = load_prior_aggregates(&self.conn, now)?;
        let mut obs_stats: BTreeMap<(String, String), (u32, u32, u32)> = BTreeMap::new();
        for pair in &aggregates {
            obs_stats.insert(
                (pair.source.clone(), pair.target.clone()),
                (pair.votes, pair.occurrences, pair.days),
            );
        }
        let snapshot = load_rules_snapshot(&self.conn)?;
        let window_targets = load_window_targets_by_source(&self.conn, now)?;
        let competitions = load_window_competitions(&self.conn, now)?;

        let mut by_target: BTreeMap<String, Vec<ReviewAlias>> = BTreeMap::new();
        for rule in rules {
            let (votes, occurrences, days) = obs_stats
                .get(&(rule.source.clone(), rule.target.clone()))
                .copied()
                .unwrap_or((0, 0, 0));
            let mut risk_reasons: Vec<String> = Vec::new();
            if rule.state == STATE_PAUSED {
                risk_reasons.push("paused".to_string());
            }
            let same_source_other_target = snapshot.for_source(&rule.source).any(|other| {
                other.id != rule.id
                    && other.target != rule.target
                    && matches!(
                        other.state.as_str(),
                        STATE_PENDING | STATE_ACTIVE | STATE_PAUSED
                    )
            });
            if same_source_other_target {
                risk_reasons.push("conflict".to_string());
            } else {
                let other_target_in_window = window_targets
                    .get(&rule.source)
                    .map(|targets| targets.iter().any(|target| target != &rule.target))
                    .unwrap_or(false)
                    || competitions
                        .get(&rule.source)
                        .map(|targets| targets.iter().any(|target| target != &rule.target))
                        .unwrap_or(false);
                if other_target_in_window {
                    risk_reasons.push("competing_target".to_string());
                }
            }
            let feedback = feedback_for_rule(
                &self.conn,
                &rule.id,
                rule.revision,
                &window.start_date,
                &window.end_date,
            )?;
            let recommendation = recommend_match_mode(&rule.source, &rule.target);
            let conflicts: Vec<ReviewConflict> = snapshot
                .for_source(&rule.source)
                .filter(|other| {
                    other.id != rule.id
                        && other.target != rule.target
                        && matches!(
                            other.state.as_str(),
                            STATE_PENDING | STATE_ACTIVE | STATE_PAUSED
                        )
                })
                .map(|other| ReviewConflict {
                    rule_id: other.id.clone(),
                    source: other.source.clone(),
                    target: other.target.clone(),
                    state: other.state.clone(),
                    revision: other.revision,
                    match_mode: other.match_mode,
                })
                .collect();
            let evidence_count: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM evidence WHERE rule_id = ?1",
                    [&rule.id],
                    |row| row.get(0),
                )
                .map_err(map_sqlite_error)?;
            let risk = !risk_reasons.is_empty();
            by_target
                .entry(rule.target.clone())
                .or_default()
                .push(ReviewAlias {
                    id: rule.id,
                    scope: rule.scope,
                    source: rule.source,
                    target: rule.target,
                    state: rule.state,
                    origin: rule.origin,
                    revision: rule.revision,
                    created_at: rule.created_at,
                    updated_at: rule.updated_at,
                    match_mode: rule.match_mode,
                    recommended_match_mode: recommendation.mode,
                    recommendation_reason: recommendation.reason,
                    recommendation_risk: recommendation.risk,
                    coverage_examples: recommendation.coverage_examples,
                    not_covered_examples: recommendation.not_covered_examples,
                    conflicts,
                    votes,
                    occurrences,
                    days,
                    evidence_count: evidence_count.max(0) as u64,
                    feedback,
                    risk,
                    risk_reasons,
                });
        }
        let priority = |alias: &ReviewAlias| -> u8 {
            if alias.risk_reasons.iter().any(|r| r == "paused") {
                0
            } else if alias.risk_reasons.iter().any(|r| r == "conflict") {
                1
            } else if alias.risk_reasons.iter().any(|r| r == "competing_target") {
                2
            } else {
                3
            }
        };
        let mut groups: Vec<ReviewTermGroup> = by_target
            .into_iter()
            .map(|(target, mut aliases)| {
                aliases.sort_by(|a, b| {
                    priority(a)
                        .cmp(&priority(b))
                        .then_with(|| b.votes.cmp(&a.votes))
                        .then_with(|| b.days.cmp(&a.days))
                        .then_with(|| a.id.cmp(&b.id))
                });
                let risk = aliases.iter().any(|alias| alias.risk);
                let total_votes = aliases.iter().map(|alias| alias.votes).sum();
                let total_occurrences = aliases.iter().map(|alias| alias.occurrences).sum();
                let max_days = aliases.iter().map(|alias| alias.days).max().unwrap_or(0);
                ReviewTermGroup {
                    target,
                    risk,
                    aliases,
                    total_votes,
                    total_occurrences,
                    max_days,
                }
            })
            .collect();
        groups.sort_by(|a, b| {
            let a_priority = a.aliases.iter().map(priority).min().unwrap_or(3);
            let b_priority = b.aliases.iter().map(priority).min().unwrap_or(3);
            a_priority
                .cmp(&b_priority)
                .then_with(|| b.risk.cmp(&a.risk))
                .then_with(|| b.total_votes.cmp(&a.total_votes))
                .then_with(|| b.max_days.cmp(&a.max_days))
                .then_with(|| a.target.cmp(&b.target))
        });
        Ok(groups)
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
        if matches!(state, STATE_DISABLED | STATE_REJECTED) {
            clear_experiment_and_auto(&tx, &current.id)?;
        }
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
        tx.execute(
            "DELETE FROM observations WHERE scope = ?1 AND source = ?2 AND target = ?3",
            params![current.scope, current.source, current.target],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "DELETE FROM competitions WHERE scope = ?1 AND source = ?2 AND target = ?3",
            params![current.scope, current.source, current.target],
        )
        .map_err(map_sqlite_error)?;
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
        tx.execute("DELETE FROM observations", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM competitions", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM daily_stats", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM skip_daily", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM telemetry_daily", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM feedback_occurrences", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM feedback_daily", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM strategy_coverage", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM rule_meta", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM evidence", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM commits", [])
            .map_err(map_sqlite_error)?;
        tx.execute("DELETE FROM rules", [])
            .map_err(map_sqlite_error)?;
        Self::clear_project_tables(&tx)?;
        crate::dictionary::dictionary_tables_clear(&tx)?;
        tx.execute(
            "UPDATE policy_state
             SET mode = 'legacy', policy_version = ?1, auto_confirmed_version = NULL, updated_at = ?2
             WHERE id = 1",
            params![memory_core::policy::CURRENT_POLICY_VERSION, self.now_str],
        )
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
        self.learn_with_options(request, &LearnOptions::default())
    }

    pub fn learn_with_options(
        &self,
        request: &LearnRequest,
        options: &LearnOptions,
    ) -> Result<LearnOutcome, StorageError> {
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

        let project_rejections = load_learn_project_rejections(&tx, options)?;
        let policy = load_policy_state(&tx)?;
        let feedback_records = collect_feedback_records(&tx, request, &self.now_str)?;
        let split_linkage =
            crate::match_preview::link_split_edits_for_learn(&tx, request, options.learning_guard)?;
        if policy.mode != MODE_LEGACY {
            let outcome = self.learn_experiment(
                &tx,
                request,
                &policy,
                feedback_records,
                options,
                &project_rejections,
                &split_linkage,
            )?;
            tx.commit().map_err(map_sqlite_error)?;
            return Ok(outcome);
        }
        let day = format_date(self.now);

        // 4. Analyze all stages in memory.
        let mut skipped: BTreeMap<String, u32> = BTreeMap::new();
        let mut asr_candidates: Vec<(usize, String, String, ByteRange)> = Vec::new();
        let mut reverts: Vec<(String, u64, String, String)> = Vec::new();
        let mut guard_hints: Vec<String> = Vec::new();
        let mut rule_suggestions: Vec<LearnRuleSuggestion> = Vec::new();
        for (idx, segment) in request.segments.iter().enumerate() {
            if segment.stage.is_empty() || segment.stage.len() > 64 {
                return Err(StorageError::InvalidRequest("invalid_stage"));
            }
            if !segment
                .applied
                .iter()
                .all(|app| applied_coordinates_valid(&segment.before, app))
            {
                bump(&mut skipped, "applied_coordinate_invalid");
                continue;
            }
            let detailed = analyze_detailed(&segment.before, &segment.after, &segment.applied)?;
            let is_asr = segment.stage == "asr";
            if options.learning_guard && is_asr {
                for suggestion in
                    suggest_rules_from_analysis(&segment.before, &segment.after, &detailed)
                {
                    rule_suggestions.push(LearnRuleSuggestion::from((idx, suggestion)));
                }
            }
            for (decision_index, decision) in detailed.analysis.decisions.iter().enumerate() {
                let guard = if options.learning_guard {
                    let range = detailed.ranges[decision_index];
                    let classified = memory_core::guard::classify_decision(decision, &range);
                    bump(
                        &mut skipped,
                        memory_core::guard::guard_reason(classified.class),
                    );
                    if let Some(hint) =
                        memory_core::guard::format_preference_hint(decision, &classified)
                    {
                        if !guard_hints.contains(&hint) {
                            guard_hints.push(hint);
                        }
                    }
                    if !classified.allows_learning
                        && !matches!(classified.class, memory_core::GuardClass::Revert)
                    {
                        continue;
                    }
                    Some(classified)
                } else {
                    None
                };
                let _ = &guard;
                match decision.kind {
                    DecisionKind::Candidate => {
                        if is_asr {
                            if split_linkage
                                .excluded_decisions
                                .get(&idx)
                                .is_some_and(|set| set.contains(&decision_index))
                            {
                                bump(&mut skipped, "split_linked_existing_rule");
                                continue;
                            }
                            let from = decision.from.clone().unwrap_or_default();
                            let to = decision.to.clone().unwrap_or_default();
                            if from.is_empty() || to.is_empty() || from == to {
                                continue;
                            }
                            if project_rejections.contains(&(from.clone(), to.clone())) {
                                bump(&mut skipped, "project_rejected_suppressed");
                                continue;
                            }
                            let after_range = detailed.ranges[decision_index].after;
                            asr_candidates.push((idx, from, to, after_range));
                        } else {
                            bump(&mut skipped, "polish_stage_diagnostic");
                        }
                    }
                    DecisionKind::Reverted => {
                        if is_asr {
                            match (&decision.rule_id, decision.revision) {
                                (Some(rule_id), Some(revision)) => {
                                    reverts.push((
                                        rule_id.clone(),
                                        revision,
                                        decision.from.clone().unwrap_or_default(),
                                        decision.to.clone().unwrap_or_default(),
                                    ));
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
        let mut candidates: BTreeMap<(String, String), u32> = BTreeMap::new();
        for (idx, from, to, after_range) in asr_candidates {
            let survived = occurrence_survives(
                &request.segments[idx].after,
                after_range,
                &request.segments[idx + 1..],
                &to,
            )?;
            if !survived {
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
        let inserted_feedback = write_feedback_records(
            &tx,
            &feedback_records,
            &request.utterance_id,
            &self.now_str,
            &day,
        )?;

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
        for (rule_id, revision, displayed, restored) in reverts {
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
            if !rule_matches_completely(&rule.source, rule.match_mode, &restored)
                || rule.target != displayed
            {
                bump(&mut skipped, "invalid_revert_ref");
                continue;
            }
            tx.execute(
                "UPDATE rules
                 SET state = 'paused', revision = revision + 1, updated_at = ?2
                 WHERE id = ?1",
                params![rule.id, self.now_str],
            )
            .map_err(map_sqlite_error)?;
            clear_experiment_and_auto(&tx, &rule.id)?;
            clear_observations_for_source(&tx, &rule.source)?;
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

        let feedback_effects = apply_feedback_rule_effects(
            &tx,
            &inserted_feedback,
            &request.utterance_id,
            &self.now_str,
            &day,
            &mut skipped,
        )?;
        paused_count += feedback_effects.paused;
        let conflicts = feedback_effects.conflicts;
        let feedback = feedback_event_counts(&inserted_feedback);

        cleanup_in_tx(&tx, self.now)?;
        tx.commit().map_err(map_sqlite_error)?;

        Ok(LearnOutcome {
            duplicate: false,
            stale_generation: false,
            stale_event: false,
            candidates: candidate_count,
            paused: paused_count,
            conflicts,
            feedback,
            skipped,
            guard_hints,
            rule_suggestions,
            split_suggestions: split_linkage.suggestions.clone(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn learn_experiment(
        &self,
        tx: &Transaction<'_>,
        request: &LearnRequest,
        policy: &PolicyState,
        feedback_records: Vec<FeedbackRecord>,
        options: &LearnOptions,
        project_rejections: &BTreeSet<(String, String)>,
        split_linkage: &crate::match_preview::SplitLearnLinkage,
    ) -> Result<LearnOutcome, StorageError> {
        let day = format_date(self.now);
        let mut skipped: BTreeMap<String, u32> = BTreeMap::new();
        let mut guard_hints: Vec<String> = Vec::new();
        let mut rule_suggestions: Vec<LearnRuleSuggestion> = Vec::new();
        let mut reverts: Vec<(String, u64, String, String)> = Vec::new();
        let mut eval_segments: Vec<Option<EvalSegment>> =
            Vec::with_capacity(request.segments.len());
        let mut proposed: BTreeMap<(String, String, Category), (u32, bool)> = BTreeMap::new();
        let mut proposed_review: BTreeMap<(String, String), u32> = BTreeMap::new();

        for (idx, segment) in request.segments.iter().enumerate() {
            if segment.stage.is_empty() || segment.stage.len() > 64 {
                return Err(StorageError::InvalidRequest("invalid_stage"));
            }
            if segment.stage != "asr" {
                let analysis = analyze(&segment.before, &segment.after, &segment.applied)?;
                for decision in analysis.decisions {
                    match decision.kind {
                        DecisionKind::Candidate => bump(&mut skipped, "polish_stage_diagnostic"),
                        DecisionKind::Reverted => {
                            bump(&mut skipped, "polish_revert_diagnostic");
                        }
                        DecisionKind::Skip | DecisionKind::Uncertain | DecisionKind::Ambiguous => {
                            bump(&mut skipped, &decision.reason);
                        }
                    }
                }
                eval_segments.push(None);
                continue;
            }

            let detailed = analyze_detailed(&segment.before, &segment.after, &segment.applied)?;
            if !segment
                .applied
                .iter()
                .all(|app| applied_coordinates_valid(&segment.before, app))
            {
                bump(&mut skipped, "applied_coordinate_invalid");
                eval_segments.push(None);
                continue;
            }
            if options.learning_guard {
                for suggestion in
                    suggest_rules_from_analysis(&segment.before, &segment.after, &detailed)
                {
                    rule_suggestions.push(LearnRuleSuggestion::from((idx, suggestion)));
                }
            }
            let mut extracted = extract_candidates(&segment.before, &segment.after, &detailed)?;
            if options.learning_guard {
                let mut allowed: BTreeSet<usize> = BTreeSet::new();
                let mut format_hints: Vec<String> = Vec::new();
                for (decision_index, decision) in detailed.analysis.decisions.iter().enumerate() {
                    let range = detailed.ranges[decision_index];
                    let classified = memory_core::guard::classify_decision(decision, &range);
                    bump(
                        &mut skipped,
                        memory_core::guard::guard_reason(classified.class),
                    );
                    if let Some(hint) =
                        memory_core::guard::format_preference_hint(decision, &classified)
                    {
                        if !format_hints.contains(&hint) {
                            format_hints.push(hint);
                        }
                    }
                    if classified.class == memory_core::GuardClass::ReliableTerm {
                        allowed.insert(decision_index);
                    }
                }
                for hint in format_hints {
                    if !guard_hints.contains(&hint) {
                        guard_hints.push(hint);
                    }
                }
                extracted
                    .candidates
                    .retain(|candidate| allowed.contains(&candidate.decision_index));
                extracted
                    .review_candidates
                    .retain(|candidate| allowed.contains(&candidate.decision_index));
                if let Some(excluded) = split_linkage.excluded_decisions.get(&idx) {
                    extracted
                        .candidates
                        .retain(|candidate| !excluded.contains(&candidate.decision_index));
                    extracted
                        .review_candidates
                        .retain(|candidate| !excluded.contains(&candidate.decision_index));
                }
            }
            for reason in &extracted.unknown_reasons {
                bump(&mut skipped, reason);
            }
            let converted: BTreeSet<usize> = extracted
                .candidates
                .iter()
                .map(|candidate| candidate.decision_index)
                .collect();
            let review_candidates = extracted.review_candidates.clone();
            let mut spans: Vec<EvalSpan> = Vec::new();
            let mut span_by_range: BTreeMap<(usize, usize, usize, usize), usize> = BTreeMap::new();
            let mut decision_to_span: Vec<usize> =
                Vec::with_capacity(detailed.analysis.decisions.len());
            for (i, decision) in detailed.analysis.decisions.iter().enumerate() {
                let range = detailed.ranges[i];
                match decision.kind {
                    DecisionKind::Candidate => {}
                    DecisionKind::Reverted => match (&decision.rule_id, decision.revision) {
                        (Some(rule_id), Some(revision)) => {
                            reverts.push((
                                rule_id.clone(),
                                revision,
                                decision.from.clone().unwrap_or_default(),
                                decision.to.clone().unwrap_or_default(),
                            ));
                        }
                        _ => bump(&mut skipped, "invalid_revert_ref"),
                    },
                    DecisionKind::Skip | DecisionKind::Uncertain | DecisionKind::Ambiguous => {
                        if !converted.contains(&i) {
                            bump(&mut skipped, &decision.reason);
                        }
                    }
                }
                let key = (
                    range.before.start,
                    range.before.end,
                    range.after.start,
                    range.after.end,
                );
                let protected = range.protected;
                let feedback = matches!(
                    decision.kind,
                    DecisionKind::Reverted | DecisionKind::Uncertain
                );
                if let Some(&existing) = span_by_range.get(&key) {
                    spans[existing].protected |= protected;
                    spans[existing].feedback &= feedback;
                    decision_to_span.push(existing);
                } else {
                    let index = spans.len();
                    spans.push(EvalSpan {
                        before_range: range.before,
                        from: decision.from.clone().unwrap_or_default(),
                        to: decision.to.clone().unwrap_or_default(),
                        protected,
                        feedback,
                        overturned: false,
                    });
                    span_by_range.insert(key, index);
                    decision_to_span.push(index);
                }
            }
            for candidate in extracted.candidates {
                let survived = occurrence_survives(
                    &segment.after,
                    candidate.after_range,
                    &request.segments[idx + 1..],
                    &candidate.to,
                )?;
                if !survived {
                    bump(&mut skipped, "overturned");
                    if let Some(&span_index) = decision_to_span.get(candidate.decision_index) {
                        if let Some(span) = spans.get_mut(span_index) {
                            span.overturned = true;
                        }
                    }
                    continue;
                }
                let entry = proposed
                    .entry((candidate.from, candidate.to, candidate.details.category))
                    .or_insert((0, false));
                entry.0 += 1;
                entry.1 |= candidate.extra_hits;
            }
            for review in review_candidates {
                let survived = occurrence_survives(
                    &segment.after,
                    review.after_range,
                    &request.segments[idx + 1..],
                    &review.to,
                )?;
                if !survived {
                    bump(&mut skipped, "overturned");
                    continue;
                }
                *proposed_review.entry((review.from, review.to)).or_insert(0) += 1;
            }
            let applied_ranges = segment
                .applied
                .iter()
                .map(|applied| applied.display_bytes)
                .collect();
            eval_segments.push(Some(EvalSegment {
                before: segment.before.clone(),
                applied_ranges,
                spans,
            }));
        }

        // Snapshot prior evidence and category qualification before any writes
        // for this utterance. The current event cannot provide its own history,
        // and qualification uses the event-before window.
        let snapshot = load_rules_snapshot(tx)?;
        let prior_aggregates = load_prior_aggregates(tx, self.now)?;
        let prior_competitions = load_window_competitions(tx, self.now)?;
        let prior_window_targets = load_window_targets_by_source(tx, self.now)?;
        let prior_qualifications = load_qualifications(
            tx,
            CURRENT_POLICY_VERSION,
            &crate::db::date_cutoff(self.now, crate::db::RETENTION_DAYS),
            &format_date(self.now),
        )?;

        // Shadow predictions: compare each strategy's prior-evidence rules
        // against the human edits in this utterance. Each recording contributes
        // at most one prediction judgment per category; conflict wins over
        // consistent over unknown. Excluded predictions are counted separately.
        for strategy in all_strategies() {
            let label = strategy.label(&policy.version);
            let candidates =
                strategy_candidates(strategy, &prior_aggregates, &snapshot, &prior_competitions);
            if candidates.is_empty() {
                continue;
            }
            let mut recording_outcomes: BTreeMap<Category, (bool, bool, bool)> = BTreeMap::new();
            for eval in eval_segments.iter().flatten() {
                let mut active_rules = Vec::new();
                let mut pair_by_id: BTreeMap<String, (Category, String)> = BTreeMap::new();
                for (index, pair) in candidates.iter().enumerate() {
                    if !eval.before.contains(&pair.source) {
                        continue;
                    }
                    let id = format!("sim-{index}");
                    active_rules.push(ActiveRule {
                        rule_id: id.clone(),
                        revision: 1,
                        source: pair.source.clone(),
                        target: pair.target.clone(),
                        match_mode: MatchMode::Exact,
                    });
                    pair_by_id.insert(id, (pair.category, pair.target.clone()));
                }
                if active_rules.is_empty() {
                    continue;
                }
                let corrected = correct(&eval.before, &active_rules);
                for applied in corrected.applied {
                    let Some((category, expected_target)) = pair_by_id.get(&applied.rule_id) else {
                        continue;
                    };
                    let occurrence = applied.source_bytes;
                    let outcome = if eval
                        .applied_ranges
                        .iter()
                        .any(|range| ranges_conflict(*range, occurrence))
                    {
                        Outcome::ExcludedApplied
                    } else {
                        let exact: Vec<&EvalSpan> = eval
                            .spans
                            .iter()
                            .filter(|span| span.before_range == occurrence)
                            .collect();
                        if exact.len() == 1 {
                            let span = exact[0];
                            if span.protected {
                                Outcome::ExcludedProtected
                            } else if span.feedback {
                                Outcome::Unknown
                            } else if span.overturned {
                                Outcome::ExcludedOverturned
                            } else if span.to == *expected_target {
                                Outcome::Consistent
                            } else {
                                Outcome::Conflict
                            }
                        } else if exact.len() > 1 {
                            Outcome::Unknown
                        } else {
                            let overlapping: Vec<&EvalSpan> = eval
                                .spans
                                .iter()
                                .filter(|span| ranges_conflict(span.before_range, occurrence))
                                .collect();
                            if overlapping.iter().any(|span| span.protected) {
                                Outcome::ExcludedProtected
                            } else if overlapping.iter().any(|span| span.overturned) {
                                Outcome::ExcludedOverturned
                            } else {
                                Outcome::Unknown
                            }
                        }
                    };
                    match outcome {
                        Outcome::Consistent => {
                            recording_outcomes.entry(*category).or_default().0 = true;
                        }
                        Outcome::Conflict => {
                            recording_outcomes.entry(*category).or_default().1 = true;
                        }
                        Outcome::Unknown => {
                            recording_outcomes.entry(*category).or_default().2 = true;
                        }
                        excluded => {
                            bump_daily_outcome(tx, &day, &label, *category, excluded, 1)?;
                        }
                    }
                }
            }
            let mut covered = false;
            for (category, (consistent, conflict, unknown)) in recording_outcomes {
                let chosen = if conflict {
                    Outcome::Conflict
                } else if consistent {
                    Outcome::Consistent
                } else if unknown {
                    Outcome::Unknown
                } else {
                    continue;
                };
                bump_daily_outcome(tx, &day, &label, category, chosen, 1)?;
                covered = true;
            }
            if covered {
                bump_strategy_coverage(tx, &day, &label, 1)?;
            }
        }

        // Filter observations suppressed by existing user decisions.
        let mut kept_observations: BTreeMap<(String, String, Category), (u32, bool)> =
            BTreeMap::new();
        for (key, occurrences) in proposed {
            if project_rejections.contains(&(key.0.clone(), key.1.clone())) {
                bump(&mut skipped, "project_rejected_suppressed");
                continue;
            }
            if let Some(rule) = snapshot.find(&key.0, &key.1) {
                match rule.state.as_str() {
                    STATE_REJECTED => {
                        bump(&mut skipped, "rejected_suppressed");
                        continue;
                    }
                    STATE_DISABLED => {
                        bump(&mut skipped, "disabled_suppressed");
                        continue;
                    }
                    STATE_PAUSED => {
                        bump(&mut skipped, "paused_suppressed");
                        continue;
                    }
                    _ => {}
                }
            }
            kept_observations.insert(key, occurrences);
        }
        let mut kept_review: BTreeMap<(String, String), u32> = BTreeMap::new();
        for ((source, target), occurrences) in proposed_review {
            if project_rejections.contains(&(source.clone(), target.clone())) {
                bump(&mut skipped, "project_rejected_suppressed");
                continue;
            }
            if let Some(rule) = snapshot.find(&source, &target) {
                match rule.state.as_str() {
                    STATE_REJECTED => {
                        bump(&mut skipped, "rejected_suppressed");
                        continue;
                    }
                    STATE_DISABLED => {
                        bump(&mut skipped, "disabled_suppressed");
                        continue;
                    }
                    STATE_PAUSED => {
                        bump(&mut skipped, "paused_suppressed");
                        continue;
                    }
                    _ => {}
                }
            }
            kept_review.insert((source, target), occurrences);
        }
        let candidate_count = (kept_observations.len() + kept_review.len()) as u32;

        // Persist the commit marker first so observations/feedback satisfy FKs.
        tx.execute(
            "INSERT INTO commits(event_id, utterance_id, committed_at) VALUES (?1, ?2, ?3)",
            params![request.event_id, request.utterance_id, self.now_str],
        )
        .map_err(map_sqlite_error)?;
        let inserted_feedback = write_feedback_records(
            tx,
            &feedback_records,
            &request.utterance_id,
            &self.now_str,
            &day,
        )?;

        let mut new_positive_pairs: Vec<(String, String, Category, u32, bool)> = Vec::new();
        for ((source, target, category), (occurrences, extra_hits)) in &kept_observations {
            insert_observation(
                tx,
                source,
                target,
                &request.utterance_id,
                *category,
                *occurrences,
                *extra_hits,
                &self.now_str,
            )?;
            if let Some(rule) = snapshot.find(source, target) {
                if matches!(rule.state.as_str(), STATE_PENDING | STATE_ACTIVE) {
                    insert_evidence(
                        tx,
                        &rule.id,
                        &request.utterance_id,
                        "correction",
                        *occurrences,
                        "asr",
                        &self.now_str,
                    )?;
                    tx.execute(
                        "UPDATE rules SET updated_at = ?2 WHERE id = ?1",
                        params![rule.id, self.now_str],
                    )
                    .map_err(map_sqlite_error)?;
                }
            }
            new_positive_pairs.push((
                source.clone(),
                target.clone(),
                *category,
                *occurrences,
                *extra_hits,
            ));
        }

        // Forward pairs that reached their category review threshold.
        let mut created_rule_ids: BTreeSet<String> = BTreeSet::new();
        // Safe phrase/review-only candidates are sent to manual review on the
        // first occurrence and never enter the observation category table.
        for ((source, target), occurrences) in &kept_review {
            if validate_rule_text(source, target).is_err() {
                bump(&mut skipped, "invalid_rule");
                continue;
            }
            if let Some(rule) = snapshot.find(source, target) {
                if matches!(rule.state.as_str(), STATE_PENDING | STATE_ACTIVE) {
                    insert_evidence(
                        tx,
                        &rule.id,
                        &request.utterance_id,
                        "correction",
                        *occurrences,
                        "asr",
                        &self.now_str,
                    )?;
                    tx.execute(
                        "UPDATE rules SET updated_at = ?2 WHERE id = ?1",
                        params![rule.id, self.now_str],
                    )
                    .map_err(map_sqlite_error)?;
                }
                continue;
            }
            let id = new_rule_id();
            tx.execute(
                "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'pending', 'learned', 1, ?5, ?5)",
                params![id, SCOPE_PERSONAL, source, target, self.now_str],
            )
            .map_err(map_sqlite_error)?;
            set_experiment_policy_version(tx, &id, &policy.version)?;
            insert_evidence(
                tx,
                &id,
                &request.utterance_id,
                "correction",
                *occurrences,
                "asr",
                &self.now_str,
            )?;
            created_rule_ids.insert(id);
        }
        for (source, target, category, current_occurrences, _extra_hits) in &new_positive_pairs {
            if snapshot.find(source, target).is_some() {
                continue;
            }
            let (votes, _occurrences, _days) = pair_stats(tx, source, target, self.now)?;
            if votes < category.review_votes() {
                continue;
            }
            let id = new_rule_id();
            tx.execute(
                "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'pending', 'learned', 1, ?5, ?5)",
                params![id, SCOPE_PERSONAL, source, target, self.now_str],
            )
            .map_err(map_sqlite_error)?;
            set_experiment_policy_version(tx, &id, &policy.version)?;
            insert_evidence(
                tx,
                &id,
                &request.utterance_id,
                "correction",
                *current_occurrences,
                "asr",
                &self.now_str,
            )?;
            created_rule_ids.insert(id);
        }

        // Reverts pause the current revision and clear associated observations.
        let mut paused_count = 0u32;
        let mut paused_sources: BTreeSet<String> = BTreeSet::new();
        for (rule_id, revision, displayed, restored) in reverts {
            let Some(rule) = find_rule_by_id(tx, &rule_id)? else {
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
            if !rule_matches_completely(&rule.source, rule.match_mode, &restored)
                || rule.target != displayed
            {
                bump(&mut skipped, "invalid_revert_ref");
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
                tx,
                &rule.id,
                &request.utterance_id,
                "reverted",
                1,
                "asr",
                &self.now_str,
            )?;
            clear_experiment_and_auto(tx, &rule.id)?;
            clear_observations_for_source(tx, &rule.source)?;
            paused_sources.insert(rule.source.clone());
            paused_count += 1;
        }

        let feedback_effects = apply_feedback_rule_effects(
            tx,
            &inserted_feedback,
            &request.utterance_id,
            &self.now_str,
            &day,
            &mut skipped,
        )?;
        paused_count += feedback_effects.paused;
        let conflicts = feedback_effects.conflicts;
        for source in &feedback_effects.paused_sources {
            paused_sources.insert(source.clone());
        }
        let feedback = feedback_event_counts(&inserted_feedback);

        // Record competition markers for explicit replacements of sources that
        // are observed or newly appearing in this batch.
        let mut observed_sources: BTreeSet<String> = prior_aggregates
            .iter()
            .map(|pair| pair.source.clone())
            .collect();
        for (source, _, _, _, _) in &new_positive_pairs {
            observed_sources.insert(source.clone());
        }
        for rule in &snapshot.entries {
            if matches!(rule.state.as_str(), STATE_PENDING | STATE_ACTIVE) {
                observed_sources.insert(rule.source.clone());
            }
        }
        let mut known_obs_targets: BTreeMap<String, BTreeSet<String>> =
            prior_window_targets.clone();
        for (source, target, _, _, _) in &new_positive_pairs {
            known_obs_targets
                .entry(source.clone())
                .or_default()
                .insert(target.clone());
        }
        let mut current_event_targets: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut new_competition_targets: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (source, targets) in &feedback_effects.competition_targets {
            current_event_targets
                .entry(source.clone())
                .or_default()
                .extend(targets.iter().cloned());
            new_competition_targets
                .entry(source.clone())
                .or_default()
                .extend(targets.iter().cloned());
        }
        for (seg_idx, eval) in eval_segments.iter().enumerate() {
            let Some(eval) = eval else { continue };
            for span in &eval.spans {
                if split_linkage
                    .excluded_ranges
                    .get(&seg_idx)
                    .is_some_and(|set| {
                        set.contains(&(span.before_range.start, span.before_range.end))
                    })
                {
                    continue;
                }
                if span.protected
                    || span.feedback
                    || span.from.is_empty()
                    || span.to.is_empty()
                    || span.from == span.to
                {
                    continue;
                }
                if !observed_sources.contains(&span.from) {
                    continue;
                }
                current_event_targets
                    .entry(span.from.clone())
                    .or_default()
                    .insert(span.to.clone());
                let already_known = known_obs_targets
                    .get(&span.from)
                    .map(|set| set.contains(&span.to))
                    .unwrap_or(false);
                if !already_known {
                    insert_competition(
                        tx,
                        &span.from,
                        &span.to,
                        &request.utterance_id,
                        &self.now_str,
                        &day,
                    )?;
                    new_competition_targets
                        .entry(span.from.clone())
                        .or_default()
                        .insert(span.to.clone());
                }
            }
        }
        for (source, target, _, _, _) in &new_positive_pairs {
            current_event_targets
                .entry(source.clone())
                .or_default()
                .insert(target.clone());
        }
        let mut window_targets = known_obs_targets.clone();
        for (source, targets) in &prior_competitions {
            window_targets
                .entry(source.clone())
                .or_default()
                .extend(targets.iter().cloned());
        }
        for (source, targets) in &new_competition_targets {
            window_targets
                .entry(source.clone())
                .or_default()
                .extend(targets.iter().cloned());
        }
        for (source, targets) in &current_event_targets {
            window_targets
                .entry(source.clone())
                .or_default()
                .extend(targets.iter().cloned());
        }

        // Auto-active rules facing a new competing target pause and clear
        // observations. Manually confirmed rules keep exact-revert semantics.
        if policy.mode == MODE_AUTO {
            let fresh = load_rules_snapshot(tx)?;
            for rule in fresh
                .entries
                .iter()
                .filter(|rule| rule.state == STATE_ACTIVE && rule.is_auto_at_current_revision())
            {
                let conflict = current_event_targets
                    .get(&rule.source)
                    .map(|targets| targets.iter().any(|target| target != &rule.target))
                    .unwrap_or(false);
                if !conflict {
                    continue;
                }
                let new_revision = rule.revision + 1;
                let changed = tx
                    .execute(
                        "UPDATE rules
                         SET state = 'paused', revision = ?2, updated_at = ?3
                         WHERE id = ?1 AND state = 'active' AND revision = ?4",
                        params![
                            rule.id,
                            new_revision as i64,
                            self.now_str,
                            rule.revision as i64
                        ],
                    )
                    .map_err(map_sqlite_error)?;
                if changed == 0 {
                    continue;
                }
                insert_evidence(
                    tx,
                    &rule.id,
                    &request.utterance_id,
                    "paused",
                    1,
                    "asr",
                    &self.now_str,
                )?;
                clear_experiment_and_auto(tx, &rule.id)?;
                clear_observations_for_source(tx, &rule.source)?;
                paused_sources.insert(rule.source.clone());
                paused_count += 1;
                bump(&mut skipped, "auto_competition_paused");
            }
        }

        // Promotion requires the pending rule to predate this event and this
        // event to add new positive evidence.
        if policy.mode == MODE_AUTO
            && policy.version == CURRENT_POLICY_VERSION
            && policy.auto_confirmed_version.as_deref() == Some(CURRENT_POLICY_VERSION)
        {
            for (source, target, category, _occurrences, extra_hits) in &new_positive_pairs {
                if paused_sources.contains(source) {
                    continue;
                }
                let Some(rule) = find_rule_by_key(tx, SCOPE_PERSONAL, source, target)? else {
                    continue;
                };
                if created_rule_ids.contains(&rule.id) {
                    continue;
                }
                if rule.state != STATE_PENDING || rule.origin != ORIGIN_LEARNED {
                    continue;
                }
                let experiment_version = snapshot
                    .find(source, target)
                    .and_then(|entry| entry.experiment_policy_version.as_deref());
                if experiment_version != Some(CURRENT_POLICY_VERSION) {
                    continue;
                }
                if *extra_hits || pair_has_extra_hits(tx, source, target, self.now)? {
                    bump(&mut skipped, "extra_hits_review_only");
                    continue;
                }
                let Some((need_votes, need_days)) = category.auto_threshold() else {
                    bump(&mut skipped, "auto_forbidden_category");
                    continue;
                };
                let confirmed = snapshot.target_confirmed(target);
                if !target_eligible(*category, target, confirmed) {
                    bump(&mut skipped, "auto_blocked_target");
                    continue;
                }
                let qualified = prior_qualifications
                    .get(category)
                    .map(|stats| stats.qualified)
                    .unwrap_or(false);
                if !qualified {
                    bump(&mut skipped, "category_not_qualified");
                    continue;
                }
                let (votes, _occurrences, days) = pair_stats(tx, source, target, self.now)?;
                if votes < need_votes || days < need_days {
                    continue;
                }
                let active_other: Option<String> = tx
                    .query_row(
                        "SELECT id FROM rules
                         WHERE scope = ?1 AND source = ?2 AND state = 'active' AND id <> ?3
                         LIMIT 1",
                        params![SCOPE_PERSONAL, source, rule.id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(map_sqlite_error)?;
                if active_other.is_some() {
                    bump(&mut skipped, "active_conflict");
                    continue;
                }
                if window_targets
                    .get(source)
                    .map(|targets| targets.iter().any(|t| t != target))
                    .unwrap_or(false)
                {
                    bump(&mut skipped, "competing_target");
                    continue;
                }
                let new_revision = rule.revision + 1;
                tx.execute(
                    "UPDATE rules
                     SET state = 'active', revision = ?2, updated_at = ?3
                     WHERE id = ?1 AND state = 'pending' AND revision = ?4",
                    params![
                        rule.id,
                        new_revision as i64,
                        self.now_str,
                        rule.revision as i64
                    ],
                )
                .map_err(map_sqlite_error)?;
                set_auto_attribution(tx, &rule.id, CURRENT_POLICY_VERSION, new_revision)?;
                bump_telemetry(tx, &day, &policy.version, "auto_promotions", 1)?;
            }
        }

        for (reason, count) in &skipped {
            bump_skip_daily(tx, &day, &policy.version, reason, *count)?;
        }
        bump_telemetry(tx, &day, &policy.version, "valid_recordings", 1)?;
        cleanup_in_tx(tx, self.now)?;

        Ok(LearnOutcome {
            duplicate: false,
            stale_generation: false,
            stale_event: false,
            candidates: candidate_count,
            paused: paused_count,
            conflicts,
            feedback,
            skipped,
            guard_hints,
            rule_suggestions,
            split_suggestions: split_linkage.suggestions.clone(),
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
                match_mode: rule.match_mode,
            })
            .collect();
        Ok(ExportDocument {
            v: PROTOCOL_VERSION,
            kind: EXPORT_KIND.to_string(),
            exported_at: self.now_str.clone(),
            rules,
        })
    }

    /// Export deduplicated, explicitly confirmed active target terms for ASR
    /// hotword use. Wrong forms, counts, evidence and history never leave the
    /// database; ordering is independent votes desc, recent use desc, term asc.
    pub fn export_hotwords(&self) -> Result<HotwordExport, StorageError> {
        let cutoff = cutoff_time(self.now, crate::db::RETENTION_DAYS);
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
        let mut aggregates: BTreeMap<String, (u64, String)> = BTreeMap::new();
        for row in rows {
            let (rule_id, source, target, revision, updated_at, confirmed_revision) =
                row.map_err(map_sqlite_error)?;
            if confirmed_revision != Some(revision) {
                continue;
            }
            if target.is_empty() || target.contains('\n') || target.contains('\r') {
                continue;
            }
            let votes: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM observations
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
            let last_used = [Some(updated_at), last_observation, last_evidence]
                .into_iter()
                .flatten()
                .max()
                .unwrap_or_default();
            let entry = aggregates.entry(target).or_insert((0, String::new()));
            entry.0 += votes.max(0) as u64;
            if last_used > entry.1 {
                entry.1 = last_used;
            }
        }
        let mut entries: Vec<(String, u64, String)> = aggregates
            .into_iter()
            .map(|(target, (votes, last_used))| (target, votes, last_used))
            .collect();
        entries.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.0.cmp(&b.0))
        });
        Ok(HotwordExport {
            targets: entries.into_iter().map(|(target, _, _)| target).collect(),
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
        let plan = plan_import(conn, document)?;
        let to_import = plan.unique_new.len();
        let mut imported = 0usize;
        if let Some(tx) = tx {
            imported = insert_import_rules(&tx, &plan.unique_new, &self.now_str)?;
            tx.commit().map_err(map_sqlite_error)?;
        }

        Ok(ImportReport {
            applied: apply,
            total: document.rules.len(),
            valid: document.rules.len(),
            to_import,
            imported,
            duplicates: plan.duplicates,
            conflicts: plan.conflicts,
        })
    }
}

struct ImportPlan {
    duplicates: Vec<ImportIssue>,
    conflicts: Vec<ImportIssue>,
    unique_new: Vec<ExportRule>,
}

fn plan_import(conn: &Connection, document: &ExportDocument) -> Result<ImportPlan, StorageError> {
    let mut duplicates = Vec::new();
    let mut conflicts = Vec::new();
    let mut seen: std::collections::BTreeSet<(String, String, String)> =
        std::collections::BTreeSet::new();
    let mut unique_new: Vec<ExportRule> = Vec::new();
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
                line: None,
            });
            continue;
        }
        if let Some(existing) = find_rule_by_key(conn, &rule.scope, &rule.source, &rule.target)? {
            duplicates.push(ImportIssue {
                source: rule.source.clone(),
                target: rule.target.clone(),
                reason: "already_exists".to_string(),
                existing_id: Some(existing.id),
                existing_target: Some(existing.target),
                existing_state: Some(existing.state),
                line: None,
            });
            continue;
        }
        for existing in find_source_conflicts(conn, &rule.scope, &rule.source)? {
            conflicts.push(ImportIssue {
                source: rule.source.clone(),
                target: rule.target.clone(),
                reason: format!("{}_conflict", existing.state),
                existing_id: Some(existing.id),
                existing_target: Some(existing.target),
                existing_state: Some(existing.state),
                line: None,
            });
        }
        unique_new.push(rule.clone());
    }
    Ok(ImportPlan {
        duplicates,
        conflicts,
        unique_new,
    })
}

fn insert_import_rules(
    tx: &Transaction<'_>,
    rules: &[ExportRule],
    now_str: &str,
) -> Result<usize, StorageError> {
    let mut imported = 0usize;
    for rule in rules {
        let id = new_rule_id();
        tx.execute(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at, match_mode)
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7, ?7, ?8)",
            params![
                id,
                SCOPE_PERSONAL,
                rule.source,
                rule.target,
                ORIGIN_IMPORTED,
                rule.revision.max(1) as i64,
                now_str,
                rule.match_mode.as_str(),
            ],
        )
        .map_err(map_sqlite_error)?;
        imported += 1;
    }
    Ok(imported)
}

fn import_issue_fingerprint(prefix: &str, issues: &[ImportIssue]) -> String {
    let rendered: Vec<String> = issues
        .iter()
        .map(|issue| {
            format!(
                "{}|{}|{}|{}|{}|{}|{}",
                prefix,
                issue.reason,
                issue.source,
                issue.target,
                issue.existing_id.as_deref().unwrap_or(""),
                issue.existing_target.as_deref().unwrap_or(""),
                issue.line.map(|v| v.to_string()).unwrap_or_default()
            )
        })
        .collect();
    let refs: Vec<&str> = rendered.iter().map(String::as_str).collect();
    crate::dictionary::hash_hex(&refs)
}

fn csv_import_token(
    generation: &str,
    total: usize,
    content_fingerprint: &str,
    invalid: &[ImportIssue],
    duplicates: &[ImportIssue],
    conflicts: &[ImportIssue],
) -> String {
    let parts = [
        "csv-import-preview-v1".to_string(),
        generation.to_string(),
        total.to_string(),
        content_fingerprint.to_string(),
        import_issue_fingerprint("invalid", invalid),
        import_issue_fingerprint("duplicate", duplicates),
        import_issue_fingerprint("conflict", conflicts),
    ];
    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    format!("itok-{}", crate::dictionary::hash_hex(&refs))
}

#[allow(clippy::too_many_arguments)]
fn build_csv_preview(
    conn: &Connection,
    generation: &str,
    document: &ExportDocument,
    total: usize,
    content_fingerprint: &str,
    parse_invalid: &[ImportIssue],
    parse_duplicates: &[ImportIssue],
    applied: bool,
    imported: usize,
) -> Result<CsvImportPreview, StorageError> {
    validate_export(document)?;
    let plan = plan_import(conn, document)?;
    let mut duplicates = parse_duplicates.to_vec();
    duplicates.extend(plan.duplicates);
    let invalid = parse_invalid.to_vec();
    let conflicts = plan.conflicts;
    let token = csv_import_token(
        generation,
        total,
        content_fingerprint,
        &invalid,
        &duplicates,
        &conflicts,
    );
    Ok(CsvImportPreview {
        applied,
        total,
        valid: document.rules.len(),
        to_import: plan.unique_new.len(),
        imported,
        duplicates,
        conflicts,
        invalid,
        preview_token: token,
    })
}

impl ReadOnlyStore {
    pub fn import_preview_csv(
        &self,
        document: &ExportDocument,
        total: usize,
        content_fingerprint: &str,
        parse_invalid: &[ImportIssue],
        parse_duplicates: &[ImportIssue],
    ) -> Result<CsvImportPreview, StorageError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(map_sqlite_error)?;
        let preview = build_csv_preview(
            &tx,
            &self.generation,
            document,
            total,
            content_fingerprint,
            parse_invalid,
            parse_duplicates,
            false,
            0,
        )?;
        tx.commit().map_err(map_sqlite_error)?;
        Ok(preview)
    }
}

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub fn import_apply_csv(
        &self,
        document: &ExportDocument,
        total: usize,
        content_fingerprint: &str,
        parse_invalid: &[ImportIssue],
        parse_duplicates: &[ImportIssue],
        preview_token: &str,
    ) -> Result<CsvImportPreview, StorageError> {
        validate_export(document)?;
        let tx = begin_immediate(&self.conn)?;
        let generation: String = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'db_generation'",
                [],
                |row| row.get(0),
            )
            .map_err(map_sqlite_error)?;
        let preview = build_csv_preview(
            &tx,
            &generation,
            document,
            total,
            content_fingerprint,
            parse_invalid,
            parse_duplicates,
            true,
            0,
        )?;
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
        let plan = plan_import(&tx, document)?;
        let imported = insert_import_rules(&tx, &plan.unique_new, &self.now_str)?;
        tx.commit().map_err(map_sqlite_error)?;
        let mut result = preview;
        result.to_import = plan.unique_new.len();
        result.imported = imported;
        Ok(result)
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
        if validate_match_mode_source(&rule.source, &rule.target, rule.match_mode).is_err() {
            return Err(StorageError::InvalidExport("invalid_match_mode_source"));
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

#[derive(Debug, Clone)]
struct EvalSpan {
    before_range: ByteRange,
    from: String,
    to: String,
    protected: bool,
    feedback: bool,
    overturned: bool,
}

#[derive(Debug, Clone)]
struct EvalSegment {
    before: String,
    applied_ranges: Vec<ByteRange>,
    spans: Vec<EvalSpan>,
}

fn applied_coordinates_valid(before: &str, applied: &AppliedRef) -> bool {
    if applied.from.is_empty() || applied.to.is_empty() {
        return false;
    }
    let display = applied.display_bytes;
    if display.start > display.end || display.end > before.len() {
        return false;
    }
    if !before.is_char_boundary(display.start) || !before.is_char_boundary(display.end) {
        return false;
    }
    before.get(display.as_range()) == Some(applied.to.as_str())
}

fn ranges_conflict(a: ByteRange, b: ByteRange) -> bool {
    if a.is_empty() && b.is_empty() {
        a.start == b.start
    } else if a.is_empty() {
        b.start <= a.start && a.start <= b.end
    } else if b.is_empty() {
        a.start <= b.start && b.start <= a.end
    } else {
        a.overlaps(b)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FeedbackRecord {
    occurrence_id: String,
    rule_id: String,
    revision: u64,
    source: String,
    target: String,
    display: ByteRange,
    outcome: &'static str,
    changed_target: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct FeedbackEffects {
    paused: u32,
    conflicts: u32,
    paused_sources: BTreeSet<String>,
    competition_targets: BTreeMap<String, BTreeSet<String>>,
}

fn feedback_event_counts(records: &[FeedbackRecord]) -> FeedbackEventCounts {
    let mut counts = FeedbackEventCounts::default();
    for record in records {
        match record.outcome {
            "kept" => counts.kept += 1,
            "reverted" => counts.reverted += 1,
            "competing" => counts.competing += 1,
            _ => counts.unknown += 1,
        }
    }
    counts
}

fn valid_feedback_ref(before: &str, app: &AppliedRef) -> bool {
    if app.occurrence_id.is_empty()
        || app.occurrence_id.len() > 256
        || app.rule_id.is_empty()
        || app.rule_id.len() > 256
    {
        return false;
    }
    if app.from.is_empty() || app.to.is_empty() || app.from == app.to {
        return false;
    }
    if app.source_bytes.start > app.source_bytes.end
        || app.source_bytes.end > memory_core::model::MAX_SIDE_BYTES
    {
        return false;
    }
    let display = app.display_bytes;
    if display.start > display.end || display.end > before.len() {
        return false;
    }
    if !before.is_char_boundary(display.start) || !before.is_char_boundary(display.end) {
        return false;
    }
    before.get(display.as_range()) == Some(app.to.as_str())
}

fn map_range_through_changes(
    range: ByteRange,
    changes: &[memory_core::RawChange],
) -> Option<ByteRange> {
    if range.is_empty() {
        return None;
    }
    let mut delta: isize = 0;
    for change in changes {
        let before = change.before_bytes;
        let after_len = change.after_bytes.len() as isize;
        let before_len = before.len() as isize;
        if before.is_empty() {
            if before.start > range.start && before.start < range.end {
                return None;
            }
            if before.start <= range.start {
                delta += after_len;
            }
            continue;
        }
        if before.overlaps(range) {
            return None;
        }
        if before.end <= range.start {
            delta += after_len - before_len;
        }
    }
    let start = (range.start as isize).checked_add(delta)?;
    if start < 0 {
        return None;
    }
    Some(ByteRange::new(start as usize, start as usize + range.len()))
}

fn map_start_through_changes(position: usize, changes: &[memory_core::RawChange]) -> Option<usize> {
    let mut delta: isize = 0;
    for change in changes {
        let before = change.before_bytes;
        let after_len = change.after_bytes.len() as isize;
        let before_len = before.len() as isize;
        if before.is_empty() {
            if before.start < position {
                delta += after_len;
            }
            continue;
        }
        if before.end <= position {
            delta += after_len - before_len;
        } else if before.start < position {
            return None;
        }
    }
    let mapped = (position as isize).checked_add(delta)?;
    (mapped >= 0).then_some(mapped as usize)
}

pub(crate) fn occurrence_survives(
    start_text: &str,
    start_range: ByteRange,
    later_segments: &[LearnSegment],
    token: &str,
) -> Result<bool, StorageError> {
    if token.is_empty() || start_text.get(start_range.as_range()) != Some(token) {
        return Ok(false);
    }
    let mut text = start_text.to_string();
    let mut range = start_range;
    for later in later_segments {
        if text == later.after {
            continue;
        }
        let detailed = analyze_detailed(&text, &later.after, &[])?;
        let Some(next) = map_range_through_changes(range, &detailed.analysis.raw_changes) else {
            return Ok(false);
        };
        if later.after.get(next.as_range()) != Some(token) {
            return Ok(false);
        }
        range = next;
        text = later.after.clone();
    }
    Ok(text.get(range.as_range()) == Some(token))
}

fn feedback_change_overlaps_display(change: &memory_core::RawChange, display: ByteRange) -> bool {
    if change.before_bytes.is_empty() {
        display.start < change.before_bytes.start && change.before_bytes.start < display.end
    } else {
        change.before_bytes.overlaps(display)
    }
}

/// Reconstruct the text that replaced the whole applied display range when
/// every overlapping raw change is contained inside it. Returns `None` when an
/// edit extends outside the applied occurrence (alignment unclear).
fn reconstruct_feedback_display(
    before: &str,
    detailed: &memory_core::DetailedAnalysis,
    display: ByteRange,
) -> Option<String> {
    let slice = before.get(display.as_range())?;
    let mut changes: Vec<&memory_core::RawChange> = detailed
        .analysis
        .raw_changes
        .iter()
        .filter(|change| feedback_change_overlaps_display(change, display))
        .collect();
    if changes.is_empty() {
        return Some(slice.to_string());
    }
    changes.sort_by_key(|change| change.before_bytes.start);
    let mut rebuilt = String::new();
    let mut cursor = display.start;
    for change in changes {
        if !display.contains_range(change.before_bytes)
            || change.before_bytes.start < cursor
            || change.before_bytes.end > display.end
        {
            return None;
        }
        rebuilt.push_str(before.get(cursor..change.before_bytes.start)?);
        rebuilt.push_str(&change.to);
        cursor = change.before_bytes.end;
    }
    rebuilt.push_str(before.get(cursor..display.end)?);
    Some(rebuilt)
}

fn classify_feedback_outcome(
    app: &AppliedRef,
    before: &str,
    after_text: &str,
    detailed: &memory_core::DetailedAnalysis,
    before_spans: &[memory_core::ProtectedSpan],
    after_spans: &[memory_core::ProtectedSpan],
    later_segments: &[LearnSegment],
) -> Result<(&'static str, Option<String>), StorageError> {
    let display = app.display_bytes;
    let mut reverted_range = None;
    for (idx, decision) in detailed.analysis.decisions.iter().enumerate() {
        if decision.kind == DecisionKind::Reverted
            && decision.rule_id.as_deref() == Some(app.rule_id.as_str())
            && decision.revision == Some(app.revision)
        {
            let range = detailed
                .ranges
                .get(idx)
                .map(|range| range.before)
                .unwrap_or_default();
            if range == display || range.overlaps(display) {
                reverted_range = detailed.ranges.get(idx).map(|range| range.after);
                break;
            }
        }
    }
    if let Some(after_range) = reverted_range {
        let survived = occurrence_survives(after_text, after_range, later_segments, &app.from)?;
        if !survived {
            return Ok(("unknown", None));
        }
        return Ok(("reverted", None));
    }

    let overlaps: Vec<&memory_core::RawChange> = detailed
        .analysis
        .raw_changes
        .iter()
        .filter(|change| feedback_change_overlaps_display(change, display))
        .collect();

    if overlaps.is_empty() {
        let Some(after_range) = map_range_through_changes(display, &detailed.analysis.raw_changes)
        else {
            return Ok(("unknown", None));
        };
        if !occurrence_survives(after_text, after_range, later_segments, &app.to)? {
            return Ok(("unknown", None));
        }
        return Ok(("kept", None));
    }

    // A change inside a protected context is never trusted as competition or
    // retention evidence.
    if overlaps.iter().any(|change| {
        protected_reason_for_ranges(
            before_spans,
            after_spans,
            change.before_bytes,
            change.after_bytes,
        )
        .is_some()
    }) {
        return Ok(("unknown", None));
    }

    let Some(rebuilt) = reconstruct_feedback_display(before, detailed, display) else {
        return Ok(("unknown", None));
    };
    if rebuilt.is_empty() {
        // Deleting the applied output (or the whole sentence) is unknown.
        return Ok(("unknown", None));
    }
    let Some(after_start) =
        map_start_through_changes(display.start, &detailed.analysis.raw_changes)
    else {
        return Ok(("unknown", None));
    };
    let rebuilt_range = ByteRange::new(after_start, after_start + rebuilt.len());
    if after_text.get(rebuilt_range.as_range()) != Some(rebuilt.as_str()) {
        return Ok(("unknown", None));
    }
    if rebuilt == app.to {
        if !occurrence_survives(after_text, rebuilt_range, later_segments, &app.to)? {
            return Ok(("unknown", None));
        }
        return Ok(("kept", None));
    }
    if rebuilt == app.from {
        // Exact revert that did not qualify as a unique Reverted decision
        // (duplicate context) is unknown, never a competing target.
        return Ok(("unknown", None));
    }
    // A partial truncation/prefix edit (`Neovim -> Neo`) is alignment
    // unclear; an explicit different word/term is a competition.
    if app.to.starts_with(&rebuilt) || rebuilt.starts_with(&app.to) {
        return Ok(("unknown", None));
    }
    if !occurrence_survives(after_text, rebuilt_range, later_segments, &rebuilt)? {
        return Ok(("unknown", None));
    }
    Ok(("competing", Some(rebuilt)))
}

/// Validate, deduplicate, and classify applied references from one learn
/// request against the pre-event rule snapshot. No writes happen here.
fn collect_feedback_records(
    tx: &Transaction<'_>,
    request: &LearnRequest,
    _now_str: &str,
) -> Result<Vec<FeedbackRecord>, StorageError> {
    let snapshot = load_rules_snapshot(tx)?;
    let mut seen: BTreeSet<(String, String, u64, usize, usize)> = BTreeSet::new();
    let mut records = Vec::new();

    for (seg_idx, segment) in request.segments.iter().enumerate() {
        if segment.stage != "asr" || segment.applied.is_empty() {
            continue;
        }
        let detailed = analyze_detailed(&segment.before, &segment.after, &segment.applied)?;
        let before_spans = find_protected_spans(&segment.before);
        let after_spans = find_protected_spans(&segment.after);
        let later_segments = &request.segments[seg_idx + 1..];
        for app in &segment.applied {
            if !valid_feedback_ref(&segment.before, app) {
                continue;
            }
            let Some(rule) = snapshot
                .entries
                .iter()
                .find(|entry| entry.id == app.rule_id)
            else {
                // Stale/deleted rule reference is excluded.
                continue;
            };
            if rule.state != STATE_ACTIVE
                || rule.revision != app.revision
                || !rule_matches_completely(&rule.source, rule.match_mode, &app.from)
                || rule.target != app.to
            {
                // Old revision or non-active rule: never affects the current
                // rule version and does not add feedback counts.
                continue;
            }
            let key = (
                app.occurrence_id.clone(),
                app.rule_id.clone(),
                app.revision,
                app.display_bytes.start,
                app.display_bytes.end,
            );
            if !seen.insert(key.clone()) {
                continue;
            }
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(
                       SELECT 1 FROM feedback_occurrences
                       WHERE utterance_id = ?1 AND occurrence_id = ?2 AND rule_id = ?3
                         AND revision = ?4 AND display_start = ?5 AND display_end = ?6
                     )",
                    params![
                        request.utterance_id,
                        app.occurrence_id,
                        app.rule_id,
                        app.revision as i64,
                        app.display_bytes.start as i64,
                        app.display_bytes.end as i64
                    ],
                    |row| row.get(0),
                )
                .map_err(map_sqlite_error)?;
            if exists {
                continue;
            }
            let (outcome, changed_target) = classify_feedback_outcome(
                app,
                &segment.before,
                &segment.after,
                &detailed,
                &before_spans,
                &after_spans,
                later_segments,
            )?;
            records.push(FeedbackRecord {
                occurrence_id: app.occurrence_id.clone(),
                rule_id: app.rule_id.clone(),
                revision: app.revision,
                source: rule.source.clone(),
                target: rule.target.clone(),
                display: app.display_bytes,
                outcome,
                changed_target,
            });
        }
    }
    Ok(records)
}

fn write_feedback_records(
    tx: &Transaction<'_>,
    records: &[FeedbackRecord],
    utterance_id: &str,
    now_str: &str,
    day: &str,
) -> Result<Vec<FeedbackRecord>, StorageError> {
    let mut inserted = Vec::new();
    for record in records {
        let changed = tx
            .execute(
                "INSERT OR IGNORE INTO feedback_occurrences(
                   occurrence_id, rule_id, revision, source, target,
                   display_start, display_end, utterance_id, outcome, received_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    record.occurrence_id,
                    record.rule_id,
                    record.revision as i64,
                    record.source,
                    record.target,
                    record.display.start as i64,
                    record.display.end as i64,
                    utterance_id,
                    record.outcome,
                    now_str
                ],
            )
            .map_err(map_sqlite_error)?;
        if changed == 0 {
            continue;
        }
        tx.execute(
            "INSERT INTO feedback_daily(day, rule_id, revision, source, target, outcome, count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)
             ON CONFLICT(day, rule_id, revision, source, target, outcome)
             DO UPDATE SET count = count + 1",
            params![
                day,
                record.rule_id,
                record.revision as i64,
                record.source,
                record.target,
                record.outcome
            ],
        )
        .map_err(map_sqlite_error)?;
        inserted.push(record.clone());
    }
    Ok(inserted)
}

fn rule_is_auto_at_revision(
    conn: &Connection,
    rule_id: &str,
    revision: u64,
) -> Result<bool, StorageError> {
    let row: Option<(Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT auto_policy_version, auto_revision FROM rule_meta WHERE rule_id = ?1",
            [rule_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(map_sqlite_error)?;
    Ok(matches!(
        row,
        Some((Some(version), Some(rev))) if !version.is_empty() && rev as u64 == revision
    ))
}

fn apply_feedback_rule_effects(
    tx: &Transaction<'_>,
    inserted: &[FeedbackRecord],
    utterance_id: &str,
    now_str: &str,
    day: &str,
    skipped: &mut BTreeMap<String, u32>,
) -> Result<FeedbackEffects, StorageError> {
    let mut effects = FeedbackEffects::default();
    for record in inserted.iter().filter(|r| r.outcome == "competing") {
        let Some(changed_target) = record.changed_target.as_ref() else {
            continue;
        };
        if changed_target.is_empty() || changed_target == &record.target {
            continue;
        }
        // Competition is attributed to the original source, never to the
        // automatically produced target as a new human source.
        insert_competition(
            tx,
            &record.source,
            changed_target,
            utterance_id,
            now_str,
            day,
        )?;
        effects
            .competition_targets
            .entry(record.source.clone())
            .or_default()
            .insert(changed_target.clone());

        let Some(rule) = find_rule_by_id(tx, &record.rule_id)? else {
            continue;
        };
        if rule.state != STATE_ACTIVE || rule.revision != record.revision {
            continue;
        }
        if rule_is_auto_at_revision(tx, &rule.id, rule.revision)? {
            let new_revision = rule.revision + 1;
            let changed = tx
                .execute(
                    "UPDATE rules
                     SET state = 'paused', revision = ?2, updated_at = ?3
                     WHERE id = ?1 AND state = 'active' AND revision = ?4",
                    params![rule.id, new_revision as i64, now_str, rule.revision as i64],
                )
                .map_err(map_sqlite_error)?;
            if changed == 0 {
                continue;
            }
            insert_evidence(tx, &rule.id, utterance_id, "paused", 1, "asr", now_str)?;
            clear_experiment_and_auto(tx, &rule.id)?;
            clear_observations_for_source(tx, &rule.source)?;
            effects.paused_sources.insert(rule.source.clone());
            effects.paused += 1;
            bump(skipped, "auto_competition_paused");
        } else {
            effects.conflicts += 1;
            bump(skipped, "manual_rule_conflict");
        }
    }
    Ok(effects)
}

fn cleanup_in_tx(conn: &Connection, now: OffsetDateTime) -> Result<CleanupReport, StorageError> {
    let cutoff = cutoff_time(now, crate::db::RETENTION_DAYS);
    let date_cutoff = crate::db::date_cutoff(now, crate::db::RETENTION_DAYS);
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
    let removed_observations = conn
        .execute("DELETE FROM observations WHERE received_at < ?1", [&cutoff])
        .map_err(map_sqlite_error)?;
    let removed_competitions = conn
        .execute("DELETE FROM competitions WHERE created_at < ?1", [&cutoff])
        .map_err(map_sqlite_error)?;
    let removed_feedback_occurrences = conn
        .execute(
            "DELETE FROM feedback_occurrences WHERE received_at < ?1",
            [&cutoff],
        )
        .map_err(map_sqlite_error)?;
    let removed_feedback_daily = conn
        .execute("DELETE FROM feedback_daily WHERE day < ?1", [&date_cutoff])
        .map_err(map_sqlite_error)?;
    let removed_feedback = removed_feedback_occurrences + removed_feedback_daily;
    let removed_commits = conn
        .execute(
            "DELETE FROM commits
             WHERE committed_at < ?1
               AND utterance_id NOT IN (SELECT utterance_id FROM evidence)
               AND utterance_id NOT IN (SELECT utterance_id FROM observations)
               AND utterance_id NOT IN (SELECT utterance_id FROM feedback_occurrences)",
            [&cutoff],
        )
        .map_err(map_sqlite_error)?;
    conn.execute("DELETE FROM daily_stats WHERE day < ?1", [&date_cutoff])
        .map_err(map_sqlite_error)?;
    conn.execute(
        "DELETE FROM strategy_coverage WHERE day < ?1",
        [&date_cutoff],
    )
    .map_err(map_sqlite_error)?;
    conn.execute("DELETE FROM skip_daily WHERE day < ?1", [&date_cutoff])
        .map_err(map_sqlite_error)?;
    conn.execute("DELETE FROM telemetry_daily WHERE day < ?1", [&date_cutoff])
        .map_err(map_sqlite_error)?;
    Ok(CleanupReport {
        removed_pending,
        removed_evidence,
        removed_observations,
        removed_competitions,
        removed_feedback,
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

fn load_learn_project_rejections(
    conn: &Connection,
    options: &LearnOptions,
) -> Result<BTreeSet<(String, String)>, StorageError> {
    let Some(project_id) = options.project_id.as_deref() else {
        return Ok(BTreeSet::new());
    };
    crate::project::validate_project_id(project_id)?;
    let exists: Option<i64> = conn
        .query_row(
            "SELECT revision FROM projects WHERE project_id = ?1",
            [project_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sqlite_error)?;
    if exists.is_none() {
        return Err(StorageError::NotFound);
    }
    let mut stmt = conn
        .prepare("SELECT source, target FROM project_rejections WHERE project_id = ?1")
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map([project_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(map_sqlite_error)?;
    let mut out = BTreeSet::new();
    for row in rows {
        out.insert(row.map_err(map_sqlite_error)?);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReviewConflict {
    pub rule_id: String,
    pub source: String,
    pub target: String,
    pub state: String,
    pub revision: u64,
    pub match_mode: MatchMode,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReviewAlias {
    pub id: String,
    pub scope: String,
    pub source: String,
    pub target: String,
    pub state: String,
    pub origin: String,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
    pub match_mode: MatchMode,
    pub recommended_match_mode: MatchMode,
    pub recommendation_reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommendation_risk: Option<String>,
    pub coverage_examples: Vec<String>,
    pub not_covered_examples: Vec<String>,
    pub conflicts: Vec<ReviewConflict>,
    pub votes: u32,
    pub occurrences: u32,
    pub days: u32,
    pub evidence_count: u64,
    pub feedback: crate::experiment::FeedbackTotals,
    pub risk: bool,
    pub risk_reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReviewTermGroup {
    pub target: String,
    pub risk: bool,
    pub aliases: Vec<ReviewAlias>,
    pub total_votes: u32,
    pub total_occurrences: u32,
    pub max_days: u32,
}
