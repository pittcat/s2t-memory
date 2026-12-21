use std::path::PathBuf;

use memory_storage::open_readonly;

use crate::alignment::{analyze_variant, Variant};
use crate::config::SuggestionConfig;
use crate::confusion::ConfusionModel;
use crate::model::Dataset;
use crate::personal::PersonalLexicon;
use crate::ranking::suggest;
use crate::replay::{run_replay, write_report};
use crate::segment::{Lexicon, Segmenter};

pub(crate) struct Args {
    pub(crate) command: String,
    pub(crate) flags: std::collections::BTreeMap<String, String>,
    pub(crate) bools: std::collections::BTreeSet<String>,
}

fn parse_args(raw: Vec<String>) -> Result<Args, String> {
    let mut iter = raw.into_iter().peekable();
    let command = iter.next().ok_or_else(|| "missing command".to_string())?;
    let mut flags = std::collections::BTreeMap::new();
    let mut bools = std::collections::BTreeSet::new();
    while let Some(arg) = iter.next() {
        if !arg.starts_with("--") {
            return Err(format!("unexpected argument: {arg}"));
        }
        let key = arg.trim_start_matches("--").to_string();
        if matches!(
            key.as_str(),
            "hmm" | "help" | "load-segmenter" | "stdin" | "no-lexicon-confirm"
        ) {
            bools.insert(key);
            continue;
        }
        let value = iter
            .next()
            .ok_or_else(|| format!("missing value for --{key}"))?;
        flags.insert(key, value);
    }
    Ok(Args {
        command,
        flags,
        bools,
    })
}

pub fn run_with<F>(raw_args: Vec<String>, fixed_variant: Option<Variant>, factory: F) -> i32
where
    F: FnOnce(&Lexicon, bool) -> Result<Box<dyn Segmenter>, String>,
{
    match run_inner(raw_args, fixed_variant, factory) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("memory-nlp: {message}");
            2
        }
    }
}

