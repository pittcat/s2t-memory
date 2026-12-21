use crate::nlp::context::{complete_ascii_edges, ContextSupport};
use crate::nlp::personal::{FormKind, KnownForm, OriginKind};
use crate::nlp::ranking::{base_score, support_bonus, Candidate, RequestContext};

fn context_reason(support: ContextSupport) -> Option<&'static str> {
    match support {
        ContextSupport::None => None,
        ContextSupport::Technical => Some("context_technical_template"),
        ContextSupport::StrongTarget => Some("context_strong_target"),
    }
}

/// 项目、文档与会话候选通道：这些来源永远只是建议，不能直接应用或持久化。
/// 当原文中出现完整的来源词形时生成显式候选；个人确认别名仍走原有模糊/
/// 原始通道，此处只处理非个人来源的精确匹配。
pub(crate) fn generate_candidates(ctx: &RequestContext<'_>) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for known in ctx.lexicon.all_known_forms() {
        if known.origin == OriginKind::Personal
            || known.kind != FormKind::Alias
            || known.form.is_empty()
            || known.form == known.target
        {
            continue;
        }
        let form_len = known.form.len();
        for (offset, _) in ctx.text.match_indices(&known.form) {
            let end = offset + form_len;
            let span = memory_core::ByteRange::new(offset, end);
            if ctx.overlaps_zone(span)
                || ctx.span_truncates_recognized(span)
                || !complete_ascii_edges(ctx.text, offset, end, &known.form)
            {
                continue;
            }
            let surface = &ctx.text[offset..end];
            if surface == known.target
                || ctx
                    .lexicon
                    .is_suppressed(surface, &known.target, Some(&known.form))
            {
                continue;
            }
            let assessment = ctx.assess(span, &known.target);
            if ctx.cfg.context_enabled {
                if !ctx.cfg.context_v2 && assessment.negative.is_some() {
                    continue;
                }
                if ctx.cfg.require_context_support && assessment.support == ContextSupport::None {
                    continue;
                }
            }
            let mut reasons = vec![format!("{}_term", known.origin.as_str())];
            if let Some(reason) = context_reason(assessment.support) {
                reasons.push(reason.to_string());
            }
            let weight = match known.origin {
                OriginKind::Project => 0.0,
                OriginKind::Document => 0.1,
                OriginKind::Session => 0.0,
                OriginKind::Technical => 0.0,
                OriginKind::Dictionary => 0.0,
                OriginKind::Personal => 0.0,
            };
            let base = base_score(ctx.cfg, weight) + support_bonus(ctx.cfg, assessment.support);
            let score = (base
                + if known.origin == OriginKind::Session {
                    0.12
                } else {
                    0.0
                })
            .min(1.0);
            let mut candidate = Candidate::from_known(
                offset,
                end,
                surface.to_string(),
                known,
                0,
                weight,
                Vec::new(),
                Vec::new(),
                assessment.support,
                reasons,
                score,
            );
            ctx.adjust_candidate(&mut candidate, &assessment);
            candidates.push(candidate);
        }
    }
    candidates
}

pub(crate) fn make_form(form: &str, target: &str, kind: FormKind, origin: OriginKind) -> KnownForm {
    KnownForm {
        form: form.to_string(),
        target: target.to_string(),
        kind,
        source_alias: if kind == FormKind::Alias {
            Some(form.to_string())
        } else {
            None
        },
        origin,
        rule_id: None,
        revision: None,
    }
}
