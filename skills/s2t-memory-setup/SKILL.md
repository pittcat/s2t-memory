---
name: s2t-memory-setup
description: Install, upgrade, and verify local s2t-memory and its companion skills for users and agents, including read-only suggestions, optional compiled term-suggestion enhancements (--enhance), experience switches, format preview, project packs/Markdown preview, versioned candidate dictionaries and incremental refresh, hotword export options, rule match modes (exact/case_insensitive/normalized) with read-only preview and reviewed batch mode manifests, and auto-rule protection modes. Use for requests such as "install s2t-memory", "安装 s2t-memory", "setup s2t-memory", "帮助 agent install", "安装 skill", "升级 schema 6", "配置 s2t-memory", "导出个人热词", "建议模式", "enhance 选项", "protect 模式", "format 排版", "项目词典", "生成词库", "更新词库", or when another skill reports that the s2t-memory binary/skills are missing or outdated.
---

# s2t-memory-setup

Install or upgrade the local `s2t-memory` binary, install the project skills into the
global agent skill directories, and prepare an explicit data directory safely.

## Hard rules

1. Run `s2t-memory setup` (or `s2t-memory help setup`) first when available. It prints
   machine-readable install/upgrade instructions for the current binary version.
2. Never initialize or write the platform default data directory during tests or
   exploratory work. Use an isolated temporary `--data-dir` unless the user explicitly
   names a data directory. Never copy real transcripts, audio, tokens, or session IDs
   into fixtures.
3. Never edit SQLite directly. Use CLI commands only. Never enable `auto` policy
   without an explicit user-confirmed policy version (`dynamic-v2`), a same-version
   report with at least one qualified category (`has_qualified_category: true`),
   and an explicit user decision. If the report has only empty/unknown/conflicting
   categories, keep `shadow`.
4. Do not use `sudo` or change system locations unless the user asks. Prefer
   `~/.local/bin` and `~/.agents/skills` / `~/.claude/skills`.
5. Do not download from the network. Build from the current repository workspace.
6. If the repository or required files are missing, report the exact missing path and
   stop; do not fabricate a binary or skill installation.
7. Preserve schema compatibility: deploy a schema-6-compatible client before migrating
   a real database. Old clients must not write schema 6. Read-only `correct` does not
   implicitly migrate older schemas; explicit `memory init` creates
   `memory.sqlite3.bak.v<old>` (`0600`; e.g. `.bak.v3`, `.bak.v4`, or `.bak.v5`).
   Schema 6 adds `rules.match_mode` with default `exact`; migration never upgrades
   existing rule modes or changes revisions/states/evidence, and the pre-migration
   backup (schema 5→6: `memory.sqlite3.bak.v5`) must never be deleted or overwritten.
8. `memory review --group-by-term` and `memory approve-batch` are management workflows,
   not installation verification. Do not approve rules on the user's behalf. Bulk
   approval requires the user to select explicit rule IDs and expected revisions;
   never invent or rewrite revisions.
9. The CLI does not install or invoke dictionary packs. Do not call or install
   `experiments/memory-suggest` or `experiments/memory-nlp` from this skill; they are
   separate experimental projects and are never required for installation or normal
   corrections.
10. Enhanced modes are built into the single `s2t-memory` binary (embedded self-authored
    lexicon; no separate resource install is required). Optional term-suggestion
    enhancements are Cargo features; the default build compiles the qualified set
    `unicode,pinyin,spelling` (equivalent to `--features unicode,pinyin,spelling`),
    while `index` is experimental and excluded; a `--no-default-features` build is the
    minimal baseline. `correct --enhance <LIST>` accepts only options compiled
    into the installed binary; unknown or uncompiled items return `bad_arguments`
    without creating a data directory. Omitted/empty lists are the baseline empty set;
    duplicates are deduplicated; `mode=off|protect` ignore valid enhancement lists.
    `setup.enhancement.enhance_options` must match `--help` and the actual build. Do not
    enable `protect`, confirm suggestions, or approve rules without explicit user
    instruction. `mode` defaults to `suggest`: suggestions are read-only and separate
    from `applied`; `off` disables lexicon loading; missing explicit `--resources-dir`
    override falls back to exact behavior with `enhancement:"unavailable"`. Keep schema
    4 and the same data directory; no migration is needed. Never copy real transcripts
    into tests/benchmarks.
