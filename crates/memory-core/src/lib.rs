pub mod boundary;
pub mod diff;
pub mod features;
pub mod guard;
pub mod learning;
pub mod matching;
pub mod model;
pub mod policy;
pub mod protection;

pub use features::{
    extract_candidates, extract_pair_features, Category, FeatureCandidate, FeatureDetails,
    FeatureExtraction, ReviewCandidate, FEATURE_VERSION,
};
pub use guard::{
    classify_decision, format_preference_hint, guard_reason, GuardClass, GuardDecision,
};
pub use learning::{analyze, analyze_detailed};
pub use matching::{correct, ActiveRule, Corrected};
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
