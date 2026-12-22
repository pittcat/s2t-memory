use std::cmp::Reverse;
use std::collections::BTreeMap;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use serde::{Deserialize, Serialize};

use crate::boundary::{grapheme_count, is_identifier_char};
use crate::match_mode::{
    is_fullwidth_alnum, match_normalized_view_at, normalized_first_segment,
    parse_normalized_source, rule_matches_completely, MatchMode, NormalizedView,
};
use crate::model::{AppliedRef, ByteRange};
use crate::protection::{find_protected_spans, occurrence_protected};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveRule {
    pub rule_id: String,
    pub revision: u64,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub match_mode: MatchMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corrected {
    pub text: String,
    pub applied: Vec<AppliedRef>,
}

/// Per-candidate diagnostic produced by the matcher. Used by previews and
/// tests; ordinary `correct` responses only return `applied`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MatchDiagnostic {
    pub rule_id: String,
    pub revision: u64,
    pub match_mode: MatchMode,
    pub rule_source: String,
    pub rule_target: String,
    pub source_bytes: ByteRange,
    pub from: String,
    pub to: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub winner_rule_id: Option<String>,
    pub applied: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailedCorrected {
    pub text: String,
    pub applied: Vec<AppliedRef>,
    pub diagnostics: Vec<MatchDiagnostic>,
}

#[derive(Debug, Clone, Copy)]
struct RawCand {
    start: usize,
    end: usize,
    rule_idx: usize,
    diag_idx: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OccKind {
    Replace,
    AlreadyCanonical,
    Ambiguous,
}

struct Occupant {
    start: usize,
    end: usize,
    layer: u8,
    kind: OccKind,
    owner_rule: usize,
    diag_indices: Vec<usize>,
}

/// Apply active rules once, over the original text only.
pub fn correct(text: &str, rules: &[ActiveRule]) -> Corrected {
    if rules.iter().all(|rule| rule.match_mode == MatchMode::Exact) {
        return correct_exact_fast(text, rules);
    }
    let detailed = correct_impl(text, rules, false);
    Corrected {
        text: detailed.text,
        applied: detailed.applied,
    }
}

/// Same matching contract as [`correct`], also returning per-candidate
/// diagnostics (matched, protected, boundary, ambiguous, overlap,
/// already_canonical, shadowed_by_exact, invalid_source).
pub fn correct_detailed(text: &str, rules: &[ActiveRule]) -> DetailedCorrected {
    correct_impl(text, rules, true)
}

fn is_usable_rule(rule: &ActiveRule) -> bool {
    if rule.source.is_empty() || rule.source == rule.target {
        return false;
    }
    // Single graphemes may be reviewed but never become a global automatic
    // replacement.
    if grapheme_count(&rule.source) <= 1 {
        return false;
    }
    match rule.match_mode {
        MatchMode::Exact | MatchMode::CaseInsensitive => true,
        MatchMode::Normalized => parse_normalized_source(&rule.source).is_ok(),
    }
}

fn source_first_char(rule: &ActiveRule) -> Option<char> {
    match rule.match_mode {
        MatchMode::Normalized => parse_normalized_source(&rule.source)
            .ok()
            .and_then(|parsed| parsed.segments.first().and_then(|s| s.chars().next())),
        _ => rule.source.chars().next(),
    }
}

fn source_last_char(rule: &ActiveRule) -> Option<char> {
    match rule.match_mode {
        MatchMode::Normalized => parse_normalized_source(&rule.source)
            .ok()
            .and_then(|parsed| parsed.segments.last().and_then(|s| s.chars().next_back())),
        _ => rule.source.chars().next_back(),
    }
}

fn boundary_ident(c: char, mode: MatchMode) -> bool {
    is_identifier_char(c) || (mode != MatchMode::Exact && is_fullwidth_alnum(c))
}

fn has_complete_boundary(text: &str, start: usize, end: usize, rule: &ActiveRule) -> bool {
    let starts_ident = source_first_char(rule)
        .map(|c| boundary_ident(c, rule.match_mode))
        .unwrap_or(false);
    let ends_ident = source_last_char(rule)
        .map(|c| boundary_ident(c, rule.match_mode))
        .unwrap_or(false);
    if starts_ident {
        if let Some(prev) = text[..start].chars().next_back() {
            if boundary_ident(prev, rule.match_mode) {
                return false;
            }
        }
    }
    if ends_ident {
        if let Some(next) = text[end..].chars().next() {
            if boundary_ident(next, rule.match_mode) {
                return false;
            }
        }
    }
    true
}

fn diagnostic_for(
    rule: &ActiveRule,
    start: usize,
    end: usize,
    text: &str,
    reason: &str,
) -> MatchDiagnostic {
    let from = text.get(start..end).map(str::to_string).unwrap_or_default();
    MatchDiagnostic {
        rule_id: rule.rule_id.clone(),
        revision: rule.revision,
        match_mode: rule.match_mode,
        rule_source: rule.source.clone(),
        rule_target: rule.target.clone(),
        source_bytes: ByteRange::new(start, end),
        from,
        to: rule.target.clone(),
        reason: reason.to_string(),
        winner_rule_id: None,
        applied: false,
    }
}

struct CandidateSink<'a> {
    text: &'a str,
    rules: &'a [ActiveRule],
    spans: Vec<crate::protection::ProtectedSpan>,
    detailed: bool,
    diagnostics: Vec<MatchDiagnostic>,
    candidates: Vec<RawCand>,
}

impl<'a> CandidateSink<'a> {
    fn push_occurrence(&mut self, rule_idx: usize, start: usize, end: usize) {
        let rule = &self.rules[rule_idx];
        if start >= end || end > self.text.len() {
            return;
        }
        if occurrence_protected(self.text, ByteRange::new(start, end), &self.spans) {
            if self.detailed {
                self.diagnostics
                    .push(diagnostic_for(rule, start, end, self.text, "protected"));
            }
            return;
        }
        if !has_complete_boundary(self.text, start, end, rule) {
            if self.detailed {
                self.diagnostics
                    .push(diagnostic_for(rule, start, end, self.text, "boundary"));
            }
            return;
        }
        let diag_idx = if self.detailed {
            let idx = self.diagnostics.len();
            self.diagnostics
                .push(diagnostic_for(rule, start, end, self.text, "matched"));
            idx
        } else {
            usize::MAX
        };
        self.candidates.push(RawCand {
            start,
            end,
            rule_idx,
            diag_idx,
        });
    }
}

fn build_ci_matcher(patterns: &[String]) -> Result<AhoCorasick, aho_corasick::BuildError> {
    AhoCorasickBuilder::new()
        .ascii_case_insensitive(true)
        .match_kind(MatchKind::Standard)
        .build(patterns)
}

/// Fallback literal scan used only if Aho-Corasick construction fails (for
/// example, a resource limit): never silently drop rules or candidates.
fn fallback_case_insensitive_scan(text: &str, rules: &[ActiveRule], sink: &mut CandidateSink<'_>) {
    for (rule_idx, rule) in rules.iter().enumerate() {
        if rule.match_mode != MatchMode::CaseInsensitive || !is_usable_rule(rule) {
            continue;
        }
        let len = rule.source.len();
        for (start, _) in text.char_indices() {
            let Some(end) = start.checked_add(len) else {
                continue;
            };
            if end > text.len() || !text.is_char_boundary(end) {
                continue;
            }
            if text[start..end].eq_ignore_ascii_case(&rule.source) {
                sink.push_occurrence(rule_idx, start, end);
            }
        }
    }
}

/// Fallback normalized anchor scan used only if Aho-Corasick construction
/// fails; preserves every rule's candidate generation.
fn fallback_normalized_scan(text: &str, rules: &[ActiveRule], sink: &mut CandidateSink<'_>) {
    let view = NormalizedView::new(text);
    let starts: Vec<usize> = view.text().char_indices().map(|(idx, _)| idx).collect();
    for (rule_idx, rule) in rules.iter().enumerate() {
        if rule.match_mode != MatchMode::Normalized || !is_usable_rule(rule) {
            continue;
        }
        for &start in &starts {
            let Some(view_end) = match_normalized_view_at(view.text(), start, &rule.source) else {
                continue;
            };
            let Some((orig_start, orig_end)) = view.to_original(start, view_end) else {
                continue;
            };
            sink.push_occurrence(rule_idx, orig_start, orig_end);
        }
    }
}

fn collect_candidates<'a>(
    text: &'a str,
    rules: &'a [ActiveRule],
    detailed: bool,
) -> CandidateSink<'a> {
    let spans = find_protected_spans(text);
    let mut sink = CandidateSink {
        text,
        rules,
        spans,
        detailed,
        diagnostics: Vec::new(),
        candidates: Vec::new(),
    };

    // Record unusable rules in diagnostics (e.g. invalid normalized sources).
    if detailed {
        for rule in rules {
            if rule.source.is_empty() || rule.source == rule.target {
                continue;
            }
            if grapheme_count(&rule.source) <= 1 {
                continue;
            }
            if rule.match_mode == MatchMode::Normalized
                && parse_normalized_source(&rule.source).is_err()
            {
                sink.diagnostics
                    .push(diagnostic_for(rule, 0, 0, text, "invalid_source"));
            }
        }
    }

    // Exact layer: preserve match_indices semantics on the original text.
    for (rule_idx, rule) in rules.iter().enumerate() {
        if rule.match_mode != MatchMode::Exact || !is_usable_rule(rule) {
            continue;
        }
        for (start, _) in text.match_indices(&rule.source) {
            let end = start + rule.source.len();
            sink.push_occurrence(rule_idx, start, end);
        }
    }

    // case_insensitive layer: ASCII case-insensitive literal scan.
    {
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (rule_idx, rule) in rules.iter().enumerate() {
            if rule.match_mode != MatchMode::CaseInsensitive || !is_usable_rule(rule) {
                continue;
            }
            let key = rule.source.to_ascii_lowercase();
            groups.entry(key).or_default().push(rule_idx);
        }
        let patterns: Vec<String> = groups.keys().cloned().collect();
        if !patterns.is_empty() {
            match build_ci_matcher(&patterns) {
                Ok(ac) => {
                    for mat in ac.find_overlapping_iter(text) {
                        let pattern_id = mat.pattern().as_usize();
                        let Some(rule_indices) = groups.get(&patterns[pattern_id]) else {
                            continue;
                        };
                        let start = mat.start();
                        let end = mat.end();
                        for rule_idx in rule_indices {
                            sink.push_occurrence(*rule_idx, start, end);
                        }
                    }
                }
                Err(_) => fallback_case_insensitive_scan(text, rules, &mut sink),
            }
        }
    }

    // normalized layer: width view + first-segment Aho-Corasick anchor +
    // per-segment finite connector validation.
    {
        let mut groups: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for (rule_idx, rule) in rules.iter().enumerate() {
            if rule.match_mode != MatchMode::Normalized || !is_usable_rule(rule) {
                continue;
            }
            let Some(first) = normalized_first_segment(&rule.source) else {
                continue;
            };
            let first_len = first.len();
            groups
                .entry(first.to_ascii_lowercase())
                .or_default()
                .push((rule_idx, first_len));
        }
        if !groups.is_empty() {
            let view = NormalizedView::new(text);
            let patterns: Vec<String> = groups.keys().cloned().collect();
            match build_ci_matcher(&patterns) {
                Ok(ac) => {
                    for mat in ac.find_overlapping_iter(view.text()) {
                        let pattern_id = mat.pattern().as_usize();
                        let Some(entries) = groups.get(&patterns[pattern_id]) else {
                            continue;
                        };
                        let view_start = mat.start();
                        for (rule_idx, _) in entries {
                            let rule = &rules[*rule_idx];
                            let Some(view_end) =
                                match_normalized_view_at(view.text(), view_start, &rule.source)
                            else {
                                continue;
                            };
                            let Some((orig_start, orig_end)) =
                                view.to_original(view_start, view_end)
                            else {
                                continue;
                            };
                            sink.push_occurrence(*rule_idx, orig_start, orig_end);
                        }
                    }
                }
                Err(_) => fallback_normalized_scan(text, rules, &mut sink),
            }
        }
    }

    sink
}

