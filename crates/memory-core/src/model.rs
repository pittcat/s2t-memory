use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_SIDE_BYTES: usize = 16 * 1024;
pub const MAX_SIDE_GRAPHEMES: usize = 4096;
pub const MAX_STAGES: usize = 8;

pub mod reasons {
    pub const TERM_LIKE: &str = "term_like";
    pub const CASE_NORMALIZATION: &str = "case_normalization";
    pub const SEPARATOR_NORMALIZATION: &str = "separator_normalization";
    pub const WHITESPACE_ONLY: &str = "whitespace_only";
    pub const PROTECTED_NUMBER: &str = "protected_number";
    pub const PROTECTED_NEGATION: &str = "protected_negation";
    pub const PROTECTED_PARAMETER: &str = "protected_parameter";
    pub const PROTECTED_PATH: &str = "protected_path";
    pub const PROTECTED_URL: &str = "protected_url";
    pub const PROTECTED_COMMAND: &str = "protected_command";
    pub const PROTECTED_SECRET: &str = "protected_secret";
    pub const PROTECTED_CODE: &str = "protected_code";
    pub const PROTECTED_EMAIL: &str = "protected_email";
    pub const LONG_REWRITE: &str = "long_rewrite";
    pub const PURE_INSERT: &str = "pure_insert";
    pub const PURE_DELETE: &str = "pure_delete";
    pub const SINGLE_GRAPHEME: &str = "single_grapheme";
    pub const ENGLISH_TO_ENGLISH: &str = "english_to_english";
    pub const NON_TERM_REPLACEMENT: &str = "non_term_replacement";
    pub const TERM_PHRASE: &str = "term_phrase";
    pub const AMBIGUOUS_SPLIT: &str = "ambiguous_split";
    pub const AMBIGUOUS_ALIGNMENT: &str = "ambiguous_alignment";
    pub const REVERTED: &str = "reverted";
    pub const REVERT_UNCERTAIN: &str = "revert_uncertain";
    pub const APPLIED_DELETED: &str = "applied_deleted";
    pub const STALE_APPLIED_REF: &str = "stale_applied_ref";
}

/// UTF-8 byte half-open range `[start, end)` relative to a complete snapshot.
/// Serialized as a two-element JSON array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ByteRange {
    pub start: usize,
    pub end: usize,
}

impl ByteRange {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn from_range(range: std::ops::Range<usize>) -> Self {
        Self {
            start: range.start,
            end: range.end,
        }
    }

    pub fn as_range(self) -> std::ops::Range<usize> {
        self.start..self.end
    }

    pub const fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub const fn is_empty(self) -> bool {
        self.start >= self.end
    }

    pub const fn contains_range(self, other: ByteRange) -> bool {
        self.start <= other.start && other.end <= self.end
    }

    pub const fn overlaps(self, other: ByteRange) -> bool {
        !(self.end <= other.start || other.end <= self.start)
    }
}

impl fmt::Display for ByteRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}, {})", self.start, self.end)
    }
}

impl Serialize for ByteRange {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        (self.start, self.end).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ByteRange {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RangeVisitor;

        impl<'de> Visitor<'de> for RangeVisitor {
            type Value = ByteRange;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a two-element array [start, end] of unsigned integers")
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let start = seq
                    .next_element::<usize>()?
                    .ok_or_else(|| de::Error::invalid_length(0, &self))?;
                let end = seq
                    .next_element::<usize>()?
                    .ok_or_else(|| de::Error::invalid_length(1, &self))?;
                if start > end {
                    return Err(de::Error::custom("byte range start must not exceed end"));
                }
                Ok(ByteRange { start, end })
            }
        }

        deserializer.deserialize_tuple(2, RangeVisitor)
    }
}

