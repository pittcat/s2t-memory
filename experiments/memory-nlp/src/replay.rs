#![allow(clippy::needless_late_init)]
use std::collections::BTreeMap;
use std::path::Path;

use memory_core::{correct, find_protected_spans, ActiveRule, AppliedRef, ByteRange, DecisionKind};
use memory_storage::repository::{LearnRequest, LearnSegment};
use memory_storage::{
    init, open_readonly, open_store, parse_time, SnapshotRule, STATE_ACTIVE, STATE_PAUSED,
};
use serde_json::{json, Map, Value};
use tempfile::TempDir;

use crate::alignment::{analyze_variant, AlignedDecision, Variant, VariantAnalysis};
use crate::config::SuggestionConfig;
use crate::confusion::ConfusionModel;
use crate::interception::apply_with_interception;
use crate::model::{AutoRiskDoc, ConfigReport, Dataset, Item, Split, TermsDoc};
use crate::personal::PersonalLexicon;
use crate::ranking::suggest;
use crate::segment::Segmenter;
use crate::Lexicon;

const FIXED_NOW: &str = "2026-12-20T02:01:00Z";
const FIXED_CREATED_AT: &str = "2026-12-20T02:00:00Z";

fn limited<T: Clone>(items: &[T], limit: Option<usize>) -> Vec<T> {
    match limit {
        Some(n) => items.iter().take(n).cloned().collect(),
        None => items.to_vec(),
    }
}

fn attribution_valid(analysis: &VariantAnalysis) -> bool {
    let mut seen = vec![false; analysis.raw_changes.len()];
    for decision in &analysis.decisions {
        for id in &decision.change_ids {
            if *id >= seen.len() || seen[*id] {
                return false;
            }
            seen[*id] = true;
        }
    }
    seen.into_iter().all(|v| v)
}

fn candidate_pairs(decisions: &[AlignedDecision]) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = decisions
        .iter()
        .filter(|d| d.kind == DecisionKind::Candidate)
        .filter_map(|d| Some((d.from.clone()?, d.to.clone()?)))
        .filter(|(from, to)| !from.is_empty() && !to.is_empty() && from != to)
        .collect();
    pairs.sort();
    pairs
}

fn make_active_rules(pairs: &[(String, String)]) -> Vec<ActiveRule> {
    pairs
        .iter()
        .enumerate()
        .map(|(idx, (source, target))| ActiveRule {
            rule_id: format!("sim-{idx:05}"),
            revision: 1,
            source: source.clone(),
            target: target.clone(),
        })
        .collect()
}

fn replay_pair(
    sentence: &str,
    expected: &str,
    pairs: &[(String, String)],
) -> (&'static str, String) {
    let rules = make_active_rules(pairs);
    let corrected = correct(sentence, &rules);
    if corrected.text == expected {
        ("expected", corrected.text)
    } else if corrected.text == sentence {
        ("unchanged", corrected.text)
    } else {
        ("wrong", corrected.text)
    }
}

fn build_snapshot_for_terms(
    terms: &TermsDoc,
    suite: &str,
) -> Result<memory_storage::MemorySnapshot, String> {
    let temp = TempDir::new().map_err(|err| format!("tempdir failed: {err}"))?;
    let generation = "g-nlp-replay";
    init(temp.path(), Some(generation)).map_err(|err| format!("init failed: {}", err.code()))?;
    let now = parse_time(FIXED_NOW).map_err(|err| format!("time failed: {}", err.code()))?;
    let store =
        open_store(temp.path(), now).map_err(|err| format!("open failed: {}", err.code()))?;
    let mut entries: Vec<_> = terms
        .terms
        .iter()
        .filter(|entry| entry.family == suite)
        .collect();
    entries.sort_by(|a, b| a.term.cmp(&b.term));
    for entry in entries {
        for alias in &entry.aliases {
            match store.add_rule(alias, &entry.term, STATE_ACTIVE, false) {
                Ok(_) => {}
                Err(memory_storage::StorageError::Duplicate) => {}
                Err(err) => return Err(format!("add_rule failed: {}", err.code())),
            }
        }
    }
    drop(store);
    let ro = open_readonly(temp.path())
        .map_err(|err| format!("readonly open failed: {}", err.code()))?
        .ok_or_else(|| "readonly store missing".to_string())?;
    ro.memory_snapshot()
        .map_err(|err| format!("snapshot failed: {}", err.code()))
}

fn snapshot_from_rules(generation: &str, rules: Vec<SnapshotRule>) -> PersonalLexicon {
    PersonalLexicon::from_rules(generation.to_string(), rules)
}

fn manual_rule(id: &str, source: &str, target: &str) -> SnapshotRule {
    SnapshotRule {
        id: id.to_string(),
        scope: "personal".to_string(),
        source: source.to_string(),
        target: target.to_string(),
        state: STATE_ACTIVE.to_string(),
        origin: "manual".to_string(),
        revision: 1,
        confirmed_revision: Some(1),
        experiment_policy_version: None,
        auto_policy_version: None,
        auto_revision: None,
    }
}

fn auto_rule(id: &str, source: &str, target: &str) -> SnapshotRule {
    SnapshotRule {
        id: id.to_string(),
        scope: "personal".to_string(),
        source: source.to_string(),
        target: target.to_string(),
        state: STATE_ACTIVE.to_string(),
        origin: "learned".to_string(),
        revision: 1,
        confirmed_revision: None,
        experiment_policy_version: Some("dynamic-v1".to_string()),
        auto_policy_version: Some("dynamic-v1".to_string()),
        auto_revision: Some(1),
    }
}

