use std::collections::{BTreeMap, BTreeSet};

use memory_storage::SnapshotRule;
use serde::{Deserialize, Serialize};

use crate::nlp::config::SuggestionConfig;
use crate::nlp::confusion::ConfusionModel;
use crate::nlp::personal::PersonalLexicon;
use crate::nlp::ranking::{suggest, Suggestion};

#[derive(Debug, Clone, Deserialize)]
pub struct TermDataset {
    pub version: u32,
    pub seed: u64,
    pub generator: String,
    pub families: Vec<TermFamily>,
    pub snapshots: BTreeMap<String, SnapshotDoc>,
    pub cases: Vec<TermCase>,
    #[serde(default)]
    pub manifest: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TermFamily {
    pub id: String,
    pub split: String,
    pub target: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SnapshotDoc {
    pub rules: Vec<SnapshotRule>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TermCase {
    pub id: String,
    pub split: String,
    #[serde(default)]
    pub suite: String,
    pub snapshot: String,
    pub kind: String,
    pub channel: String,
    #[serde(default)]
    pub family: Option<String>,
    pub text: String,
    pub expected: Expected,
    #[serde(default)]
    pub query: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Expected {
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub range: Option<[usize; 2]>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub forbid: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ChannelMetrics {
    pub total: usize,
    pub correct: usize,
    pub abstained: usize,
    pub wrong: usize,
    pub returned_suggestions: usize,
    pub correct_returned: usize,
    pub interference_sentences: usize,
}

impl ChannelMetrics {
    fn merge(&mut self, other: &ChannelMetrics) {
        self.total += other.total;
        self.correct += other.correct;
        self.abstained += other.abstained;
        self.wrong += other.wrong;
        self.returned_suggestions += other.returned_suggestions;
        self.correct_returned += other.correct_returned;
        self.interference_sentences += other.interference_sentences;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SplitReport {
    pub split: String,
    pub channels: BTreeMap<String, ChannelMetrics>,
    pub total_cases: usize,
    pub returned_suggestions: usize,
    pub correct_returned: usize,
    pub precision: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvaluationReport {
    pub dataset_version: u32,
    pub dataset_seed: u64,
    pub generator: String,
    pub split_filter: String,
    pub splits: BTreeMap<String, SplitReport>,
    pub total_channel_metrics: BTreeMap<String, ChannelMetrics>,
}

impl TermDataset {
    pub fn parse(text: &str) -> Result<Self, String> {
        let dataset: TermDataset =
            serde_json::from_str(text).map_err(|err| format!("invalid dataset: {err}"))?;
        Ok(dataset)
    }

    /// Reject duplicate identifiers, duplicate sentences within a split, a
    /// term family crossing splits, missing snapshots and invalid byte ranges.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("unsupported dataset version {}", self.version));
        }
        let mut family_splits: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for family in &self.families {
            if family.id.is_empty() || family.target.is_empty() {
                return Err("family missing id or target".to_string());
            }
            family_splits
                .entry(family.target.as_str())
                .or_default()
                .insert(family.split.as_str());
        }
        for (target, splits) in &family_splits {
            if splits.len() != 1 {
                return Err(format!("term family {target} crosses splits {splits:?}"));
            }
        }
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        let mut sentences: BTreeSet<(&str, &str)> = BTreeSet::new();
        for case in &self.cases {
            if !ids.insert(case.id.as_str()) {
                return Err(format!("duplicate case id {}", case.id));
            }
            if !sentences.insert((case.split.as_str(), case.text.as_str())) {
                return Err(format!("duplicate sentence in split {}", case.split));
            }
            if !self.snapshots.contains_key(&case.snapshot) {
                return Err(format!(
                    "case {} references missing snapshot {}",
                    case.id, case.snapshot
                ));
            }
            if case.expected.forbid.unwrap_or(false) {
                continue;
            }
            let target = case
                .expected
                .target
                .as_deref()
                .ok_or_else(|| format!("case {} missing expected target", case.id))?;
            let range = case
                .expected
                .range
                .ok_or_else(|| format!("case {} missing expected range", case.id))?;
            let query = case
                .query
                .as_deref()
                .ok_or_else(|| format!("case {} missing query surface", case.id))?;
            let bytes = case.text.as_bytes();
            if range[0] >= range[1] || range[1] > bytes.len() {
                return Err(format!("case {} range out of bounds", case.id));
            }
            let slice = std::str::from_utf8(&bytes[range[0]..range[1]])
                .map_err(|_| format!("case {} range splits UTF-8", case.id))?;
            if slice != query {
                return Err(format!(
                    "case {} range slices to a different surface",
                    case.id
                ));
            }
            let snapshot = &self.snapshots[&case.snapshot].rules;
            if !snapshot
                .iter()
                .any(|rule| rule.state == "active" && rule.target == target)
            {
                return Err(format!(
                    "case {} expected target is not in the active snapshot",
                    case.id
                ));
            }
            if snapshot
                .iter()
                .any(|rule| rule.state == "active" && rule.source == query)
            {
                return Err(format!(
                    "case {} unseen query leaked into active snapshot",
                    case.id
                ));
            }
        }
        Ok(())
    }
}

fn score_one(case: &TermCase, suggestions: &[Suggestion]) -> ChannelMetrics {
    let mut metrics = ChannelMetrics {
        total: 1,
        returned_suggestions: suggestions.len(),
        ..ChannelMetrics::default()
    };
    if case.expected.forbid.unwrap_or(false) {
        if !suggestions.is_empty() {
            metrics.interference_sentences = 1;
        }
        metrics.correct = usize::from(suggestions.is_empty());
        return metrics;
    }
    let target = case.expected.target.as_deref().unwrap_or("");
    let range = case.expected.range.unwrap_or([0, 0]);
    let exact: Vec<&Suggestion> = suggestions
        .iter()
        .filter(|item| item.target == target && item.start == range[0] && item.end == range[1])
        .collect();
    metrics.correct_returned = exact.len();
    if !exact.is_empty() {
        metrics.correct = 1;
    } else if suggestions.is_empty() {
        metrics.abstained = 1;
    } else {
        metrics.wrong = 1;
    }
    metrics
}

/// Score recorded case outcomes. This keeps the denominator explicit: a wrong
/// range, a wrong target and an abstention are all misses; only an exact
/// range+target match counts as a hit.
pub fn score_cases(
    cases: &[TermCase],
    outputs: &BTreeMap<String, Vec<Suggestion>>,
) -> Result<EvaluationReport, String> {
    let mut per_split: BTreeMap<String, BTreeMap<String, ChannelMetrics>> = BTreeMap::new();
    for case in cases {
        let suggestions = outputs
            .get(&case.id)
            .ok_or_else(|| format!("missing outcome for case {}", case.id))?;
        let metrics = score_one(case, suggestions);
        let split_entry = per_split.entry(case.split.clone()).or_default();
        let channel_entry = split_entry.entry(case.channel.clone()).or_default();
        channel_entry.merge(&metrics);
    }
    let mut total_channel_metrics: BTreeMap<String, ChannelMetrics> = BTreeMap::new();
    let mut splits = BTreeMap::new();
    for (split, channels) in per_split {
        let total_cases: usize = channels.values().map(|m| m.total).sum();
        let returned_suggestions: usize = channels.values().map(|m| m.returned_suggestions).sum();
        let correct_returned: usize = channels.values().map(|m| m.correct_returned).sum();
        for (channel, metrics) in &channels {
            total_channel_metrics
                .entry(channel.clone())
                .or_default()
                .merge(metrics);
        }
        let precision = if returned_suggestions == 0 {
            0.0
        } else {
            correct_returned as f64 / returned_suggestions as f64
        };
        splits.insert(
            split.clone(),
            SplitReport {
                split,
                channels,
                total_cases,
                returned_suggestions,
                correct_returned,
                precision,
            },
        );
    }
    Ok(EvaluationReport {
        dataset_version: 1,
        dataset_seed: 0,
        generator: String::new(),
        split_filter: "all".to_string(),
        splits,
        total_channel_metrics,
    })
}

/// Run the suggestion pipeline for every selected case and score the outcomes.
///
/// `reverse_rule_order` reverses each snapshot's rule list before building the
/// personal lexicon; the output must be identical because lexicon construction
/// sorts rules deterministically.
pub fn evaluate_dataset(
    dataset: &TermDataset,
    split_filter: Option<&str>,
    cfg: &SuggestionConfig,
    reverse_rule_order: bool,
) -> Result<EvaluationReport, String> {
    dataset.validate()?;
    let mut lexicons: BTreeMap<String, (PersonalLexicon, ConfusionModel)> = BTreeMap::new();
    let mut selected: Vec<&TermCase> = Vec::new();
    for case in &dataset.cases {
        if let Some(filter) = split_filter {
            if case.split != filter {
                continue;
            }
        }
        selected.push(case);
    }
    let mut outputs: BTreeMap<String, Vec<Suggestion>> = BTreeMap::new();
    for case in &selected {
        let entry = match lexicons.get(&case.snapshot) {
            Some(entry) => entry,
            None => {
                let snapshot = dataset.snapshots.get(&case.snapshot).ok_or_else(|| {
                    format!(
                        "case {} references missing snapshot {}",
                        case.id, case.snapshot
                    )
                })?;
                let mut rules = snapshot.rules.clone();
                if reverse_rule_order {
                    rules.reverse();
                }
                let personal = PersonalLexicon::from_rules(case.snapshot.clone(), rules);
                let confusion = ConfusionModel::from_lexicon(&personal);
                lexicons.insert(case.snapshot.clone(), (personal, confusion));
                &lexicons[&case.snapshot]
            }
        };
        let outcome = suggest(&case.text, &entry.0, &entry.1, cfg);
        outputs.insert(case.id.clone(), outcome.suggestions);
    }
    let owned_cases: Vec<TermCase> = selected.into_iter().cloned().collect();
    let mut report = score_cases(&owned_cases, &outputs)?;
    report.dataset_version = dataset.version;
    report.dataset_seed = dataset.seed;
    report.generator = dataset.generator.clone();
    report.split_filter = split_filter.unwrap_or("all").to_string();
    Ok(report)
}

/// Convenience for tests: build a single expected case.
pub fn positive_case(
    id: &str,
    split: &str,
    channel: &str,
    text: &str,
    query: &str,
    target: &str,
) -> TermCase {
    let start = text.find(query).expect("query appears in text");
    let start_bytes = text[..start].len();
    let end_bytes = start_bytes + query.len();
    TermCase {
        id: id.to_string(),
        split: split.to_string(),
        suite: split.to_string(),
        snapshot: split.to_string(),
        kind: channel.to_string(),
        channel: channel.to_string(),
        family: None,
        text: text.to_string(),
        expected: Expected {
            target: Some(target.to_string()),
            range: Some([start_bytes, end_bytes]),
            channel: Some(channel.to_string()),
            forbid: Some(false),
            reason: None,
        },
        query: Some(query.to_string()),
    }
}

pub fn forbid_case(id: &str, split: &str, channel: &str, text: &str) -> TermCase {
    TermCase {
        id: id.to_string(),
        split: split.to_string(),
        suite: split.to_string(),
        snapshot: split.to_string(),
        kind: channel.to_string(),
        channel: channel.to_string(),
        family: None,
        text: text.to_string(),
        expected: Expected {
            target: None,
            range: None,
            channel: None,
            forbid: Some(true),
            reason: Some("forbid".to_string()),
        },
        query: None,
    }
}
