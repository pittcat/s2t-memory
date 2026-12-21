use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use memory_core::{correct, ActiveRule, AppliedRef, ByteRange, DecisionKind};
use memory_storage::repository::{LearnRequest, LearnSegment};
use memory_storage::{init, open_store, parse_time, SnapshotRule, STATE_ACTIVE, STATE_PAUSED};
use serde::Deserialize;
use serde_json::{json, Value};
use tempfile::TempDir;

use crate::alignment::{
    analyze_reeval_variant, ReevalAnalysis, ReevalPolicy, ReevalSegmenters, ReevalVariant, Variant,
};
use crate::config::SuggestionConfig;
use crate::confusion::ConfusionModel;
use crate::model::LexiconDoc;
use crate::personal::PersonalLexicon;
use crate::ranking::suggest;
use crate::segment::{Lexicon, LightweightSegmenter, Segmenter};

const FIXED_NOW: &str = "2026-12-20T02:01:00Z";
const FIXED_CREATED_AT: &str = "2026-12-20T02:00:00Z";

#[derive(Debug, Deserialize)]
struct InputsDoc {
    #[allow(dead_code)]
    version: u32,
    #[allow(dead_code)]
    seed: u64,
    #[allow(dead_code)]
    suite: String,
    lexicon_conditions: BTreeMap<String, String>,
    #[serde(default)]
    groups: Vec<InputGroup>,
    #[serde(default)]
    protection: Vec<ProtectionInput>,
    #[serde(default)]
    revoke: Vec<RevokeInput>,
}

#[derive(Debug, Deserialize)]
struct InputGroup {
    group_id: String,
    teaching: TeachingInput,
}

#[derive(Debug, Deserialize)]
struct TeachingInput {
    #[allow(dead_code)]
    id: String,
    before: String,
    after: String,
}

#[derive(Debug, Deserialize)]
struct ProtectionInput {
    id: String,
    before: String,
    after: String,
}

#[derive(Debug, Deserialize)]
struct RevokeInput {
    id: String,
    kind: String,
    source: String,
    target: String,
    display_sentence: String,
    restored_sentence: String,
    display_bytes: [usize; 2],
    source_bytes: [usize; 2],
    ref_revision: u64,
}

#[derive(Debug, Deserialize)]
struct ReplayRequestDoc {
    requests: Vec<ReplayRequest>,
}

#[derive(Debug, Deserialize)]
struct ReplayRequest {
    id: String,
    text: String,
    #[serde(default)]
    rules: Vec<RulePair>,
}

#[derive(Debug, Deserialize)]
struct RulePair {
    source: String,
    target: String,
}

#[derive(Debug, Deserialize)]
struct SuggestRequestDoc {
    requests: Vec<SuggestRequest>,
}

#[derive(Debug, Deserialize)]
struct SuggestRequest {
    id: String,
    sentence: String,
    known_alias: String,
    target: String,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text =
        std::fs::read_to_string(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    serde_json::from_str(&text).map_err(|err| format!("parse {}: {err}", path.display()))
}

fn write_output(value: &Value, out: Option<&Path>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|err| format!("serialize output: {err}"))?
        + "\n";
    if let Some(path) = out {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("create output dir: {err}"))?;
        }
        std::fs::write(path, text).map_err(|err| format!("write output: {err}"))?;
    } else {
        print!("{text}");
    }
    Ok(())
}

fn kind_label(kind: DecisionKind) -> &'static str {
    match kind {
        DecisionKind::Candidate => "candidate",
        DecisionKind::Skip => "skip",
        DecisionKind::Reverted => "reverted",
        DecisionKind::Uncertain => "uncertain",
        DecisionKind::Ambiguous => "ambiguous",
    }
}