struct TeachingResult {
    report: Value,
    failures: Vec<Value>,
}

fn evaluate_teaching(
    known: &[Item],
    unseen: &[Item],
    variant: Variant,
    segmenter: Option<&dyn Segmenter>,
    lexicon: &Lexicon,
) -> Result<TeachingResult, String> {
    let mut items: Vec<&Item> = Vec::new();
    items.extend(known.iter());
    items.extend(unseen.iter());
    let samples = items.len();
    let mut unique_pair = 0usize;
    let mut empty_expected = 0usize;
    let mut empty_unchanged = 0usize;
    let mut empty_wrong = 0usize;
    let mut seq_expected = 0usize;
    let mut seq_unchanged = 0usize;
    let mut seq_wrong = 0usize;
    let mut attribution_ok = 0usize;
    let mut empty_rows: Vec<Value> = Vec::new();
    let mut seq_rows: Vec<Value> = Vec::new();
    let mut failures = Vec::new();
    let mut sequential_pairs: BTreeMap<(String, String), ActiveRule> = BTreeMap::new();
    let mut next_rule_id = 0usize;
    for item in &items {
        let term = item.term.clone().unwrap_or_default();
        let wrong = item.wrong.clone().unwrap_or_default();
        let analysis =
            analyze_variant(&item.before, &item.after, variant, segmenter, Some(lexicon))
                .map_err(|err| format!("analysis failed for {}: {}", item.id, err.code()))?;
        let attribution = attribution_valid(&analysis);
        if attribution {
            attribution_ok += 1;
        } else {
            failures.push(json!({"id": item.id, "stage": "attribution", "reason": "change_not_attributed_once"}));
        }
        let pairs = candidate_pairs(&analysis.decisions);
        let is_unique = pairs.len() == 1 && pairs[0].0 == wrong && pairs[0].1 == term;
        if is_unique {
            unique_pair += 1;
        }
        let (empty_status, _) = replay_pair(&item.sentence, &item.expected, &pairs);
        let empty_ok = empty_status == "expected";
        match empty_status {
            "expected" => empty_expected += 1,
            "unchanged" => empty_unchanged += 1,
            _ => empty_wrong += 1,
        }
        if !is_unique {
            failures.push(json!({
                "id": item.id,
                "stage": "extract",
                "expected_pair": format!("{wrong}->{term}"),
                "actual_pairs_count": pairs.len(),
            }));
        }
        if !empty_ok {
            failures.push(json!({
                "id": item.id,
                "stage": "empty_replay",
                "actual": empty_status,
            }));
        }
        // Shared-Memory-DB sequential replay: approve extracted pairs in
        // teaching order; the original sentence is then replayed against all
        // rules accumulated so far.
        for pair in &pairs {
            sequential_pairs.entry(pair.clone()).or_insert_with(|| {
                let rule = ActiveRule {
                    rule_id: format!("seq-{next_rule_id:05}"),
                    revision: 1,
                    source: pair.0.clone(),
                    target: pair.1.clone(),
                };
                next_rule_id += 1;
                rule
            });
        }
        let all_rules: Vec<ActiveRule> = sequential_pairs.values().cloned().collect();
        let corrected = correct(&item.sentence, &all_rules);
        let seq_status = if corrected.text == item.expected {
            seq_expected += 1;
            "expected"
        } else if corrected.text == item.sentence {
            seq_unchanged += 1;
            "unchanged"
        } else {
            seq_wrong += 1;
            "wrong"
        };
        if seq_status != "expected" {
            failures.push(json!({
                "id": item.id,
                "stage": "sequential_replay",
                "actual": seq_status,
            }));
        }
        let family = item.family.clone().unwrap_or_default();
        let slice = item.slice.clone();
        empty_rows.push(json!({
            "id": item.id,
            "slice": slice,
            "family": family,
            "unique_complete_pair": is_unique,
            "approved_expected": empty_status == "expected",
            "attribution_valid": attribution,
        }));
        seq_rows.push(json!({
            "id": item.id,
            "slice": slice,
            "family": family,
            "approved_expected": seq_status == "expected",
        }));
    }
    let report = json!({
        "samples": samples,
        "unique_complete_pair": unique_pair,
        "attribution_valid": attribution_ok,
        "empty_db": {
            "samples": samples,
            "unique_complete_pair": unique_pair,
            "approved_expected": empty_expected,
            "approved_unchanged": empty_unchanged,
            "approved_wrong": empty_wrong,
        },
        "shared_db_sequential": {
            "samples": samples,
            "unique_complete_pair": unique_pair,
            "approved_expected": seq_expected,
            "approved_unchanged": seq_unchanged,
            "approved_wrong": seq_wrong,
            "rules_accumulated": sequential_pairs.len(),
        },
        "item_outcomes": empty_rows,
        "sequential_item_outcomes": seq_rows,
    });
    Ok(TeachingResult { report, failures })
}

struct SuggestionGroupMetrics {
    samples: usize,
    top1_correct: usize,
    top3_correct: usize,
    coverage: usize,
    abstain: usize,
    gold_in_pool: usize,
    candidate_missing: usize,
    ranking_error: usize,
    rows: Vec<Value>,
    failures: Vec<Value>,
}

