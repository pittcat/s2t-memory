# s2t-memory analysis report format

Use this structure for detailed analyses. Include only sections supported by CLI output.
Analysis is read-only by default; include sections 5-6 only when the user explicitly
enters the two-phase rule-formation workflow and then selects candidates.

1. **Scope**
   - Data directory alias (never print secrets or full home paths unless the user asks).
   - CLI version/protocol/schema from `s2t-memory --version` (current `protocol 1, schema 6`).
   - Rolling window (`days`, `start_date`, `end_date`) from `stats`/`evaluate`.
   - Active policy mode and policy version (`dynamic-v2` for schema 6); auto confirmation
     version if present.
2. **Raw counts**
   - Effective recordings, observation votes, occurrences, distinct pairs, rule counts
     (`pending`, `active`, `paused`, `rejected`, `disabled`, `auto_active`,
     `confirmed_active`).
   - Feedback totals separately: `kept`, `reverted`, `competing`, `unknown`,
     `attributable`, `samples`, and `explicit_negative_rate` (show `null` when the
     attributable denominator is zero). Never add feedback counts to human vote counts.
   - Skip reasons as aggregate counts only.
3. **Strategy comparison and qualification**
   - Table columns: strategy, active, coverage, consistent, conflict, unknown,
     conflict/unknown/consistent ratios, consistent and unknown 95% Wilson intervals,
     excluded (applied/protected/overturned), `has_decided_samples`,
     `qualified_categories`, `has_qualified_category`.
   - Show `null`/empty when a denominator is zero. Do not fill with zero or invent a
     best strategy when `has_decided_samples` is false.
   - For each category, show decided, consistent, conflict, unknown, sample counts,
     observation votes, `qualified`, and qualification blockers
     (`insufficient_decided_samples`, `consistent_lower_bound_below_threshold`,
     `unknown_rate_above_threshold`). Qualification uses `decided >= 20`, consistent
     Wilson lower bound `>= 0.80`, unknown ratio `<= 0.50`.
   - Keep the active policy separate from historical strategy labels
     (`fixed-1..3`, `dynamic-v1`, `dynamic-v2`).
4. **Targeted explanation** (only for user-named words)
   - Source word, each observed target, category, feature details, votes/days/occurrences.
   - Per-pair feedback totals and explicit negative rate.
   - Rule state/origin/revision, auto/confirmed flags, review gap, auto vote/day gaps,
     category qualification fields and blockers.
   - Veto reasons (`auto_forbidden_category`, `target_not_technical`,
     `target_not_confirmed`, `competing_target`, `active_conflict`, `rule_rejected`,
     `rule_disabled`, `rule_paused`, `policy_not_auto`, etc.).
   - If `no_record`: state that no retained record exists for that word; do not use
     global skips to speculate.
5. **Grouped review boundary** (only when the user explicitly asks to inspect review)
   - Management `memory review --group-by-term` output shows target groups, aliases,
     state, independent votes, occurrences, days, risk flags/reasons, and feedback.
   - Grouping never changes rule IDs, revisions, or independence; it exposes stored
     word forms and may open the database write path (migration/automatic retention
     cleanup). Disclose this before running it.
   - Approving selected aliases is a separate mutation requiring the explicit
     two-phase rule-formation confirmation and expected revisions. The skill never
     approves or rejects merely from a review request.
6. **Rule-formation candidates and results** (only after explicit user request)
   - Phase 1 candidate table columns: session ID (C1, C2, ...), action (`approve` or
     `add active`), source→target, category, votes/occurrences/days, rule ID and
     revision (existing rules), evidence/feedback, risk reasons, and what a conflict
     confirmation would disable.
   - Eligible existing rules: `pending` (normal) and `paused` (high-risk, individual
     confirmation only). Never `rejected` or `disabled`.
   - Eligible new rules: `observations list --show-words` pairs with `state: "ready"`
     and no existing rule. Exclude `insufficient`, `conflict`, and existing rule states.
     Keep excluded observations as aggregate counts only.
   - High-risk flags (`paused`, `conflict`, `competing_target`) are never part of a
     normal batch. Mark them clearly and require the user to name them individually.
   - Confirmation request: ask the user to reply with the candidate numbers or rule IDs
     to apply; state that no write happens without that selection.
   - Phase 2 result table columns: candidate/rule ID, action, CLI result
     (`approved`/`rule`/error code), resulting state and revision, verification via
     read-only `explain --source`. Report rollback/error codes verbatim; never claim
     success without verification.
   - State that proposed candidates are not rules until the CLI confirms the write.
7. **Limitations**
   - Empty/unknown-only reports cannot establish accuracy; small samples may remain
     below qualification even with high consistency.
   - No full sentences or contexts are stored, so occurrence-level causes cannot be
     reconstructed beyond counts.
   - Synthetic sequences and mock evaluation measure mechanics, not real user recall.
   - Corrections use explicit rules; the independent `memory-suggest`/`memory-nlp`
     experiments are suggestions-only and never change displayed text. The CLI's
     `mode=suggest` suggestions are read-only and separated from `applied`;
     optional `correct --enhance` options only refine read-only suggestions and must be
     compiled into the binary (unknown/uncompiled -> `bad_arguments`); reasons use
     stable enums without pronunciation/context text and never modify stats, rules,
     evidence, commits or generation. `mode=protect` only filters current-revision auto
     rules; confirm through the user and `memory confirm`/`add`/`approve`, never
     automatically.
   - P0/P1 experience diagnostics (`guard_*` counts, `format_preferences`,
     `rule_suggestions`) are transient classification outputs, not persisted
     rules/evidence; project, document and session terms are read-only candidates and
     are absent from `stats`/`explain`/export unless an explicit personal global rule
     was approved.
   - Match-mode reports: show each rule's `match_mode` (`exact`,
     `case_insensitive`, `normalized`), recommendation and coverage examples from
     `memory review --group-by-term` or read-only `memory preview`, plus
     `shadowed_by_exact` winners/conflicts and any short-word `preview_token`
     requirement. Existing rules remain `exact` unless the user explicitly confirms a
     mode change; never describe match-mode suggestions or previews as active rules.
   - Split-term reports: `analyze`/`learn` `split_suggestions` are read-only hints
     (in `learn` they carry `rule_id`/`expected_revision` only when linked to a
     confirmed active non-auto rule, plus `applicable` and `reason`). When explaining
     a per-rule split expansion, quote `memory split-preview` fields: `baseline_rule`
     vs `proposed_rule` (`source`/`target`/`match_mode`), `coverage_examples` vs
     `not_covered_examples`, `old_form_preserved`, `conflicts` and `blockers`. State
     explicitly that `applicable:false` cannot be applied, that cancelling writes
     nothing, and that restoration uses `reverse` via `split-preview --restore` plus
     a separate confirmed `split-apply --restore` at a new higher revision.
   - Any missing runtime/binary/DB blocks analysis rather than being guessed.
8. **Next safe actions**
   - Read-only suggestions (inspect another named source, run `evaluate` again after
     more shadow recordings, generate fictional sample cases), or, for an explicit
     rule-formation request, present candidates and wait for the user's selection.
   - Never suggest automatic rule approval, direct SQLite edits, running the experiment
     pack installer, or enabling `auto` without human confirmation, qualified-category
     evidence, and the explicit `dynamic-v2` version.