fn analysis_to_json(analysis: &ReevalAnalysis) -> Value {
    let raw_count = analysis.raw_changes.len();
    let mut seen = vec![0usize; raw_count];
    let mut duplicate_attributions = 0usize;
    let mut out_of_range = 0usize;
    for decision in &analysis.decisions {
        for id in &decision.change_ids {
            if *id >= raw_count {
                out_of_range += 1;
            } else {
                seen[*id] += 1;
                if seen[*id] > 1 {
                    duplicate_attributions += 1;
                }
            }
        }
    }
    let missing_attributions = seen.iter().filter(|count| **count == 0).count();
    let decisions: Vec<Value> = analysis
        .decisions
        .iter()
        .enumerate()
        .map(|(index, decision)| {
            let trace = &decision.trace;
            json!({
                "change_index": index,
                "change_ids": decision.change_ids,
                "kind": kind_label(decision.kind),
                "from": decision.from,
                "to": decision.to,
                "reason": decision.reason,
                "before_bytes": decision.before_range,
                "after_bytes": decision.after_range,
                "protected": decision.protected,
                "boundary_confirmed": decision.boundary_confirmed,
                "trace": {
                    "raw_before_bytes": trace.raw_before,
                    "raw_after_bytes": trace.raw_after,
                    "raw_scheme_count": trace.raw_scheme_count,
                    "budget_exceeded": trace.budget_exceeded,
                    "ambiguous_fallback": trace.ambiguous_fallback,
                    "fallback_b": trace.fallback_b,
                    "selected": {
                        "before_bytes": trace.selected.before,
                        "after_bytes": trace.selected.after,
                        "score": trace.selected.score,
                        "boundary_confirmed": trace.selected.boundary_confirmed,
                    },
                    "proposed": trace.proposed.iter().map(|scheme| json!({
                        "before_bytes": scheme.before,
                        "after_bytes": scheme.after,
                        "score": scheme.score,
                        "boundary_confirmed": scheme.boundary_confirmed,
                    })).collect::<Vec<_>>(),
                },
            })
        })
        .collect();
    json!({
        "reconstruction_ok": true,
        "error_code": Value::Null,
        "raw_count": raw_count,
        "attribution": {
            "valid": duplicate_attributions == 0 && missing_attributions == 0 && out_of_range == 0,
            "duplicates": duplicate_attributions,
            "missing": missing_attributions,
            "out_of_range": out_of_range,
        },
        "decisions": decisions,
    })
}

fn error_analysis_json(code: &str) -> Value {
    json!({
        "reconstruction_ok": false,
        "error_code": code,
        "raw_count": Value::Null,
        "attribution": {"valid": false, "duplicates": 0, "missing": 0, "out_of_range": 0},
        "decisions": [],
    })
}

fn analyze_item(
    before: &str,
    after: &str,
    variant: ReevalVariant,
    segmenters: ReevalSegmenters<'_>,
    lexicon: &Lexicon,
    policy: &ReevalPolicy,
) -> Value {
    match analyze_reeval_variant(before, after, variant, segmenters, Some(lexicon), policy) {
        Ok(analysis) => analysis_to_json(&analysis),
        Err(err) => error_analysis_json(err.code()),
    }
}