fn evaluate_suggestion_group(
    items: &[Item],
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    cfg: &SuggestionConfig,
) -> SuggestionGroupMetrics {
    let mut m = SuggestionGroupMetrics {
        samples: items.len(),
        top1_correct: 0,
        top3_correct: 0,
        coverage: 0,
        abstain: 0,
        gold_in_pool: 0,
        candidate_missing: 0,
        ranking_error: 0,
        rows: Vec::new(),
        failures: Vec::new(),
    };
    for item in items {
        let Some(term) = item.term.as_deref() else {
            continue;
        };
        let Some(wb) = item.wrong_bytes else {
            continue;
        };
        let outcome = suggest(&item.sentence, lexicon, confusion, cfg);
        let suggestions = &outcome.suggestions;
        let top1_correct = suggestions
            .first()
            .map(|s| s.start == wb[0] && s.end == wb[1] && s.target == term)
            .unwrap_or(false);
        let top3_correct = suggestions
            .iter()
            .take(3)
            .any(|s| s.start == wb[0] && s.end == wb[1] && s.target == term);
        let covered = !suggestions.is_empty();
        let gold_in_pool = outcome
            .candidates
            .iter()
            .any(|c| c.target == term && c.start == wb[0] && c.end == wb[1]);
        if top1_correct {
            m.top1_correct += 1;
        }
        if top3_correct {
            m.top3_correct += 1;
        }
        if covered {
            m.coverage += 1;
        } else {
            m.abstain += 1;
        }
        if gold_in_pool {
            m.gold_in_pool += 1;
        } else {
            m.candidate_missing += 1;
        }
        if gold_in_pool && !top1_correct {
            m.ranking_error += 1;
        }
        let family = item.family.clone().unwrap_or_default();
        m.rows.push(json!({
            "id": item.id,
            "family": family,
            "top1_correct": top1_correct,
            "top3_correct": top3_correct,
            "coverage": covered,
            "gold_in_pool": gold_in_pool,
        }));
        if !top1_correct {
            m.failures.push(json!({
                "id": item.id,
                "stage": if gold_in_pool { "ranking" } else { "candidate_missing" },
                "expected_target": term,
                "suggestions": suggestions.len(),
            }));
        }
    }
    m
}

fn evaluate_negative_group(
    items: &[Item],
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    cfg: &SuggestionConfig,
) -> Value {
    let mut false_suggestions = 0usize;
    let mut abstain = 0usize;
    let mut false_ids = Vec::new();
    let mut rows = Vec::new();
    for item in items {
        let outcome = suggest(&item.sentence, lexicon, confusion, cfg);
        let has = !outcome.suggestions.is_empty();
        if has {
            false_suggestions += 1;
            false_ids.push(item.id.clone());
        } else {
            abstain += 1;
        }
        rows.push(json!({
            "id": item.id,
            "family": item.negative_kind.clone().unwrap_or_else(|| item.family.clone().unwrap_or_default()),
            "false_suggestion": has,
        }));
    }
    json!({
        "samples": items.len(),
        "false_suggestions": false_suggestions,
        "abstain": abstain,
        "false_ids": false_ids,
        "item_outcomes": rows,
    })
}

fn evaluate_target_hidden(
    items: &[Item],
    lexicon: &PersonalLexicon,
    cfg: &SuggestionConfig,
) -> Value {
    let mut cache: BTreeMap<String, (PersonalLexicon, ConfusionModel)> = BTreeMap::new();
    let mut abstain = 0usize;
    let mut suggested = 0usize;
    for item in items {
        let Some(term) = item.term.as_deref() else {
            continue;
        };
        if !cache.contains_key(term) {
            let hidden = lexicon.without_target(term);
            let confusion = ConfusionModel::from_lexicon(&hidden);
            cache.insert(term.to_string(), (hidden, confusion));
        }
        let (hidden, confusion) = cache.get(term).unwrap();
        let outcome = suggest(&item.sentence, hidden, confusion, cfg);
        if outcome.suggestions.is_empty() {
            abstain += 1;
        } else {
            suggested += 1;
        }
    }
    json!({
        "samples": items.len(),
        "abstain": abstain,
        "suggested": suggested,
        "abstain_rate": if items.is_empty() { 0.0 } else { abstain as f64 / items.len() as f64 },
    })
}

fn evaluate_ambiguity(
    neutral: &[Item],
    context: &[Item],
    lexicon: &PersonalLexicon,
    confusion: &ConfusionModel,
    cfg: &SuggestionConfig,
) -> Value {
    let mut neutral_suggested = 0usize;
    let mut neutral_failures = Vec::new();
    for item in neutral {
        let outcome = suggest(&item.sentence, lexicon, confusion, cfg);
        if !outcome.suggestions.is_empty() {
            neutral_suggested += 1;
            neutral_failures.push(json!({"id": item.id, "suggestions": outcome.suggestions.len()}));
        }
    }
    let mut context_hits = 0usize;
    let mut context_abstain = 0usize;
    let mut context_wrong = 0usize;
    let mut context_failures = Vec::new();
    for item in context {
        let outcome = suggest(&item.sentence, lexicon, confusion, cfg);
        let expected_target = item.expected_target.clone().or_else(|| item.term.clone());
        let wb = item.wrong_bytes;
        let hit = match (outcome.suggestions.first(), expected_target.as_deref(), wb) {
            (Some(s), Some(target), Some(wb)) => {
                s.start == wb[0] && s.end == wb[1] && s.target == target
            }
            _ => false,
        };
        if hit {
            context_hits += 1;
        } else if outcome.suggestions.is_empty() {
            context_abstain += 1;
            context_failures
                .push(json!({"id": item.id, "actual": "abstain", "expected": expected_target}));
        } else {
            context_wrong += 1;
            context_failures
                .push(json!({"id": item.id, "actual": "wrong", "expected": expected_target}));
        }
    }
    json!({
        "neutral": {
            "samples": neutral.len(),
            "suggested_violations": neutral_suggested,
            "failures": neutral_failures,
        },
        "context": {
            "samples": context.len(),
            "hits": context_hits,
            "abstain": context_abstain,
            "wrong": context_wrong,
            "failures": context_failures,
        },
    })
}