11. Experience switches default on: `correct.experience.{context_v2,aliases_v2,technical,project_enabled,document_enabled,session_enabled}`, `learn.experience.{learning_guard,project_enabled}`, and `analyze.experience.learning_guard` are `true` when omitted, so requests without `experience` use the implemented P0/P1 behavior. To roll back or restore pre-P0 semantics, send explicit `false` for the individual switch (or all switches). Read `setup.experience_capabilities` (`default_enabled`, `requires_caller_context`, `experimental`, limits, commands) before using new commands/fields. Project/document/session suggestions need caller-supplied context: `project_id` of a stored pack, adapter-extracted `document_terms` (<=32), and adapter-managed `session_terms` (<=64, `age_seconds < 1800`); `correct` never scans project files. `format` and `memory project preview|refresh` are explicit read-only commands; cross-language transliteration remains an independent experiment in `scripts/translit_experiment.py` and is not wired into the production CLI; `--enhance index` is experimental. Unknown or wrongly typed options return `invalid_request` (exit 2) with no writes. `format` is a read-only preview without a database; cancel/close writes no learning evidence. `memory project preview` / `refresh` are read-only, respect the fixed path/budget/ignore/symlink rules, and must not log document bodies or absolute paths. Project/document/session/technical suggestions are read-only candidates and never become active rules; project terms require explicit `memory project save` (candidate only) and only an explicit user global confirmation may create a personal active rule. `memory reject-suggestion` and project `import/enable/disable/rollback/unreject/allow-export` require explicit user decisions, `db_generation`/project revision checks and confirmation window; never auto-confirm or auto-approve for the user. Hotword export with `--sort relevance`/`--limit`/`--project-id` includes project targets only with an explicit `memory project allow-export` grant whose source version is still current; default old export behavior remains unchanged. Verify new workflows with synthetic data only in an isolated temporary directory, keep default analysis read-only, and require the analyze skill's explicit two-phase user selection before any rule-formation write; record why no skill change is needed if a CLI change does not affect this skill.

## Install workflow

1. **Install/upgrade the binary from the repository**
   ```bash
   # Default/qualified term-suggestion enhancements (recommended release build)
   cargo build --release --locked -p memory-cli --bin s2t-memory
   # Equivalent explicit feature selection
   # cargo build --release --locked -p memory-cli --bin s2t-memory --features unicode,pinyin,spelling
   # Baseline build without enhancement features (use only when exact baseline is required)
   # cargo build --release --locked -p memory-cli --bin s2t-memory --no-default-features
   # Experimental build with index scan (not part of the qualified release)
   # cargo build --release --locked -p memory-cli --bin s2t-memory --features unicode,pinyin,spelling,index
   install -d ~/.local/bin
   install -m 0755 target/release/s2t-memory ~/.local/bin/s2t-memory
   s2t-memory --version
   s2t-memory setup   # verify enhancement.enhance_options matches the compiled build
   ```
   Expected version format: `0.1.0 (protocol 1, schema 6)` with current policy
   version `dynamic-v2`. Confirm `command -v s2t-memory` resolves to the intended
   installed binary and that help/setup accept only compiled `--enhance` options.
   The default build and a `--features unicode,pinyin,spelling` build report
   `enhance_options` `["unicode","pinyin","spelling"]`; only a
   `--no-default-features` baseline build reports `[]`.