#[derive(Clone, Copy)]
struct ExactCandidate {
    start: usize,
    end: usize,
    rule_idx: usize,
}

/// Allocation-light exact-only path preserving the existing exact contract
/// (complete boundaries, protected spans, earlier/longer selection, single
/// interval ambiguity preservation, single-pass assembly).
fn correct_exact_fast(text: &str, rules: &[ActiveRule]) -> Corrected {
    let spans = find_protected_spans(text);
    let mut candidates: Vec<ExactCandidate> = Vec::new();
    for (rule_idx, rule) in rules.iter().enumerate() {
        if rule.source.is_empty() || rule.source == rule.target {
            continue;
        }
        if grapheme_count(&rule.source) <= 1 {
            continue;
        }
        let mut boundary_flags: Option<(bool, bool)> = None;
        for (start, _) in text.match_indices(&rule.source) {
            let end = start + rule.source.len();
            if occurrence_protected(text, ByteRange::new(start, end), &spans) {
                continue;
            }
            let (starts_ident, ends_ident) = *boundary_flags.get_or_insert_with(|| {
                (
                    rule.source
                        .chars()
                        .next()
                        .map(is_identifier_char)
                        .unwrap_or(false),
                    rule.source
                        .chars()
                        .next_back()
                        .map(is_identifier_char)
                        .unwrap_or(false),
                )
            });
            if starts_ident {
                if let Some(prev) = text[..start].chars().next_back() {
                    if is_identifier_char(prev) {
                        continue;
                    }
                }
            }
            if ends_ident {
                if let Some(next) = text[end..].chars().next() {
                    if is_identifier_char(next) {
                        continue;
                    }
                }
            }
            candidates.push(ExactCandidate {
                start,
                end,
                rule_idx,
            });
        }
    }
    candidates.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| b.end.cmp(&a.end))
            .then_with(|| rules[a.rule_idx].rule_id.cmp(&rules[b.rule_idx].rule_id))
            .then_with(|| rules[a.rule_idx].revision.cmp(&rules[b.rule_idx].revision))
    });
    let mut selected: Vec<ExactCandidate> = Vec::new();
    let mut occupied_end = 0usize;
    let mut i = 0usize;
    while i < candidates.len() {
        let start = candidates[i].start;
        let end = candidates[i].end;
        if start < occupied_end {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < candidates.len() && candidates[j].start == start && candidates[j].end == end {
            j += 1;
        }
        let target = &rules[candidates[i].rule_idx].target;
        let ambiguous = candidates[i + 1..j]
            .iter()
            .any(|candidate| rules[candidate.rule_idx].target != *target);
        occupied_end = end;
        if !ambiguous && text.get(start..end) != Some(target.as_str()) {
            selected.push(candidates[i]);
        }
        i = j;
    }
    let mut out = String::with_capacity(text.len());
    let mut applied = Vec::with_capacity(selected.len());
    let mut cursor = 0usize;
    for candidate in selected {
        let rule = &rules[candidate.rule_idx];
        out.push_str(&text[cursor..candidate.start]);
        let display_start = out.len();
        out.push_str(&rule.target);
        let display_end = out.len();
        applied.push(AppliedRef {
            occurrence_id: format!("occ-{}-{}-{}", rule.rule_id, candidate.start, candidate.end),
            rule_id: rule.rule_id.clone(),
            revision: rule.revision,
            from: text[candidate.start..candidate.end].to_string(),
            to: rule.target.clone(),
            source_bytes: ByteRange::new(candidate.start, candidate.end),
            display_bytes: ByteRange::new(display_start, display_end),
        });
        cursor = candidate.end;
    }
    out.push_str(&text[cursor..]);
    Corrected { text: out, applied }
}

