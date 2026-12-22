# Repository Guidelines

`s2t-memory` is a local, offline Rust CLI that learns personal terminology mappings from manual edits to ASR text and applies approved rules to later confirmation-window text. The S2T.nvim adapter lives in a separate repository.

## Repository Rules

- **Deploy after verified development.** After feature development and its verification pass, update the local installation (`~/.local/bin/s2t-memory`, and sync global or project skill installs (`s2t-memory install-skills --scope global|project`) when skills changed) and safely migrate the local database with explicit `memory init`. Preserve the pre-migration backup (`memory.sqlite3.bak.v<old>`, mode `0600`); never delete or overwrite it. Verify the installed binary (`--version`, `setup`) and migrated database (`stats`), and report the backup and verification paths. If no local database exists, report that instead of silently creating or modifying the default directory during tests. Do not use real personal data in tests.
- **Keep CLI and skills in sync.** Whenever CLI commands, flags, defaults, JSON fields, errors, exit codes, protocol/schema versions, or policy behavior change, check all three skills: `skills/s2t-memory-setup/`, `skills/s2t-memory-analyze/` and `skills/s2t-memory-dictionary/`. Update affected `SKILL.md`, `references/`, `scripts/refresh.py` and `evals/cases.json` in the same change, including examples in CLI help and `s2t-memory setup` where applicable. Verify affected skill workflows against the updated binary with synthetic data in isolated temporary directories. Preserve read-only analysis and existing confirmation requirements for sensitive actions. If no skill changes are needed, record why in the verification summary.
- **Never create a new Git branch without explicit user permission.** Work on the current branch unless the user authorizes a branch creation.
- Never add real speech transcripts, audio, tokens, session IDs, or private text to fixtures. Use synthetic data only (`testdata/README.md`).
- Preserve protocol v1 compatibility, UTF-8 byte-range semantics, lossless diff reconstruction, storage transactionality, and privacy guarantees. See the sections below before changing behavior.
- Keep runtime local/offline: no AI classification, vector search, network calls, daemon, or background service. The built-in lightweight tokenizer uses the self-authored embedded lexicon in `crates/memory-cli/resources/lexicon.json` (no third-party segmentation library or Jieba in production). Optional term-suggestion enhancements (`unicode`, `pinyin`, `spelling`) are default Cargo features for the qualified release build but remain opt-in at runtime via `correct --enhance`; `index` is experimental only. Suggestions are read-only and separated from `applied`; user confirmation is always required before writing rules.

## Project Overview

- Runtime modes exposed through the S2T.nvim config are `off` (default, no process), `observe` (collect pending candidates without changing display text), and `active` (apply approved rules).
- Core corrections use exact, case-sensitive UTF-8 text rules in the `personal` scope. Users approve candidates manually; classification and suggestions only propose, never prove intent.
- `analyze`/`correct`/`learn` accept optional `mode`: `off` skips lexicon loading; `suggest` (default) returns read-only `suggestions`/`enhanced_candidates` separated from `applied`; `protect` filters risky current-revision auto-active rule hits and reports manual-rule warnings. `memory confirm` atomically validates generation, related revisions, suppression and conflicts in one immediate write transaction.
- P0/P1 experience switches (`context_v2`, `aliases_v2`, `technical`, `learning_guard`, `project_enabled`, `document_enabled`, `session_enabled`) default on; explicit `false` disables an individual switch and explicit `false` for all switches restores pre-P0 behavior. Project/document/session suggestions need caller-supplied `project_id` / `document_terms` / `session_terms`; `correct` never scans project files. `format` and `memory project preview` are explicit commands, and cross-language transliteration remains an independent experiment outside production CLI.
- Supported platforms are macOS and Linux. Windows is unsupported.
- CLI invocations are short-lived synchronous processes using a single-JSON stdin/stdout protocol. There is no async runtime, server, network access, or persistent background process.
- `correct` is fail-open: a missing, corrupt, or newer-schema database returns the original text with `not_ready: true` and exit code `0`.
- Data directory precedence: `--data-dir` > `S2T_MEMORY_DATA_DIR` > platform default (macOS `~/Library/Application Support/s2t-memory/`; Linux `${XDG_DATA_HOME:-~/.local/share}/s2t-memory/`).

## Architecture & Data Flow

### Workspace layers

Dependency direction is one-way: `memory-cli` -> `memory-storage` -> `memory-core`.