fn evaluate_protection(
    items: &[Item],
    variant: Variant,
    segmenter: Option<&dyn Segmenter>,
    lexicon: &Lexicon,
    personal: &PersonalLexicon,
    confusion: &ConfusionModel,
    cfg: &SuggestionConfig,
) -> Result<Value, String> {
    let mut extraction_violations = 0usize;
    let mut correction_violations = 0usize;
    let mut suggestion_violations = 0usize;
    let mut attribution_violations = 0usize;
    let mut failures = Vec::new();
    for item in items {
        let analysis =
            analyze_variant(&item.before, &item.after, variant, segmenter, Some(lexicon))
                .map_err(|err| format!("analysis failed for {}: {}", item.id, err.code()))?;
        if !attribution_valid(&analysis) {
            attribution_violations += 1;
            failures.push(json!({"id": item.id, "stage": "attribution"}));
        }
        let candidates = analysis
            .decisions
            .iter()
            .filter(|d| d.kind == DecisionKind::Candidate)
            .count();
        if candidates > 0 {
            extraction_violations += 1;
            failures.push(json!({"id": item.id, "stage": "extraction", "candidates": candidates}));
        }
        let wrong = item.wrong.clone().unwrap_or_default();
        let term = item.term.clone().unwrap_or_default();
        let active = vec![ActiveRule {
            rule_id: "protect-check".to_string(),
            revision: 1,
            source: wrong,
            target: term,
        }];
        let corrected = correct(&item.before, &active);
        if corrected.text != item.before {
            correction_violations += 1;
            failures.push(json!({"id": item.id, "stage": "correction"}));
        }
        let outcome = suggest(&item.before, personal, confusion, cfg);
        if !outcome.suggestions.is_empty() {
            suggestion_violations += 1;
            failures.push(json!({
                "id": item.id,
                "stage": "suggestion",
                "suggestions": outcome.suggestions.len(),
            }));
        }
    }
    Ok(json!({
        "samples": items.len(),
        "extraction_violations": extraction_violations,
        "feature_violations": extraction_violations,
        "correction_violations": correction_violations,
        "suggestion_violations": suggestion_violations,
        "attribution_violations": attribution_violations,
        "failures": failures,
    }))
}

fn evaluate_mixed(
    items: &[Item],
    variant: Variant,
    segmenter: Option<&dyn Segmenter>,
    lexicon: &Lexicon,
    personal: &PersonalLexicon,
    confusion: &ConfusionModel,
    cfg: &SuggestionConfig,
) -> Result<Value, String> {
    let mut exact = 0usize;
    let mut attribution_ok = 0usize;
    let mut protected_candidate_violations = 0usize;
    let mut suggestion_protected_violations = 0usize;
    let mut failures = Vec::new();
    for item in items {
        let analysis =
            analyze_variant(&item.before, &item.after, variant, segmenter, Some(lexicon))
                .map_err(|err| format!("analysis failed for {}: {}", item.id, err.code()))?;
        let attr = attribution_valid(&analysis);
        if attr {
            attribution_ok += 1;
        }
        let expected: Vec<(String, String)> = {
            let mut pairs: Vec<(String, String)> = item
                .learnable_pairs
                .iter()
                .map(|p| (p.from.clone(), p.to.clone()))
                .collect();
            pairs.sort();
            pairs
        };
        let actual = candidate_pairs(&analysis.decisions);
        if actual == expected && attr {
            exact += 1;
        } else {
            failures.push(json!({
                "id": item.id,
                "stage": "extraction",
                "expected_pairs": expected.len(),
                "actual_pairs": actual.len(),
            }));
        }
        let protected = find_protected_spans(&item.before);
        for decision in &analysis.decisions {
            if decision.kind == DecisionKind::Candidate
                && protected
                    .iter()
                    .any(|span| span.range.overlaps(decision.before_range))
            {
                protected_candidate_violations += 1;
            }
        }
        let outcome = suggest(&item.before, personal, confusion, cfg);
        let protected_spans = find_protected_spans(&item.before);
        for suggestion in &outcome.suggestions {
            let range = ByteRange::new(suggestion.start, suggestion.end);
            if protected_spans
                .iter()
                .any(|span| span.range.overlaps(range))
            {
                suggestion_protected_violations += 1;
            }
        }
    }
    Ok(json!({
        "samples": items.len(),
        "extraction_exact": exact,
        "attribution_valid": attribution_ok,
        "protected_candidate_violations": protected_candidate_violations,
        "suggestion_protected_violations": suggestion_protected_violations,
        "failures": failures,
    }))
}

