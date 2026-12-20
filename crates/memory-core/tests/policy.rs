use memory_core::features::{extract_pair_features, Category};
use memory_core::policy::{
    all_strategies, compare_target, meets_threshold, strategy_labels, target_eligible, Outcome,
    Strategy, CURRENT_POLICY_VERSION,
};

#[test]
fn thresholds_follow_strategy_and_category_tables() {
    assert_eq!(
        strategy_labels(CURRENT_POLICY_VERSION),
        vec!["fixed-1", "fixed-2", "fixed-3", "dynamic-v1"]
    );
    let strategies = all_strategies();
    assert_eq!(strategies.len(), 4);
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
        Strategy::Dynamic,
        Category::LatinNear,
        3,
        1,
        "C++",
        false
    ));
    assert!(meets_threshold(
        Strategy::Dynamic,
        Category::LatinNear,
        3,
        2,
        "C++",
        false
    ));
    assert!(!meets_threshold(
        Strategy::Dynamic,
        Category::LatinNear,
        3,
        2,
        "Cmux",
        false
    ));
    assert!(meets_threshold(
        Strategy::Dynamic,
        Category::LatinNear,
        3,
        2,
        "Cmux",
        true
    ));
    assert!(meets_threshold(
        Strategy::Dynamic,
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
