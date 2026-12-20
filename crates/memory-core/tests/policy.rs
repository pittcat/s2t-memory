use memory_core::features::{extract_pair_features, Category};
use memory_core::policy::{
    all_strategies, compare_target, meets_threshold, qualification_from_counts, strategy_labels,
    target_eligible, wilson_interval, Outcome, Strategy, CURRENT_POLICY_VERSION,
    LEGACY_POLICY_VERSION,
};

#[test]
fn thresholds_follow_strategy_and_category_tables() {
    assert_eq!(
        strategy_labels(CURRENT_POLICY_VERSION),
        vec!["fixed-1", "fixed-2", "fixed-3", "dynamic-v1", "dynamic-v2"]
    );
    assert_eq!(CURRENT_POLICY_VERSION, "dynamic-v2");
    assert_eq!(LEGACY_POLICY_VERSION, "dynamic-v1");
    assert_eq!(
        strategy_labels(LEGACY_POLICY_VERSION),
        vec!["fixed-1", "fixed-2", "fixed-3", "dynamic-v1"]
    );
    let strategies = all_strategies();
    assert_eq!(strategies.len(), 5);
    assert!(Strategy::DynamicV2.requires_category_qualification());
    assert!(!Strategy::DynamicV1.requires_category_qualification());
    assert!(!Strategy::Fixed(2).requires_category_qualification());
    for strategy in strategies {
        assert!(!meets_threshold(
            strategy,
            Category::CjkHomophone,
            99,
            99,
            "C++",
            true
        ));
    }
    // Fixed strategies ignore days and only change vote threshold.
    assert!(meets_threshold(
        Strategy::Fixed(1),
        Category::LatinNear,
        1,
        0,
        "C++",
        false
    ));
    assert!(!meets_threshold(
        Strategy::Fixed(2),
        Category::LatinNear,
        1,
        9,
        "C++",
        false
    ));
    assert!(meets_threshold(
        Strategy::Fixed(3),
        Category::LatinNear,
        3,
        0,
        "C++",
        false
    ));
    // Dynamic requires both votes and independent days, plus eligible target.
    assert!(!meets_threshold(
        Strategy::DynamicV2,
        Category::LatinNear,
        3,
        1,
        "C++",
        false
    ));
    assert!(meets_threshold(
        Strategy::DynamicV2,
        Category::LatinNear,
        3,
        2,
        "C++",
        false
    ));
    assert!(!meets_threshold(
        Strategy::DynamicV2,
        Category::LatinNear,
        3,
        2,
        "Cmux",
        false
    ));
    assert!(meets_threshold(
        Strategy::DynamicV2,
        Category::LatinNear,
        3,
        2,
        "Cmux",
        true
    ));
    assert!(meets_threshold(
        Strategy::DynamicV2,
        Category::CaseSeparator,
        2,
        1,
        "Neovim",
        false
    ));
}

#[test]
fn target_eligibility_and_outcomes_are_explicit() {
    assert!(target_eligible(Category::CaseSeparator, "Neovim", false));
    assert!(!target_eligible(Category::TermLike, "plain", false));
    assert!(target_eligible(Category::TermLike, "Neo4j", false));
    assert!(target_eligible(Category::TermLike, "plain", true));
    assert!(!target_eligible(Category::CjkHomophone, "牛威姆", true));

    assert_eq!(compare_target("Cmux", "Cmux"), Outcome::Consistent);
    assert_eq!(compare_target("Cmux", "CMake"), Outcome::Conflict);
    assert!(Outcome::Consistent.is_prediction());
    assert!(Outcome::ExcludedApplied.is_excluded());
}

#[test]
fn feature_categories_match_policy_expectations() {
    let near = extract_pair_features("Cmax", "Cmux").unwrap();
    assert_eq!(near.category, Category::LatinNear);
    let term = extract_pair_features("牛维姆", "Neovim").unwrap();
    assert_eq!(term.category, Category::TermLike);
    let homophone = extract_pair_features("牛维姆", "牛威姆").unwrap();
    assert_eq!(homophone.category, Category::CjkHomophone);
    let normalized = extract_pair_features("github", "GitHub").unwrap();
    assert_eq!(normalized.category, Category::CaseSeparator);
}

#[test]
fn qualification_thresholds_intervals_and_empty_denominators() {
    // 20/20 qualifies; 19/20 does not because the Wilson lower bound is ~76.4%.
    let perfect = qualification_from_counts(20, 0, 0);
    assert!(perfect.qualified, "{perfect:?}");
    let lower = perfect.consistent_lower.unwrap();
    assert!((lower - 0.839).abs() < 0.002, "20/20 lower={lower}");
    let almost = qualification_from_counts(19, 1, 0);
    assert!(!almost.qualified);
    assert!(almost
        .blockers
        .contains(&"consistent_lower_bound_below_threshold".to_string()));
    assert!((almost.consistent_lower.unwrap() - 0.764).abs() < 0.002);

    // Unknown-rate boundary: exactly 50% passes; >50% blocks.
    let ok_unknown = qualification_from_counts(20, 0, 20);
    assert!(ok_unknown.qualified, "{ok_unknown:?}");
    let too_unknown = qualification_from_counts(20, 0, 21);
    assert!(!too_unknown.qualified);
    assert!(too_unknown
        .blockers
        .contains(&"unknown_rate_above_threshold".to_string()));

    // Empty, pure conflict, and pure unknown never qualify; zero denominators
    // return None rather than NaN.
    let empty = qualification_from_counts(0, 0, 0);
    assert!(!empty.qualified);
    assert_eq!(empty.consistent_rate, None);
    assert_eq!(empty.unknown_rate, None);
    assert_eq!(wilson_interval(0, 0, 1.96), None);
    let conflict = qualification_from_counts(0, 25, 0);
    assert!(!conflict.qualified);
    assert!(!conflict.consistent_lower.unwrap().is_nan());
    let unknown = qualification_from_counts(0, 0, 25);
    assert!(!unknown.qualified);
    assert_eq!(unknown.consistent_ci_lower(), None);

    // Interval bounds stay inside [0, 1] at extremes.
    let (low, high) = wilson_interval(20, 20, 1.96).unwrap();
    assert!(low > 0.0 && low < 1.0 && high == 1.0);
}

trait CiLowerExt {
    fn consistent_ci_lower(&self) -> Option<f64>;
}
impl CiLowerExt for memory_core::QualificationStats {
    fn consistent_ci_lower(&self) -> Option<f64> {
        self.consistent_lower
    }
}
