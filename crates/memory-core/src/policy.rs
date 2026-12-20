use serde::{Deserialize, Serialize};

use crate::features::{is_technical_target, Category};

pub const CURRENT_POLICY_VERSION: &str = "dynamic-v1";
pub const FIXED_ACTIVE_THRESHOLDS: [u32; 3] = [1, 2, 3];
pub const STRATEGY_FIXED_1: &str = "fixed-1";
pub const STRATEGY_FIXED_2: &str = "fixed-2";
pub const STRATEGY_FIXED_3: &str = "fixed-3";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    Fixed(u32),
    Dynamic,
}

impl Strategy {
    pub fn label(self, policy_version: &str) -> String {
        match self {
            Strategy::Fixed(n) => format!("fixed-{n}"),
            Strategy::Dynamic => policy_version.to_string(),
        }
    }

    /// Returns `(votes, days)`. Fixed strategies ignore days.
    pub fn threshold(self, category: Category) -> Option<(u32, u32)> {
        match self {
            Strategy::Fixed(n) => Some((n, 0)),
            Strategy::Dynamic => category.auto_threshold(),
        }
    }

    pub fn allows_category(self, category: Category) -> bool {
        category.auto_threshold().is_some()
    }
}

pub fn all_strategies() -> [Strategy; 4] {
    [
        Strategy::Fixed(1),
        Strategy::Fixed(2),
        Strategy::Fixed(3),
        Strategy::Dynamic,
    ]
}

/// Labels always used in reports, in deterministic order.
pub fn strategy_labels(policy_version: &str) -> Vec<String> {
    vec![
        STRATEGY_FIXED_1.to_string(),
        STRATEGY_FIXED_2.to_string(),
        STRATEGY_FIXED_3.to_string(),
        policy_version.to_string(),
    ]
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