- **`crates/memory-core`** — pure library with no I/O, database, or network access. Owns UTF-8 grapheme/byte mapping, Myers diff (`similar`), lossless reconstruction, learning classification/protection/ambiguity, exact rule matching, boundary checks, and range tracking. `Algorithm::Patience` exists only for comparison in `examples/compare.rs`; production uses Myers.
- **`crates/memory-storage`** — owns all SQLite access, bundled via `rusqlite` (`bundled`). Handles schema/migrations, single-transaction `learn`, review state machine, dedupe, retention cleanup, conflict resolution, and export/import.
- **`crates/memory-cli`** — builds single binary `s2t-memory`. Handles clap arguments, stdin/stdout protocol parsing, JSON responses, lazy database opening, and built-in lightweight NLP enhancement (`src/nlp/`: grapheme alignment, lightweight longest-match segmentation, personal confusion/context suggestions, auto-rule risk interception; embedded lexicon resource).
- **S2T.nvim adapter** (external repo) calls the CLI with command arrays (`vim.system`), never shell strings, and validates protocol/version/ranges.

### Command flows

- **`analyze`** (`crates/memory-cli/src/commands.rs`): reads one request, validates `v == 1`, optionally uses enhanced lightweight boundary alignment (`mode=off` uses core only; applied reverts keep core revert-first semantics). Never resolves a data dir or opens/creates the database; must work in non-writable directories.
  - Core flow: validate input limits -> grapheme Myers diff -> verify two-way reconstruction -> apply `applied` feedback to detect exact reverts/stale references -> merge recognized Latin normalization changes -> expand boundaries/context -> classify and protect changes.
  - Each raw change is attributed by exactly one decision. Protection takes priority over learning.
- **`correct`**: opens the store read-only, reads `(db_generation, active_rules)` in one read transaction, and calls `memory_core::correct`.
  - Matches only `active` rules against the original text, with no recursive replacement. Requires complete identifier boundaries on ASCII edges; skips protected path/URL/command/parameter/secret contexts; deterministic ordering by start -> longest match -> rule ID -> revision; crossing conflicts are skipped.
  - `observe: true` reads state but applies nothing.
  - On missing/corrupt/newer-schema/read errors, falls back to original text, `applied: []`, `db_generation: null`, `not_ready: true`, exit `0`.
  - `mode=suggest` reads one `MemorySnapshot` and returns separate `suggestions`; `mode=protect` uses rule metadata to intercept risky current-revision auto-active hits and recomputes `display_bytes`; manual rules keep exact output with `warnings`; `observe=true` never changes text. Missing explicit resource override falls back to exact output with `enhancement:"unavailable"`.
- **`learn`**: opens an existing initialized store and performs one `BEGIN IMMEDIATE` transaction.
  - Validates IDs/stages/time, checks `db_generation` (`stale_generation`), enforces the event window (`stale_event`), and dedupes both `event_id` and `utterance_id` (`duplicate`); `mode != off` additionally returns read-only `enhanced_candidates` without writing or auto-promoting them.
  - Analyzes all segments, but only `stage == "asr"` human edits generate candidates or suppression. New mappings start as `pending`; rejected/disabled rules suppress re-learning; delete/clear permits learning again.
  - An exact revert of an `applied` reference matching the current active `rule.revision` pauses the rule, increments revision, and writes `reverted` evidence. It never creates a reverse rule.
  - Any failure before commit rolls back the entire transaction.