fn evaluate_auto_risk(auto: &AutoRiskDoc) -> Value {
    let auto_lexicon = snapshot_from_rules(
        "g-auto",
        auto.pairs
            .iter()
            .enumerate()
            .map(|(idx, pair)| auto_rule(&format!("auto-{idx:02}"), &pair.source, &pair.target))
            .collect(),
    );
    let manual_lexicon = snapshot_from_rules(
        "g-manual",
        auto.pairs
            .iter()
            .enumerate()
            .map(|(idx, pair)| manual_rule(&format!("manual-{idx:02}"), &pair.source, &pair.target))
            .collect(),
    );
    let auto_rules: Vec<ActiveRule> = auto_lexicon.active_rules.clone();
    let manual_rules: Vec<ActiveRule> = manual_lexicon.active_rules.clone();

    let mut base_neg_false = 0usize;
    let mut intercepted_neg_false = 0usize;
    let mut auto_neg_interceptions = 0usize;
    let mut auto_neg_warnings = 0usize;
    let mut manual_neg_warnings = 0usize;
    let mut manual_neg_v1_preserved = 0usize;
    let mut manual_neg_interceptions = 0usize;
    for item in &auto.negative {
        let base = correct(&item.sentence, &auto_rules);
        if base.text != item.sentence {
            base_neg_false += 1;
        }
        let auto_out = apply_with_interception(&item.sentence, &auto_lexicon);
        if auto_out.text != item.sentence {
            intercepted_neg_false += 1;
        }
        auto_neg_interceptions += auto_out.interceptions.len();
        auto_neg_warnings += auto_out.warnings.len();
        let manual_out = apply_with_interception(&item.sentence, &manual_lexicon);
        manual_neg_warnings += manual_out.warnings.len();
        manual_neg_interceptions += manual_out.interceptions.len();
        let manual_v1 = correct(&item.sentence, &manual_rules);
        if manual_out.text == manual_v1.text {
            manual_neg_v1_preserved += 1;
        }
    }
    let mut base_pos_expected = 0usize;
    let mut intercepted_pos_expected = 0usize;
    let mut newly_missed_positive = 0usize;
    let mut auto_pos_interceptions = 0usize;
    let mut manual_pos_warnings = 0usize;
    for item in &auto.positive {
        let base = correct(&item.sentence, &auto_rules);
        if base.text == item.expected {
            base_pos_expected += 1;
        }
        let auto_out = apply_with_interception(&item.sentence, &auto_lexicon);
        if auto_out.text == item.expected {
            intercepted_pos_expected += 1;
        } else {
            newly_missed_positive += 1;
        }
        auto_pos_interceptions += auto_out.interceptions.len();
        let manual_out = apply_with_interception(&item.sentence, &manual_lexicon);
        manual_pos_warnings += manual_out.warnings.len();
    }
    json!({
        "negative_samples": auto.negative.len(),
        "positive_samples": auto.positive.len(),
        "baseline_false_edits": base_neg_false,
        "intercepted_false_edits": intercepted_neg_false,
        "auto_interceptions_on_negative": auto_neg_interceptions,
        "auto_warnings_on_negative": auto_neg_warnings,
        "manual_warnings_on_negative": manual_neg_warnings,
        "manual_interceptions": manual_neg_interceptions,
        "manual_v1_output_preserved_items": manual_neg_v1_preserved,
        "manual_v1_output_preserved": manual_neg_v1_preserved == auto.negative.len(),
        "baseline_positive_applied": base_pos_expected,
        "intercepted_positive_applied": intercepted_pos_expected,
        "newly_missed_positive": newly_missed_positive,
        "auto_positive_interceptions": auto_pos_interceptions,
        "manual_warnings_on_positive": manual_pos_warnings,
        "feature_needed": base_neg_false > 0,
    })
}