fn run_inner<F>(
    raw_args: Vec<String>,
    fixed_variant: Option<Variant>,
    factory: F,
) -> Result<(), String>
where
    F: FnOnce(&Lexicon, bool) -> Result<Box<dyn Segmenter>, String>,
{
    let args = parse_args(raw_args)?;
    match args.command.as_str() {
        "reeval-extract" => {
            crate::reeval::run_extract(&args.flags, &args.bools, fixed_variant, factory)?;
            Ok(())
        }
        "reeval-analyze" => {
            crate::reeval::run_analyze(&args.flags, &args.bools, fixed_variant, factory)?;
            Ok(())
        }
        "reeval-replay" => crate::reeval::run_replay(&args.flags),
        "reeval-sequence" => crate::reeval::run_sequence(&args.flags),
        "reeval-revoke" => crate::reeval::run_revoke(&args.flags),
        "reeval-suggest" => crate::reeval::run_suggest(&args.flags),
        "help" | "--help" => {
            println!(
                "memory-nlp commands:\n  replay --dataset <DIR> --suite validation|test --variant a|b|c|d|e [--out FILE] [--limit N] [--hmm]\n  analyze --variant a|b|c|d|e [--lexicon FILE --load-segmenter] [--hmm]\n  suggest --data-dir <DIR> [--config personal|confusion|final|no_confusion|no_context|extended|off] [--lexicon FILE --load-segmenter] [--hmm]\n  reeval-extract --dataset <DIR> --suite validation|test --variant a|b|c|d|e|f --lexicon-condition K0|K1|K2 [--hmm] [--no-lexicon-confirm] [--out FILE]\n  reeval-replay --requests FILE [--out FILE]\n  reeval-revoke --dataset <DIR> --suite validation|test [--out FILE]\n  reeval-suggest --requests FILE [--out FILE]"
            );
            Ok(())
        }
        "analyze" => {
            let variant = match fixed_variant {
                Some(variant) => variant,
                None => Variant::parse(
                    args.flags
                        .get("variant")
                        .ok_or_else(|| "missing --variant".to_string())?,
                )
                .ok_or_else(|| "unknown --variant".to_string())?,
            };
            let lexicon = if variant.needs_segmenter() || args.bools.contains("load-segmenter") {
                let lexicon_path = args
                    .flags
                    .get("lexicon")
                    .ok_or_else(|| "missing --lexicon".to_string())?;
                let text = std::fs::read_to_string(lexicon_path)
                    .map_err(|err| format!("read lexicon: {err}"))?;
                let doc: crate::model::LexiconDoc =
                    serde_json::from_str(&text).map_err(|err| format!("parse lexicon: {err}"))?;
                Lexicon::from_doc(&doc)
            } else {
                Lexicon::from_entries(Vec::new())
            };
            let segmenter: Option<Box<dyn Segmenter>> = if variant.needs_segmenter() {
                Some(factory(&lexicon, args.bools.contains("hmm"))?)
            } else {
                None
            };
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)
                .map_err(|err| format!("read stdin: {err}"))?;
            let value: serde_json::Value =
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
                analyze_variant(before, after, variant, segmenter.as_deref(), Some(&lexicon))
                    .map_err(|err| format!("analyze failed: {}", err.code()))?;
            let output = serde_json::json!({
                "v": 1,
                "variant": variant.label(),
                "raw_changes": analysis.raw_changes,
                "decisions": analysis.decisions.iter().map(|d| serde_json::json!({
                    "change_ids": d.change_ids,
                    "kind": d.kind,
                    "from": d.from,
                    "to": d.to,
                    "reason": d.reason,
                })).collect::<Vec<_>>(),
            });
            println!(
                "{}",
                serde_json::to_string(&output).map_err(|err| format!("serialize output: {err}"))?
            );
            Ok(())
        }
        "replay" => {
            let dataset_dir = args
                .flags
                .get("dataset")
                .map(PathBuf::from)
                .ok_or_else(|| "missing --dataset".to_string())?;
            let suite = args
                .flags
                .get("suite")
                .cloned()
                .unwrap_or_else(|| "validation".to_string());
            let variant = match fixed_variant {
                Some(variant) => variant,
                None => Variant::parse(
                    args.flags
                        .get("variant")
                        .ok_or_else(|| "missing --variant".to_string())?,
                )
                .ok_or_else(|| "unknown --variant".to_string())?,
            };
            let limit = args
                .flags
                .get("limit")
                .map(|value| {
                    value
                        .parse::<usize>()
                        .map_err(|_| "invalid --limit".to_string())
                })
                .transpose()?;
            let dataset = Dataset::load(&dataset_dir)?;
            let lexicon = Lexicon::from_doc(&dataset.lexicon);
            let hmm = args.bools.contains("hmm");
            let segmenter: Option<Box<dyn Segmenter>> = if variant.needs_segmenter() {
                if matches!(variant, Variant::D | Variant::E) && fixed_variant.is_none() {
                    return Err("variants D/E require the Jieba experiment binary".to_string());
                }
                Some(factory(&lexicon, hmm)?)
            } else {
                None
            };
            let report = run_replay(
                &dataset_dir,
                &suite,
                variant.label(),
                segmenter.as_deref(),
                limit,
            )?;
            let out = args.flags.get("out").map(PathBuf::from);
            write_report(&report, out.as_deref())
        }
        "suggest" => {
            let data_dir = args
                .flags
                .get("data-dir")
                .map(PathBuf::from)
                .ok_or_else(|| "missing --data-dir".to_string())?;
            let config_name = args
                .flags
                .get("config")
                .cloned()
                .unwrap_or_else(|| "final".to_string());
            let cfg = match config_name.as_str() {
                "personal" => SuggestionConfig::personal_only(),
                "confusion" => SuggestionConfig::personal_confusion(),
                "final" => SuggestionConfig::final_config(),
                "no_confusion" => SuggestionConfig::personal_context(),
                "no_context" => SuggestionConfig::personal_confusion(),
                "extended" => SuggestionConfig::extended_final(),
                "off" => SuggestionConfig {
                    personal_enabled: false,
                    confusion_enabled: false,
                    context_enabled: false,
                    ..SuggestionConfig::default()
                },
                _ => return Err(format!("unknown --config: {config_name}")),
            };
            // Optional segmenter construction is used by process/resource
            // benchmarks so dictionary initialization is included when the
            // variant depends on a dictionary.
            let _segmenter: Option<Box<dyn Segmenter>> = if args.bools.contains("load-segmenter") {
                let lexicon_path = args
                    .flags
                    .get("lexicon")
                    .ok_or_else(|| "missing --lexicon".to_string())?;
                let text = std::fs::read_to_string(lexicon_path)
                    .map_err(|err| format!("read lexicon: {err}"))?;
                let doc: crate::model::LexiconDoc =
                    serde_json::from_str(&text).map_err(|err| format!("parse lexicon: {err}"))?;
                let lexicon = Lexicon::from_doc(&doc);
                Some(factory(&lexicon, args.bools.contains("hmm"))?)
            } else {
                None
            };
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)
                .map_err(|err| format!("read stdin: {err}"))?;
            let value: serde_json::Value = if input.trim().is_empty() {
                serde_json::json!({"v": 1, "text": ""})
            } else {
                serde_json::from_str(&input).map_err(|err| format!("invalid stdin json: {err}"))?
            };
            let text = value
                .get("text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing text field".to_string())?;
            let ro = open_readonly(&data_dir)
                .map_err(|err| format!("open store failed: {}", err.code()))?
                .ok_or_else(|| "store not initialized".to_string())?;
            let snapshot = ro
                .memory_snapshot()
                .map_err(|err| format!("snapshot failed: {}", err.code()))?;
            let personal = PersonalLexicon::from_snapshot(&snapshot);
            let confusion = ConfusionModel::from_lexicon(&personal);
            let outcome = suggest(text, &personal, &confusion, &cfg);
            let output = serde_json::json!({
                "v": 1,
                "ok": true,
                "generation": snapshot.generation,
                "suggestions": outcome.suggestions,
                "candidates": outcome.candidates.len(),
            });
            println!(
                "{}",
                serde_json::to_string(&output).map_err(|err| format!("serialize output: {err}"))?
            );
            Ok(())
        }
        other => Err(format!("unknown command: {other}")),
    }
}
