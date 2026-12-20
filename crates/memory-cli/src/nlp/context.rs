use memory_core::boundary::is_identifier_char;
use memory_core::{ByteRange, ProtectedSpan};

use crate::nlp::personal::PersonalLexicon;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContextSupport {
    None,
    Technical,
    StrongTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextAssessment {
    pub support: ContextSupport,
    pub reasons: Vec<String>,
    pub negative: Option<String>,
}

const LEFT_ACTION_ANCHORS: &[&str] = &[
    "配置", "安装", "使用", "打开", "升级", "运行", "部署", "调试", "测试", "编写", "检查", "保存",
    "下载", "处理", "启动", "调用", "选择", "修改",
];

const RIGHT_ANCHOR_SUFFIXES: &[&str] = &[
    "插件",
    "系统",
    "服务",
    "配置",
    "文档",
    "命令",
    "接口",
    "项目",
    "代码",
    "版本",
    "说明",
    "模型",
    "提示词",
    "日志",
    "仓库",
    "容器",
    "镜像",
];

const STRONG_NEGATIVES: &[&str] = &[
    "无法判断",
    "没有其他线索",
    "需要更多说明",
    "暂时",
    "今天",
    "到家",
    "天气",
    "散步",
    "学校",
    "孩子",
    "故事",
    "公园",
    "周末",
    "吃饭",
    "牛奶",
    "牛排",
    "报销",
    "会议",
    "普通",
];

fn is_clause_delim(c: char) -> bool {
    matches!(
        c,
        '。' | '！' | '？' | '；' | '，' | '、' | ',' | ';' | ':' | '!' | '?' | '\n'
    )
}

/// Contiguous byte window around `span` inside the same non-protected clause.
/// Protected spans split the window so text on opposite sides of a protected
/// area can never be combined as context or as one candidate window.
pub fn clause_chunk(text: &str, span: ByteRange, protected: &[ProtectedSpan]) -> ByteRange {
    let mut start = 0usize;
    for (idx, c) in text.char_indices() {
        if idx >= span.start {
            break;
        }
        if is_clause_delim(c) {
            start = idx + c.len_utf8();
        }
    }
    for p in protected {
        if p.range.end <= span.start && p.range.end > start {
            start = p.range.end;
        }
    }
    let mut end = text.len();
    for (idx, c) in text.char_indices() {
        if idx < span.end {
            continue;
        }
        if is_clause_delim(c) {
            end = idx;
            break;
        }
    }
    for p in protected {
        if p.range.start >= span.end && p.range.start < end {
            end = p.range.start;
        }
    }
    if start > span.start {
        start = span.start;
    }
    if end < span.end {
        end = span.end;
    }
    ByteRange::new(start, end)
}

fn occurrence_overlaps(start: usize, end: usize, span: ByteRange) -> bool {
    !(end <= span.start || span.end <= start)
}

/// ASCII edges of a form must sit on complete identifier boundaries; this
/// prevents `Go` inside `Google` or `Git` inside `GitHub` from acting as a
/// reliable word or candidate span.
pub fn complete_ascii_edges(text: &str, start: usize, end: usize, form: &str) -> bool {
    if start > end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        return false;
    }
    if form.chars().next().map(is_identifier_char).unwrap_or(false) {
        if let Some(prev) = text[..start].chars().next_back() {
            if is_identifier_char(prev) {
                return false;
            }
        }
    }
    if form
        .chars()
        .next_back()
        .map(is_identifier_char)
        .unwrap_or(false)
    {
        if let Some(next) = text[end..].chars().next() {
            if is_identifier_char(next) {
                return false;
            }
        }
    }
    true
}

fn find_reliable_forms(
    text: &str,
    chunk: ByteRange,
    candidate: ByteRange,
    lexicon: &PersonalLexicon,
    target: &str,
) -> (bool, bool) {
    let mut same_target = false;
    let mut other_technical = false;
    let Some(chunk_text) = text.get(chunk.as_range()) else {
        return (false, false);
    };
    for known in lexicon.all_known_forms() {
        if known.form.is_empty() {
            continue;
        }
        for (offset, _) in chunk_text.match_indices(&known.form) {
            let start = chunk.start + offset;
            let end = start + known.form.len();
            if occurrence_overlaps(start, end, candidate)
                || !complete_ascii_edges(text, start, end, &known.form)
            {
                continue;
            }
            if known.target == target {
                same_target = true;
            } else {
                other_technical = true;
            }
        }
    }
    (same_target, other_technical)
}

pub fn assess_context(
    text: &str,
    span: ByteRange,
    target: &str,
    lexicon: &PersonalLexicon,
    protected: &[ProtectedSpan],
) -> ContextAssessment {
    let chunk = clause_chunk(text, span, protected);
    let mut reasons = Vec::new();
    if let Some(chunk_text) = text.get(chunk.as_range()) {
        if let Some(marker) = STRONG_NEGATIVES
            .iter()
            .find(|marker| chunk_text.contains(**marker))
        {
            return ContextAssessment {
                support: ContextSupport::None,
                reasons: vec![format!("strong_negative:{marker}")],
                negative: Some((*marker).to_string()),
            };
        }
    }
    let before = text
        .get(chunk.start..span.start.min(chunk.end))
        .unwrap_or("");
    let after = text.get(span.end.max(chunk.start)..chunk.end).unwrap_or("");
    let trimmed_before = before.trim_end_matches([' ', '\t']);
    let trimmed_after = after.trim_start_matches([' ', '\t']);
    let (same_target, other_reliable) = find_reliable_forms(text, chunk, span, lexicon, target);
    if same_target {
        reasons.push("context_same_target_reliable_word".to_string());
        return ContextAssessment {
            support: ContextSupport::StrongTarget,
            reasons,
            negative: None,
        };
    }
    if let Some(anchor) = LEFT_ACTION_ANCHORS
        .iter()
        .find(|anchor| trimmed_before.ends_with(**anchor))
    {
        reasons.push(format!("context_technical_template:{anchor}"));
        return ContextAssessment {
            support: ContextSupport::Technical,
            reasons,
            negative: None,
        };
    }
    if let Some(anchor) = RIGHT_ANCHOR_SUFFIXES
        .iter()
        .find(|anchor| trimmed_after.starts_with(**anchor))
    {
        reasons.push(format!("context_technical_template:{anchor}"));
        return ContextAssessment {
            support: ContextSupport::Technical,
            reasons,
            negative: None,
        };
    }
    if other_reliable {
        reasons.push("context_other_reliable_word".to_string());
        return ContextAssessment {
            support: ContextSupport::Technical,
            reasons,
            negative: None,
        };
    }
    ContextAssessment {
        support: ContextSupport::None,
        reasons,
        negative: None,
    }
}
