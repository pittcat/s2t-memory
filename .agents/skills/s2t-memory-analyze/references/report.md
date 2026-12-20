# s2t-memory analysis report format

Use this structure for detailed analyses. Include only sections supported by CLI output.

1. **Scope**
   - Data directory alias (never print secrets or full home paths unless the user asks).
   - CLI version/protocol/schema from `s2t-memory --version`.
   - Rolling window (`days`, `start_date`, `end_date`) from `stats`/`evaluate`.
   - Active policy mode and policy version; auto confirmation version if present.
2. **Raw counts**
   - Effective recordings, observation votes, occurrences, distinct pairs, rule counts
     (`pending`, `active`, `paused`, `rejected`, `disabled`, `auto_active`,
     `confirmed_active`).
   - Skip reasons as aggregate counts only.
3. **Strategy comparison**
   - Table columns: strategy, active, coverage, consistent, conflict, unknown,
     conflict ratio, unknown ratio, excluded (applied/protected/overturned).
   - Show `null`/empty when the denominator is zero. Do not fill with zero or invent a
     best strategy when `has_decided_samples` is false.
   - List per-category sample sizes and observation votes when comparing thresholds.
4. **Targeted explanation** (only for user-named words)
   - Source word, each observed target, category, feature details, votes/days/occurrences.
   - Rule state/origin/revision, auto/confirmed flags, review gap, auto vote/day gaps.
   - Veto reasons (`auto_forbidden_category`, `target_not_technical`,
     `target_not_confirmed`, `competing_target`, `active_conflict`, `rule_rejected`,
     `rule_disabled`, `rule_paused`, `policy_not_auto`, etc.).
   - If `no_record`: state that no retained record exists for that word; do not use
     global skips to speculate.
5. **Limitations**
   - Empty/unknown-only reports cannot establish accuracy.
   - No full sentences or contexts are stored, so occurrence-level causes cannot be
     reconstructed beyond counts.
   - Synthetic sequences measure mechanics, not real user recall.
   - Any missing runtime/binary/DB blocks analysis rather than being guessed.
6. **Next safe actions**
   - Read-only suggestions only (inspect another named source, run `evaluate` again
     after more shadow recordings, generate fictional sample cases).
   - Never suggest automatic rule approval, direct SQLite edits, or enabling `auto`
     without human confirmation and decided samples.
