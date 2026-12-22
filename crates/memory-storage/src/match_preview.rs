use std::collections::BTreeSet;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use memory_core::{
    correct_detailed, recommend_match_mode, validate_match_mode_source, ActiveRule,
    MatchDiagnostic, MatchMode, MatchRecommendation, PROTOCOL_VERSION,
};

use crate::db::map_sqlite_error;
use crate::error::StorageError;
use crate::repository::{
    begin_immediate, clear_experiment_and_auto, compute_mode_preview_token, find_rule_by_id,
    load_active_rules, map_rule_row, preview_required_for, read_generation, set_confirmed_revision,
    validate_mode_preview_token, validate_rule_mode, ReadOnlyStore, RuleRecord, Store,
    RULE_COLUMNS,
};

const MODE_MANIFEST_KIND: &str = "s2t-memory-mode-manifest";

#[derive(Debug, Clone, Serialize)]
pub struct RuleConflict {
    pub rule_id: String,
    pub source: String,
    pub target: String,
    pub state: String,
    pub revision: u64,
    pub match_mode: MatchMode,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewSide {
    pub text: String,
    pub applied: Vec<memory_core::AppliedRef>,
    pub diagnostics: Vec<MatchDiagnostic>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RulePreviewReport {
    pub source: String,
    pub target: String,
    pub match_mode: MatchMode,
    pub rule_id: Option<String>,
    pub db_generation: String,
    pub recommended_match_mode: MatchMode,
    pub recommendation_reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommendation_risk: Option<String>,
    pub coverage_examples: Vec<String>,
    pub not_covered_examples: Vec<String>,
    pub simulated: bool,
    pub sample_text: String,
    pub baseline: PreviewSide,
    pub proposed: PreviewSide,
    pub conflicts: Vec<RuleConflict>,
    pub short_word_risk: bool,
    pub preview_required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_token: Option<String>,
}

fn rules_with_source(conn: &Connection, source: &str) -> Result<Vec<RuleRecord>, StorageError> {
    let sql = format!(
        "SELECT {RULE_COLUMNS} FROM rules WHERE scope = 'personal' AND source = ?1 ORDER BY id ASC"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_sqlite_error)?;
    let rows = stmt
        .query_map([source], map_rule_row)
        .map_err(map_sqlite_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(map_sqlite_error)?);
    }
    Ok(out)
}

fn conflicts_for(
    conn: &Connection,
    source: &str,
    target: &str,
    exclude_id: Option<&str>,
) -> Result<Vec<RuleConflict>, StorageError> {
    let mut conflicts = Vec::new();
    for rule in rules_with_source(conn, source)? {
        if Some(rule.id.as_str()) == exclude_id {
            continue;
        }
        if rule.target == target {
            continue;
        }
        if !matches!(
            rule.state.as_str(),
            crate::repository::STATE_PENDING
                | crate::repository::STATE_ACTIVE
                | crate::repository::STATE_PAUSED
        ) {
            continue;
        }
        conflicts.push(RuleConflict {
            rule_id: rule.id,
            source: rule.source,
            target: rule.target,
            state: rule.state,
            revision: rule.revision,
            match_mode: rule.match_mode,
        });
    }
    Ok(conflicts)
}

fn simulated_text(source: &str, recommendation: &MatchRecommendation) -> String {
    let example = recommendation
        .coverage_examples
        .iter()
        .find(|example| example.as_str() != source)
        .cloned()
        .unwrap_or_else(|| source.to_string());
    format!("我在项目中使用{example}。")
}

fn proposed_rules_for_preview(
    active: &[ActiveRule],
    rule_id: Option<&str>,
    source: &str,
    target: &str,
    match_mode: MatchMode,
) -> Vec<ActiveRule> {
    let mut proposed: Vec<ActiveRule> = active
        .iter()
        .filter(|rule| {
            if let Some(rule_id) = rule_id {
                rule.rule_id != rule_id
            } else {
                // Adding a rule with the same source replaces an active
                // conflicting source in the proposed active set (conflicts are
                // reported separately).
                rule.source != source
            }
        })
        .cloned()
        .collect();
    proposed.push(ActiveRule {
        rule_id: rule_id.unwrap_or("preview-rule").to_string(),
        revision: rule_id
            .and_then(|id| active.iter().find(|rule| rule.rule_id == id))
            .map(|rule| rule.revision + 1)
            .unwrap_or(1),
        source: source.to_string(),
        target: target.to_string(),
        match_mode,
    });
    proposed.sort_by(|a, b| a.rule_id.cmp(&b.rule_id));
    proposed
}

impl ReadOnlyStore {
    /// Read-only preview of adding or editing a rule against the current active
    /// rule set. Never writes, cleans up, or updates learning statistics.
    pub fn preview_rule_change(
        &self,
        source: &str,
        target: &str,
        match_mode: MatchMode,
        text: Option<&str>,
        rule_id: Option<&str>,
    ) -> Result<RulePreviewReport, StorageError> {
        if source.trim().is_empty() || target.trim().is_empty() {
            return Err(StorageError::InvalidRule("empty_text"));
        }
        if source == target {
            return Err(StorageError::InvalidRule("identity"));
        }
        validate_rule_mode(source, target, match_mode)?;
        let recommendation = recommend_match_mode(source, target);
        let active = load_active_rules(&self.conn)?;
        let proposed_rules =
            proposed_rules_for_preview(&active, rule_id, source, target, match_mode);
        let simulated = text.is_none();
        let sample_text = match text {
            Some(text) => text.to_string(),
            None => simulated_text(source, &recommendation),
        };
        let baseline_detailed = correct_detailed(&sample_text, &active);
        let proposed_detailed = correct_detailed(&sample_text, &proposed_rules);
        let conflicts = conflicts_for(&self.conn, source, target, rule_id)?;
        let preview_required = preview_required_for(source, match_mode);
        let preview_token = if preview_required {
            Some(compute_mode_preview_token(
                &self.conn,
                &self.generation,
                source,
                target,
                match_mode,
                rule_id,
            )?)
        } else {
            None
        };
        Ok(RulePreviewReport {
            source: source.to_string(),
            target: target.to_string(),
            match_mode,
            rule_id: rule_id.map(str::to_string),
            db_generation: self.generation.clone(),
            recommended_match_mode: recommendation.mode,
            recommendation_reason: recommendation.reason,
            recommendation_risk: recommendation.risk,
            coverage_examples: recommendation.coverage_examples,
            not_covered_examples: recommendation.not_covered_examples,
            simulated,
            sample_text: sample_text.clone(),
            baseline: PreviewSide {
                text: baseline_detailed.text,
                applied: baseline_detailed.applied,
                diagnostics: baseline_detailed.diagnostics,
            },
            proposed: PreviewSide {
                text: proposed_detailed.text,
                applied: proposed_detailed.applied,
                diagnostics: proposed_detailed.diagnostics,
            },
            conflicts,
            short_word_risk: preview_required,
            preview_required,
            preview_token,
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct SampleInput {
    pub text: String,
    #[serde(default)]
    pub expected: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SampleDiffDetail {
    pub line: usize,
    pub before_text: String,
    pub after_text: String,
    pub before_rule_ids: Vec<String>,
    pub after_rule_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SampleReplaySummary {
    pub samples: usize,
    pub changed_sentences: usize,
    pub baseline_hits: usize,
    pub proposed_hits: usize,
    pub new_hits: usize,
    pub ambiguous_candidates: usize,
    pub protected_candidates: usize,
    pub boundary_rejected_candidates: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotated_samples: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence_accuracy_before: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence_accuracy_after: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_correct_after_wrong_lines: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<SampleDiffDetail>,
}

pub(crate) fn replay_samples(
    before_rules: &[ActiveRule],
    after_rules: &[ActiveRule],
    samples: &[SampleInput],
    include_details: bool,
) -> SampleReplaySummary {
    let mut changed_sentences = 0usize;
    let mut baseline_hits = 0usize;
    let mut proposed_hits = 0usize;
    let mut ambiguous_candidates = 0usize;
    let mut protected_candidates = 0usize;
    let mut boundary_rejected_candidates = 0usize;
    let mut annotated = 0usize;
    let mut correct_before = 0usize;
    let mut correct_after = 0usize;
    let mut before_correct_after_wrong_lines = Vec::new();
    let mut details = Vec::new();
    for (index, sample) in samples.iter().enumerate() {
        let before = correct_detailed(&sample.text, before_rules);
        let after = correct_detailed(&sample.text, after_rules);
        baseline_hits += before.applied.len();
        proposed_hits += after.applied.len();
        ambiguous_candidates += after
            .diagnostics
            .iter()
            .filter(|d| d.reason == "ambiguous")
            .count();
        protected_candidates += after
            .diagnostics
            .iter()
            .filter(|d| d.reason == "protected")
            .count();
        boundary_rejected_candidates += after
            .diagnostics
            .iter()
            .filter(|d| d.reason == "boundary")
            .count();
        let changed = before.text != after.text;
        if changed {
            changed_sentences += 1;
        }
        if let Some(expected) = &sample.expected {
            annotated += 1;
            let before_ok = before.text == *expected;
            let after_ok = after.text == *expected;
            if before_ok {
                correct_before += 1;
            }
            if after_ok {
                correct_after += 1;
            }
            if before_ok && !after_ok {
                before_correct_after_wrong_lines.push(index + 1);
            }
        }
        if include_details && changed {
            details.push(SampleDiffDetail {
                line: index + 1,
                before_text: before.text,
                after_text: after.text,
                before_rule_ids: before.applied.iter().map(|a| a.rule_id.clone()).collect(),
                after_rule_ids: after.applied.iter().map(|a| a.rule_id.clone()).collect(),
            });
        }
    }
    let (annotated_samples, sentence_accuracy_before, sentence_accuracy_after) = if annotated > 0 {
        (
            Some(annotated),
            Some(correct_before as f64 / annotated as f64),
            Some(correct_after as f64 / annotated as f64),
        )
    } else {
        (None, None, None)
    };
    SampleReplaySummary {
        samples: samples.len(),
        changed_sentences,
        baseline_hits,
        proposed_hits,
        new_hits: proposed_hits.saturating_sub(baseline_hits),
        ambiguous_candidates,
        protected_candidates,
        boundary_rejected_candidates,
        annotated_samples,
        sentence_accuracy_before,
        sentence_accuracy_after,
        before_correct_after_wrong_lines,
        details,
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModeConflictEntry {
    pub rule_id: String,
    pub source: String,
    pub target: String,
    pub state: String,
    pub revision: u64,
    pub match_mode: MatchMode,
}

impl From<RuleConflict> for ModeConflictEntry {
    fn from(value: RuleConflict) -> Self {
        Self {
            rule_id: value.rule_id,
            source: value.source,
            target: value.target,
            state: value.state,
            revision: value.revision,
            match_mode: value.match_mode,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModeManifestEntry {
    pub rule_id: String,
    pub expected_revision: u64,
    pub source: String,
    pub target: String,
    pub old_mode: MatchMode,
    pub new_mode: MatchMode,
    pub recommended_mode: MatchMode,
    pub recommendation_reason: String,
    #[serde(default)]
    pub recommendation_risk: Option<String>,
    #[serde(default)]
    pub conflicts: Vec<ModeConflictEntry>,
    #[serde(default)]
    pub preview_token: Option<String>,
    #[serde(default = "default_true")]
    pub selected: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModeSkippedEntry {
    pub rule_id: String,
    pub reason: String,
    pub match_mode: MatchMode,
    pub recommended_mode: MatchMode,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModeManifest {
    pub v: u32,
    pub kind: String,
    pub db_generation: String,
    pub exported_at: String,
    pub entries: Vec<ModeManifestEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<ModeSkippedEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub samples: Option<SampleReplaySummary>,
}

fn now_string(now: &str) -> String {
    now.to_string()
}

impl ReadOnlyStore {
    /// Build a read-only, reviewable batch mode-change manifest for explicit
    /// rule IDs. Short words, conflicting rules, and already-canonical modes are
    /// kept out of the default manifest and listed in `skipped`.
    pub fn build_mode_manifest(
        &self,
        now_str: &str,
        ids: &[String],
        to_mode: Option<MatchMode>,
        samples: &[SampleInput],
        include_details: bool,
    ) -> Result<ModeManifest, StorageError> {
        let generation = self.generation.clone();
        let active = load_active_rules(&self.conn)?;
        let mut entries = Vec::new();
        let mut skipped = Vec::new();
        let mut seen = BTreeSet::new();
        for id in ids {
            if !seen.insert(id.clone()) {
                return Err(StorageError::InvalidRequest("duplicate_rule_id"));
            }
            let rule = find_rule_by_id(&self.conn, id)?.ok_or(StorageError::NotFound)?;
            let recommendation = recommend_match_mode(&rule.source, &rule.target);
            let conflicts = conflicts_for(&self.conn, &rule.source, &rule.target, Some(&rule.id))?;
            let new_mode = to_mode.unwrap_or(recommendation.mode);
            if validate_match_mode_source(&rule.source, &rule.target, new_mode).is_err() {
                return Err(StorageError::InvalidRule("unsupported_source"));
            }
            if new_mode == rule.match_mode {
                skipped.push(ModeSkippedEntry {
                    rule_id: rule.id.clone(),
                    reason: if preview_required_for(&rule.source, new_mode) {
                        "short_word_kept_exact".to_string()
                    } else if !conflicts.is_empty() {
                        "conflict_kept_exact".to_string()
                    } else {
                        "already_mode".to_string()
                    },
                    match_mode: rule.match_mode,
                    recommended_mode: recommendation.mode,
                });
                continue;
            }
            if to_mode.is_none() && !conflicts.is_empty() {
                skipped.push(ModeSkippedEntry {
                    rule_id: rule.id.clone(),
                    reason: "conflict_kept_exact".to_string(),
                    match_mode: rule.match_mode,
                    recommended_mode: recommendation.mode,
                });
                continue;
            }
            if to_mode.is_none() && preview_required_for(&rule.source, new_mode) {
                skipped.push(ModeSkippedEntry {
                    rule_id: rule.id.clone(),
                    reason: "short_word_kept_exact".to_string(),
                    match_mode: rule.match_mode,
                    recommended_mode: recommendation.mode,
                });
                continue;
            }
            let preview_token = if preview_required_for(&rule.source, new_mode) {
                Some(compute_mode_preview_token(
                    &self.conn,
                    &generation,
                    &rule.source,
                    &rule.target,
                    new_mode,
                    Some(&rule.id),
                )?)
            } else {
                None
            };
            entries.push(ModeManifestEntry {
                rule_id: rule.id,
                expected_revision: rule.revision,
                source: rule.source,
                target: rule.target,
                old_mode: rule.match_mode,
                new_mode,
                recommended_mode: recommendation.mode,
                recommendation_reason: recommendation.reason,
                recommendation_risk: recommendation.risk,
                conflicts: conflicts.into_iter().map(Into::into).collect(),
                preview_token,
                selected: true,
            });
        }
        let samples = if samples.is_empty() {
            None
        } else {
            let mut after = active.clone();
            for entry in &entries {
                if let Some(rule) = after.iter_mut().find(|rule| rule.rule_id == entry.rule_id) {
                    rule.match_mode = entry.new_mode;
                }
            }
            Some(replay_samples(&active, &after, samples, include_details))
        };
        Ok(ModeManifest {
            v: PROTOCOL_VERSION,
            kind: MODE_MANIFEST_KIND.to_string(),
            db_generation: generation,
            exported_at: now_string(now_str),
            entries,
            skipped,
            samples,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ModeAppliedEntry {
    pub rule_id: String,
    pub old_mode: MatchMode,
    pub new_mode: MatchMode,
    pub previous_revision: u64,
    pub new_revision: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModeApplyReport {
    pub applied: Vec<ModeAppliedEntry>,
    pub reverse_manifest: ModeManifest,
    pub samples: Option<SampleReplaySummary>,
}

impl Store {
    /// Apply selected manifest entries in one immediate transaction. Validates
    /// generation, expected revisions, current mode, source content, latest
    /// conflicts, and preview tokens before any write; any failure rolls back
    /// the entire manifest.
    pub fn apply_mode_manifest(
        &self,
        manifest: &ModeManifest,
    ) -> Result<ModeApplyReport, StorageError> {
        if manifest.v != PROTOCOL_VERSION || manifest.kind != MODE_MANIFEST_KIND {
            return Err(StorageError::InvalidExport("invalid_mode_manifest"));
        }
        let selected: Vec<&ModeManifestEntry> = manifest
            .entries
            .iter()
            .filter(|entry| entry.selected)
            .collect();
        if selected.is_empty() {
            return Err(StorageError::InvalidRequest("no_selected_entries"));
        }
        let tx = begin_immediate(&self.conn)?;
        let generation = read_generation(&tx)?;
        if generation != manifest.db_generation {
            return Err(StorageError::StaleGeneration);
        }
        struct PendingUpdate {
            rule: RuleRecord,
            new_mode: MatchMode,
            new_revision: u64,
        }
        let mut pending: Vec<PendingUpdate> = Vec::with_capacity(selected.len());
        let mut seen_ids: BTreeSet<String> = BTreeSet::new();
        for entry in &selected {
            if !seen_ids.insert(entry.rule_id.clone()) {
                return Err(StorageError::InvalidRequest("duplicate_rule_id"));
            }
            let rule = find_rule_by_id(&tx, &entry.rule_id)?.ok_or(StorageError::NotFound)?;
            if rule.revision != entry.expected_revision {
                return Err(StorageError::RevisionMismatch {
                    id: entry.rule_id.clone(),
                    expected: entry.expected_revision,
                    actual: rule.revision,
                });
            }
            if rule.match_mode != entry.old_mode {
                return Err(StorageError::StaleSuggestion);
            }
            if rule.source != entry.source || rule.target != entry.target {
                return Err(StorageError::StaleSuggestion);
            }
            validate_rule_mode(&rule.source, &rule.target, entry.new_mode)?;
            let conflicts = conflicts_for(&tx, &rule.source, &rule.target, Some(&rule.id))?;
            if let Some(conflict) = conflicts.first() {
                return Err(StorageError::Conflict {
                    existing_id: conflict.rule_id.clone(),
                    existing_target: conflict.target.clone(),
                });
            }
            validate_mode_preview_token(
                &tx,
                &generation,
                &rule.source,
                &rule.target,
                entry.new_mode,
                Some(&rule.id),
                entry.preview_token.as_deref(),
            )?;
            pending.push(PendingUpdate {
                new_revision: rule.revision + 1,
                new_mode: entry.new_mode,
                rule,
            });
        }
        let mut applied = Vec::with_capacity(pending.len());
        for update in &pending {
            let changed = tx
                .execute(
                    "UPDATE rules
                     SET match_mode = ?2, revision = ?3, updated_at = ?4
                     WHERE id = ?1 AND revision = ?5 AND match_mode = ?6",
                    params![
                        update.rule.id,
                        update.new_mode.as_str(),
                        update.new_revision as i64,
                        self.now_str,
                        update.rule.revision as i64,
                        update.rule.match_mode.as_str()
                    ],
                )
                .map_err(map_sqlite_error)?;
            if changed == 0 {
                return Err(StorageError::StaleSuggestion);
            }
            clear_experiment_and_auto(&tx, &update.rule.id)?;
            if update.rule.state == crate::repository::STATE_ACTIVE {
                set_confirmed_revision(&tx, &update.rule.id, update.new_revision)?;
            }
            applied.push(ModeAppliedEntry {
                rule_id: update.rule.id.clone(),
                old_mode: update.rule.match_mode,
                new_mode: update.new_mode,
                previous_revision: update.rule.revision,
                new_revision: update.new_revision,
            });
        }
        let mut reverse_entries = Vec::with_capacity(applied.len());
        for entry in &applied {
            let rule = find_rule_by_id(&tx, &entry.rule_id)?.ok_or(StorageError::NotFound)?;
            let recommendation = recommend_match_mode(&rule.source, &rule.target);
            let conflicts = conflicts_for(&tx, &rule.source, &rule.target, Some(&rule.id))?
                .into_iter()
                .map(Into::into)
                .collect();
            let preview_token = if preview_required_for(&rule.source, entry.old_mode) {
                Some(compute_mode_preview_token(
                    &tx,
                    &generation,
                    &rule.source,
                    &rule.target,
                    entry.old_mode,
                    Some(&rule.id),
                )?)
            } else {
                None
            };
            reverse_entries.push(ModeManifestEntry {
                rule_id: rule.id.clone(),
                expected_revision: rule.revision,
                source: rule.source.clone(),
                target: rule.target.clone(),
                old_mode: entry.new_mode,
                new_mode: entry.old_mode,
                recommended_mode: recommendation.mode,
                recommendation_reason: recommendation.reason,
                recommendation_risk: recommendation.risk,
                conflicts,
                preview_token,
                selected: true,
            });
        }
        let reverse_manifest = ModeManifest {
            v: PROTOCOL_VERSION,
            kind: MODE_MANIFEST_KIND.to_string(),
            db_generation: generation.clone(),
            exported_at: self.now_str.clone(),
            entries: reverse_entries,
            skipped: Vec::new(),
            samples: None,
        };
        tx.commit().map_err(map_sqlite_error)?;
        Ok(ModeApplyReport {
            applied,
            reverse_manifest,
            samples: None,
        })
    }
}


// ---------------------------------------------------------------------------
// Per-rule ASR split expansion: match-language intersection (KTD4), conflict
// checking shared with learn linkage (KTD2), and dedicated preview/apply (KTD3).
// ---------------------------------------------------------------------------

use std::collections::{BTreeMap, VecDeque};

use memory_core::{
    correct, detect_split_term_edits, proposed_split_source, rule_matches_completely,
    DetailedAnalysis,
};

use crate::repository::{
    SCOPE_PERSONAL, STATE_ACTIVE, STATE_DISABLED, STATE_PAUSED, STATE_REJECTED,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SplitBlocker {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing_target: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct RuleMetaRow {
    pub record: RuleRecord,
    pub confirmed_revision: Option<u64>,
    pub auto_policy_version: Option<String>,
    pub auto_revision: Option<u64>,
}

impl RuleMetaRow {
    pub fn confirmed_active_non_auto(&self) -> bool {
        self.record.scope == SCOPE_PERSONAL
            && self.record.state == STATE_ACTIVE
            && self.confirmed_revision == Some(self.record.revision)
            && !(self.auto_policy_version.is_some()
                && self.auto_revision == Some(self.record.revision))
    }
}

pub(crate) fn load_rule_meta_rows(conn: &Connection) -> Result<Vec<RuleMetaRow>, StorageError> {
    let sql = format!("SELECT {RULE_COLUMNS} FROM rules ORDER BY id ASC");
    let mut stmt = conn.prepare(&sql).map_err(map_sqlite_error)?;
    let rows = stmt.query_map([], map_rule_row).map_err(map_sqlite_error)?;
    let mut records = Vec::new();
    for row in rows {
        records.push(row.map_err(map_sqlite_error)?);
    }
    let mut meta_stmt = conn
        .prepare(
            "SELECT rule_id, confirmed_revision, auto_policy_version, auto_revision FROM rule_meta",
        )
        .map_err(map_sqlite_error)?;
    let meta_rows = meta_stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (
                    row.get::<_, Option<i64>>(1)?.map(|v| v as u64),
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                ),
            ))
        })
        .map_err(map_sqlite_error)?;
    type MetaTuple = (Option<u64>, Option<String>, Option<u64>);
    let mut meta: BTreeMap<String, MetaTuple> = BTreeMap::new();
    for row in meta_rows {
        let (id, value) = row.map_err(map_sqlite_error)?;
        meta.insert(id, value);
    }
    Ok(records
        .into_iter()
        .map(|record| {
            let (confirmed_revision, auto_policy_version, auto_revision) =
                meta.get(&record.id).cloned().unwrap_or((None, None, None));
            RuleMetaRow {
                record,
                confirmed_revision,
                auto_policy_version,
                auto_revision,
            }
        })
        .collect())
}

// --- Epsilon-NFA over original characters for complete-match language intersection ---

struct TinyNfa {
    eps: Vec<Vec<usize>>,
    trans: Vec<Vec<(Vec<char>, usize)>>,
    start: usize,
    accept: usize,
}

impl TinyNfa {
    fn new() -> Self {
        Self {
            eps: vec![Vec::new(), Vec::new()],
            trans: vec![Vec::new(), Vec::new()],
            start: 0,
            accept: 1,
        }
    }

    fn state(&mut self) -> usize {
        self.eps.push(Vec::new());
        self.trans.push(Vec::new());
        self.eps.len() - 1
    }

    fn char_step(&mut self, from: usize, chars: Vec<char>) -> usize {
        let to = self.state();
        self.trans[from].push((chars, to));
        to
    }

    fn connector_fragment(&mut self, from: usize, to: usize) {
        let ws: Vec<char> = vec![' ', '\t', '\u{3000}'];
        let hyph: Vec<char> = vec!['-', '\u{FF0D}'];
        // Whitespace form: 0..=4 horizontal whitespace chars in original text.
        let mut cur = self.state();
        self.eps[from].push(cur);
        for _ in 0..memory_core::match_mode::MAX_HORIZONTAL_WHITESPACE {
            self.eps[cur].push(to);
            cur = self.char_step(cur, ws.clone());
        }
        self.eps[cur].push(to);

        // Hyphen form: optional 1 ws, hyphen, optional 1 ws.
        let h_start = self.state();
        self.eps[from].push(h_start);
        let h_after_lead = self.char_step(h_start, ws.clone());
        let h_dash = self.state();
        self.eps[h_start].push(h_dash);
        self.eps[h_after_lead].push(h_dash);
        let h_after_dash = self.char_step(h_dash, hyph);
        let h_after_trail = self.char_step(h_after_dash, ws);
        self.eps[h_after_dash].push(to);
        self.eps[h_after_trail].push(to);
    }

    fn build(source: &str, mode: MatchMode) -> Option<Self> {
        let mut nfa = Self::new();
        let mut cur = nfa.start;
        match mode {
            MatchMode::Exact => {
                for c in source.chars() {
                    cur = nfa.char_step(cur, vec![c]);
                }
            }
            MatchMode::CaseInsensitive => {
                for c in source.chars() {
                    let mut set = vec![c];
                    if c.is_ascii_alphabetic() {
                        set.push(c.to_ascii_lowercase());
                        set.push(c.to_ascii_uppercase());
                    }
                    cur = nfa.char_step(cur, set);
                }
            }
            MatchMode::Normalized => {
                let parsed = memory_core::parse_normalized_source(source).ok()?;
                for (idx, segment) in parsed.segments.iter().enumerate() {
                    if idx > 0 {
                        let next = nfa.state();
                        nfa.connector_fragment(cur, next);
                        cur = next;
                    }
                    for sc in segment.chars() {
                        let lower = sc.to_ascii_lowercase();
                        let upper = sc.to_ascii_uppercase();
                        let mut set = vec![lower, upper];
                        if sc.is_ascii_alphanumeric() {
                            let fl = char::from_u32(lower as u32 + 0xFEE0)?;
                            let fu = char::from_u32(upper as u32 + 0xFEE0)?;
                            set.push(fl);
                            set.push(fu);
                        }
                        set.sort();
                        set.dedup();
                        cur = nfa.char_step(cur, set);
                    }
                }
            }
        }
        nfa.eps[cur].push(nfa.accept);
        Some(nfa)
    }

    fn closure(&self, seeds: &[usize]) -> Vec<usize> {
        let mut seen = vec![false; self.eps.len()];
        let mut stack = seeds.to_vec();
        let mut out = Vec::new();
        while let Some(s) = stack.pop() {
            if seen[s] {
                continue;
            }
            seen[s] = true;
            out.push(s);
            stack.extend(self.eps[s].iter().copied());
        }
        out.sort_unstable();
        out
    }

    fn step(&self, set: &[usize], ch: char) -> Vec<usize> {
        let mut next = Vec::new();
        for &s in set {
            for (chars, target) in &self.trans[s] {
                if chars.contains(&ch) {
                    next.push(*target);
                }
            }
        }
        self.closure(&next)
    }

    fn alphabet(&self) -> BTreeSet<char> {
        let mut out = BTreeSet::new();
        for edges in &self.trans {
            for (chars, _) in edges {
                out.extend(chars.iter().copied());
            }
        }
        out
    }
}

/// Find a concrete string completely matched by both rule patterns that is not
/// the canonical target of either rule (so both would actually replace it).
pub(crate) fn find_common_match(
    source_a: &str,
    mode_a: MatchMode,
    target_a: &str,
    source_b: &str,
    mode_b: MatchMode,
    target_b: &str,
) -> Option<String> {
    let a = TinyNfa::build(source_a, mode_a)?;
    let b = TinyNfa::build(source_b, mode_b)?;
    let alphabet: Vec<char> = a.alphabet().union(&b.alphabet()).copied().collect();
    let start = (a.closure(&[a.start]), b.closure(&[b.start]));

    let valid = |text: &str| {
        !text.is_empty()
            && text != target_a
            && text != target_b
            && rule_matches_completely(source_a, mode_a, text)
            && rule_matches_completely(source_b, mode_b, text)
    };

    let mut queue = VecDeque::new();
    let mut visited: std::collections::BTreeSet<(Vec<usize>, Vec<usize>)> =
        std::collections::BTreeSet::new();
    queue.push_back((start.0.clone(), start.1.clone(), String::new()));
    visited.insert(start.clone());
    while let Some((sa, sb, text)) = queue.pop_front() {
        if sa.contains(&a.accept) && sb.contains(&b.accept) && valid(&text) {
            return Some(text);
        }
        if visited.len() > 20_000 {
            break;
        }
        for &ch in &alphabet {
            let na = a.step(&sa, ch);
            if na.is_empty() {
                continue;
            }
            let nb = b.step(&sb, ch);
            if nb.is_empty() {
                continue;
            }
            let key = (na.clone(), nb.clone());
            if visited.insert(key) {
                let mut next_text = text.clone();
                next_text.push(ch);
                queue.push_back((na, nb, next_text));
            }
        }
    }

    fn dfs_sets(
        a: &TinyNfa,
        b: &TinyNfa,
        sa: &[usize],
        sb: &[usize],
        text: &mut String,
        valid: &dyn Fn(&str) -> bool,
        budget: &mut usize,
    ) -> Option<String> {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        if sa.contains(&a.accept) && sb.contains(&b.accept) && valid(text) {
            return Some(text.clone());
        }
        let mut chars: Vec<char> = Vec::new();
        for &s in sa {
            for (cs, _) in &a.trans[s] {
                chars.extend(cs.iter().copied());
            }
        }
        for &s in sb {
            for (cs, _) in &b.trans[s] {
                chars.extend(cs.iter().copied());
            }
        }
        chars.sort_unstable();
        chars.dedup();
        for ch in chars {
            let na = a.step(sa, ch);
            if na.is_empty() {
                continue;
            }
            let nb = b.step(sb, ch);
            if nb.is_empty() {
                continue;
            }
            text.push(ch);
            if let Some(found) = dfs_sets(a, b, &na, &nb, text, valid, budget) {
                return Some(found);
            }
            text.pop();
        }
        None
    }

    let mut budget = 50_000usize;
    let mut text = String::new();
    dfs_sets(&a, &b, &start.0, &start.1, &mut text, &valid, &mut budget)
}

pub(crate) fn languages_intersect(
    source_a: &str,
    mode_a: MatchMode,
    source_b: &str,
    mode_b: MatchMode,
) -> bool {
    find_common_match(source_a, mode_a, "", source_b, mode_b, "").is_some()
}

fn is_connected_ascii_alnum(source: &str) -> bool {
    !source.is_empty() && source.chars().all(|c| c.is_ascii_alphanumeric())
}

pub(crate) fn forward_split_source_for(rule: &RuleRecord) -> Result<String, StorageError> {
    proposed_split_source(&rule.source).ok_or(StorageError::InvalidRule("unsupported_split_source"))
}

fn proposed_rules_with_split(
    active: &[memory_core::ActiveRule],
    rule: &RuleRecord,
    new_source: &str,
    new_mode: MatchMode,
) -> Vec<memory_core::ActiveRule> {
    let mut out: Vec<memory_core::ActiveRule> = active
        .iter()
        .filter(|r| r.rule_id != rule.id)
        .cloned()
        .collect();
    if rule.state == STATE_ACTIVE {
        out.push(memory_core::ActiveRule {
            rule_id: rule.id.clone(),
            revision: rule.revision + 1,
            source: new_source.to_string(),
            target: rule.target.clone(),
            match_mode: new_mode,
        });
    }
    out.sort_by(|a, b| a.rule_id.cmp(&b.rule_id));
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn split_blockers(
    all_rules: &[RuleMetaRow],
    active: &[memory_core::ActiveRule],
    rule: &RuleRecord,
    preserve_source: &str,
    new_source: &str,
    new_mode: MatchMode,
) -> (Vec<SplitBlocker>, bool) {
    let mut blockers = Vec::new();
    if rule.scope != SCOPE_PERSONAL {
        blockers.push(SplitBlocker {
            code: "invalid_scope".to_string(),
            rule_id: None,
            existing_target: None,
        });
    }
    if rule.state != STATE_ACTIVE {
        blockers.push(SplitBlocker {
            code: "not_active".to_string(),
            rule_id: None,
            existing_target: None,
        });
    }
    if new_source == rule.source && new_mode == rule.match_mode {
        blockers.push(SplitBlocker {
            code: "no_change".to_string(),
            rule_id: None,
            existing_target: None,
        });
    }
    if validate_rule_mode(new_source, &rule.target, new_mode).is_err() {
        blockers.push(SplitBlocker {
            code: "invalid_source".to_string(),
            rule_id: None,
            existing_target: None,
        });
        return (blockers, false);
    }

    let proposed_active = proposed_rules_with_split(active, rule, new_source, new_mode);
    let old_form_baseline = correct(preserve_source, active);
    let old_form_proposed = correct(preserve_source, &proposed_active);
    let old_form_preserved =
        old_form_baseline.text != rule.target || old_form_proposed.text == rule.target;
    if !old_form_preserved {
        blockers.push(SplitBlocker {
            code: "loses_original_source".to_string(),
            rule_id: None,
            existing_target: None,
        });
    }

    for other in all_rules.iter().filter(|o| o.record.id != rule.id) {
        let o = &other.record;
        if o.scope != SCOPE_PERSONAL {
            continue;
        }
        if o.source == new_source && o.target == rule.target {
            let code = if matches!(
                o.state.as_str(),
                STATE_REJECTED | STATE_DISABLED | STATE_PAUSED
            ) {
                "suppressed"
            } else {
                "duplicate_rule"
            };
            blockers.push(SplitBlocker {
                code: code.to_string(),
                rule_id: Some(o.id.clone()),
                existing_target: Some(o.target.clone()),
            });
            continue;
        }
        if o.state == STATE_ACTIVE && o.target != rule.target {
            if find_common_match(
                new_source,
                new_mode,
                &rule.target,
                &o.source,
                o.match_mode,
                &o.target,
            )
            .is_some()
            {
                blockers.push(SplitBlocker {
                    code: "conflict".to_string(),
                    rule_id: Some(o.id.clone()),
                    existing_target: Some(o.target.clone()),
                });
            }
            continue;
        }
        if matches!(
            o.state.as_str(),
            STATE_REJECTED | STATE_DISABLED | STATE_PAUSED
        ) {
            let same_key = o.source == rule.source || o.source == new_source;
            let rejected_overlap = matches!(o.state.as_str(), STATE_REJECTED | STATE_DISABLED)
                && o.target == rule.target
                && languages_intersect(&o.source, o.match_mode, new_source, new_mode);
            if same_key || rejected_overlap {
                blockers.push(SplitBlocker {
                    code: "suppressed".to_string(),
                    rule_id: Some(o.id.clone()),
                    existing_target: Some(o.target.clone()),
                });
            }
        }
    }
    blockers.sort_by(|a, b| {
        a.code
            .cmp(&b.code)
            .then_with(|| a.rule_id.cmp(&b.rule_id))
            .then_with(|| a.existing_target.cmp(&b.existing_target))
    });
    blockers.dedup();
    let ok = blockers.is_empty();
    (blockers, ok)
}

// --- U2 learn linkage (shared across legacy and experiment learning paths) ---

pub(crate) struct SplitLearnLinkage {
    pub suggestions: Vec<crate::repository::LearnSplitSuggestion>,
    pub excluded_decisions: BTreeMap<usize, BTreeSet<usize>>,
    pub excluded_ranges: BTreeMap<usize, BTreeSet<(usize, usize)>>,
}

pub(crate) fn link_split_edits_for_learn(
    tx: &Connection,
    request: &crate::repository::LearnRequest,
    learning_guard: bool,
) -> Result<SplitLearnLinkage, StorageError> {
    let mut result = SplitLearnLinkage {
        suggestions: Vec::new(),
        excluded_decisions: BTreeMap::new(),
        excluded_ranges: BTreeMap::new(),
    };
    if !learning_guard {
        return Ok(result);
    }
    let all_rules = load_rule_meta_rows(tx)?;
    let active = load_active_rules(tx)?;
    let mut index: BTreeMap<String, Vec<&RuleMetaRow>> = BTreeMap::new();
    for row in &all_rules {
        if row.confirmed_active_non_auto() && is_connected_ascii_alnum(&row.record.source) {
            index
                .entry(row.record.source.to_ascii_lowercase())
                .or_default()
                .push(row);
        }
    }

    for (seg_idx, segment) in request.segments.iter().enumerate() {
        if segment.stage != "asr" {
            continue;
        }
        let detailed: DetailedAnalysis =
            memory_core::analyze_detailed(&segment.before, &segment.after, &segment.applied)?;
        for edit in detect_split_term_edits(&segment.before, &segment.after, &detailed) {
            let survived = crate::repository::occurrence_survives(
                &segment.after,
                edit.after_bytes,
                &request.segments[seg_idx + 1..],
                &edit.target,
            )?;
            if !survived {
                continue;
            }
            let Some(candidates) = index.get(&edit.joined_source.to_ascii_lowercase()) else {
                continue;
            };
            let matched: Vec<&RuleMetaRow> = candidates
                .iter()
                .copied()
                .filter(|row| row.record.target == edit.target)
                .collect();
            if matched.is_empty() {
                continue;
            }
            let already_covered = correct(&edit.source, &active).text == edit.target;
            if already_covered {
                continue;
            }

            // Linked to an existing confirmed active rule: never also feed
            // ordinary candidates, positive votes, or auto-promotion.
            result
                .excluded_decisions
                .entry(seg_idx)
                .or_default()
                .insert(edit.decision_index);
            result
                .excluded_ranges
                .entry(seg_idx)
                .or_default()
                .insert((edit.before_bytes.start, edit.before_bytes.end));

            if matched.len() > 1 {
                result
                    .suggestions
                    .push(crate::repository::LearnSplitSuggestion {
                        rule_id: None,
                        expected_revision: None,
                        candidate_rule_ids: matched.iter().map(|r| r.record.id.clone()).collect(),
                        source: edit.source,
                        proposed_source: String::new(),
                        rule_source: String::new(),
                        target: edit.target,
                        old_match_mode: MatchMode::Exact,
                        proposed_match_mode: MatchMode::Normalized,
                        reason: "ambiguous_rule".to_string(),
                        applicable: false,
                        before_bytes: edit.before_bytes,
                        after_bytes: edit.after_bytes,
                        segment: seg_idx,
                    });
                continue;
            }
            let row = matched[0];
            let rule = &row.record;
            let proposed_source = forward_split_source_for(rule)?;
            let (blockers, applicable) = split_blockers(
                &all_rules,
                &active,
                rule,
                &rule.source,
                &proposed_source,
                MatchMode::Normalized,
            );
            let reason = if applicable {
                "confirmed_rule_split_match".to_string()
            } else {
                blockers[0].code.clone()
            };
            result
                .suggestions
                .push(crate::repository::LearnSplitSuggestion {
                    rule_id: Some(rule.id.clone()),
                    expected_revision: Some(rule.revision),
                    candidate_rule_ids: vec![rule.id.clone()],
                    source: edit.source,
                    proposed_source,
                    rule_source: rule.source.clone(),
                    target: edit.target,
                    old_match_mode: rule.match_mode,
                    proposed_match_mode: MatchMode::Normalized,
                    reason,
                    applicable,
                    before_bytes: edit.before_bytes,
                    after_bytes: edit.after_bytes,
                    segment: seg_idx,
                });
        }
    }
    Ok(result)
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn common_match_covers_case_width_hyphen_and_rejects_other_splits() {
        let proposed = "C max";
        let pm = MatchMode::Normalized;
        for (src, mode, should_overlap) in [
            ("C Max", MatchMode::Exact, true),
            ("Cmax", MatchMode::CaseInsensitive, true),
            ("C-max", MatchMode::Exact, true),
            ("Ｃｍａｘ", MatchMode::Exact, true),
            ("Ｃ－ｍａｘ", MatchMode::Exact, true),
            ("c     max", MatchMode::Exact, false), // 5 spaces
            ("Cm ax", MatchMode::Exact, false),     // literal different spacing
            ("Cm ax", MatchMode::Normalized, true), // other segmentation intersects at zero-width connector
            ("C maximum", MatchMode::Exact, false),
            ("Cmax", MatchMode::Exact, true), // 0-width connector also intersects joined
        ] {
            let found = find_common_match(proposed, pm, "DemoTerm", src, mode, "OtherTarget");
            assert_eq!(
                found.is_some(),
                should_overlap,
                "proposed {proposed} vs {src} ({mode:?}) found={found:?}"
            );
            if let Some(s) = found {
                assert!(rule_matches_completely(proposed, pm, &s));
                assert!(rule_matches_completely(src, mode, &s));
                assert_ne!(s, "DemoTerm");
                assert_ne!(s, "OtherTarget");
            }
        }
    }

    #[test]
    fn canonical_only_overlap_is_not_a_replacement_conflict() {
        // Both rules have target equal to the shared literal variant; the other
        // case variant is non-canonical so a real conflict still exists.
        let found = find_common_match(
            "a b",
            MatchMode::Normalized,
            "A b",
            "AB",
            MatchMode::CaseInsensitive,
            "A b",
        );
        assert!(found.is_some());
        if let Some(s) = found {
            assert_ne!(s, "A b");
            assert!(rule_matches_completely("a b", MatchMode::Normalized, &s));
        }
    }
}