fn correct_impl(text: &str, rules: &[ActiveRule], detailed: bool) -> DetailedCorrected {
    let mut sink = collect_candidates(text, rules, detailed);
    let rules = sink.rules;

    let mut groups: BTreeMap<(usize, usize), Vec<RawCand>> = BTreeMap::new();
    for candidate in sink.candidates.drain(..) {
        groups
            .entry((candidate.start, candidate.end))
            .or_default()
            .push(candidate);
    }

    let mut occupants: Vec<Occupant> = Vec::new();
    for ((start, end), candidates) in groups {
        let best_layer = candidates
            .iter()
            .map(|c| rules[c.rule_idx].match_mode.layer())
            .min()
            .unwrap_or(0);
        let winners: Vec<&RawCand> = candidates
            .iter()
            .filter(|c| rules[c.rule_idx].match_mode.layer() == best_layer)
            .collect();
        let mut distinct_targets: Vec<&str> = winners
            .iter()
            .map(|c| rules[c.rule_idx].target.as_str())
            .collect();
        distinct_targets.sort();
        distinct_targets.dedup();

        let lower_diag_reason = if best_layer == 0 {
            "shadowed_by_exact"
        } else {
            "overlap"
        };
        for candidate in candidates
            .iter()
            .filter(|c| rules[c.rule_idx].match_mode.layer() != best_layer)
        {
            if detailed && candidate.diag_idx != usize::MAX {
                let diag = &mut sink.diagnostics[candidate.diag_idx];
                diag.reason = lower_diag_reason.to_string();
            }
        }

        let winner_diags: Vec<usize> = winners
            .iter()
            .filter(|c| c.diag_idx != usize::MAX)
            .map(|c| c.diag_idx)
            .collect();

        if distinct_targets.len() > 1 {
            if detailed {
                for diag_idx in &winner_diags {
                    sink.diagnostics[*diag_idx].reason = "ambiguous".to_string();
                }
            }
            occupants.push(Occupant {
                start,
                end,
                layer: best_layer,
                kind: OccKind::Ambiguous,
                owner_rule: usize::MAX,
                diag_indices: winner_diags,
            });
            continue;
        }

        let mut owner = winners[0];
        for candidate in &winners {
            let a = &rules[candidate.rule_idx];
            let b = &rules[owner.rule_idx];
            if (a.rule_id.as_str(), a.revision) < (b.rule_id.as_str(), b.revision) {
                owner = candidate;
            }
        }
        let target = &rules[owner.rule_idx].target;
        if text.get(start..end) == Some(target.as_str()) {
            if detailed {
                for diag_idx in &winner_diags {
                    let diag = &mut sink.diagnostics[*diag_idx];
                    diag.reason = "already_canonical".to_string();
                    diag.applied = false;
                }
            }
            occupants.push(Occupant {
                start,
                end,
                layer: best_layer,
                kind: OccKind::AlreadyCanonical,
                owner_rule: owner.rule_idx,
                diag_indices: winner_diags,
            });
            continue;
        }

        if detailed {
            for diag_idx in &winner_diags {
                let diag = &mut sink.diagnostics[*diag_idx];
                if *diag_idx == owner.diag_idx {
                    diag.reason = "matched".to_string();
                    diag.applied = true;
                } else {
                    diag.reason = "merged_same_target".to_string();
                    diag.applied = false;
                    diag.winner_rule_id = Some(rules[owner.rule_idx].rule_id.clone());
                }
            }
        }
        occupants.push(Occupant {
            start,
            end,
            layer: best_layer,
            kind: OccKind::Replace,
            owner_rule: owner.rule_idx,
            diag_indices: winner_diags,
        });
    }

    occupants.sort_by(|a, b| {
        (a.layer, a.start, Reverse(a.end))
            .cmp(&(b.layer, b.start, Reverse(b.end)))
            .then_with(|| a.owner_rule.cmp(&b.owner_rule))
    });

    let mut accepted_intervals: Vec<(usize, usize, u8, Option<usize>)> = Vec::new();
    let mut selected: Vec<&Occupant> = Vec::new();
    for occupant in &occupants {
        let overlapping: Vec<(usize, usize, u8, Option<usize>)> = accepted_intervals
            .iter()
            .copied()
            .filter(|(s, e, _, _)| !(occupant.end <= *s || *e <= occupant.start))
            .collect();
        if !overlapping.is_empty() {
            if detailed {
                let exact_overlap = overlapping.iter().find(|(_, _, l, _)| *l == 0);
                let winner_rule = exact_overlap
                    .and_then(|(_, _, _, owner)| *owner)
                    .or_else(|| overlapping.iter().find_map(|(_, _, _, owner)| *owner));
                let reason = if occupant.layer > 0 && exact_overlap.is_some() {
                    "shadowed_by_exact"
                } else {
                    "overlap"
                };
                for diag_idx in &occupant.diag_indices {
                    let diag = &mut sink.diagnostics[*diag_idx];
                    if diag.reason == "matched" || diag.reason == "already_canonical" {
                        diag.reason = reason.to_string();
                        diag.winner_rule_id = winner_rule.map(|idx| rules[idx].rule_id.clone());
                    }
                    diag.applied = false;
                }
            }
            continue;
        }
        accepted_intervals.push((
            occupant.start,
            occupant.end,
            occupant.layer,
            if occupant.owner_rule == usize::MAX {
                None
            } else {
                Some(occupant.owner_rule)
            },
        ));
        if occupant.kind == OccKind::Replace {
            selected.push(occupant);
        }
        if detailed {
            // Rejected overlaps are the only path that clears applied; accepted
            // occupants keep their diagnostic state.
        }
    }

    selected.sort_by_key(|occupant| occupant.start);

    let mut out = String::with_capacity(text.len());
    let mut applied = Vec::with_capacity(selected.len());
    let mut cursor = 0usize;
    for occupant in selected {
        let rule = &rules[occupant.owner_rule];
        out.push_str(&text[cursor..occupant.start]);
        let display_start = out.len();
        out.push_str(&rule.target);
        let display_end = out.len();
        applied.push(AppliedRef {
            occurrence_id: format!("occ-{}-{}-{}", rule.rule_id, occupant.start, occupant.end),
            rule_id: rule.rule_id.clone(),
            revision: rule.revision,
            from: text[occupant.start..occupant.end].to_string(),
            to: rule.target.clone(),
            source_bytes: ByteRange::new(occupant.start, occupant.end),
            display_bytes: ByteRange::new(display_start, display_end),
        });
        cursor = occupant.end;
    }
    out.push_str(&text[cursor..]);

    DetailedCorrected {
        text: out,
        applied,
        diagnostics: sink.diagnostics,
    }
}

/// True when a persisted rule source matches the complete supplied text under
/// the rule's mode. Used for revert and feedback validation.
pub fn rule_matches_complete(rule_source: &str, mode: MatchMode, text: &str) -> bool {
    rule_matches_completely(rule_source, mode, text)
}
