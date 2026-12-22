use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;
use time::OffsetDateTime;

use memory_core::features::{extract_pair_features, is_technical_target, Category, FeatureDetails};
use memory_core::policy::{
    meets_threshold, qualification_from_counts, strategy_labels, Outcome, QualificationStats,
    Strategy, CURRENT_POLICY_VERSION,
};

use crate::db::{cutoff_time, date_cutoff, format_date, map_sqlite_error, RETENTION_DAYS};
use crate::error::StorageError;

pub const MODE_LEGACY: &str = "legacy";
pub const MODE_SHADOW: &str = "shadow";
pub const MODE_AUTO: &str = "auto";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PolicyState {
    pub mode: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_confirmed_version: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowInfo {
    pub days: i64,
    pub start_date: String,
    pub end_date: String,
    pub start_time: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatsReport {
    pub policy: PolicyState,
    pub window: WindowInfo,
    pub recordings: u64,
    pub skipped: BTreeMap<String, u64>,
    pub observations: ObservationTotals,
    pub feedback: FeedbackTotals,
    pub qualifications: Vec<CategoryQualification>,
    pub rules: RuleCounts,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FeedbackTotals {
    pub kept: u64,
    pub reverted: u64,
    pub competing: u64,
    pub unknown: u64,
    pub attributable: u64,
    pub samples: u64,
    pub explicit_negative_rate: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryQualification {
    pub category: String,
    pub qualified: bool,
    pub decided: u64,
    pub consistent: u64,
    pub conflict: u64,
    pub unknown: u64,
    pub consistent_ratio: Option<f64>,
    pub consistent_ci_lower: Option<f64>,
    pub consistent_ci_upper: Option<f64>,
    pub unknown_ratio: Option<f64>,
    pub unknown_ci_lower: Option<f64>,
    pub unknown_ci_upper: Option<f64>,
    pub samples: u64,
    pub blockers: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObservationTotals {
    pub votes: u64,
    pub occurrences: u64,
    pub pairs: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleCounts {
    pub pending: u64,
    pub active: u64,
    pub paused: u64,
    pub rejected: u64,
    pub disabled: u64,
    pub auto_active: u64,
    pub confirmed_active: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObservationRecord {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub category: String,
    pub votes: u32,
    pub occurrences: u32,
    pub days: u32,
    pub state: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObservationsReport {
    pub window: WindowInfo,
    pub show_words: bool,
    pub observations: Vec<ObservationRecord>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ExcludedBreakdown {
    pub applied: u64,
    pub protected: u64,
    pub overturned: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CategoryEvaluation {
    pub category: String,
    pub consistent: u64,
    pub conflict: u64,
    pub unknown: u64,
    pub decided: u64,
    pub coverage: u64,
    pub coverage_ratio: Option<f64>,
    pub excluded: u64,
    pub excluded_breakdown: ExcludedBreakdown,
    pub conflict_ratio: Option<f64>,
    pub unknown_ratio: Option<f64>,
    pub consistent_ratio: Option<f64>,
    pub consistent_ci_lower: Option<f64>,
    pub consistent_ci_upper: Option<f64>,
    pub unknown_ci_lower: Option<f64>,
    pub unknown_ci_upper: Option<f64>,
    pub qualified: bool,
    pub blockers: Vec<String>,
    pub samples: u64,
    pub observation_votes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StrategyEvaluation {
    pub strategy: String,
    pub active: bool,
    pub decided: u64,
    pub consistent: u64,
    pub conflict: u64,
    pub unknown: u64,
    pub coverage: u64,
    pub coverage_ratio: Option<f64>,
    pub excluded: u64,
    pub excluded_breakdown: ExcludedBreakdown,
    pub conflict_ratio: Option<f64>,
    pub unknown_ratio: Option<f64>,
    pub consistent_ratio: Option<f64>,
    pub consistent_ci_lower: Option<f64>,
    pub consistent_ci_upper: Option<f64>,
    pub unknown_ci_lower: Option<f64>,
    pub unknown_ci_upper: Option<f64>,
    pub has_decided_samples: bool,
    pub qualified_categories: Vec<String>,
    pub has_qualified_category: bool,
    pub categories: Vec<CategoryEvaluation>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvaluateReport {
    pub window: WindowInfo,
    pub active_policy: PolicyState,
    pub recordings: u64,
    pub feedback: FeedbackTotals,
    pub strategies: Vec<StrategyEvaluation>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExplainRule {
    pub id: String,
    pub state: String,
    pub origin: String,
    pub revision: u64,
    pub auto: bool,
    pub confirmed: bool,
    pub feedback: FeedbackTotals,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExplainPair {
    pub target: String,
    pub category: String,
    pub votes: u32,
    pub occurrences: u32,
    pub days: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<FeatureDetails>,
    pub feedback: FeedbackTotals,
    pub review_votes_needed: u32,
    pub auto_allowed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_votes_needed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_days_needed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_votes_gap: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_days_gap: Option<u32>,
    pub category_qualified: bool,
    pub qualification_blockers: Vec<String>,
    pub qualification_decided: u64,
    pub qualification_consistent: u64,
    pub qualification_conflict: u64,
    pub qualification_unknown: u64,
    pub qualification_consistent_ratio: Option<f64>,
    pub qualification_consistent_ci_lower: Option<f64>,
    pub qualification_consistent_ci_upper: Option<f64>,
    pub qualification_unknown_ratio: Option<f64>,
    pub veto_reasons: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<ExplainRule>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExplainReport {
    pub source: String,
    pub window: WindowInfo,
    pub policy: PolicyState,
    pub status: String,
    pub reasons: Vec<String>,
    pub pairs: Vec<ExplainPair>,
    pub rules: Vec<ExplainRule>,
    pub competing_targets: Vec<String>,
    pub qualifications: Vec<CategoryQualification>,
}

#[derive(Debug, Clone)]
pub(crate) struct PairAggregate {
    pub source: String,
    pub target: String,
    pub category: Category,
    pub votes: u32,
    pub occurrences: u32,
    pub days: u32,
    pub extra_hits: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct RuleSnapshotEntry {
    pub id: String,
    pub scope: String,
    pub source: String,
    pub target: String,
    pub state: String,
    pub origin: String,
    pub revision: u64,
    pub experiment_policy_version: Option<String>,
    pub confirmed_revision: Option<u64>,
    pub auto_policy_version: Option<String>,
    pub auto_revision: Option<u64>,
    pub match_mode: memory_core::MatchMode,
}

impl RuleSnapshotEntry {
    pub fn is_auto_at_current_revision(&self) -> bool {
        self.auto_policy_version.is_some() && self.auto_revision == Some(self.revision)
    }

    pub fn is_confirmed_at_current_revision(&self) -> bool {
        self.confirmed_revision == Some(self.revision)
    }
}

pub(crate) struct RuleSnapshot {
    pub entries: Vec<RuleSnapshotEntry>,
}

impl RuleSnapshot {
    pub fn find(&self, source: &str, target: &str) -> Option<&RuleSnapshotEntry> {
        self.entries
            .iter()
            .find(|e| e.scope == "personal" && e.source == source && e.target == target)
    }

    pub fn for_source<'a>(
        &'a self,
        source: &'a str,
    ) -> impl Iterator<Item = &'a RuleSnapshotEntry> + 'a {
        self.entries
            .iter()
            .filter(move |e| e.scope == "personal" && e.source == source)
    }

    pub fn active_for_source(&self, source: &str) -> Option<&RuleSnapshotEntry> {
        self.entries
            .iter()
            .find(|e| e.scope == "personal" && e.source == source && e.state == "active")
    }

    pub fn target_confirmed(&self, target: &str) -> bool {
        self.entries.iter().any(|e| {
            e.scope == "personal"
                && e.state == "active"
                && e.target == target
                && e.is_confirmed_at_current_revision()
        })
    }
}

fn begin_immediate(conn: &Connection) -> Result<rusqlite::Transaction<'_>, StorageError> {
    rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(map_sqlite_error)
}

pub(crate) fn window_info(now: OffsetDateTime) -> WindowInfo {
    WindowInfo {
        days: RETENTION_DAYS,
        start_date: date_cutoff(now, RETENTION_DAYS),
        end_date: format_date(now),
        start_time: cutoff_time(now, RETENTION_DAYS),
    }
}

pub(crate) fn load_policy_state(conn: &Connection) -> Result<PolicyState, StorageError> {
    let state = conn
        .query_row(
            "SELECT mode, policy_version, auto_confirmed_version, updated_at
             FROM policy_state WHERE id = 1",
            [],
            |row| {
                Ok(PolicyState {
                    mode: row.get(0)?,
                    version: row.get(1)?,
                    auto_confirmed_version: row.get(2)?,
                    updated_at: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(map_sqlite_error)?;
    match state {
        Some(state) => Ok(state),
        None => Err(StorageError::NotInitialized),
    }
}

/// Reset an auto mode whose policy version no longer matches, demoting rules
/// whose automatic attribution still matches their current revision.
pub(crate) fn reconcile_policy_version(
    conn: &Connection,
    now_str: &str,
) -> Result<(), StorageError> {
    let state = load_policy_state(conn)?;
    if state.version == CURRENT_POLICY_VERSION {
        return Ok(());
    }
    let tx = begin_immediate(conn)?;
    let state = load_policy_state(&tx)?;
    if state.version != CURRENT_POLICY_VERSION {
        tx.execute(
            "UPDATE rules
             SET state = 'pending', revision = revision + 1, updated_at = ?1
             WHERE state = 'active'
               AND EXISTS (
                 SELECT 1 FROM rule_meta m
                 WHERE m.rule_id = rules.id
                   AND m.auto_revision = rules.revision
               )",
            [now_str],
        )
        .map_err(map_sqlite_error)?;
        tx.execute(
            "UPDATE rule_meta SET auto_policy_version = NULL, auto_revision = NULL
             WHERE auto_policy_version IS NOT NULL OR auto_revision IS NOT NULL",
            [],
        )
        .map_err(map_sqlite_error)?;
        let next_mode = if state.mode == MODE_AUTO {
            MODE_SHADOW
        } else {
            state.mode.as_str()
        };
        tx.execute(
            "UPDATE policy_state
             SET mode = ?1, policy_version = ?2, auto_confirmed_version = NULL, updated_at = ?3
             WHERE id = 1",
            params![next_mode, CURRENT_POLICY_VERSION, now_str],
        )
        .map_err(map_sqlite_error)?;
    }
    tx.commit().map_err(map_sqlite_error)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct PolicyChange {
    pub state: PolicyState,
    pub demoted: u64,
    pub notice: Option<String>,
}

pub(crate) fn set_policy_mode(
    conn: &Connection,
    mode: &str,
    confirm_version: Option<&str>,
    now: OffsetDateTime,
    now_str: &str,
) -> Result<PolicyChange, StorageError> {
    if !matches!(mode, MODE_LEGACY | MODE_SHADOW | MODE_AUTO) {
        return Err(StorageError::InvalidPolicyMode);
    }
    let tx = begin_immediate(conn)?;
    let current = load_policy_state(&tx)?;
    if current.version != CURRENT_POLICY_VERSION {
        return Err(StorageError::PolicyVersionMismatch);
    }
    let mut demoted = 0u64;
    let mut notice = None;
    match mode {
        MODE_AUTO => {
            match confirm_version {
                None => return Err(StorageError::ConfirmationRequired),
                Some(value) if value != CURRENT_POLICY_VERSION => {
                    return Err(StorageError::PolicyVersionMismatch);
                }
                Some(_) => {}
            }
            if !qualified_category_exists(&tx, CURRENT_POLICY_VERSION, now)? {
                return Err(StorageError::PolicyNotEvaluated);
            }
            tx.execute(
                "UPDATE policy_state
                 SET mode = 'auto', auto_confirmed_version = ?1, updated_at = ?2
                 WHERE id = 1",
                params![CURRENT_POLICY_VERSION, now_str],
            )
            .map_err(map_sqlite_error)?;
            notice = Some(
                "observe mode never changes displayed text; auto promotion still updates the database"
                    .to_string(),
            );
        }
        MODE_SHADOW | MODE_LEGACY => {
            if current.mode == MODE_AUTO {
                let rows: Vec<(String, u64, Option<String>, Option<u64>)> = {
                    let mut stmt = tx
                        .prepare(
                            "SELECT r.id, r.revision, m.auto_policy_version, m.auto_revision
                             FROM rules r JOIN rule_meta m ON m.rule_id = r.id
                             WHERE r.state = 'active' AND m.auto_revision IS NOT NULL
                             ORDER BY r.id ASC",
                        )
                        .map_err(map_sqlite_error)?;
                    let mapped = stmt
                        .query_map([], |row| {
                            Ok((
                                row.get(0)?,
                                row.get::<_, i64>(1)? as u64,
                                row.get(2)?,
                                row.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                            ))
                        })
                        .map_err(map_sqlite_error)?;
                    let mut out = Vec::new();
                    for row in mapped {
                        out.push(row.map_err(map_sqlite_error)?);
                    }
                    out
                };
                for (id, revision, auto_version, auto_revision) in rows {
                    if auto_revision == Some(revision)
                        && auto_version.as_deref() == Some(current.version.as_str())
                    {
                        tx.execute(
                            "UPDATE rules
                             SET state = 'pending', revision = revision + 1, updated_at = ?2
                             WHERE id = ?1 AND state = 'active'",
                            params![id, now_str],
                        )
                        .map_err(map_sqlite_error)?;
                        clear_auto_attribution(&tx, &id)?;
                        demoted += 1;
                    }
                }
            }
            tx.execute(
                "UPDATE policy_state
                 SET mode = ?1, auto_confirmed_version = NULL, updated_at = ?2
                 WHERE id = 1",
                params![mode, now_str],
            )
            .map_err(map_sqlite_error)?;
        }
        _ => unreachable!(),
    }
    tx.commit().map_err(map_sqlite_error)?;
    let state = load_policy_state(conn)?;
    Ok(PolicyChange {
        state,
        demoted,
        notice,
    })
}

pub(crate) fn clear_auto_attribution(conn: &Connection, rule_id: &str) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE rule_meta SET auto_policy_version = NULL, auto_revision = NULL WHERE rule_id = ?1",
        [rule_id],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

pub(crate) fn load_qualifications(
    conn: &Connection,
    strategy: &str,
    start_date: &str,
    end_date: &str,
) -> Result<BTreeMap<Category, QualificationStats>, StorageError> {
    let mut counts: BTreeMap<Category, (u64, u64, u64)> = BTreeMap::new();
    for category in Category::ALL {
        counts.insert(category, (0, 0, 0));
    }
    let mut stmt = conn
        .prepare(
            "SELECT category, outcome, COALESCE(SUM(count), 0) FROM daily_stats
             WHERE strategy = ?1 AND day >= ?2 AND day <= ?3
               AND outcome IN ('consistent', 'conflict', 'unknown')
             GROUP BY category, outcome",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map(params![strategy, start_date, end_date], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(map_sqlite_error)?;
    for row in rows {
        let (category, outcome, count) = row.map_err(map_sqlite_error)?;
        let Some(category) = Category::parse(&category) else {
            continue;
        };
        let Some(outcome) = Outcome::parse(&outcome) else {
            continue;
        };
        let count = count.max(0) as u64;
        let entry = counts.entry(category).or_insert((0, 0, 0));
        match outcome {
            Outcome::Consistent => entry.0 += count,
            Outcome::Conflict => entry.1 += count,
            Outcome::Unknown => entry.2 += count,
            _ => {}
        }
    }
    Ok(counts
        .into_iter()
        .map(|(category, (consistent, conflict, unknown))| {
            (
                category,
                qualification_from_counts(consistent, conflict, unknown),
            )
        })
        .collect())
}

pub(crate) fn qualified_category_exists(
    conn: &Connection,
    strategy: &str,
    now: OffsetDateTime,
) -> Result<bool, StorageError> {
    let start_date = date_cutoff(now, RETENTION_DAYS);
    let end_date = format_date(now);
    let qualifications = load_qualifications(conn, strategy, &start_date, &end_date)?;
    Ok(qualifications.values().any(|stats| stats.qualified))
}

pub(crate) fn category_qualification(
    category: Category,
    stats: &QualificationStats,
) -> CategoryQualification {
    CategoryQualification {
        category: category.as_str().to_string(),
        qualified: stats.qualified,
        decided: stats.decided,
        consistent: stats.consistent,
        conflict: stats.conflict,
        unknown: stats.unknown,
        consistent_ratio: stats.consistent_rate,
        consistent_ci_lower: stats.consistent_lower,
        consistent_ci_upper: stats.consistent_upper,
        unknown_ratio: stats.unknown_rate,
        unknown_ci_lower: stats.unknown_lower,
        unknown_ci_upper: stats.unknown_upper,
        samples: stats.decided + stats.unknown,
        blockers: stats.blockers.clone(),
    }
}

pub(crate) fn load_rules_snapshot(conn: &Connection) -> Result<RuleSnapshot, StorageError> {
    let mut stmt = conn
        .prepare(
            "SELECT r.id, r.scope, r.source, r.target, r.state, r.origin, r.revision,
                    m.experiment_policy_version, m.confirmed_revision,
                    m.auto_policy_version, m.auto_revision, r.match_mode
             FROM rules r LEFT JOIN rule_meta m ON m.rule_id = r.id
             ORDER BY r.id ASC",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(RuleSnapshotEntry {
                id: row.get(0)?,
                scope: row.get(1)?,
                source: row.get(2)?,
                target: row.get(3)?,
                state: row.get(4)?,
                origin: row.get(5)?,
                revision: row.get::<_, i64>(6)? as u64,
                experiment_policy_version: row.get(7)?,
                confirmed_revision: row.get::<_, Option<i64>>(8)?.map(|v| v as u64),
                auto_policy_version: row.get(9)?,
                auto_revision: row.get::<_, Option<i64>>(10)?.map(|v| v as u64),
                match_mode: match row.get::<_, String>(11)?.as_str() {
                    "exact" => memory_core::MatchMode::Exact,
                    "case_insensitive" => memory_core::MatchMode::CaseInsensitive,
                    "normalized" => memory_core::MatchMode::Normalized,
                    _ => {
                        return Err(rusqlite::Error::InvalidColumnType(
                            11,
                            "match_mode".to_string(),
                            rusqlite::types::Type::Text,
                        ))
                    }
                },
            })
        })
        .map_err(map_sqlite_error)?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row.map_err(map_sqlite_error)?);
    }
    Ok(RuleSnapshot { entries })
}

pub(crate) fn load_prior_aggregates(
    conn: &Connection,
    now: OffsetDateTime,
) -> Result<Vec<PairAggregate>, StorageError> {
    let cutoff = cutoff_time(now, RETENTION_DAYS);
    let mut stmt = conn
        .prepare(
            "SELECT scope, source, target, category, occurrences, received_date, extra_hits
             FROM observations
             WHERE received_at >= ?1 AND feature_version = ?2
             ORDER BY received_at ASC, id ASC",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map(
            params![&cutoff, memory_core::features::FEATURE_VERSION],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)? as u32,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)? != 0,
                ))
            },
        )
        .map_err(map_sqlite_error)?;
    struct Acc {
        category: Category,
        votes: u32,
        occurrences: u32,
        days: BTreeSet<String>,
        extra_hits: bool,
    }
    let mut map: BTreeMap<(String, String), Acc> = BTreeMap::new();
    for row in rows {
        let (scope, source, target, category, occurrences, day, extra_hits) =
            row.map_err(map_sqlite_error)?;
        if scope != "personal" {
            continue;
        }
        let Some(category) = Category::parse(&category) else {
            continue;
        };
        let entry = map.entry((source, target)).or_insert_with(|| Acc {
            category,
            votes: 0,
            occurrences: 0,
            days: BTreeSet::new(),
            extra_hits: false,
        });
        entry.category = category;
        entry.votes += 1;
        entry.occurrences += occurrences;
        entry.days.insert(day);
        entry.extra_hits |= extra_hits;
    }
    Ok(map
        .into_iter()
        .map(|((source, target), acc)| PairAggregate {
            source,
            target,
            category: acc.category,
            votes: acc.votes,
            occurrences: acc.occurrences,
            days: acc.days.len() as u32,
            extra_hits: acc.extra_hits,
        })
        .collect())
}

pub(crate) fn load_window_targets_by_source(
    conn: &Connection,
    now: OffsetDateTime,
) -> Result<BTreeMap<String, BTreeSet<String>>, StorageError> {
    let cutoff = cutoff_time(now, RETENTION_DAYS);
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT source, target FROM observations
             WHERE scope = 'personal' AND received_at >= ?1 AND feature_version = ?2",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map(
            params![&cutoff, memory_core::features::FEATURE_VERSION],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .map_err(map_sqlite_error)?;
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in rows {
        let (source, target) = row.map_err(map_sqlite_error)?;
        out.entry(source).or_default().insert(target);
    }
    Ok(out)
}

pub(crate) fn pair_stats(
    conn: &Connection,
    source: &str,
    target: &str,
    now: OffsetDateTime,
) -> Result<(u32, u32, u32), StorageError> {
    let cutoff = cutoff_time(now, RETENTION_DAYS);
    let row = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(occurrences), 0), COUNT(DISTINCT received_date)
             FROM observations
             WHERE scope = 'personal' AND source = ?1 AND target = ?2
               AND received_at >= ?3 AND feature_version = ?4",
            params![
                source,
                target,
                cutoff,
                memory_core::features::FEATURE_VERSION
            ],
            |row| {
                Ok((
                    row.get::<_, i64>(0)? as u32,
                    row.get::<_, i64>(1)? as u32,
                    row.get::<_, i64>(2)? as u32,
                ))
            },
        )
        .map_err(map_sqlite_error)?;
    Ok(row)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_observation(
    conn: &Connection,
    source: &str,
    target: &str,
    utterance_id: &str,
    category: Category,
    occurrences: u32,
    extra_hits: bool,
    received_at: &str,
) -> Result<(), StorageError> {
    let received_date = received_at.get(..10).unwrap_or("1970-01-01");
    conn.execute(
        "INSERT OR IGNORE INTO observations(
           scope, source, target, utterance_id, category, occurrences,
           feature_version, received_at, received_date, extra_hits
         ) VALUES ('personal', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            source,
            target,
            utterance_id,
            category.as_str(),
            occurrences as i64,
            memory_core::features::FEATURE_VERSION,
            received_at,
            received_date,
            i64::from(extra_hits)
        ],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

pub(crate) fn pair_has_extra_hits(
    conn: &Connection,
    source: &str,
    target: &str,
    now: OffsetDateTime,
) -> Result<bool, StorageError> {
    let cutoff = cutoff_time(now, RETENTION_DAYS);
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(
               SELECT 1 FROM observations
               WHERE scope = 'personal' AND source = ?1 AND target = ?2
                 AND received_at >= ?3 AND extra_hits != 0
                 AND feature_version = ?4
             )",
            params![
                source,
                target,
                cutoff,
                memory_core::features::FEATURE_VERSION
            ],
            |row| row.get(0),
        )
        .map_err(map_sqlite_error)?;
    Ok(exists)
}

pub(crate) fn insert_competition(
    conn: &Connection,
    source: &str,
    target: &str,
    utterance_id: &str,
    created_at: &str,
    created_date: &str,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT OR IGNORE INTO competitions(scope, source, target, utterance_id, created_at, created_date)
         VALUES ('personal', ?1, ?2, ?3, ?4, ?5)",
        params![source, target, utterance_id, created_at, created_date],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

pub(crate) fn bump_daily_outcome(
    conn: &Connection,
    day: &str,
    strategy: &str,
    category: Category,
    outcome: Outcome,
    delta: u32,
) -> Result<(), StorageError> {
    if delta == 0 {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO daily_stats(day, strategy, category, outcome, count)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(day, strategy, category, outcome)
         DO UPDATE SET count = count + excluded.count",
        params![
            day,
            strategy,
            category.as_str(),
            outcome.as_str(),
            delta as i64
        ],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

pub(crate) fn bump_strategy_coverage(
    conn: &Connection,
    day: &str,
    strategy: &str,
    delta: u32,
) -> Result<(), StorageError> {
    if delta == 0 {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO strategy_coverage(day, strategy, count)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(day, strategy)
         DO UPDATE SET count = count + excluded.count",
        params![day, strategy, delta as i64],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

pub(crate) fn bump_skip_daily(
    conn: &Connection,
    day: &str,
    policy_version: &str,
    reason: &str,
    delta: u32,
) -> Result<(), StorageError> {
    if delta == 0 {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO skip_daily(day, policy_version, reason, count)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(day, policy_version, reason)
         DO UPDATE SET count = count + excluded.count",
        params![day, policy_version, reason, delta as i64],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

pub(crate) fn bump_telemetry(
    conn: &Connection,
    day: &str,
    policy_version: &str,
    metric: &str,
    delta: u64,
) -> Result<(), StorageError> {
    if delta == 0 {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO telemetry_daily(day, policy_version, metric, count)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(day, policy_version, metric)
         DO UPDATE SET count = count + excluded.count",
        params![day, policy_version, metric, delta as i64],
    )
    .map_err(map_sqlite_error)?;
    Ok(())
}

/// Candidate pairs for one strategy after hard vetoes, keyed by source.
/// Pairs with competing targets or an active rule for the same source are
/// excluded before matching.
pub(crate) fn load_window_competitions(
    conn: &Connection,
    now: OffsetDateTime,
) -> Result<BTreeMap<String, BTreeSet<String>>, StorageError> {
    let cutoff = cutoff_time(now, RETENTION_DAYS);
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT source, target FROM competitions
             WHERE scope = 'personal' AND created_at >= ?1",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map([&cutoff], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(map_sqlite_error)?;
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in rows {
        let (source, target) = row.map_err(map_sqlite_error)?;
        out.entry(source).or_default().insert(target);
    }
    Ok(out)
}

pub(crate) fn strategy_candidates(
    strategy: Strategy,
    aggregates: &[PairAggregate],
    snapshot: &RuleSnapshot,
    competition_targets: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<PairAggregate> {
    let mut all_targets: BTreeMap<String, BTreeSet<String>> = competition_targets.clone();
    for pair in aggregates {
        all_targets
            .entry(pair.source.clone())
            .or_default()
            .insert(pair.target.clone());
    }
    let mut eligible: BTreeMap<String, Vec<PairAggregate>> = BTreeMap::new();
    for pair in aggregates {
        if let Some(rule) = snapshot.find(&pair.source, &pair.target) {
            if !matches!(rule.state.as_str(), "pending" | "active") {
                // rejected/disabled/paused suppress the pair.
                continue;
            }
        }
        if strategy_allows_pair(strategy, pair, snapshot) {
            eligible
                .entry(pair.source.clone())
                .or_default()
                .push(pair.clone());
        }
    }
    let mut out = Vec::new();
    for (source, pairs) in eligible {
        if pairs.len() != 1 {
            continue;
        }
        if all_targets
            .get(&source)
            .map(|set| set.len() > 1)
            .unwrap_or(false)
        {
            continue;
        }
        if snapshot.active_for_source(&source).is_some() {
            continue;
        }
        let pair = &pairs[0];
        let confirmed = snapshot.target_confirmed(&pair.target);
        if meets_threshold(
            strategy,
            pair.category,
            pair.votes,
            pair.days,
            &pair.target,
            confirmed,
        ) {
            out.push(pair.clone());
        }
    }
    out
}

fn strategy_allows_pair(strategy: Strategy, pair: &PairAggregate, snapshot: &RuleSnapshot) -> bool {
    if !strategy.allows_category(pair.category) || pair.extra_hits {
        return false;
    }
    let confirmed = snapshot.target_confirmed(&pair.target);
    if !memory_core::policy::target_eligible(pair.category, &pair.target, confirmed) {
        return false;
    }
    let Some((votes, days)) = strategy.threshold(pair.category) else {
        return false;
    };
    pair.votes >= votes && pair.days >= days
}

pub(crate) fn stats_report(
    conn: &Connection,
    now: OffsetDateTime,
) -> Result<StatsReport, StorageError> {
    let policy = load_policy_state(conn)?;
    let window = window_info(now);
    let cutoff = &window.start_time;
    let recordings: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM commits WHERE committed_at >= ?1",
            [cutoff],
            |row| row.get(0),
        )
        .map_err(map_sqlite_error)?;

    let mut skipped = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT reason, SUM(count) FROM skip_daily
                 WHERE day >= ?1 AND day <= ?2
                 GROUP BY reason ORDER BY reason ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(params![window.start_date, window.end_date], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            let (reason, count) = row.map_err(map_sqlite_error)?;
            skipped.insert(reason, count.max(0) as u64);
        }
    }

    let (votes, occurrences, pairs): (i64, i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(occurrences), 0),
                    COUNT(DISTINCT source || char(31) || target)
             FROM observations WHERE received_at >= ?1 AND feature_version = ?2",
            params![cutoff, memory_core::features::FEATURE_VERSION],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(map_sqlite_error)?;

    let mut counts = RuleCounts {
        pending: 0,
        active: 0,
        paused: 0,
        rejected: 0,
        disabled: 0,
        auto_active: 0,
        confirmed_active: 0,
    };
    {
        let mut stmt = conn
            .prepare(
                "SELECT r.state,
                        CASE WHEN r.state = 'active' AND m.auto_revision = r.revision THEN 1 ELSE 0 END,
                        CASE WHEN r.state = 'active' AND m.confirmed_revision = r.revision THEN 1 ELSE 0 END
                 FROM rules r LEFT JOIN rule_meta m ON m.rule_id = r.id",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            let (state, auto_active, confirmed_active) = row.map_err(map_sqlite_error)?;
            match state.as_str() {
                "pending" => counts.pending += 1,
                "active" => counts.active += 1,
                "paused" => counts.paused += 1,
                "rejected" => counts.rejected += 1,
                "disabled" => counts.disabled += 1,
                _ => {}
            }
            if auto_active != 0 {
                counts.auto_active += 1;
            }
            if confirmed_active != 0 {
                counts.confirmed_active += 1;
            }
        }
    }

    let feedback = feedback_totals_in_window(conn, &window.start_date, &window.end_date)?;
    let qualification_map =
        load_qualifications(conn, &policy.version, &window.start_date, &window.end_date)?;
    let qualifications = Category::ALL
        .iter()
        .filter_map(|category| {
            qualification_map
                .get(category)
                .map(|stats| category_qualification(*category, stats))
        })
        .collect();
    Ok(StatsReport {
        policy,
        window,
        recordings: recordings.max(0) as u64,
        skipped,
        observations: ObservationTotals {
            votes: votes.max(0) as u64,
            occurrences: occurrences.max(0) as u64,
            pairs: pairs.max(0) as u64,
        },
        feedback,
        qualifications,
        rules: counts,
    })
}

pub(crate) fn observations_report(
    conn: &Connection,
    now: OffsetDateTime,
    show_words: bool,
    category_filter: Option<&str>,
    limit: Option<u32>,
) -> Result<ObservationsReport, StorageError> {
    if let Some(category) = category_filter {
        if Category::parse(category).is_none() {
            return Err(StorageError::InvalidRequest("invalid_category"));
        }
    }
    let window = window_info(now);
    let aggregates = load_prior_aggregates(conn, now)?;
    let snapshot = load_rules_snapshot(conn)?;
    let window_targets = load_window_targets_by_source(conn, now)?;
    let limit = limit.unwrap_or(200).min(1000) as usize;
    let mut records: Vec<(String, String, ObservationRecord)> = Vec::new();
    for pair in aggregates {
        if let Some(filter) = category_filter {
            if pair.category.as_str() != filter {
                continue;
            }
        }
        let state = if let Some(rule) = snapshot.find(&pair.source, &pair.target) {
            rule.state.clone()
        } else if window_targets
            .get(&pair.source)
            .map(|set| set.len() > 1)
            .unwrap_or(false)
        {
            "conflict".to_string()
        } else if pair.votes >= pair.category.review_votes() {
            "ready".to_string()
        } else {
            "insufficient".to_string()
        };
        let record = ObservationRecord {
            source: if show_words {
                Some(pair.source.clone())
            } else {
                None
            },
            target: if show_words {
                Some(pair.target.clone())
            } else {
                None
            },
            category: pair.category.as_str().to_string(),
            votes: pair.votes,
            occurrences: pair.occurrences,
            days: pair.days,
            state,
        };
        records.push((pair.source, pair.target, record));
    }
    records.sort_by(|a, b| {
        b.2.votes
            .cmp(&a.2.votes)
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.1.cmp(&b.1))
    });
    records.truncate(limit);
    Ok(ObservationsReport {
        window,
        show_words,
        observations: records.into_iter().map(|(_, _, record)| record).collect(),
    })
}

pub(crate) fn feedback_totals_in_window(
    conn: &Connection,
    start_date: &str,
    end_date: &str,
) -> Result<FeedbackTotals, StorageError> {
    let mut totals = FeedbackTotals::default();
    let mut stmt = conn
        .prepare(
            "SELECT outcome, COALESCE(SUM(count), 0) FROM feedback_daily
             WHERE day >= ?1 AND day <= ?2 GROUP BY outcome",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map(params![start_date, end_date], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(map_sqlite_error)?;
    for row in rows {
        let (outcome, count) = row.map_err(map_sqlite_error)?;
        let count = count.max(0) as u64;
        match outcome.as_str() {
            "kept" => totals.kept = count,
            "reverted" => totals.reverted = count,
            "competing" => totals.competing = count,
            "unknown" => totals.unknown = count,
            _ => {}
        }
    }
    totals.attributable = totals.kept + totals.reverted + totals.competing;
    totals.samples = totals.attributable;
    totals.explicit_negative_rate = ratio(totals.reverted + totals.competing, totals.attributable);
    Ok(totals)
}

pub(crate) fn feedback_for_rule(
    conn: &Connection,
    rule_id: &str,
    revision: u64,
    start_date: &str,
    end_date: &str,
) -> Result<FeedbackTotals, StorageError> {
    let mut totals = FeedbackTotals::default();
    let mut stmt = conn
        .prepare(
            "SELECT outcome, COALESCE(SUM(count), 0) FROM feedback_daily
             WHERE rule_id = ?1 AND revision = ?2 AND day >= ?3 AND day <= ?4
             GROUP BY outcome",
        )
        .map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map(
            params![rule_id, revision as i64, start_date, end_date],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .map_err(map_sqlite_error)?;
    for row in rows {
        let (outcome, count) = row.map_err(map_sqlite_error)?;
        let count = count.max(0) as u64;
        match outcome.as_str() {
            "kept" => totals.kept = count,
            "reverted" => totals.reverted = count,
            "competing" => totals.competing = count,
            "unknown" => totals.unknown = count,
            _ => {}
        }
    }
    totals.attributable = totals.kept + totals.reverted + totals.competing;
    totals.samples = totals.attributable;
    totals.explicit_negative_rate = ratio(totals.reverted + totals.competing, totals.attributable);
    Ok(totals)
}

fn ratio(numerator: u64, denominator: u64) -> Option<f64> {
    if denominator == 0 {
        None
    } else {
        Some(numerator as f64 / denominator as f64)
    }
}

pub(crate) fn evaluate_report(
    conn: &Connection,
    now: OffsetDateTime,
) -> Result<EvaluateReport, StorageError> {
    let policy = load_policy_state(conn)?;
    let window = window_info(now);
    let cutoff = &window.start_time;
    let recordings: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM commits WHERE committed_at >= ?1",
            [cutoff],
            |row| row.get(0),
        )
        .map_err(map_sqlite_error)?;

    let mut stats: BTreeMap<String, BTreeMap<Category, BTreeMap<Outcome, u64>>> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT strategy, category, outcome, SUM(count) FROM daily_stats
                 WHERE day >= ?1 AND day <= ?2
                 GROUP BY strategy, category, outcome
                 ORDER BY strategy, category, outcome",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(params![window.start_date, window.end_date], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            let (strategy, category, outcome, count) = row.map_err(map_sqlite_error)?;
            let Some(category) = Category::parse(&category) else {
                continue;
            };
            let Some(outcome) = Outcome::parse(&outcome) else {
                continue;
            };
            stats
                .entry(strategy)
                .or_default()
                .entry(category)
                .or_default()
                .insert(outcome, count.max(0) as u64);
        }
    }

    let mut recording_coverage: BTreeMap<String, u64> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT strategy, COALESCE(SUM(count), 0) FROM strategy_coverage
                 WHERE day >= ?1 AND day <= ?2
                 GROUP BY strategy",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(params![window.start_date, window.end_date], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(map_sqlite_error)?;
        for row in rows {
            let (strategy, count) = row.map_err(map_sqlite_error)?;
            recording_coverage.insert(strategy, count.max(0) as u64);
        }
    }

    let mut observation_votes: BTreeMap<Category, u64> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT category, COUNT(*) FROM observations
                 WHERE received_at >= ?1 AND feature_version = ?2 GROUP BY category",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(
                params![cutoff, memory_core::features::FEATURE_VERSION],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .map_err(map_sqlite_error)?;
        for row in rows {
            let (category, count) = row.map_err(map_sqlite_error)?;
            if let Some(category) = Category::parse(&category) {
                observation_votes.insert(category, count.max(0) as u64);
            }
        }
    }

    let recordings_u64 = recordings.max(0) as u64;
    let mut labels = strategy_labels(&policy.version);
    for label in stats.keys() {
        if !labels.contains(label) {
            labels.push(label.clone());
        }
    }
    // Sort historical dynamic versions deterministically after fixed labels.
    let mut strategies = Vec::new();
    for strategy in labels {
        let category_map = stats.get(&strategy);
        let mut categories = Vec::new();
        let mut total_consistent = 0u64;
        let mut total_conflict = 0u64;
        let mut total_unknown = 0u64;
        let mut total_excluded = 0u64;
        let mut total_breakdown = ExcludedBreakdown::default();
        for category in Category::ALL {
            let outcomes = category_map.and_then(|m| m.get(&category));
            let get = |outcome: Outcome| -> u64 {
                outcomes.and_then(|m| m.get(&outcome).copied()).unwrap_or(0)
            };
            let consistent = get(Outcome::Consistent);
            let conflict = get(Outcome::Conflict);
            let unknown = get(Outcome::Unknown);
            let breakdown = ExcludedBreakdown {
                applied: get(Outcome::ExcludedApplied),
                protected: get(Outcome::ExcludedProtected),
                overturned: get(Outcome::ExcludedOverturned),
            };
            let coverage = consistent + conflict + unknown;
            let excluded = breakdown.applied + breakdown.protected + breakdown.overturned;
            if coverage == 0
                && excluded == 0
                && observation_votes.get(&category).copied().unwrap_or(0) == 0
            {
                continue;
            }
            let qualification = qualification_from_counts(consistent, conflict, unknown);
            total_consistent += consistent;
            total_conflict += conflict;
            total_unknown += unknown;
            total_excluded += excluded;
            total_breakdown.applied += breakdown.applied;
            total_breakdown.protected += breakdown.protected;
            total_breakdown.overturned += breakdown.overturned;
            categories.push(CategoryEvaluation {
                category: category.as_str().to_string(),
                consistent,
                conflict,
                unknown,
                decided: qualification.decided,
                coverage,
                coverage_ratio: ratio(coverage, recordings_u64),
                excluded,
                excluded_breakdown: breakdown,
                conflict_ratio: ratio(conflict, consistent + conflict),
                unknown_ratio: qualification.unknown_rate,
                consistent_ratio: qualification.consistent_rate,
                consistent_ci_lower: qualification.consistent_lower,
                consistent_ci_upper: qualification.consistent_upper,
                unknown_ci_lower: qualification.unknown_lower,
                unknown_ci_upper: qualification.unknown_upper,
                qualified: qualification.qualified,
                blockers: qualification.blockers,
                samples: coverage,
                observation_votes: observation_votes.get(&category).copied().unwrap_or(0),
            });
        }
        let totals = qualification_from_counts(total_consistent, total_conflict, total_unknown);
        let decided = totals.decided;
        let coverage = recording_coverage.get(&strategy).copied().unwrap_or(0);
        let qualified_categories: Vec<String> = categories
            .iter()
            .filter(|category| category.qualified)
            .map(|category| category.category.clone())
            .collect();
        strategies.push(StrategyEvaluation {
            strategy: strategy.clone(),
            active: strategy == policy.version,
            decided,
            consistent: total_consistent,
            conflict: total_conflict,
            unknown: total_unknown,
            coverage,
            coverage_ratio: ratio(coverage, recordings_u64),
            excluded: total_excluded,
            excluded_breakdown: total_breakdown,
            conflict_ratio: ratio(total_conflict, decided),
            unknown_ratio: totals.unknown_rate,
            consistent_ratio: totals.consistent_rate,
            consistent_ci_lower: totals.consistent_lower,
            consistent_ci_upper: totals.consistent_upper,
            unknown_ci_lower: totals.unknown_lower,
            unknown_ci_upper: totals.unknown_upper,
            has_decided_samples: decided > 0,
            has_qualified_category: !qualified_categories.is_empty(),
            qualified_categories,
            categories,
        });
    }

    let feedback = feedback_totals_in_window(conn, &window.start_date, &window.end_date)?;
    Ok(EvaluateReport {
        window,
        active_policy: policy,
        recordings: recordings_u64,
        feedback,
        strategies,
    })
}

pub(crate) fn explain_report(
    conn: &Connection,
    now: OffsetDateTime,
    source: &str,
) -> Result<ExplainReport, StorageError> {
    if source.trim().is_empty() || source.len() > 256 {
        return Err(StorageError::InvalidRequest("invalid_source"));
    }
    let policy = load_policy_state(conn)?;
    let window = window_info(now);
    let snapshot = load_rules_snapshot(conn)?;
    let window_targets = load_window_targets_by_source(conn, now)?;
    let qualification_map =
        load_qualifications(conn, &policy.version, &window.start_date, &window.end_date)?;
    let qualifications: Vec<CategoryQualification> = Category::ALL
        .iter()
        .filter_map(|category| {
            qualification_map
                .get(category)
                .map(|stats| category_qualification(*category, stats))
        })
        .collect();
    let cutoff = &window.start_time;

    let pairs: Vec<(String, String, Category, u32, u32, u32, bool)> = {
        let mut stmt = conn
            .prepare(
                "SELECT target, category, COUNT(*), COALESCE(SUM(occurrences), 0),
                        COUNT(DISTINCT received_date), COALESCE(MAX(extra_hits), 0)
                 FROM observations
                 WHERE scope = 'personal' AND source = ?1 AND received_at >= ?2
                   AND feature_version = ?3
                 GROUP BY target, category
                 ORDER BY target ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(
                params![source, cutoff, memory_core::features::FEATURE_VERSION],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)? as u32,
                        row.get::<_, i64>(3)? as u32,
                        row.get::<_, i64>(4)? as u32,
                        row.get::<_, i64>(5)? != 0,
                    ))
                },
            )
            .map_err(map_sqlite_error)?;
        let mut out = Vec::new();
        for row in rows {
            let (target, category, votes, occurrences, days, extra_hits) =
                row.map_err(map_sqlite_error)?;
            if let Some(category) = Category::parse(&category) {
                out.push((
                    source.to_string(),
                    target,
                    category,
                    votes,
                    occurrences,
                    days,
                    extra_hits,
                ));
            }
        }
        out
    };

    let competing_targets: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT target FROM competitions
                 WHERE scope = 'personal' AND source = ?1 AND created_at >= ?2
                 ORDER BY target ASC",
            )
            .map_err(map_sqlite_error)?;
        let rows = stmt
            .query_map(params![source, cutoff], |row| row.get::<_, String>(0))
            .map_err(map_sqlite_error)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(map_sqlite_error)?);
        }
        out
    };

    let mut rules: Vec<ExplainRule> = Vec::new();
    for rule in snapshot.for_source(source) {
        let feedback = feedback_for_rule(
            conn,
            &rule.id,
            rule.revision,
            &window.start_date,
            &window.end_date,
        )?;
        rules.push(ExplainRule {
            id: rule.id.clone(),
            state: rule.state.clone(),
            origin: rule.origin.clone(),
            revision: rule.revision,
            auto: rule.is_auto_at_current_revision(),
            confirmed: rule.is_confirmed_at_current_revision(),
            feedback,
        });
    }

    let targets_for_source = window_targets.get(source);
    let has_window_competition = targets_for_source
        .map(|set| set.len() > 1 || competing_targets.iter().any(|t| !set.contains(t)))
        .unwrap_or(!competing_targets.is_empty());
    let active_other = snapshot
        .for_source(source)
        .find(|r| r.state == "active")
        .map(|r| r.target.clone());

    let mut explain_pairs = Vec::new();
    for (_, target, category, votes, occurrences, days, extra_hits) in pairs {
        let feature = extract_pair_features(source, &target).ok();
        let target_confirmed = snapshot.target_confirmed(&target);
        let rule = snapshot.find(source, &target);
        let mut veto_reasons = Vec::new();
        if category.auto_threshold().is_none() {
            veto_reasons.push("auto_forbidden_category".to_string());
        } else {
            if category.requires_target_eligibility()
                && !is_technical_target(&target)
                && !target_confirmed
            {
                veto_reasons.push("target_not_technical".to_string());
                if !target_confirmed {
                    veto_reasons.push("target_not_confirmed".to_string());
                }
            }
            if policy.mode != MODE_AUTO {
                veto_reasons.push("policy_not_auto".to_string());
            }
        }
        if extra_hits {
            veto_reasons.push("extra_hits_review_only".to_string());
        }
        if has_window_competition {
            veto_reasons.push("competing_target".to_string());
        }
        if let Some(active) = &active_other {
            if active != &target {
                veto_reasons.push("active_conflict".to_string());
            }
        }
        if let Some(rule) = rule {
            match rule.state.as_str() {
                "rejected" => veto_reasons.push("rule_rejected".to_string()),
                "disabled" => veto_reasons.push("rule_disabled".to_string()),
                "paused" => veto_reasons.push("rule_paused".to_string()),
                _ => {}
            }
        }
        let (auto_votes_needed, auto_days_needed, auto_votes_gap, auto_days_gap) =
            match category.auto_threshold() {
                Some((need_votes, need_days)) => (
                    Some(need_votes),
                    Some(need_days),
                    Some(need_votes.saturating_sub(votes)),
                    Some(need_days.saturating_sub(days)),
                ),
                None => (None, None, None, None),
            };
        let pair_feedback = match rule {
            Some(r) => feedback_for_rule(
                conn,
                &r.id,
                r.revision,
                &window.start_date,
                &window.end_date,
            )?,
            None => FeedbackTotals::default(),
        };
        let qual = qualification_map
            .get(&category)
            .cloned()
            .unwrap_or_else(|| memory_core::policy::qualification_from_counts(0, 0, 0));
        for blocker in &qual.blockers {
            if !veto_reasons.contains(blocker) {
                veto_reasons.push(blocker.clone());
            }
        }
        let nested_rule_feedback = pair_feedback.clone();
        explain_pairs.push(ExplainPair {
            target,
            category: category.as_str().to_string(),
            votes,
            occurrences,
            days,
            feature,
            feedback: pair_feedback,
            review_votes_needed: category.review_votes().saturating_sub(votes),
            auto_allowed: category.auto_threshold().is_some(),
            auto_votes_needed,
            auto_days_needed,
            auto_votes_gap,
            auto_days_gap,
            category_qualified: qual.qualified,
            qualification_blockers: qual.blockers.clone(),
            qualification_decided: qual.decided,
            qualification_consistent: qual.consistent,
            qualification_conflict: qual.conflict,
            qualification_unknown: qual.unknown,
            qualification_consistent_ratio: qual.consistent_rate,
            qualification_consistent_ci_lower: qual.consistent_lower,
            qualification_consistent_ci_upper: qual.consistent_upper,
            qualification_unknown_ratio: qual.unknown_rate,
            veto_reasons,
            rule: rule.map(|r| ExplainRule {
                id: r.id.clone(),
                state: r.state.clone(),
                origin: r.origin.clone(),
                revision: r.revision,
                auto: r.is_auto_at_current_revision(),
                confirmed: r.is_confirmed_at_current_revision(),
                feedback: nested_rule_feedback,
            }),
        });
    }

    let mut reasons = Vec::new();
    let status = if rules.iter().any(|r| r.state == "paused") {
        reasons.push("rule_paused".to_string());
        "paused".to_string()
    } else if rules.iter().any(|r| r.state == "active") {
        reasons.push("rule_active".to_string());
        "active".to_string()
    } else if explain_pairs.is_empty() && rules.is_empty() && competing_targets.is_empty() {
        reasons.push("no_observation_record".to_string());
        "no_record".to_string()
    } else if explain_pairs.len() > 1 || !competing_targets.is_empty() || has_window_competition {
        reasons.push("competing_targets".to_string());
        "conflict".to_string()
    } else if let Some(pair) = explain_pairs.first() {
        if let Some(rule) = &pair.rule {
            reasons.push(format!("rule_{}", rule.state));
            rule.state.clone()
        } else if pair.votes >= category_threshold(pair.category.as_str()) {
            reasons.push("review_threshold_met".to_string());
            "ready".to_string()
        } else {
            reasons.push("insufficient_votes".to_string());
            "insufficient".to_string()
        }
    } else if let Some(rule) = rules.first() {
        reasons.push(format!("rule_{}", rule.state));
        rule.state.clone()
    } else {
        reasons.push("no_observation_record".to_string());
        "no_record".to_string()
    };

    Ok(ExplainReport {
        source: source.to_string(),
        window,
        policy,
        status,
        reasons,
        pairs: explain_pairs,
        rules,
        competing_targets,
        qualifications,
    })
}

fn category_threshold(category: &str) -> u32 {
    Category::parse(category)
        .map(|c| c.review_votes())
        .unwrap_or(u32::MAX)
}
