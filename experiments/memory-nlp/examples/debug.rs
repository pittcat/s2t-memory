use std::path::Path;

use memory_nlp::alignment::{analyze_variant, Variant};
use memory_nlp::config::SuggestionConfig;
use memory_nlp::confusion::ConfusionModel;
use memory_nlp::model::Dataset;
use memory_nlp::personal::PersonalLexicon;
use memory_nlp::ranking::suggest;
use memory_nlp::segment::LightweightSegmenter;
use memory_nlp::{Lexicon, Segmenter};

fn rules_snapshot(dataset: &Dataset, suite: &str) -> PersonalLexicon {
    let mut rules = Vec::new();
    for entry in dataset.terms.terms.iter().filter(|t| t.family == suite) {
        for (idx, alias) in entry.aliases.iter().enumerate() {
            rules.push(memory_storage::SnapshotRule {
                id: format!("{}-{}-{}", entry.term, idx, alias),
                scope: "personal".into(),
                source: alias.clone(),
                target: entry.term.clone(),
                state: "active".into(),
                origin: "manual".into(),
                revision: 1,
                confirmed_revision: Some(1),
                experiment_policy_version: None,
                auto_policy_version: None,
                auto_revision: None,
            });
        }
    }
    PersonalLexicon::from_rules("g-debug".into(), rules)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dataset = Dataset::load(Path::new("../../testdata/nlp")).expect("dataset");
    let lexicon = Lexicon::from_doc(&dataset.lexicon);
    let seg = LightweightSegmenter::new(lexicon.clone());
    let variant = Variant::parse(args.get(1).map(String::as_str).unwrap_or("c")).unwrap();
    if args.get(2).map(String::as_str) == Some("analyze") {
        let before = &args[3];
        let after = &args[4];
        let out = analyze_variant(before, after, variant, Some(&seg), Some(&lexicon)).unwrap();
        println!("raw={:?}", out.raw_changes);
        println!("tokens_before={:?}", seg.tokenize(before));
        println!("tokens_after={:?}", seg.tokenize(after));
        for d in out.decisions {
            println!("decision {:?}", d);
        }
    } else if args.get(2).map(String::as_str) == Some("suggest") {
        let suite = &args[3];
        let text = &args[4];
        let cfg = match args.get(5).map(String::as_str).unwrap_or("final") {
            "personal" => SuggestionConfig::personal_only(),
            "confusion" => SuggestionConfig::personal_confusion(),
            "no_context" => SuggestionConfig::personal_confusion(),
            "no_confusion" => SuggestionConfig::personal_context(),
            "extended" => SuggestionConfig::extended_final(),
            _ => SuggestionConfig::final_config(),
        };
        let personal = rules_snapshot(&dataset, suite);
        let confusion = ConfusionModel::from_lexicon(&personal);
        let out = suggest(text, &personal, &confusion, &cfg);
        println!("suggestions={:?}", out.suggestions);
        for c in out.candidates {
            println!(
                "cand {:?} surface={:?} form={:?} cost={} score={:.4} support={:?} reasons={:?}",
                (c.start, c.end),
                c.surface,
                c.target,
                c.weighted_cost,
                c.score,
                c.support,
                c.reasons
            );
        }
    }
}