2. **Install all three project skills globally or at project level**
   ```bash
   # Global: ~/.agents/skills and ~/.claude/skills
   s2t-memory install-skills --scope global
   # Project: <PROJECT>/.agents/skills and <PROJECT>/.claude/skills
   s2t-memory install-skills --scope project --project-dir <PROJECT>
   ```
   The command validates all three skills in the source directory before writing,
   replaces only `s2t-memory-*` directories, and never opens or creates a database.
   Source resolution is `--skills-dir` > `S2T_MEMORY_SKILLS_DIR` > `./skills` >
   `<binary dir>/skills`. Manual fallback (from the repository root):
   ```bash
   install -d ~/.agents/skills ~/.claude/skills
   for skill in s2t-memory-analyze s2t-memory-setup s2t-memory-dictionary; do
     rm -rf "$HOME/.agents/skills/$skill"
     cp -R "skills/$skill" "$HOME/.agents/skills/"
     rm -rf "$HOME/.claude/skills/$skill"
     cp -R "skills/$skill" "$HOME/.claude/skills/"
   done
   ```
   Verify required files exist:
   ```bash
   test -f ~/.agents/skills/s2t-memory-analyze/SKILL.md
   test -f ~/.agents/skills/s2t-memory-setup/SKILL.md
   test -f ~/.agents/skills/s2t-memory-dictionary/SKILL.md
   test -f ~/.claude/skills/s2t-memory-analyze/SKILL.md
   test -f ~/.claude/skills/s2t-memory-setup/SKILL.md
   test -f ~/.claude/skills/s2t-memory-dictionary/SKILL.md
   ```
   Project skill sources live under `skills/` in the repository; the CLI copies
   them to `~/.agents/skills/` and `~/.claude/skills/` for global scope, or to
   `<PROJECT>/.agents/skills/` and `<PROJECT>/.claude/skills/` for project scope.
   A new agent session may be needed before skills are auto-discovered.

3. **Choose and initialize a data directory explicitly**
   ```bash
   s2t-memory --data-dir <DIR> memory init
   ```
   - Use the user's real data directory only after they choose it; for verification use
     a temporary directory.
   - Existing older-schema databases are backed up as `memory.sqlite3.bak.v<old>`
     (`0600`) before migration to schema 6. Schema 3 adds feedback attribution tables
     (`feedback_occurrences`, `feedback_daily`); schema 5 adds project-scoped tables
     and dictionaries; schema 6 adds `rules.match_mode` (`exact`,
     `case_insensitive`, `normalized`, default `exact`). Per-rule ASR split
     expansion is an explicit user-confirmed workflow (`memory split-preview`
     read-only, then `memory split-apply` with `--expected-revision` and
     `--preview-token`); upgrades never widen any rule automatically.
   - Default learning policy after init/upgrade is `legacy`.

4. **Prepare the experimental policy (optional, read-only safe)**
   ```bash
   s2t-memory --data-dir <DIR> memory policy --mode shadow
   s2t-memory --data-dir <DIR> stats
   s2t-memory --data-dir <DIR> evaluate
   ```
   Keep `shadow` until at least one category is qualified in the same `dynamic-v2`
   report and the user explicitly confirms `auto`:
   ```bash
   s2t-memory --data-dir <DIR> memory policy --mode auto --confirm-version dynamic-v2
   ```
   Qualification needs decided samples `n >= 20`, a 95% Wilson lower bound for
   consistency `>= 0.80`, and unknown ratio `<= 0.50`; `stats`/`evaluate` expose the
   blockers and `has_qualified_category`. Observe plugin mode never changes displayed
   text, but `auto` can still update stored rules; call this out before enabling.

5. **Optional read-only outputs**
   - Export personal ASR hotwords from explicitly confirmed active rules:
     ```bash
     s2t-memory --data-dir <DIR> memory export-hotwords --output <FILE>
     ```
     The file is `0600`, contains one deduplicated target term per line, excludes
     wrong forms/counts/history, and is separate from `memory export` JSON.
   - Dictionary hotwords are separate and require an explicit selected dictionary,
     `--scope personal|project`, optional `--project-id`, current enabled version and
     per-target `memory dictionary allow-export` grants. Default personal export never
     includes project data. `memory dictionary import` preview is read-only; apply
     requires `--apply --preview-token`; delete requires `--yes`; never auto-apply or
     approve grants on the user's behalf. `memory import --format csv` also requires
     a preview token for `--apply`; legacy JSON import without `--format` is unchanged.
   - Inspect review groups only after an explicit user request:
     ```bash
     s2t-memory --data-dir <DIR> memory review --group-by-term
     ```
     This management view exposes stored word forms and risk reasons. Approval is a
     separate user action: `memory approve <id> --expected-revision N` or an explicit
     stdin request to `memory approve-batch` with selected IDs/revisions. Never run
     either mutation automatically.

