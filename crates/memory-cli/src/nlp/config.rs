/// Frozen thresholds and weights for the synthetic NLP experiment.
///
/// These values are tuned only on the validation split and then frozen before
/// the held-out test split is evaluated. They are intentionally explicit so
/// reports can reproduce every score.
#[derive(Debug, Clone, Copy)]
pub struct SuggestionConfig {
    pub personal_enabled: bool,
    pub confusion_enabled: bool,
    pub context_enabled: bool,
    pub extended_candidates: bool,
    pub require_context_support: bool,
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

impl Default for SuggestionConfig {
    fn default() -> Self {
        Self {
            personal_enabled: true,
            confusion_enabled: true,
            context_enabled: true,
            extended_candidates: false,
            require_context_support: true,
            common_max_len_diff: 1,
            common_max_distance: 1,
            extended_max_len_diff: 2,
            extended_max_cost: 1.7,
            confusion_reduction: 0.35,
            base_cost_weight: 0.5,
            target_support_bonus: 0.5,
            technical_support_bonus: 0.1,
            min_score: 0.6,
            min_margin: 0.02,
            max_suggestions: 3,
        }
    }
}

impl SuggestionConfig {
    pub fn personal_only() -> Self {
        Self {
            personal_enabled: true,
            confusion_enabled: false,
            context_enabled: false,
            require_context_support: false,
            ..Self::default()
        }
    }

    pub fn personal_confusion() -> Self {
        Self {
            personal_enabled: true,
            confusion_enabled: true,
            context_enabled: false,
            require_context_support: false,
            ..Self::default()
        }
    }

    pub fn personal_context() -> Self {
        Self {
            personal_enabled: true,
            confusion_enabled: false,
            context_enabled: true,
            require_context_support: true,
            ..Self::default()
        }
    }

    pub fn final_config() -> Self {
        Self::default()
    }

    pub fn extended_final() -> Self {
        Self {
            extended_candidates: true,
            ..Self::default()
        }
    }
}