fn run_ae_checks(
    dataset: &Dataset,
    variant: Variant,
    segmenter: Option<&dyn Segmenter>,
    lexicon: &Lexicon,
) -> Vec<Value> {
    let acceptance = &dataset.splits.acceptance;
    let mut results = Vec::new();
    let mut record = |ae: &str, pass: bool, detail: Value| {
        results.push(json!({"id": ae, "pass": pass, "detail": detail}));
    };

    // AE1: mixed term extraction and replay must not affect 麦克风.
    {
        let before = acceptance["AE1"]["before"].as_str().unwrap_or("");
        let after = acceptance["AE1"]["after"].as_str().unwrap_or("");
        let pair = (
            acceptance["AE1"]["pair"][0]
                .as_str()
                .unwrap_or("")
                .to_string(),
            acceptance["AE1"]["pair"][1]
                .as_str()
                .unwrap_or("")
                .to_string(),
        );
        let analysis = analyze_variant(before, after, variant, segmenter, Some(lexicon));
        let pairs = analysis
            .as_ref()
            .map(|a| candidate_pairs(&a.decisions))
            .unwrap_or_default();
        let extracted = pairs == vec![pair.clone()];
        let negative_text = acceptance["AE1"]["negative_replay"]["text"]
            .as_str()
            .unwrap_or("麦克风");
        let negative_expected = acceptance["AE1"]["negative_replay"]["expected"]
            .as_str()
            .unwrap_or("麦克风");
        let replay = correct(
            negative_text,
            &[ActiveRule {
                rule_id: "ae1".into(),
                revision: 1,
                source: pair.0,
                target: pair.1,
            }],
        );
        record(
            "AE1",
            extracted && replay.text == negative_expected,
            json!({"extracted_pair": extracted, "negative_replay": replay.text == negative_expected}),
        );
    }

    // AE2: unknown transliteration anchors must not swallow 在 / 里面.
    {
        let before = acceptance["AE2"]["before"].as_str().unwrap_or("");
        let after = acceptance["AE2"]["after"].as_str().unwrap_or("");
        let expected_pair = vec![(
            acceptance["AE2"]["pair"][0]
                .as_str()
                .unwrap_or("")
                .to_string(),
            acceptance["AE2"]["pair"][1]
                .as_str()
                .unwrap_or("")
                .to_string(),
        )];
        let pairs = analyze_variant(before, after, variant, segmenter, Some(lexicon))
            .map(|a| candidate_pairs(&a.decisions))
            .unwrap_or_default();
        let pass = pairs == expected_pair;
        record("AE2", pass, json!({"pairs": pairs}));
    }

    // AE3: local confusion evidence exists, but one target cannot generalize
    // a character substitution across words.
    {
        let target = acceptance["AE3"]["target"].as_str().unwrap_or("Neovim");
        let aliases: Vec<String> = acceptance["AE3"]["aliases"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let rules: Vec<SnapshotRule> = aliases
            .iter()
            .enumerate()
            .map(|(i, alias)| manual_rule(&format!("ae3-{i}"), alias, target))
            .collect();
        let lexicon = snapshot_from_rules("g-ae3", rules);
        let confusion = ConfusionModel::from_lexicon(&lexicon);
        let pair = crate::confusion::normalized_pair('牛', '纽');
        let local = confusion.local_count(target, pair) > 0;
        let cross_word = confusion.can_cross_word(pair);
        let has_reverse_rule = lexicon
            .rules
            .iter()
            .any(|rule| rule.source == "牛" && rule.target == "纽");
        record(
            "AE3",
            local && !cross_word && !has_reverse_rule,
            json!({"local_evidence": local, "cross_word": cross_word, "reverse_rule": has_reverse_rule}),
        );
    }

    // AE4: Mason context support vs an ordinary sentence.
    {
        let positive_sentence = acceptance["AE4"]["positive_sentence"]
            .as_str()
            .unwrap_or("配置梅森和 LSP");
        let negative_sentence = acceptance["AE4"]["negative_sentence"]
            .as_str()
            .unwrap_or("梅森今天到家");
        let probe = acceptance["AE4"]["probe"].as_str().unwrap_or("梅森");
        let target = acceptance["AE4"]["target"].as_str().unwrap_or("Mason");
        let mut rules = vec![
            manual_rule("ae4-0", "马森", target),
            manual_rule("ae4-1", "梅生", target),
            manual_rule("ae4-2", "莱斯皮", "LSP"),
        ];
        rules.sort_by(|a, b| a.id.cmp(&b.id));
        let lexicon = snapshot_from_rules("g-ae4", rules);
        let confusion = ConfusionModel::from_lexicon(&lexicon);
        let cfg = SuggestionConfig::final_config();
        let positive = suggest(positive_sentence, &lexicon, &confusion, &cfg);
        let negative = suggest(negative_sentence, &lexicon, &confusion, &cfg);
        let pos = positive
            .suggestions
            .first()
            .map(|s| s.source == probe && s.target == target)
            .unwrap_or(false);
        let neg = negative.suggestions.is_empty();
        record(
            "AE4",
            pos && neg,
            json!({"positive_hit": pos, "negative_abstain": neg}),
        );
    }

    // AE5: auto short rule interception vs manual warning-only v1 preservation.
    {
        let source = acceptance["AE5"]["source"].as_str().unwrap_or("麦克");
        let target = acceptance["AE5"]["target"].as_str().unwrap_or("Mac");
        let text = acceptance["AE5"]["text"]
            .as_str()
            .unwrap_or("升级麦克风系统");
        let auto_lexicon =
            snapshot_from_rules("g-ae5-auto", vec![auto_rule("ae5-auto", source, target)]);
        let manual_lexicon = snapshot_from_rules(
            "g-ae5-manual",
            vec![manual_rule("ae5-manual", source, target)],
        );
        let auto_out = apply_with_interception(text, &auto_lexicon);
        let manual_out = apply_with_interception(text, &manual_lexicon);
        let v1 = correct(
            text,
            &[ActiveRule {
                rule_id: "ae5-manual".into(),
                revision: 1,
                source: source.into(),
                target: target.into(),
            }],
        );
        let pass = auto_out.text == text
            && auto_out.applied.is_empty()
            && !auto_out.interceptions.is_empty()
            && manual_out.interceptions.is_empty()
            && !manual_out.warnings.is_empty()
            && manual_out.text == v1.text;
        record(
            "AE5",
            pass,
            json!({
                "auto_unchanged": auto_out.text == text,
                "auto_applied": auto_out.applied.len(),
                "auto_interceptions": auto_out.interceptions.len(),
                "manual_warnings": manual_out.warnings.len(),
                "manual_v1_preserved": manual_out.text == v1.text,
            }),
        );
    }

    // AE6: command section produces no features/suggestions.
    {
        let before = acceptance["AE6"]["before"].as_str().unwrap_or("");
        let after = acceptance["AE6"]["after"].as_str().unwrap_or("");
        let expected_pair = (
            acceptance["AE6"]["pair"][0]
                .as_str()
                .unwrap_or("")
                .to_string(),
            acceptance["AE6"]["pair"][1]
                .as_str()
                .unwrap_or("")
                .to_string(),
        );
        let analysis = analyze_variant(before, after, variant, segmenter, Some(lexicon));
        let pairs = analysis
            .as_ref()
            .map(|a| candidate_pairs(&a.decisions))
            .unwrap_or_default();
        let extraction = pairs == vec![expected_pair.clone()];
        let lexicon_rules = snapshot_from_rules(
            "g-ae6",
            vec![manual_rule("ae6", &expected_pair.0, &expected_pair.1)],
        );
        let confusion = ConfusionModel::from_lexicon(&lexicon_rules);
        let outcome = suggest(
            before,
            &lexicon_rules,
            &confusion,
            &SuggestionConfig::final_config(),
        );
        let second_start = before.rfind(&expected_pair.0).unwrap_or(before.len());
        let command_span = ByteRange::new(second_start, second_start + expected_pair.0.len());
        let suggestion_protected = outcome
            .suggestions
            .iter()
            .any(|s| ByteRange::new(s.start, s.end).overlaps(command_span));
        let pass = extraction && !suggestion_protected;
        record(
            "AE6",
            pass,
            json!({
                "extraction": extraction,
                "command_suggestion_violation": suggestion_protected,
            }),
        );
    }

    // AE7: storage-backed pause and clear update the snapshot immediately and
    // never learn a reverse rule.
    {
        let source = acceptance["AE7"]["source"].as_str().unwrap_or("牛维姆");
        let target = acceptance["AE7"]["target"].as_str().unwrap_or("Neovim");
        let temp = match TempDir::new() {
            Ok(temp) => temp,
            Err(_) => {
                record("AE7", false, json!({"error": "tempdir"}));
                return results;
            }
        };
        let now = match parse_time(FIXED_NOW) {
            Ok(now) => now,
            Err(_) => {
                record("AE7", false, json!({"error": "time"}));
                return results;
            }
        };
        let pass;
        let detail;
        match init(temp.path(), Some("g-ae7")).and_then(|_| open_store(temp.path(), now)) {
            Ok(store) => {
                let rule = match store.add_rule(source, target, STATE_ACTIVE, false) {
                    Ok(rule) => rule,
                    Err(err) => {
                        record("AE7", false, json!({"error": err.code()}));
                        return results;
                    }
                };
                let before_positive = store
                    .memory_snapshot()
                    .map(|s| {
                        s.rules
                            .iter()
                            .any(|r| r.source == source && r.is_positive_evidence())
                    })
                    .unwrap_or(false);
                let before_text = format!("用{target}打开");
                let display_start = before_text.find(target).unwrap_or(0);
                let revert = LearnRequest {
                    event_id: "ae7-revert".into(),
                    created_at: FIXED_CREATED_AT.into(),
                    utterance_id: "ae7-revert-u".into(),
                    db_generation: store.db_generation().to_string(),
                    segments: vec![LearnSegment {
                        stage: "asr".into(),
                        before: before_text.clone(),
                        after: format!("用{source}打开"),
                        applied: vec![AppliedRef {
                            occurrence_id: "ae7-occ".into(),
                            rule_id: rule.id.clone(),
                            revision: rule.revision,
                            from: source.into(),
                            to: target.into(),
                            source_bytes: ByteRange::new(
                                display_start,
                                display_start + target.len(),
                            ),
                            display_bytes: ByteRange::new(
                                display_start,
                                display_start + target.len(),
                            ),
                        }],
                    }],
                };
                let paused_outcome = store.learn(&revert);
                let paused_ok = paused_outcome
                    .map(|outcome| outcome.paused == 1)
                    .unwrap_or(false);
                let paused_positive = store
                    .memory_snapshot()
                    .map(|s| {
                        s.rules
                            .iter()
                            .any(|r| r.source == source && r.is_positive_evidence())
                    })
                    .unwrap_or(true);
                let paused_state = store
                    .memory_snapshot()
                    .map(|s| {
                        s.rules
                            .iter()
                            .find(|r| r.source == source && r.target == target)
                            .map(|r| r.state.clone())
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                let reverse_rule = store
                    .memory_snapshot()
                    .map(|s| {
                        s.rules
                            .iter()
                            .any(|r| r.source == target && r.target == source)
                    })
                    .unwrap_or(true);
                let paused_lexicon = store
                    .memory_snapshot()
                    .map(|s| PersonalLexicon::from_snapshot(&s))
                    .unwrap_or_else(|_| snapshot_from_rules("g-ae7", Vec::new()));
                let paused_confusion = ConfusionModel::from_lexicon(&paused_lexicon);
                let paused_suggestions = suggest(
                    "配置牛威姆插件",
                    &paused_lexicon,
                    &paused_confusion,
                    &SuggestionConfig::final_config(),
                )
                .suggestions
                .len();
                let old_generation = store.db_generation().to_string();
                let clear_result = store.clear(true);
                let (new_generation_ok, cleared_ok, cleared_generation) = match clear_result {
                    Ok(new_gen) => {
                        let reopened = open_readonly(temp.path())
                            .ok()
                            .flatten()
                            .and_then(|ro| ro.memory_snapshot().ok());
                        match reopened {
                            Some(snapshot) => (
                                new_gen != old_generation && snapshot.generation == new_gen,
                                snapshot.rules.is_empty(),
                                snapshot.generation,
                            ),
                            None => (new_gen != old_generation, false, String::new()),
                        }
                    }
                    Err(_) => (false, false, String::new()),
                };
                pass = before_positive
                    && paused_ok
                    && !paused_positive
                    && paused_state == STATE_PAUSED
                    && !reverse_rule
                    && paused_suggestions == 0
                    && new_generation_ok
                    && cleared_ok;
                detail = json!({
                    "before_positive": before_positive,
                    "paused": paused_ok,
                    "paused_state": paused_state,
                    "paused_still_positive": paused_positive,
                    "reverse_rule": reverse_rule,
                    "paused_suggestions": paused_suggestions,
                    "new_generation": new_generation_ok,
                    "cleared": cleared_ok,
                    "cleared_generation_kept_distinct": cleared_generation != old_generation,
                });
            }
            Err(err) => {
                pass = false;
                detail = json!({"error": err.code()});
            }
        }
        record("AE7", pass, detail);
    }
    results
}

pub fn run_replay(
    dataset_dir: &Path,
    suite: &str,
    variant_label: &str,
    segmenter: Option<&dyn Segmenter>,
    limit: Option<usize>,
) -> Result<Value, String> {
    let dataset = Dataset::load(dataset_dir)?;
    let variant =
        Variant::parse(variant_label).ok_or_else(|| format!("unknown variant: {variant_label}"))?;
    if variant.needs_segmenter() && segmenter.is_none() {
        return Err(format!("variant {} requires a segmenter", variant.label()));
    }
    let lexicon = Lexicon::from_doc(&dataset.lexicon);
    let split: Split = dataset.split(suite)?.clone();
    let known = limited(&split.teaching_known, limit);
    let unseen = limited(&split.teaching_unseen, limit);
    let negatives = limited(&split.negative, limit);
    let ambiguity_neutral = limited(&split.ambiguity_neutral, limit);
    let ambiguity_context = limited(&split.ambiguity_context, limit);
    let protection = limited(&split.protection, limit);
    let mixed = limited(&split.mixed, limit);

    let teaching = evaluate_teaching(&known, &unseen, variant, segmenter, &lexicon)?;
    let snapshot = build_snapshot_for_terms(&dataset.terms, suite)?;
    let personal = PersonalLexicon::from_snapshot(&snapshot);
    let confusion = ConfusionModel::from_lexicon(&personal);

    let groups = [
        ("personal_only", SuggestionConfig::personal_only()),
        ("personal_confusion", SuggestionConfig::personal_confusion()),
        (
            "personal_confusion_context",
            SuggestionConfig::final_config(),
        ),
        ("personal_context", SuggestionConfig::personal_context()),
        ("extended_final", SuggestionConfig::extended_final()),
    ];
    let mut suggestion_groups = Map::new();
    let mut suggestion_rows = Map::new();
    let mut group_failures = Map::new();
    let mut negative_groups = Map::new();
    for (name, cfg) in &groups {
        let metrics = evaluate_suggestion_group(&unseen, &personal, &confusion, cfg);
        suggestion_groups.insert(
            name.to_string(),
            json!({
                "samples": metrics.samples,
                "top1_correct": metrics.top1_correct,
                "top3_correct": metrics.top3_correct,
                "coverage": metrics.coverage,
                "abstain": metrics.abstain,
                "gold_in_pool": metrics.gold_in_pool,
                "candidate_missing": metrics.candidate_missing,
                "ranking_error": metrics.ranking_error,
                "top1_rate": if metrics.samples == 0 { 0.0 } else { metrics.top1_correct as f64 / metrics.samples as f64 },
                "coverage_rate": if metrics.samples == 0 { 0.0 } else { metrics.coverage as f64 / metrics.samples as f64 },
            }),
        );
        suggestion_rows.insert(name.to_string(), Value::Array(metrics.rows));
        group_failures.insert(name.to_string(), Value::Array(metrics.failures));
        negative_groups.insert(
            name.to_string(),
            evaluate_negative_group(&negatives, &personal, &confusion, cfg),
        );
    }
    let final_cfg = SuggestionConfig::final_config();
    let target_hidden = evaluate_target_hidden(&unseen, &personal, &final_cfg);
    let ambiguity = evaluate_ambiguity(
        &ambiguity_neutral,
        &ambiguity_context,
        &personal,
        &confusion,
        &final_cfg,
    );
    let protection_report = evaluate_protection(
        &protection,
        variant,
        segmenter,
        &lexicon,
        &personal,
        &confusion,
        &final_cfg,
    )?;
    let mixed_report = evaluate_mixed(
        &mixed, variant, segmenter, &lexicon, &personal, &confusion, &final_cfg,
    )?;
    let auto_interception = evaluate_auto_risk(&dataset.auto_risk);
    let acceptance = run_ae_checks(&dataset, variant, segmenter, &lexicon);

    let mut failures = Vec::new();
    failures.extend(teaching.failures.clone());
    for item in &acceptance {
        if !item["pass"].as_bool().unwrap_or(false) {
            failures
                .push(json!({"id": item["id"], "stage": "acceptance", "detail": item["detail"]}));
        }
    }
    if let Some(final_failures) = group_failures
        .get("personal_confusion_context")
        .and_then(|v| v.as_array())
    {
        for failure in final_failures {
            failures.push(failure.clone());
        }
    }
    for key in ["protection", "mixed"] {
        let report = if key == "protection" {
            &protection_report
        } else {
            &mixed_report
        };
        if let Some(list) = report.get("failures").and_then(|v| v.as_array()) {
            for failure in list {
                failures.push(failure.clone());
            }
        }
    }
    let mut failure_ids: Vec<String> = failures
        .iter()
        .filter_map(|f| f.get("id").and_then(|v| v.as_str()).map(str::to_string))
        .collect();
    failure_ids.sort();
    failure_ids.dedup();

    Ok(json!({
        "version": 1,
        "report_kind": "lightweight-nlp-replay",
        "variant": variant.label(),
        "suite": suite,
        "seed": dataset.manifest.seed,
        "dataset": {
            "files": dataset.manifest.files,
            "counts": dataset.manifest.counts,
            "terms": dataset.terms.terms.len(),
        },
        "config": ConfigReport::from(&final_cfg),
        "teaching": teaching.report,
        "suggestions": {
            "groups": suggestion_groups,
            "item_outcomes": suggestion_rows,
            "failures": group_failures,
            "target_hidden_abstain": target_hidden,
            "negatives": negative_groups,
        },
        "acceptance": acceptance,
        "auto_interception": auto_interception,
        "ambiguity": ambiguity,
        "protection": protection_report,
        "mixed": mixed_report,
        "failures": failures,
        "failure_ids": failure_ids,
    }))
}

pub fn write_report(value: &Value, out: Option<&Path>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|err| format!("serialize report: {err}"))?
        + "\n";
    if let Some(path) = out {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("create report dir: {err}"))?;
        }
        std::fs::write(path, text).map_err(|err| format!("write report: {err}"))?;
    } else {
        print!("{text}");
    }
    Ok(())
}
