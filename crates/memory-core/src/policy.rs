use serde::{Deserialize, Serialize};

use crate::features::{is_technical_target, Category};

pub const CURRENT_POLICY_VERSION: &str = "dynamic-v2";
pub const LEGACY_POLICY_VERSION: &str = "dynamic-v1";
pub const FIXED_ACTIVE_THRESHOLDS: [u32; 3] = [1, 2, 3];
pub const STRATEGY_FIXED_1: &str = "fixed-1";
pub const STRATEGY_FIXED_2: &str = "fixed-2";
pub const STRATEGY_FIXED_3: &str = "fixed-3";
pub const STRATEGY_DYNAMIC_V1: &str = LEGACY_POLICY_VERSION;
pub const STRATEGY_DYNAMIC_V2: &str = CURRENT_POLICY_VERSION;

/// Initial, uncalibrated category-qualification thresholds from the plan's
/// Statistical Policy. Changing them requires a new policy version.
pub const QUALIFICATION_MIN_DECIDED: u64 = 20;
pub const QUALIFICATION_MIN_CONSISTENT_LOWER: f64 = 0.80;
pub const QUALIFICATION_MAX_UNKNOWN_RATIO: f64 = 0.50;
pub const WILSON_Z: f64 = 1.96;

pub const BLOCKER_INSUFFICIENT_DECIDED: &str = "insufficient_decided_samples";
pub const BLOCKER_CONSISTENT_LOWER: &str = "consistent_lower_bound_below_threshold";
pub const BLOCKER_UNKNOWN_RATIO: &str = "unknown_rate_above_threshold";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    Fixed(u32),
    DynamicV1,
    DynamicV2,
}

impl Strategy {
    /// Deterministic report label. The `policy_version` argument is retained for
    /// call compatibility; dynamic variants always use their own version.
    pub fn label(self, _policy_version: &str) -> String {
        match self {
            Strategy::Fixed(n) => format!("fixed-{n}"),
            Strategy::DynamicV1 => STRATEGY_DYNAMIC_V1.to_string(),
            Strategy::DynamicV2 => STRATEGY_DYNAMIC_V2.to_string(),
        }
    }

    /// Returns `(votes, days)`. Fixed strategies ignore days.
    pub fn threshold(self, category: Category) -> Option<(u32, u32)> {
        match self {
            Strategy::Fixed(n) => Some((n, 0)),
            Strategy::DynamicV1 | Strategy::DynamicV2 => category.auto_threshold(),
        }
    }

    pub fn allows_category(self, category: Category) -> bool {
        category.auto_threshold().is_some()
    }

    /// Only dynamic-v2 requires category qualification at event-before time.
    pub fn requires_category_qualification(self) -> bool {
        matches!(self, Strategy::DynamicV2)
    }
}

pub fn all_strategies() -> [Strategy; 5] {
    [
        Strategy::Fixed(1),
        Strategy::Fixed(2),
        Strategy::Fixed(3),
        Strategy::DynamicV1,
        Strategy::DynamicV2,
    ]
}

/// Labels always used in reports, in deterministic order. Dynamic-v1 stays as
/// an offline control alongside the active policy version.
pub fn strategy_labels(policy_version: &str) -> Vec<String> {
    let mut labels = vec![
        STRATEGY_FIXED_1.to_string(),
        STRATEGY_FIXED_2.to_string(),
        STRATEGY_FIXED_3.to_string(),
        STRATEGY_DYNAMIC_V1.to_string(),
    ];
    if !labels.iter().any(|label| label == policy_version) {
        labels.push(policy_version.to_string());
    }
    labels
}

/// Automatic replacement requires category permission and, for similarity
/// categories, a technical target or an explicitly confirmed target.
pub fn target_eligible(category: Category, target: &str, target_confirmed: bool) -> bool {
    if category.auto_threshold().is_none() {
        return false;
    }
    if !category.requires_target_eligibility() {
        return true;
    }
    is_technical_target(target) || target_confirmed
}

pub fn meets_threshold(
    strategy: Strategy,
    category: Category,
    votes: u32,
    days: u32,
    target: &str,
    target_confirmed: bool,
) -> bool {
    if !target_eligible(category, target, target_confirmed) {
        return false;
    }
    let Some((required_votes, required_days)) = strategy.threshold(category) else {
        return false;
    };
    votes >= required_votes && days >= required_days
}