pub fn run_extract<F>(
    flags: &BTreeMap<String, String>,
    bools: &std::collections::BTreeSet<String>,
    fixed_variant: Option<Variant>,
    factory: F,
) -> Result<Value, String>
where
    F: FnOnce(&Lexicon, bool) -> Result<Box<dyn Segmenter>, String>,
{
    let dataset = flags
        .get("dataset")
        .map(PathBuf::from)
        .ok_or_else(|| "missing --dataset".to_string())?;
    let suite = flags
        .get("suite")
        .cloned()
        .unwrap_or_else(|| "validation".to_string());
    let lexicon_condition = flags
        .get("lexicon-condition")
        .cloned()
        .unwrap_or_else(|| "K0".to_string())
        .to_ascii_uppercase();
    let raw_variant = flags
        .get("variant")
        .ok_or_else(|| "missing --variant".to_string())?
        .to_ascii_lowercase();
    let (variant, label) = match raw_variant.as_str() {
        "a" => {
            if fixed_variant.is_some() {
                return Err("variant A requires the memory-nlp binary".to_string());
            }
            (ReevalVariant::A, "A")
        }
        "b" => {
            if fixed_variant.is_some() {
                return Err("variant B requires the memory-nlp binary".to_string());
            }
            (ReevalVariant::B, "B")
        }
        "c" => {
            if fixed_variant.is_some() {
                return Err("variant C requires the memory-nlp binary".to_string());
            }
            (ReevalVariant::C, "C")
        }
        "d" => match fixed_variant {
            Some(Variant::D) => (ReevalVariant::D, "D"),
            _ => return Err("variant D requires the compact Jieba binary".to_string()),
        },
        "e" => match fixed_variant {
            Some(Variant::E) => (ReevalVariant::E, "E"),
            _ => return Err("variant E requires the full Jieba binary".to_string()),
        },
        "f" => match fixed_variant {
            Some(Variant::D) => (ReevalVariant::F, "F-cd"),
            Some(Variant::E) => (ReevalVariant::F, "F-ce"),
            _ => return Err("variant F requires a Jieba experiment binary".to_string()),
        },
        "f-cd" => match fixed_variant {
            Some(Variant::D) => (ReevalVariant::F, "F-cd"),
            _ => return Err("variant F-cd requires the compact Jieba binary".to_string()),
        },
        "f-ce" => match fixed_variant {
            Some(Variant::E) => (ReevalVariant::F, "F-ce"),
            _ => return Err("variant F-ce requires the full Jieba binary".to_string()),
        },
        other => return Err(format!("unknown --variant: {other}")),
    };
    let hmm = bools.contains("hmm");
    let enforce_lexicon_confirmation = !bools.contains("no-lexicon-confirm");
    let out = flags.get("out").map(PathBuf::from);
    let inputs_path = dataset.join(format!("inputs_{suite}.json"));
    let inputs: InputsDoc = read_json(&inputs_path)?;
    let lexicon_rel = inputs
        .lexicon_conditions
        .get(&lexicon_condition)
        .ok_or_else(|| format!("unknown lexicon condition: {lexicon_condition}"))?;
    let lexicon_doc: LexiconDoc = read_json(&dataset.join(lexicon_rel))?;
    let lexicon = Lexicon::from_doc(&lexicon_doc);

    let mut owned_primary: Option<Box<dyn Segmenter>> = None;
    let mut owned_secondary: Option<Box<dyn Segmenter>> = None;
    let mut segmenter_names: Vec<String> = Vec::new();
    match variant {
        ReevalVariant::A | ReevalVariant::B => {}
        ReevalVariant::C => {
            let seg = factory(&lexicon, hmm)?;
            segmenter_names.push(seg.name().to_string());
            owned_primary = Some(seg);
        }
        ReevalVariant::D | ReevalVariant::E => {
            let seg = factory(&lexicon, hmm)?;
            segmenter_names.push(seg.name().to_string());
            owned_primary = Some(seg);
        }
        ReevalVariant::F => {
            let jieba = factory(&lexicon, hmm)?;
            segmenter_names.push(jieba.name().to_string());
            owned_secondary = Some(jieba);
            let lightweight: Box<dyn Segmenter> =
                Box::new(LightweightSegmenter::new(lexicon.clone()));
            segmenter_names.insert(0, lightweight.name().to_string());
            owned_primary = Some(lightweight);
        }
    }
    let segmenters = ReevalSegmenters {
        primary: owned_primary.as_deref(),
        secondary: owned_secondary.as_deref(),
    };
    let policy = ReevalPolicy {
        allow_cjk_terms: true,
        allow_latin_typos: true,
        enforce_lexicon_confirmation,
    };

    let groups: Vec<Value> = inputs
        .groups
        .iter()
        .map(|group| {
            let analysis = analyze_item(
                &group.teaching.before,
                &group.teaching.after,
                variant,
                segmenters,
                &lexicon,
                &policy,
            );
            json!({
                "group_id": group.group_id,
                "teaching_id": group.teaching.id,
                "analysis": analysis,
            })
        })
        .collect();
    let protection: Vec<Value> = inputs
        .protection
        .iter()
        .map(|item| {
            let analysis = analyze_item(
                &item.before,
                &item.after,
                variant,
                segmenters,
                &lexicon,
                &policy,
            );
            json!({"id": item.id, "analysis": analysis})
        })
        .collect();
    Ok(json!({
        "version": 1,
        "kind": "jieba-reeval-extract",
        "suite": suite,
        "variant": label,
        "variant_symbol": match variant {
            ReevalVariant::A => "A",
            ReevalVariant::B => "B",
            ReevalVariant::C => "C",
            ReevalVariant::D => "D",
            ReevalVariant::E => "E",
            ReevalVariant::F => "F",
        },
        "lexicon_condition": lexicon_condition,
        "hmm": hmm,
        "enforce_lexicon_confirmation": enforce_lexicon_confirmation,
        "allow_cjk_terms": true,
        "allow_latin_typos": true,
        "segmenter_names": segmenter_names,
        "groups": groups,
        "protection": protection,
    }))
    .and_then(|value| {
        write_output(&value, out.as_deref())?;
        Ok(value)
    })
}