- **`memory` management commands**: `init`, `list`, `review [--group-by-term]`, `approve [--expected-revision N]`, `approve-batch`, `reject`, `disable`, `delete --yes`, `clear --yes`, `add`, `edit`, `export`, `export-hotwords`, `import`, `cleanup`, `confirm`, `policy`, `preview`, `mode-preview`, `mode-apply`, `split-preview`, `split-apply`. Per-rule ASR split expansion (`split-preview` read-only -> confirmed `split-apply` with `--preview-token` and expected revision; reverse descriptor restores at a higher revision) never auto-widens rules on upgrade or preview. `confirm` validates `db_generation`, related rule revisions, suppression and conflicts in one immediate write transaction (stale/failed requests reject with zero writes).
  - `init` creates the directory (`0700`) and database (`0600`), runs migrations with backup, and preserves existing `db_generation` on repeat calls.
  - `clear --yes` deletes rules/evidence/commits/observations/feedback/policy history and rotates `db_generation` in one transaction.
  - `delete`/`clear` require `--yes`, otherwise return `confirmation_required`.
  - `approve`/`edit`/`add` with a conflicting active rule require `--confirm-conflict`; confirmation disables the old active rule and increments its revision in the same transaction.
  - `export` writes rules/versions only (no IDs/evidence/history) to a `0600` file; `export-hotwords` writes deduplicated confirmed active target terms only to a `0600` text file; dictionary export requires explicit `--dictionary --scope [--project-id]`, current enabled version and per-target grants; default personal export never includes project data; `import` validates the whole payload before applying; legacy JSON default unchanged, CSV requires `--format csv` and preview token for `--apply`.
  - Candidate dictionaries (`memory dictionary`): explicit `--scope personal|project` (`--project-id` for project), names unique per scope/project, independent library IDs; immutable versions, current pointer separate from monotonic revision; max 10,000 terms+aliases combined; preview is read-only and apply requires `--apply --preview-token` in one immediate transaction; updates/rollbacks/delete clear old grants; delete requires `--yes`; `clear --yes` removes dictionary tables and rotates generation. `correct` retrieves only enabled current personal + selected project dictionaries via capability-versioned index rows; dictionary suggestions are read-only (`origin_kind:"dictionary"`) and never personal confirmation, confusion-learning or auto-promotion evidence.
  - `review --group-by-term` preserves default review output and rule IDs/independence; `approve-batch` validates explicit IDs and expected revisions transactionally (whole batch rolls back on stale revision/conflict).

### Protocol invariants

- One UTF-8 JSON request on stdin and one JSON response on stdout. Errors use `{"v":1,"error":{"code":"..."}}`, print stable error codes/diagnostics to stderr, and exit `2`; never echo input body text.
- Byte ranges are zero-based UTF-8 half-open `[start, end)` offsets, serialized as two-element arrays. Never treat grapheme indices as protocol offsets.
- Compatibility constants: `PROTOCOL_VERSION = 1` (`memory-core/src/model.rs`), `CURRENT_SCHEMA_VERSION = 5` (`memory-storage/src/migration.rs`), `CURRENT_POLICY_VERSION = "dynamic-v2"` (`memory-core/src/policy.rs`), `VERSION_STRING = "(protocol 1, schema 5)"` (`memory-cli/src/commands.rs`).
- Additive v1 changes are allowed; changing or removing field meaning requires a protocol version bump, docs updates, client validation updates, and version-string updates.
- Current schema/state invariants:
  - Rules: `state` in `pending|active|paused|rejected|disabled`, `origin` in `learned|manual|imported`, monotonic `revision` starting at 1, `scope` only `personal`.
  - Partial unique index enforces at most one `active` rule per `(scope, source)`. Repository logic and SQL constraints must stay aligned.
  - Every mutation bumps `revision` and `updated_at`.

## Key Directories