/// Two-sided Wilson score interval for a binomial proportion at 95% (`z=1.96`).
/// Returns `None` when the denominator is zero; never produces NaN.
pub fn wilson_interval(successes: u64, total: u64, z: f64) -> Option<(f64, f64)> {
    if total == 0 {
        return None;
    }
    let n = total as f64;
    let p = (successes.min(total) as f64) / n;
    let z2 = z * z;
    let denominator = 1.0 + z2 / n;
    let center = (p + z2 / (2.0 * n)) / denominator;
    let variance = p * (1.0 - p) / n + z2 / (4.0 * n * n);
    let margin = z * variance.max(0.0).sqrt() / denominator;
    Some(((center - margin).max(0.0), (center + margin).min(1.0)))
}

#[derive(Debug, Clone, PartialEq)]
pub struct QualificationStats {
    pub decided: u64,
    pub consistent: u64,
    pub conflict: u64,
    pub unknown: u64,
    pub consistent_rate: Option<f64>,
    pub consistent_lower: Option<f64>,
    pub consistent_upper: Option<f64>,
    pub unknown_rate: Option<f64>,
    pub unknown_lower: Option<f64>,
    pub unknown_upper: Option<f64>,
    pub blockers: Vec<String>,
    pub qualified: bool,
}

/// Compute category qualification from per-recording outcome counts:
/// C = consistent, D = conflict, U = unknown.
///
/// `n = C + D`; consistent rate is C/n; unknown rate is U/(n + U). A category
/// qualifies when n >= 20, the Wilson 95% lower bound for C/n is >= 0.80, and
/// the unknown rate is <= 0.50. Zero denominators return `None` ratios and
/// block qualification.
pub fn qualification_from_counts(
    consistent: u64,
    conflict: u64,
    unknown: u64,
) -> QualificationStats {
    let decided = consistent + conflict;
    let predicted = decided + unknown;
    let consistent_rate = if decided == 0 {
        None
    } else {
        Some(consistent as f64 / decided as f64)
    };
    let consistent_ci = wilson_interval(consistent, decided, WILSON_Z);
    let unknown_rate = if predicted == 0 {
        None
    } else {
        Some(unknown as f64 / predicted as f64)
    };
    let unknown_ci = wilson_interval(unknown, predicted, WILSON_Z);

    let mut blockers = Vec::new();
    if decided < QUALIFICATION_MIN_DECIDED {
        blockers.push(BLOCKER_INSUFFICIENT_DECIDED.to_string());
    }
    if consistent_ci
        .map(|(lower, _)| lower < QUALIFICATION_MIN_CONSISTENT_LOWER)
        .unwrap_or(true)
    {
        blockers.push(BLOCKER_CONSISTENT_LOWER.to_string());
    }
    if unknown_rate
        .map(|ratio| ratio > QUALIFICATION_MAX_UNKNOWN_RATIO)
        .unwrap_or(false)
    {
        blockers.push(BLOCKER_UNKNOWN_RATIO.to_string());
    }
    QualificationStats {
        decided,
        consistent,
        conflict,
        unknown,
        consistent_rate,
        consistent_lower: consistent_ci.map(|(lower, _)| lower),
        consistent_upper: consistent_ci.map(|(_, upper)| upper),
        unknown_rate,
        unknown_lower: unknown_ci.map(|(lower, _)| lower),
        unknown_upper: unknown_ci.map(|(_, upper)| upper),
        qualified: blockers.is_empty(),
        blockers,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Consistent,
    Conflict,
    Unknown,
    ExcludedApplied,
    ExcludedProtected,
    ExcludedOverturned,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Consistent => "consistent",
            Outcome::Conflict => "conflict",
            Outcome::Unknown => "unknown",
            Outcome::ExcludedApplied => "excluded_applied",
            Outcome::ExcludedProtected => "excluded_protected",
            Outcome::ExcludedOverturned => "excluded_overturned",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "consistent" => Some(Outcome::Consistent),
            "conflict" => Some(Outcome::Conflict),
            "unknown" => Some(Outcome::Unknown),
            "excluded_applied" => Some(Outcome::ExcludedApplied),
            "excluded_protected" => Some(Outcome::ExcludedProtected),
            "excluded_overturned" => Some(Outcome::ExcludedOverturned),
            _ => None,
        }
    }

    pub fn is_prediction(self) -> bool {
        matches!(
            self,
            Outcome::Consistent | Outcome::Conflict | Outcome::Unknown
        )
    }

    pub fn is_excluded(self) -> bool {
        !self.is_prediction()
    }
}

pub fn compare_target(expected: &str, actual: &str) -> Outcome {
    if expected == actual {
        Outcome::Consistent
    } else {
        Outcome::Conflict
    }
}