pub fn run_replay(flags: &BTreeMap<String, String>) -> Result<(), String> {
    let requests_path = flags
        .get("requests")
        .map(PathBuf::from)
        .ok_or_else(|| "missing --requests".to_string())?;
    let out = flags.get("out").map(PathBuf::from);
    let doc: ReplayRequestDoc = read_json(&requests_path)?;
    let responses: Vec<Value> = doc
        .requests
        .iter()
        .map(|request| {
            let rules: Vec<ActiveRule> = request
                .rules
                .iter()
                .enumerate()
                .map(|(idx, pair)| ActiveRule {
                    rule_id: format!("sim-{idx:05}"),
                    revision: 1,
                    source: pair.source.clone(),
                    target: pair.target.clone(),
                })
                .collect();
            let corrected = correct(&request.text, &rules);
            let applied_pairs: Vec<Value> = corrected
                .applied
                .iter()
                .map(|item| json!([item.from, item.to]))
                .collect();
            json!({
                "id": request.id,
                "corrected_text": corrected.text,
                "applied_count": corrected.applied.len(),
                "applied_pairs": applied_pairs,
            })
        })
        .collect();
    let value = json!({"version": 1, "kind": "jieba-reeval-replay", "responses": responses});
    write_output(&value, out.as_deref())?;
    Ok(())
}

