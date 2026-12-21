# Repository Guidelines

Follow the project rules in `AGENTS.md`.

- **Keep CLI and skills in sync.** Whenever CLI commands, flags, defaults, JSON fields, errors, exit codes, protocol/schema versions, or policy behavior change, check all three skills: `skills/s2t-memory-setup/`, `skills/s2t-memory-analyze/`, and `skills/s2t-memory-dictionary/`. Update affected `SKILL.md`, `references/`, `scripts/refresh.py`, and `evals/cases.json` in the same change, including examples in CLI help and `s2t-memory setup` where applicable. Verify affected skill workflows against the updated binary with synthetic data in isolated temporary directories. Preserve read-only analysis and existing confirmation requirements for sensitive actions. If no skill changes are needed, record why in the verification summary.