| Path | Purpose |
|---|---|
| `crates/memory-core/src/` | Pure analysis and matching modules: `model.rs`, `diff.rs`, `boundary.rs`, `protection.rs`, `learning.rs`, `matching.rs`, `features.rs`, `policy.rs`, `lib.rs`. |
| `crates/memory-cli/src/nlp/` | Built-in lightweight NLP enhancement: `alignment.rs`, `segment.rs`, `personal.rs`, `confusion.rs`, `context.rs`, `ranking.rs`, `interception.rs`, `config.rs`, `model.rs`. |
| `crates/memory-cli/resources/lexicon.json` | Self-authored embedded lightweight lexicon resource (`include_str!`), no third-party dictionary data. |
| `crates/memory-core/tests/` | Core integration tests: `golden.rs`, `learning.rs`, `matching.rs`, `roundtrip.rs`, `features.rs`, `policy.rs`, `sequences.rs`. |
| `crates/memory-core/benches/` | Criterion benchmark `engine.rs`. |
| `crates/memory-core/examples/` | `compare.rs` Myers vs Patience diagnostic comparison. |
| `crates/memory-storage/src/` | `db.rs` connection/permissions/lifecycle, `migration.rs`, `dictionary.rs` versioned dictionaries/index/grants, `project.rs`, `repository.rs` transactions/state, `experiment.rs` shadow/qualification/feedback reports, `error.rs`. |
| `crates/memory-storage/migrations/` | Embedded SQL migrations (`0001_init.sql`, `0002_learning.sql`, `0003_feedback.sql`, `0004_projects.sql`, `0005_dictionaries.sql`). |
| `crates/memory-storage/tests/` | Storage integration tests (`storage.rs`, `shadow.rs`, `dictionary.rs`). |
| `crates/memory-cli/src/` | Binary entry `main.rs`, command dispatch `commands.rs`, protocol DTO/parsing `protocol.rs`, dictionary format/index/retrieval `dictionary.rs`. |
| `crates/memory-cli/tests/` | Process-level CLI tests (`cli.rs`, `replay.rs`, `dictionary.rs`, `candidate_guards.rs`, `enhanced_cli.rs`). |
| `experiments/memory-suggest/` | Independent Cargo workspace for suggestions-only dictionary packs, read-only snapshot adapter, pipeline, and replay; no production dependency. |
| `experiments/memory-nlp/` | Independent Cargo workspace for the A–E alignment/segmentation experiment (lightweight + compact/full Jieba), synthetic evaluation and replay; no production dependency. |
| `testdata/nlp/` | Synthetic lightweight-NLP dataset/manifest (`scripts/generate_nlp.py`). |
| `testdata/golden/` | Synthetic golden cases (`cases.json`); fixture policy in `testdata/README.md`. |
| `docs/` | Protocol, operations, dependency, and baseline documentation. |
| `scripts/` | `package_release.sh`, `bench_cli.py`, `bench_nlp.py`, `generate_nlp.py`, `test_nlp_e2e.py`, `test_term_e2e.py`, `test_dictionary_e2e.py`, `test_dictionary_skill.py`, deterministic mock generator/replay (`generate_mock.py`, `replay_memory.py`, `test_replay_memory.py`). |
| `testdata/learning/` | Synthetic sequences/feedback fixtures and deterministic mock dataset (`mock/{terms,splits,manifest}.json`). |
| `docs/reports/` | Committed evaluation reports (`memory-mock-evaluation.md`, `lightweight-nlp.md`). |
| `dist/` | Generated release archives/checksums (build output). |
| `target/` | Cargo output (ignored). |

## Development Commands

Run from the workspace root. Always pass `--locked` for builds, tests, and benches unless intentionally updating the lockfile.

```bash
# Build and inspect
cargo build --locked -p memory-cli --bin s2t-memory
cargo build --release --locked -p memory-cli --bin s2t-memory
./target/release/s2t-memory --version
# Expected: 0.1.0 (protocol 1, schema 5)

# Stateless analyze; requires no database and works in non-writable directories
printf '%s\n' '{"v":1,"before":"用牛维姆。","after":"用Neovim。","applied":[]}' |
  ./target/debug/s2t-memory analyze

# Format and lint gates
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings

# Test gates
cargo test --workspace --locked
PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip

# Targeted integration tests
cargo test --locked -p memory-core --test golden
cargo test --locked -p memory-core --test learning
cargo test --locked -p memory-core --test matching
cargo test --locked -p memory-core --test roundtrip
cargo test --locked -p memory-storage --test storage
cargo test --locked -p memory-cli --test cli
cargo test --locked -p memory-cli --test replay
cargo test --locked --manifest-path experiments/memory-suggest/Cargo.toml
cargo test --locked --manifest-path experiments/memory-nlp/Cargo.toml
python3 scripts/test_replay_memory.py -v
python3 scripts/generate_mock.py --check --out testdata/learning/mock
python3 scripts/generate_nlp.py --check --out testdata/nlp
python3 scripts/test_nlp_e2e.py
python3 scripts/bench_nlp.py --out /tmp/nlp-bench.json

# Benchmarks and algorithm comparison
cargo bench --locked -p memory-core --bench engine
cargo run --release --locked -p memory-core --example compare
python3 scripts/bench_cli.py --bin target/release/s2t-memory --iterations 50 --timeout 0.5

# Package a host-native release
bash scripts/package_release.sh
# Creates dist/s2t-memory-<version>-<host-triple>.tar.gz and .tar.gz.sha256
```

External S2T.nvim regression (run in the plugin repository):

```bash
S2T_MEMORY_BIN=/path/to/s2t-memory nvim --headless -u tests/minimal_init.lua -l tests/run.lua
```

## Code Conventions & Common Patterns