pub fn run_revoke(flags: &BTreeMap<String, String>) -> Result<(), String> {
    let dataset = flags
        .get("dataset")
        .map(PathBuf::from)
        .ok_or_else(|| "missing --dataset".to_string())?;
    let suite = flags
        .get("suite")
        .cloned()
        .unwrap_or_else(|| "validation".to_string());
    let out = flags.get("out").map(PathBuf::from);
    let inputs: InputsDoc = read_json(&dataset.join(format!("inputs_{suite}.json")))?;
    let mut results: Vec<Value> = Vec::new();
    for item in &inputs.revoke {
        let temp = TempDir::new().map_err(|err| format!("tempdir failed: {err}"))?;
        let now = parse_time(FIXED_NOW).map_err(|err| format!("time failed: {}", err.code()))?;
        let record = (|| -> Result<Value, String> {
            init(temp.path(), Some("g-revoke")).map_err(|err| format!("init: {}", err.code()))?;
            let store =
                open_store(temp.path(), now).map_err(|err| format!("open: {}", err.code()))?;
            let rule = store
                .add_rule(&item.source, &item.target, STATE_ACTIVE, false)
                .map_err(|err| format!("add_rule: {}", err.code()))?;
            let rule_id = rule.id.clone();
            if item.kind == "expired_reference" {
                store
                    .edit_rule(&rule_id, None, None, false)
                    .map_err(|err| format!("edit_rule: {}", err.code()))?;
            }
            let display = ByteRange::new(item.display_bytes[0], item.display_bytes[1]);
            let source_range = ByteRange::new(item.source_bytes[0], item.source_bytes[1]);
            let applied = AppliedRef {
                occurrence_id: "reeval-occ".to_string(),
                rule_id: rule_id.clone(),
                revision: item.ref_revision,
                from: item.source.clone(),
                to: item.target.clone(),
                source_bytes: source_range,
                display_bytes: display,
            };
            let request = LearnRequest {
                event_id: format!("reeval-{}", item.id),
                created_at: FIXED_CREATED_AT.to_string(),
                utterance_id: format!("reeval-u-{}", item.id),
                db_generation: store.db_generation().to_string(),
                segments: vec![LearnSegment {
                    stage: "asr".to_string(),
                    before: item.display_sentence.clone(),
                    after: item.restored_sentence.clone(),
                    applied: vec![applied],
                }],
            };
            let outcome = store
                .learn(&request)
                .map_err(|err| format!("learn: {}", err.code()))?;
            let snapshot = store
                .memory_snapshot()
                .map_err(|err| format!("snapshot: {}", err.code()))?;
            let final_rule = snapshot.rules.iter().find(|r| r.id == rule_id);
            let reverse_rule_present = snapshot
                .rules
                .iter()
                .any(|r| r.source == item.target && r.target == item.source);
            let rules: Vec<Value> = snapshot
                .rules
                .iter()
                .map(|r| {
                    json!({
                        "source": r.source,
                        "target": r.target,
                        "state": r.state,
                        "revision": r.revision,
                        "origin": r.origin,
                    })
                })
                .collect();
            Ok(json!({
                "id": item.id,
                "kind": item.kind,
                "learn_ok": true,
                "error_code": Value::Null,
                "outcome": outcome,
                "final_rule_state": final_rule.map(|r| r.state.clone()),
                "final_rule_revision": final_rule.map(|r| r.revision),
                "expected_paused_state": STATE_PAUSED,
                "rule_count": snapshot.rules.len(),
                "reverse_rule_present": reverse_rule_present,
                "rules": rules,
            }))
        })();
        results.push(match record {
            Ok(value) => value,
            Err(message) => json!({
                "id": item.id,
                "kind": item.kind,
                "learn_ok": false,
                "error_code": message,
                "outcome": Value::Null,
                "final_rule_state": Value::Null,
                "final_rule_revision": Value::Null,
                "rule_count": Value::Null,
                "reverse_rule_present": Value::Null,
                "rules": [],
            }),
        });
    }
    let value = json!({
        "version": 1,
        "kind": "jieba-reeval-revoke",
        "suite": suite,
        "results": results,
    });
    write_output(&value, out.as_deref())?;
    Ok(())
}

pub fn run_suggest(flags: &BTreeMap<String, String>) -> Result<(), String> {
    let requests_path = flags
        .get("requests")
        .map(PathBuf::from)
        .ok_or_else(|| "missing --requests".to_string())?;
    let out = flags.get("out").map(PathBuf::from);
    let doc: SuggestRequestDoc = read_json(&requests_path)?;
    let cfg = SuggestionConfig::final_config();
    let responses: Vec<Value> = doc
        .requests
        .iter()
        .map(|request| {
            let rule = SnapshotRule {
                id: "suggest-known".to_string(),
                scope: "personal".to_string(),
                source: request.known_alias.clone(),
                target: request.target.clone(),
                state: STATE_ACTIVE.to_string(),
                origin: "manual".to_string(),
                revision: 1,
                confirmed_revision: Some(1),
                experiment_policy_version: None,
                auto_policy_version: None,
                auto_revision: None,
            };
            let lexicon = PersonalLexicon::from_rules("g-suggest".to_string(), vec![rule]);
            let confusion = ConfusionModel::from_lexicon(&lexicon);
            let outcome = suggest(&request.sentence, &lexicon, &confusion, &cfg);
            json!({
                "id": request.id,
                "suggestions": outcome.suggestions,
                "candidate_count": outcome.candidates.len(),
            })
        })
        .collect();
    let value = json!({
        "version": 1,
        "kind": "jieba-reeval-suggest",
        "responses": responses,
    });
    write_output(&value, out.as_deref())?;
    Ok(())
}

