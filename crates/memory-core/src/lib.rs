pub mod boundary;
pub mod diff;
pub mod features;
pub mod guard;
pub mod learning;
pub mod match_mode;
pub mod matching;
pub mod model;
pub mod policy;
pub mod protection;

pub use features::{
    extract_candidates, extract_pair_features, Category, FeatureCandidate, FeatureDetails,
    FeatureExtraction, ReviewCandidate, FEATURE_VERSION,
};
pub use guard::{
    classify_decision, detect_split_term_edits, format_preference_hint, guard_reason,
    suggest_rules_from_analysis, GuardClass, GuardDecision, RuleSuggestion, SplitTermEdit,
};
pub use learning::{analyze, analyze_detailed};
pub use match_mode::{
    is_short_ascii_word, normalized_matches_completely, parse_normalized_source,
    proposed_split_source, recommend_match_mode, rule_matches_completely,
    validate_match_mode_source, MatchMode, MatchRecommendation, NormalizedSource,
};
pub use matching::{
    correct, correct_detailed, rule_matches_complete, ActiveRule, Corrected, DetailedCorrected,
    MatchDiagnostic,
};
pub use model::{
    reasons, Analysis, AppliedRef, ByteRange, CoreError, Decision, DecisionKind, DecisionRange,
    DetailedAnalysis, RawChange, PROTOCOL_VERSION,
};
pub use policy::{
    all_strategies, qualification_from_counts, strategy_labels, wilson_interval, Outcome,
    QualificationStats, Strategy, CURRENT_POLICY_VERSION, LEGACY_POLICY_VERSION,
};
pub use protection::{
    find_protected_spans, occurrence_protected, protected_reason_for_range,
    protected_reason_for_ranges, ProtectedSpan,
};