- **Rust style**: edition 2021, default rustfmt, no custom `rustfmt.toml`/`clippy.toml`. `snake_case` functions/variables, `SCREAMING_SNAKE_CASE` constants, `PascalCase` types. Re-export public types through each crate's `lib.rs`.
- **Error handling**: no `anyhow`. Use typed `thiserror` enums (`CoreError`, `StorageError`), map them through `CliError`, and expose stable string codes via `.code()`. SQLite errors are classified for corruption/not-a-database before generic mapping. Never put request body text or full utterances into stderr, error messages, or logs.
- **Synchronous design**: no async/Tokio. SQLite opens with `SQLITE_OPEN_NO_MUTEX`, `busy_timeout = 2000ms`, and `PRAGMA foreign_keys = ON`. Writes use `TransactionBehavior::Immediate`; read-only opens set `query_only = ON` and take a single read transaction for a consistent snapshot.
- **Serialization**: use `serde` derives and snake_case enums. Optional absent fields use `skip_serializing_if`; `ByteRange` has custom two-element array serialization and rejects `start > end` on deserialize. All responses include `v`; management responses include `ok: true`. Keep outputs deterministic with explicit ordering (`ORDER BY`, sorted matching candidates, `BTreeMap`/`BTreeSet`) rather than hash iteration order.
- **Persistence and migrations**: append a new embedded migration and bump `CURRENT_SCHEMA_VERSION`; never edit an already-shipped migration. Preserve the pre-migration backup (`memory.sqlite3.bak.v<old>`, `0600`), per-migration transaction rollback, refusal of newer schemas, and never overwrite a corrupt database.
- **Privacy and permissions**: persist only rule data and minimal evidence/commit metadata (IDs, counts, stage, timestamps), plus versioned dictionary terms/aliases and versioned hotword grants. Do not store full sentences, surrounding context, audio, prompts, or target parameters. Data directories are `0700`; databases, backups, exports, hotword files, Skill baselines and preview/state metadata are `0600` (Skill baseline dirs `0700`). Exports omit IDs, evidence, and history. Clearing memory never touches S2T.nvim's `history.json`. Project material is untrusted data; dictionaries never scan files or execute embedded instructions.
- **Deterministic test hooks**: `S2T_MEMORY_NOW`, `S2T_MEMORY_GENERATION`, and `S2T_MEMORY_DATA_DIR` are production-compiled environment hooks used by tests and manual diagnostics. Preserve their behavior.
- **Dependency policy**: consult `docs/dependencies.md` before adding crates. Avoid unneeded/deferred dependencies such as async runtimes, tokenization libraries (Jieba remains experimental-only), alternative diff engines, vector search, or AI clients; the qualified default `pinyin`/`unicode-normalization`/`rapidfuzz` enhancements are documented in `docs/dependencies.md` and stay opt-in at runtime.

## Important Files

| Path | Why it matters |
|---|---|
| `README.md` | Project purpose, quickstart, verification commands, data locations, privacy/limitations. |
| `docs/protocol-v1.md` | Authoritative wire contract, request/response shapes, error codes, compatibility rules. |
| `docs/operations.md` | Installation, S2T.nvim config, permissions, backup/restore, migration, rollback, troubleshooting. |
| `docs/dependencies.md` | Resolved dependency rationale, bundled SQLite, intentionally excluded crates. |
| `docs/baseline.md` | Recorded toolchain, MSRV rationale, verification commands, platform notes. |
| `s2t-memory-rust-development-plan.md` | Durable design/acceptance intent and regression commands. |
| `REPORT.md` | Delivery verification and known unverified limitations; check before assuming platform coverage. |
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | Workspace layout, shared dependencies, lockfile, pinned toolchain/MSRV. |
| `crates/memory-core/src/lib.rs` | Public `analyze`/`correct` entry points and re-exports. |
| `crates/memory-core/src/diff.rs` | Grapheme table, Myers diff, lossless reconstruction checks, input limits. |
| `crates/memory-core/src/learning.rs` | Candidate/revert classification and protection logic. |
| `crates/memory-core/src/matching.rs` | Active-rule application, boundaries, protected contexts, occurrence ranges. |
| `crates/memory-storage/src/db.rs` | Data-dir resolution, permissions, connections, migrations, cleanup hooks. |
| `crates/memory-storage/src/repository.rs` | Transactional `learn`, review state machine, conflicts, export/import. |
| `crates/memory-storage/migrations/0001_init.sql` | Schema, constraints, and partial unique active-rule index. |
| `crates/memory-cli/src/commands.rs` | CLI subcommand dispatch and `analyze`/`correct`/`learn`/`memory` handlers. |
| `crates/memory-cli/src/protocol.rs` | Request parsing, version check, protocol error mapping. |
| `crates/memory-cli/src/main.rs` | Binary entry, JSON error/success output, exit codes. |
| `testdata/golden/cases.json` | Synthetic golden fixture consumed by tests and `compare` example. |
| `testdata/README.md` | Hard fixture privacy policy. |
| `scripts/package_release.sh`, `scripts/bench_cli.py` | Release packaging and CLI latency measurement. |