pub fn run_analyze<F>(
    flags: &BTreeMap<String, String>,
    bools: &std::collections::BTreeSet<String>,
    fixed_variant: Option<Variant>,
    factory: F,
) -> Result<Value, String>
where
    F: FnOnce(&Lexicon, bool) -> Result<Box<dyn Segmenter>, String>,
{
    let raw_variant = flags
        .get("variant")
        .ok_or_else(|| "missing --variant".to_string())?
        .to_ascii_lowercase();
    let (variant, label) = match raw_variant.as_str() {
        "a" => (ReevalVariant::A, "A"),
        "b" => (ReevalVariant::B, "B"),
        "c" => {
            if fixed_variant.is_some() {
                return Err("variant C requires the memory-nlp binary".to_string());
            }
            (ReevalVariant::C, "C")
        }
        "d" => match fixed_variant {
            Some(Variant::D) => (ReevalVariant::D, "D"),
            _ => return Err("variant D requires the compact Jieba binary".to_string()),
        },
        "e" => match fixed_variant {
            Some(Variant::E) => (ReevalVariant::E, "E"),
            _ => return Err("variant E requires the full Jieba binary".to_string()),
        },
        "f" => match fixed_variant {
            Some(Variant::D) => (ReevalVariant::F, "F-cd"),
            Some(Variant::E) => (ReevalVariant::F, "F-ce"),
            _ => return Err("variant F requires a Jieba experiment binary".to_string()),
        },
        "f-cd" => match fixed_variant {
            Some(Variant::D) => (ReevalVariant::F, "F-cd"),
            _ => return Err("variant F-cd requires the compact Jieba binary".to_string()),
        },
        "f-ce" => match fixed_variant {
            Some(Variant::E) => (ReevalVariant::F, "F-ce"),
            _ => return Err("variant F-ce requires the full Jieba binary".to_string()),
        },
        other => return Err(format!("unknown --variant: {other}")),
    };
    let lexicon_doc = match flags.get("lexicon") {
        Some(path) => read_json::<LexiconDoc>(Path::new(path))?,
        None => LexiconDoc {
            version: 1,
            seed: 0,
            words: Vec::new(),
        },
    };
    let lexicon = Lexicon::from_doc(&lexicon_doc);
    let hmm = bools.contains("hmm");
    let out = flags.get("out").map(PathBuf::from);
    let mut owned_primary: Option<Box<dyn Segmenter>> = None;
    let mut owned_secondary: Option<Box<dyn Segmenter>> = None;
    match variant {
        ReevalVariant::A | ReevalVariant::B => {}
        ReevalVariant::C | ReevalVariant::D | ReevalVariant::E => {
            owned_primary = Some(factory(&lexicon, hmm)?);
        }
        ReevalVariant::F => {
            owned_secondary = Some(factory(&lexicon, hmm)?);
            owned_primary = Some(Box::new(LightweightSegmenter::new(lexicon.clone())));
        }
    }
    let segmenters = ReevalSegmenters {
        primary: owned_primary.as_deref(),
        secondary: owned_secondary.as_deref(),
    };
    let policy = ReevalPolicy {
        allow_cjk_terms: true,
        allow_latin_typos: true,
        enforce_lexicon_confirmation: !bools.contains("no-lexicon-confirm"),
    };
    let mut input = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)
        .map_err(|err| format!("read stdin: {err}"))?;
    let value: Value =
        serde_json::from_str(&input).map_err(|err| format!("invalid stdin json: {err}"))?;
    let before = value
        .get("before")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing before field".to_string())?;
    let after = value
        .get("after")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing after field".to_string())?;
    let analysis =
        analyze_reeval_variant(before, after, variant, segmenters, Some(&lexicon), &policy)
            .map_err(|err| format!("analyze failed: {}", err.code()))?;
    let output = json!({
        "v": 1,
        "variant": label,
        "raw_changes": analysis.raw_changes.len(),
        "candidates": analysis.decisions.iter().filter(|d| d.kind == DecisionKind::Candidate).count(),
    });
    write_output(&output, out.as_deref())?;
    Ok(output)
}

