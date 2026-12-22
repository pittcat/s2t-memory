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