## Runtime/Tooling Preferences

- **Rust toolchain**: pinned `1.100.1` with minimal profile and `clippy` + `rustfmt` (`rust-toolchain.toml`). Declared MSRV is `1.89` (driven by locked `rusqlite 0.44`); local validation uses the pinned toolchain.
- **Cargo workspace**: resolver 2, three members, version `0.1.0`, MIT license, edition 2021, committed `Cargo.lock` (format v4). No custom crate features or custom build profiles beyond stripping release symbols.
- **Native requirement**: bundled SQLite compiles C sources, so a host C compiler is required; no system `libsqlite` dependency is expected. Unix permission APIs mean macOS/Linux only.
- **External tools**: Python 3 for `scripts/bench_cli.py`; Bash plus `tar` and `shasum`/`sha256sum` for release packaging. There is no Makefile, justfile, CI workflow file, coverage configuration, or in-repo S2T.nvim test suite.
- **Performance target**: the development plan targets end-to-end P95 <= 50 ms for `correct` with 1000 active rules. Use `scripts/bench_cli.py` for process-level latency and the Criterion `engine` bench for core microbenchmarks; record environment/toolchain details with results.
- **Declared but unused dev deps**: `insta` and `assert_cmd` are present in manifests, but current golden/CLI tests use hand-written assertions and `CARGO_BIN_EXE_s2t-memory` directly.

## Testing & QA

- **Test structure**: standard Cargo tests plus `proptest` and Criterion. Inline unit tests live in `crates/memory-core/src/diff.rs`; integration tests live under `crates/*/tests/` and are named by file (`golden`, `learning`, `matching`, `roundtrip`, `storage`, `cli`). CLI tests spawn the real binary via `env!("CARGO_BIN_EXE_s2t-memory")`.
- **Coverage**: no coverage tooling or CI workflow is configured. Treat the documented fmt/clippy/test/property/bench commands as the quality gates.
- **Required checks**: always run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and `cargo test --workspace --locked`; run the 4096-case property regression when touching core roundtrip/diff behavior. Run `cargo build --release --locked -p memory-cli --bin s2t-memory` when changing release/packaging behavior.
- **Golden fixtures**: `testdata/golden/cases.json` is a hand-maintained JSON fixture, not snapshot-blessed. It must remain `version: 1`, contain at least 20 cases, attribute every raw change by exactly one decision, and be reviewed manually when behavior changes. Update it deliberately with `cargo test --locked -p memory-core --test golden`.
- **Isolation and determinism**: storage/CLI tests create per-test `TempDir`s and never touch the default data directory. Use `S2T_MEMORY_NOW` and `S2T_MEMORY_GENERATION` for fixed clocks/generations and remove/avoid ambient `S2T_MEMORY_DATA_DIR` in process tests. Storage tests age rows explicitly for retention checks; CLI tests include replay and multi-process approval concurrency coverage. Permission tests require Unix.
- **Privacy QA**: tests assert error stderr does not contain body text, corrupt databases remain untouched, and exports omit IDs/evidence. Preserve these assertions when modifying protocol/storage behavior.
- **Behavior-change expectations**: changing classification or matching requires updating affected golden cases and core tests; changing storage/state machines requires transactional, migration, and permission tests; changing CLI output requires checking callers' exact JSON/exit-code expectations. Do not weaken diff reconstruction, revert-only-to-pause, active-source uniqueness, or fail-open `correct` invariants. Keep mode off/suggest/protect and `memory confirm` transactional zero-write guarantees covered by process tests plus `scripts/test_nlp_e2e.py`.
- **Manual debugging workflow**: use `--data-dir` consistently across manual CLI calls and S2T config; inspect data read-only with `sqlite3 -readonly` as shown in `README.md` and `docs/operations.md`. `analyze` needs no data directory, while `memory init` is the only command that creates one.