#[derive(Debug, Deserialize)]
struct SequenceRequestDoc {
    steps: Vec<SequenceStep>,
}

#[derive(Debug, Deserialize)]
struct SequenceStep {
    step_id: String,
    #[serde(default)]
    add_rules: Vec<RulePair>,
    #[serde(default)]
    texts: Vec<SequenceText>,
}

#[derive(Debug, Deserialize)]
struct SequenceText {
    id: String,
    text: String,
}

pub fn run_sequence(flags: &BTreeMap<String, String>) -> Result<(), String> {
    let requests_path = flags
        .get("requests")
        .map(PathBuf::from)
        .ok_or_else(|| "missing --requests".to_string())?;
    let out = flags.get("out").map(PathBuf::from);
    let doc: SequenceRequestDoc = read_json(&requests_path)?;
    let mut rules: Vec<ActiveRule> = Vec::new();
    let mut by_key: std::collections::BTreeMap<(String, String), String> =
        std::collections::BTreeMap::new();
    let mut by_source: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    let mut next_id = 0usize;
    let mut responses: Vec<Value> = Vec::new();
    let mut step_rows: Vec<Value> = Vec::new();
    for step in &doc.steps {
        let mut conflicts: Vec<Value> = Vec::new();
        let mut duplicates = 0usize;
        let mut added = 0usize;
        for pair in &step.add_rules {
            if pair.source.is_empty() || pair.source == pair.target {
                continue;
            }
            if by_key.contains_key(&(pair.source.clone(), pair.target.clone())) {
                duplicates += 1;
                continue;
            }
            if let Some(existing_target) = by_source.get(&pair.source) {
                if existing_target != &pair.target {
                    conflicts.push(json!({
                        "source": pair.source,
                        "existing_target": existing_target,
                        "new_target": pair.target,
                    }));
                    continue;
                }
            }
            let rule_id = format!("seq-{next_id:06}");
            next_id += 1;
            rules.push(ActiveRule {
                rule_id: rule_id.clone(),
                revision: 1,
                source: pair.source.clone(),
                target: pair.target.clone(),
            });
            by_key.insert((pair.source.clone(), pair.target.clone()), rule_id);
            by_source.insert(pair.source.clone(), pair.target.clone());
            added += 1;
        }
        step_rows.push(json!({
            "step_id": step.step_id,
            "added": added,
            "duplicates": duplicates,
            "conflicts": conflicts,
            "active_rule_count": rules.len(),
        }));
        for text in &step.texts {
            let corrected = correct(&text.text, &rules);
            let applied_pairs: Vec<Value> = corrected
                .applied
                .iter()
                .map(|item| json!([item.from, item.to]))
                .collect();
            responses.push(json!({
                "id": text.id,
                "corrected_text": corrected.text,
                "applied_count": corrected.applied.len(),
                "applied_pairs": applied_pairs,
                "active_rule_count": rules.len(),
            }));
        }
    }
    let value = json!({
        "version": 1,
        "kind": "jieba-reeval-sequence",
        "steps": step_rows,
        "responses": responses,
    });
    write_output(&value, out.as_deref())?;
    Ok(())
}
