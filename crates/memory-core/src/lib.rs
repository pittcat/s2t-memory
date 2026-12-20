pub mod boundary;
pub mod diff;
pub mod learning;
pub mod matching;
pub mod model;

pub use learning::analyze;
pub use matching::{correct, ActiveRule, Corrected};
pub use model::{
    reasons, Analysis, AppliedRef, ByteRange, CoreError, Decision, DecisionKind, RawChange,
    PROTOCOL_VERSION,
};
