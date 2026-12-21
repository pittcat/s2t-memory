use serde::Serialize;

use crate::learning::is_protected_reason;
use crate::model::{reasons, Decision, DecisionKind, DecisionRange};

/// 附录 B 的共用编辑归因分类。原始分析结果保持不变，调用方按此分类决定是否
/// 允许学习、是否只生成本次提示，以及返回哪些诊断原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardClass {
    Revert,
    ReliableTerm,
    Numeric,
    Negation,
    FormatOnly,
    Rewrite,
    Protected,
    UnknownTerm,
    ThirdTerm,
}

impl GuardClass {
    pub fn as_str(self) -> &'static str {
        match self {
            GuardClass::Revert => "revert",
            GuardClass::ReliableTerm => "reliable_term",
            GuardClass::Numeric => "numeric",
            GuardClass::Negation => "negation",
            GuardClass::FormatOnly => "format_only",
            GuardClass::Rewrite => "rewrite",
            GuardClass::Protected => "protected",
            GuardClass::UnknownTerm => "unknown_term",
            GuardClass::ThirdTerm => "third_term",
        }
    }

    pub fn allows_learning(self) -> bool {
        matches!(self, GuardClass::Revert | GuardClass::ReliableTerm)
    }

    pub fn prompt_only(self) -> bool {
        matches!(self, GuardClass::FormatOnly | GuardClass::UnknownTerm)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuardDecision {
    pub class: GuardClass,
    pub allows_learning: bool,
    pub prompt_only: bool,
    pub reason: String,
}

/// 对一处已归因的变化给出单一分类与允许用途。仅依据已有分析原因与保护状态，
/// 不重新拆句、不引入新的持久化字段。
pub fn classify_decision(decision: &Decision, range: &DecisionRange) -> GuardDecision {
    let reason = decision.reason.clone();
    let class = if decision.kind == DecisionKind::Reverted {
        GuardClass::Revert
    } else if range.protected || is_protected_reason(&reason) {
        match reason.as_str() {
            reasons::PROTECTED_NUMBER => GuardClass::Numeric,
            reasons::PROTECTED_NEGATION => GuardClass::Negation,
            _ => GuardClass::Protected,
        }
    } else {
        match reason.as_str() {
            reasons::CASE_NORMALIZATION
            | reasons::SEPARATOR_NORMALIZATION
            | reasons::WHITESPACE_ONLY => GuardClass::FormatOnly,
            reasons::PROTECTED_NUMBER => GuardClass::Numeric,
            reasons::PROTECTED_NEGATION => GuardClass::Negation,
            reasons::LONG_REWRITE
            | reasons::PURE_INSERT
            | reasons::PURE_DELETE
            | reasons::ENGLISH_TO_ENGLISH
            | reasons::NON_TERM_REPLACEMENT => GuardClass::Rewrite,
            reasons::TERM_LIKE | reasons::TERM_PHRASE => GuardClass::ReliableTerm,
            reasons::REVERT_UNCERTAIN => GuardClass::ThirdTerm,
            _ => match decision.kind {
                DecisionKind::Candidate => GuardClass::ReliableTerm,
                DecisionKind::Skip => GuardClass::Rewrite,
                DecisionKind::Uncertain | DecisionKind::Ambiguous => GuardClass::UnknownTerm,
                DecisionKind::Reverted => GuardClass::Revert,
            },
        }
    };
    GuardDecision {
        class,
        allows_learning: class.allows_learning(),
        prompt_only: class.prompt_only(),
        reason,
    }
}

/// 供 learn/analyze 诊断使用的稳定原因名。
pub fn guard_reason(class: GuardClass) -> &'static str {
    match class {
        GuardClass::Revert => "guard_revert",
        GuardClass::ReliableTerm => "guard_reliable_term",
        GuardClass::Numeric => "guard_numeric",
        GuardClass::Negation => "guard_negation",
        GuardClass::FormatOnly => "guard_format_only",
        GuardClass::Rewrite => "guard_rewrite",
        GuardClass::Protected => "guard_protected",
        GuardClass::UnknownTerm => "guard_unknown_term",
        GuardClass::ThirdTerm => "guard_third_term",
    }
}

/// 纯格式偏好只可作本次提示，不能进入 enhanced_candidates 或任何票表。
pub fn format_preference_hint(decision: &Decision, guard: &GuardDecision) -> Option<String> {
    if guard.class != GuardClass::FormatOnly {
        return None;
    }
    let from = decision.from.as_deref().unwrap_or("");
    let to = decision.to.as_deref().unwrap_or("");
    if from.is_empty() || to.is_empty() || from == to {
        return None;
    }
    Some(format!("format_preference:{from}->{to}"))
}
