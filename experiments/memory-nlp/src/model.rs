use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::SuggestionConfig;

#[derive(Debug, Clone, Deserialize)]
pub struct TermsDoc {
    pub version: u32,
    pub seed: u64,
    pub terms: Vec<TermEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TermEntry {
    pub term: String,
    pub domain: String,
    pub family: String,
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Split {
    #[serde(default)]
    pub teaching_known: Vec<Item>,
    #[serde(default)]
    pub teaching_unseen: Vec<Item>,
    #[serde(default)]
    pub negative: Vec<Item>,
    #[serde(default)]
    pub ambiguity_neutral: Vec<Item>,
    #[serde(default)]
    pub ambiguity_context: Vec<Item>,
    #[serde(default)]
    pub protection: Vec<Item>,
    #[serde(default)]
    pub mixed: Vec<Item>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Item {
    pub id: String,
    #[serde(default)]
    pub slice: String,
    #[serde(default)]
    pub term: Option<String>,
    #[serde(default)]
    pub wrong: Option<String>,
    #[serde(default)]
    pub alias_evidence: Option<String>,
    #[serde(default)]
    pub form_kind: Option<String>,
    #[serde(default)]
    pub negative_kind: Option<String>,
    #[serde(default)]
    pub protection_kind: Option<String>,
    #[serde(default)]
    pub mixed_kind: Option<String>,
    #[serde(default)]
    pub template_family: Option<String>,
    #[serde(default)]
    pub family: Option<String>,
    #[serde(default)]
    pub ambiguous_pair: Option<Vec<String>>,
    pub sentence: String,
    pub before: String,
    pub after: String,
    pub expected: String,
    #[serde(default)]
    pub wrong_bytes: Option<[usize; 2]>,
    #[serde(default)]
    pub expected_action: Option<String>,
    #[serde(default)]
    pub expected_target: Option<String>,
    #[serde(default)]
    pub learnable_pairs: Vec<LearnablePair>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LearnablePair {
    pub from: String,
    pub to: String,
    pub wrong_bytes: [usize; 2],
}

#[derive(Debug, Clone, Deserialize)]
pub struct SplitsDoc {
    pub version: u32,
    pub seed: u64,
    pub splits: BTreeMap<String, Split>,
    #[serde(default)]
    pub acceptance: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LexiconDoc {
    pub version: u32,
    pub seed: u64,
    pub words: Vec<LexiconWord>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LexiconWord {
    pub word: String,
    pub freq: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub seed: u64,
    pub files: BTreeMap<String, String>,
    pub counts: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AutoRiskDoc {
    pub version: u32,
    pub pairs: Vec<AutoRiskPair>,
    pub negative: Vec<AutoRiskItem>,
    pub positive: Vec<AutoRiskItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AutoRiskPair {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AutoRiskItem {
    pub id: String,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub compound: Option<String>,
    pub sentence: String,
    #[serde(default)]
    pub wrong_bytes: Option<[usize; 2]>,
    pub expected: String,
    #[serde(default)]
    pub expected_action: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Dataset {
    pub root: std::path::PathBuf,
    pub terms: TermsDoc,
    pub splits: SplitsDoc,
    pub lexicon: LexiconDoc,
    pub manifest: Manifest,
    pub auto_risk: AutoRiskDoc,
}

impl Dataset {
    pub fn load(root: &Path) -> Result<Self, String> {
        let required = [
            "terms.json",
            "splits.json",
            "lexicon.json",
            "manifest.json",
            "auto_risk.json",
        ];
        for name in required {
            if !root.join(name).is_file() {
                return Err(format!(
                    "missing required nlp file: {}",
                    root.join(name).display()
                ));
            }
        }
        let read = |name: &str| -> Result<String, String> {
            std::fs::read_to_string(root.join(name))
                .map_err(|err| format!("failed to read {name}: {err}"))
        };
        let manifest: Manifest = serde_json::from_str(&read("manifest.json")?)
            .map_err(|err| format!("invalid manifest.json: {err}"))?;
        if manifest.version != 1 {
            return Err("unsupported manifest version".to_string());
        }
        let terms: TermsDoc = serde_json::from_str(&read("terms.json")?)
            .map_err(|err| format!("invalid terms.json: {err}"))?;
        let splits: SplitsDoc = serde_json::from_str(&read("splits.json")?)
            .map_err(|err| format!("invalid splits.json: {err}"))?;
        let lexicon: LexiconDoc = serde_json::from_str(&read("lexicon.json")?)
            .map_err(|err| format!("invalid lexicon.json: {err}"))?;
        let auto_risk: AutoRiskDoc = serde_json::from_str(&read("auto_risk.json")?)
            .map_err(|err| format!("invalid auto_risk.json: {err}"))?;
        if terms.seed != manifest.seed || splits.seed != manifest.seed {
            return Err("dataset seed mismatch".to_string());
        }
        if terms.terms.len() != 100 {
            return Err("terms.json must contain 100 terms".to_string());
        }
        Ok(Self {
            root: root.to_path_buf(),
            terms,
            splits,
            lexicon,
            manifest,
            auto_risk,
        })
    }

    pub fn split(&self, suite: &str) -> Result<&Split, String> {
        self.splits
            .splits
            .get(suite)
            .ok_or_else(|| format!("unknown suite: {suite}"))
    }

    pub fn family_terms(&self, suite: &str) -> Vec<&TermEntry> {
        self.terms
            .terms
            .iter()
            .filter(|entry| entry.family == suite)
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredRuleSnapshot {
    pub generation: String,
    pub rules: Vec<memory_storage::SnapshotRule>,
}

impl StoredRuleSnapshot {
    pub fn from_memory(snapshot: memory_storage::MemorySnapshot) -> Self {
        Self {
            generation: snapshot.generation,
            rules: snapshot.rules,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ConfigReport {
    pub common_max_len_diff: usize,
    pub common_max_distance: usize,
    pub extended_max_len_diff: usize,
    pub extended_max_cost: f64,
    pub confusion_reduction: f64,
    pub base_cost_weight: f64,
    pub target_support_bonus: f64,
    pub technical_support_bonus: f64,
    pub min_score: f64,
    pub min_margin: f64,
    pub max_suggestions: usize,
}

impl From<&SuggestionConfig> for ConfigReport {
    fn from(cfg: &SuggestionConfig) -> Self {
        Self {
            common_max_len_diff: cfg.common_max_len_diff,
            common_max_distance: cfg.common_max_distance,
            extended_max_len_diff: cfg.extended_max_len_diff,
            extended_max_cost: cfg.extended_max_cost,
            confusion_reduction: cfg.confusion_reduction,
            base_cost_weight: cfg.base_cost_weight,
            target_support_bonus: cfg.target_support_bonus,
            technical_support_bonus: cfg.technical_support_bonus,
            min_score: cfg.min_score,
            min_margin: cfg.min_margin,
            max_suggestions: cfg.max_suggestions,
        }
    }
}