6. **Configure S2T.nvim (optional)**
   Inspect `setup.config` from `s2t-memory setup` for data-directory precedence,
   environment variables, and the S2T.nvim `memory` config example. Point
   `memory.bin` to `~/.local/bin/s2t-memory` (or PATH) and set the same
   `memory.data_dir`. Start with `"mode": "off"`, then `observe`, then `active` only
   after the user approves changes. The plugin passes `cli_mode`
   (`off|suggest|protect`, default `suggest`) in requests, `enhance` (for example
   `unicode,pinyin,spelling` verified via `s2t-memory setup`) to `correct --enhance`,
   and optional `resources_dir` as `--resources-dir`; memory work stays background-only
   with no extra UI prompts, and `:S2TMemory confirm`/`memory confirm` still requires
   explicit user confirmation with `db_generation` and rule revisions.

7. **Verify**
   ```bash
   s2t-memory --version
   s2t-memory setup
   s2t-memory --data-dir <TEMP_DIR> memory init
   s2t-memory --data-dir <TEMP_DIR> stats
   s2t-memory --data-dir <TEMP_DIR> memory review
   printf '%s\n' '{"v":1,"mode":"off","text":"用牛维姆打开"}' | s2t-memory --data-dir <TEMP_DIR> correct
   printf '%s\n' '{"v":1,"mode":"suggest","text":"配置扭维姆时先检查插件列表"}' | s2t-memory --data-dir <TEMP_DIR> correct
   printf '%s\n' '{"v":1,"mode":"suggest","text":"使用示例ＣｏｄｅＸ"}' | s2t-memory --data-dir <TEMP_DIR> correct --enhance unicode,pinyin,spelling
   ```
   The enhancement verification uses synthetic text only and must keep the temporary
   data directory; read-only suggestions never write rules. Confirm `setup` reports
   `experience_capabilities.default_enabled` with all P0/P1 switches `true`,
   `dictionary_format` 1, `dictionary_index_version` 1, `dictionary_limits`,
   dictionary commands, `opt_out`/`rollback`, `requires_caller_context`, and
   `experimental` entries;
   verify an omitted `experience` object enables defaults and explicit `false`
   disables an individual switch. Remove temporary directories after verification.

## Upgrade and rollback notes

- Check `s2t-memory --help` includes the `setup` command and `s2t-memory setup` lists
  all three skill names, install commands, schema-6 safety notes, `match_modes`
  capabilities, and the `dynamic-v2` auto-confirmation example.
- After feature development and verification in the repository, update the local
  installation and safely migrate the local database: install the verified binary,
  sync both skills when changed, and run explicit `memory init` on the chosen data
  directory to migrate while preserving `memory.sqlite3.bak.v<old>` (`0600`). Verify
  `--version`, `setup`, and read-only `stats`; never delete or overwrite the backup.
  If no local database exists, report that instead of touching the default directory
  during tests.
- If a real database is upgraded from an older schema, keep the pre-upgrade backup
  (`memory.sqlite3.bak.v<old>`). To roll back to an old binary, stop writes,
  preserve a copy of the current database, restore the matching pre-upgrade backup as
  `memory.sqlite3` (`0600`), and use the matching old binary/client. New rules,
  observations, and feedback recorded after upgrade are not in that backup. For
  experience behavior, first send explicit `false` for the relevant `experience`
  switches (or all of them) to restore pre-P0 request behavior without touching the
  schema or backups.
- Enhancement rollback: omit or clear `correct --enhance` (baseline empty set), send
  `mode:"off"` per request (skips lexicon loading and uses exact/core behavior),
  install the baseline/old binary without enhancement features, or remove any
  `--resources-dir`/`S2T_MEMORY_RESOURCES_DIR` override. Schema 6, `match_mode` values,
  rules and generation stay unchanged; no backup restore or clear is needed.
  Per-rule split expansions (`source` like `C max` with `match_mode:"normalized"`)
  remain active on any schema-6 binary after a binary-only downgrade; to undo one,
  use its saved `reverse` descriptor (`memory split-preview --restore` then confirmed
  `memory split-apply --restore`) at a higher revision, or `memory edit` back to the
  original source/mode, while keeping schema 6 and the database backup intact. Experimental `index` is not
  compiled into the qualified build; `--enhance index` on that build returns
  `bad_arguments` without side effects. Confirmations via `memory confirm` require the
  user's explicit approval and carry `db_generation` plus related rule revisions;
  stale requests reject with zero writes. Never auto-confirm enhanced suggestions.
- If `s2t-memory-analyze` reports `not_ready`, `schema_too_new`, or a missing binary,
  check the installed version and data directory first; do not invent statistics.

Behavior cases: `evals/cases.json`.
