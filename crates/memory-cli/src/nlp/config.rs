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
    pub enhancements: Enhancements,
    pub unicode_width_fold: bool,
    pub pinyin_homophone: bool,
    pub pinyin_tone_only: bool,
    pub pinyin_near_initial: bool,
    pub pinyin_near_requires_strong: bool,
    pub spelling_max_distance: usize,
    pub spelling_min_similarity: f64,
    pub spelling_similarity_cost: bool,
    pub index_enabled: bool,
    pub context_v2: bool,
    pub aliases_v2: bool,
    pub technical_enabled: bool,
}

/// Optional enhancement switches accepted by `correct --enhance`.
///
/// Each feature is compiled independently and defaults to off. Requesting an
/// unknown or uncompiled option is a parameter error.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Enhancements {
    pub unicode: bool,
    pub pinyin: bool,
    pub spelling: bool,
    pub index: bool,
}

impl Enhancements {
    pub const NAMES: [&'static str; 4] = ["unicode", "pinyin", "spelling", "index"];

    pub fn is_empty(self) -> bool {
        !self.unicode && !self.pinyin && !self.spelling && !self.index
    }

    pub fn compiled() -> Self {
        Self {
            unicode: cfg!(feature = "unicode"),
            pinyin: cfg!(feature = "pinyin"),
            spelling: cfg!(feature = "spelling"),
            index: cfg!(feature = "index"),
        }
    }

    pub fn compiled_names() -> Vec<&'static str> {
        let compiled = Self::compiled();
        Self::NAMES
            .iter()
            .copied()
            .filter(|name| match *name {
                "unicode" => compiled.unicode,
                "pinyin" => compiled.pinyin,
                "spelling" => compiled.spelling,
                "index" => compiled.index,
                _ => false,
            })
            .collect()
    }

    /// Parse a comma-separated list. Duplicates are deduplicated; an unknown
    /// or not-compiled item is rejected.
    pub fn parse_list(input: &str) -> Result<Self, String> {
        if input.trim().is_empty() {
            return Ok(Self::default());
        }
        let compiled = Self::compiled();
        let mut set = Self::default();
        for raw in input.split(',') {
            let name = raw.trim();
            match name {
                "unicode" if compiled.unicode => set.unicode = true,
                "pinyin" if compiled.pinyin => set.pinyin = true,
                "spelling" if compiled.spelling => set.spelling = true,
                "index" if compiled.index => set.index = true,
                "unicode" | "pinyin" | "spelling" | "index" => {
                    return Err(format!(
                        "enhancement {name} is not compiled into this binary"
                    ))
                }
                _ => return Err(format!("unknown enhancement {name}")),
            }
        }
        Ok(set)
    }

    pub fn labels(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.unicode {
            out.push("unicode");
        }
        if self.pinyin {
            out.push("pinyin");
        }
        if self.spelling {
            out.push("spelling");
        }
        if self.index {
            out.push("index");
        }
        out
    }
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
            enhancements: Enhancements::default(),
            unicode_width_fold: true,
            pinyin_homophone: true,
            pinyin_tone_only: true,
            pinyin_near_initial: true,
            pinyin_near_requires_strong: true,
            spelling_max_distance: 2,
            spelling_min_similarity: 0.65,
            spelling_similarity_cost: true,
            index_enabled: true,
            context_v2: false,
            aliases_v2: false,
            technical_enabled: false,
        }
    }
}

impl SuggestionConfig {
    pub fn new_scoring_enabled(&self) -> bool {
        self.context_v2 || self.aliases_v2 || self.technical_enabled
    }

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

    pub fn with_enhance_list(&self, list: &str) -> Result<Self, String> {
        let mut next = *self;
        next.enhancements = Enhancements::parse_list(list)?;
        Ok(next)
    }

    pub fn with_enhancements(&self, enhancements: Enhancements) -> Self {
        let mut next = *self;
        next.enhancements = enhancements;
        next
    }

    /// Configure offline evaluation knobs used by `replay_terms`.
    pub fn with_experiment_options(
        &self,
        unicode_mode: &str,
        pinyin_modes: &str,
        spelling_distance: usize,
        spelling_min_similarity: f64,
        score_mode: &str,
        index_mode: &str,
    ) -> Result<Self, String> {
        let mut next = *self;
        next.unicode_width_fold = match unicode_mode {
            "nfc" => false,
            "width" => true,
            other => return Err(format!("invalid unicode mode {other}")),
        };
        next.pinyin_homophone = false;
        next.pinyin_tone_only = false;
        next.pinyin_near_initial = false;
        if pinyin_modes.trim().is_empty() {
            return Err("empty pinyin mode list".to_string());
        }
        for raw in pinyin_modes.split(',') {
            match raw.trim() {
                "all" => {
                    next.pinyin_homophone = true;
                    next.pinyin_tone_only = true;
                    next.pinyin_near_initial = true;
                }
                "homophone" => next.pinyin_homophone = true,
                "tone" => next.pinyin_tone_only = true,
                "near" => next.pinyin_near_initial = true,
                other => return Err(format!("invalid pinyin mode {other}")),
            }
        }
        if spelling_distance != 1 && spelling_distance != 2 {
            return Err(format!("invalid spelling distance {spelling_distance}"));
        }
        next.spelling_max_distance = spelling_distance;
        if !(spelling_min_similarity.is_finite()
            && spelling_min_similarity > 0.0
            && spelling_min_similarity <= 1.0)
        {
            return Err(format!(
                "invalid spelling minimum similarity {spelling_min_similarity}"
            ));
        }
        next.spelling_min_similarity = spelling_min_similarity;
        next.spelling_similarity_cost = match score_mode {
            "similarity" => true,
            "fixed" => false,
            other => return Err(format!("invalid score mode {other}")),
        };
        next.index_enabled = match index_mode {
            "auto" => true,
            "legacy" => false,
            other => return Err(format!("invalid index mode {other}")),
        };
        Ok(next)
    }
}