/// Lossless raw change between `before` and `after`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawChange {
    pub before_bytes: ByteRange,
    pub after_bytes: ByteRange,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Candidate,
    Skip,
    Reverted,
    Uncertain,
    Ambiguous,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub change_ids: Vec<usize>,
    pub kind: DecisionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

impl Decision {
    pub fn candidate(change_ids: Vec<usize>, from: String, to: String, reason: &str) -> Self {
        Self {
            change_ids,
            kind: DecisionKind::Candidate,
            from: Some(from),
            to: Some(to),
            reason: reason.to_string(),
            rule_id: None,
            revision: None,
        }
    }

    pub fn skip(change_ids: Vec<usize>, from: String, to: String, reason: &str) -> Self {
        Self {
            change_ids,
            kind: DecisionKind::Skip,
            from: Some(from),
            to: Some(to),
            reason: reason.to_string(),
            rule_id: None,
            revision: None,
        }
    }

    pub fn uncertain(change_ids: Vec<usize>, from: String, to: String, reason: &str) -> Self {
        Self {
            change_ids,
            kind: DecisionKind::Uncertain,
            from: Some(from),
            to: Some(to),
            reason: reason.to_string(),
            rule_id: None,
            revision: None,
        }
    }

    pub fn ambiguous(change_ids: Vec<usize>, from: String, to: String, reason: &str) -> Self {
        Self {
            change_ids,
            kind: DecisionKind::Ambiguous,
            from: Some(from),
            to: Some(to),
            reason: reason.to_string(),
            rule_id: None,
            revision: None,
        }
    }

    pub fn reverted(
        change_ids: Vec<usize>,
        from: String,
        to: String,
        rule_id: String,
        revision: u64,
    ) -> Self {
        Self {
            change_ids,
            kind: DecisionKind::Reverted,
            from: Some(from),
            to: Some(to),
            reason: reasons::REVERTED.to_string(),
            rule_id: Some(rule_id),
            revision: Some(revision),
        }
    }
}

/// One applied personal rule, as returned by `correct` and passed back to
/// `analyze` / `learn`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedRef {
    pub occurrence_id: String,
    pub rule_id: String,
    pub revision: u64,
    pub from: String,
    pub to: String,
    /// Range in the raw/source text before personal correction.
    pub source_bytes: ByteRange,
    /// Range in the displayed text where `to` was placed.
    pub display_bytes: ByteRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Analysis {
    pub raw_changes: Vec<RawChange>,
    pub decisions: Vec<Decision>,
}

impl Analysis {
    pub fn empty() -> Self {
        Self {
            raw_changes: Vec::new(),
            decisions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CoreError {
    #[error("input on {side} exceeds size limit")]
    InputTooLarge { side: &'static str },
    #[error("too many edit stages")]
    TooManyStages,
    #[error("no edit stages supplied")]
    NoStages,
    #[error("invalid byte range")]
    InvalidRange,
    #[error("change text does not match source snapshot")]
    ChangeTextMismatch,
    #[error("reconstruction mismatch")]
    ReconstructionMismatch,
    #[error("protocol version mismatch")]
    VersionMismatch,
    #[error("invalid request")]
    InvalidRequest,
}

impl CoreError {
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::InputTooLarge { .. } => "input_too_large",
            CoreError::TooManyStages => "too_many_stages",
            CoreError::NoStages => "no_stages",
            CoreError::InvalidRange => "invalid_range",
            CoreError::ChangeTextMismatch => "change_text_mismatch",
            CoreError::ReconstructionMismatch => "reconstruction_mismatch",
            CoreError::VersionMismatch => "version_mismatch",
            CoreError::InvalidRequest => "invalid_request",
        }
    }
}

/// Byte ranges and protection state for one decision in a detailed analysis.
/// `ranges[i]` corresponds to `decisions[i]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionRange {
    pub before: ByteRange,
    pub after: ByteRange,
    pub protected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailedAnalysis {
    pub analysis: Analysis,
    pub ranges: Vec<DecisionRange>,
}
