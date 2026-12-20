#[allow(dead_code)]
#[path = "../src/nlp/mod.rs"]
mod nlp;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use clap::Parser;

use nlp::config::SuggestionConfig;
use nlp::evaluation::{evaluate_dataset, TermDataset};
use nlp::ranking::Suggestion;

#[derive(Debug, Parser)]
#[command(
    name = "replay_terms",
    about = "Offline replay of synthetic term-suggestion cases (read-only, no database)"
)]
struct Args {
    /// Dataset JSON (default: testdata/learning/term-suggestions.json)
    #[arg(long, default_value = "testdata/learning/term-suggestions.json")]
    dataset: PathBuf,
    /// calibration, validation, test, or all
    #[arg(long, default_value = "all")]
    split: String,
    /// Optional comma list of compiled enhancements: unicode,pinyin,spelling,index
    #[arg(long)]
    enhance: Option<String>,
    /// Record no-enhance suggestions for every selected case into this JSON file
    #[arg(long)]
    record_baseline: Option<PathBuf>,
    /// Reverse snapshot rule order before evaluation (determinism check)
    #[arg(long)]
    reverse_rules: bool,
    /// Unicode experiment mode: nfc or width
    #[arg(long, default_value = "width")]
    unicode_mode: String,
    /// Pinyin experiment modes (comma list of homophone,tone,near)
    #[arg(long, default_value = "homophone,tone,near")]
    pinyin_modes: String,
    /// Spelling maximum Levenshtein distance (1 or 2)
    #[arg(long, default_value_t = 2)]
    spelling_distance: usize,
    /// Spelling minimum normalized similarity (0.65, 0.75, 0.85)
    #[arg(long, default_value_t = 0.65)]
    spelling_min_similarity: f64,
    /// Spelling scoring scale: similarity or fixed
    #[arg(long, default_value = "similarity")]
    score_mode: String,
    /// Exclusion zone scanner: auto or legacy
    #[arg(long, default_value = "auto")]
    index_mode: String,
}

fn main() {
    let args = Args::parse();
    match run(args) {
        Ok(value) => match serde_json::to_string_pretty(&value) {
            Ok(text) => println!("{text}"),
            Err(_) => {
                eprintln!("replay_terms: internal_error");
                std::process::exit(2);
            }
        },
        Err(err) => {
            eprintln!("replay_terms: {err}");
            std::process::exit(2);
        }
    }
}

fn run(args: Args) -> Result<serde_json::Value, String> {
    let text =
        fs::read_to_string(&args.dataset).map_err(|err| format!("cannot read dataset: {err}"))?;
    let dataset = TermDataset::parse(&text)?;
    dataset.validate()?;
    let split = if args.split == "all" {
        None
    } else {
        Some(args.split.as_str())
    };
    let mut cfg = SuggestionConfig::default();
    // Experiment configuration is filled in by the enhanced pipeline; unknown
    // values are rejected so reports cannot silently use a different config.
    cfg = cfg.with_experiment_options(
        args.unicode_mode.as_str(),
        args.pinyin_modes.as_str(),
        args.spelling_distance,
        args.spelling_min_similarity,
        args.score_mode.as_str(),
        args.index_mode.as_str(),
    )?;
    if let Some(enhance) = &args.enhance {
        cfg = cfg.with_enhance_list(enhance)?;
    }

    if let Some(path) = &args.record_baseline {
        let baseline_cfg = SuggestionConfig::default();
        let selected_cases: Vec<_> = dataset
            .cases
            .iter()
            .filter(|case| split.map(|s| case.split == s).unwrap_or(true))
            .cloned()
            .collect();
        let mut lexicons = BTreeMap::new();
        let mut outputs: BTreeMap<String, Vec<Suggestion>> = BTreeMap::new();
        for case in &selected_cases {
            if !lexicons.contains_key(&case.snapshot) {
                let snapshot = &dataset.snapshots[&case.snapshot];
                let rules = if args.reverse_rules {
                    snapshot.rules.iter().cloned().rev().collect()
                } else {
                    snapshot.rules.clone()
                };
                let personal =
                    nlp::personal::PersonalLexicon::from_rules(case.snapshot.clone(), rules);
                let confusion = nlp::confusion::ConfusionModel::from_lexicon(&personal);
                lexicons.insert(case.snapshot.clone(), (personal, confusion));
            }
            let (personal, confusion) = &lexicons[&case.snapshot];
            let outcome = nlp::ranking::suggest(&case.text, personal, confusion, &baseline_cfg);
            outputs.insert(case.id.clone(), outcome.suggestions);
        }
        let doc = serde_json::json!({
            "version": 1,
            "dataset": args.dataset.to_string_lossy(),
            "split": args.split,
            "note": "Recorded with enhancements disabled (no --enhance) before term-suggestion changes.",
            "cases": outputs,
        });
        let serialized = serde_json::to_string_pretty(&doc)
            .map_err(|err| format!("baseline serialize failed: {err}"))?;
        fs::write(path, format!("{serialized}\n"))
            .map_err(|err| format!("baseline write failed: {err}"))?;
    }

    let report = evaluate_dataset(&dataset, split, &cfg, args.reverse_rules)?;
    Ok(serde_json::to_value(report).map_err(|err| format!("report serialize failed: {err}"))?)
}
