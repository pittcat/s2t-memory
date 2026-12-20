use std::path::PathBuf;

use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use memory_core::model::PROTOCOL_VERSION;
use memory_core::policy::CURRENT_POLICY_VERSION;
use memory_core::{analyze, correct};
use memory_storage::{
    env_clock, env_generation_override, init, open_readonly, open_store,
    open_store_without_cleanup, resolve_data_dir, write_private_file, ExportDocument, LearnRequest,
    ReadOnlyStore, RuleRecord, Store, SCOPE_PERSONAL, STATE_ACTIVE, STATE_PENDING,
};

use crate::protocol::{
    parse_protocol_stdin, AnalyzeRequest, ApproveBatchRequest, CliError, CorrectRequest,
    LearnRequestJson,
};

pub const BINARY_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const VERSION_STRING: &str = concat!(env!("CARGO_PKG_VERSION"), " (protocol 1, schema 3)");

#[derive(Debug, Parser)]
#[command(
    name = "s2t-memory",
    version = VERSION_STRING,
    about = "Local personal terminology memory for S2T",
    after_help = "Setup help for users and agents:\n  s2t-memory setup          Print machine-readable install/upgrade instructions\n  s2t-memory help setup     Show detailed setup command help\n\nAgent install quick start:\n  1. Build and install this binary:\n     cargo build --release --locked -p memory-cli --bin s2t-memory\n     install -m 0755 target/release/s2t-memory ~/.local/bin/s2t-memory\n  2. Install project skills to ~/.agents/skills/ and ~/.claude/skills/:\n     .agents/skills/s2t-memory-analyze and .agents/skills/s2t-memory-setup\n     (see `s2t-memory setup` for exact commands)\n  3. Verify `s2t-memory --version` reports protocol 1, schema 3.\n  4. Initialize only the chosen data dir: `s2t-memory --data-dir <DIR> memory init`.\n     Never initialize the default data dir during tests; default policy is legacy."
)]
pub struct Cli {
    /// Explicit data directory (default: platform data dir or S2T_MEMORY_DATA_DIR)
    #[arg(long, global = true, value_name = "PATH")]
    pub data_dir: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Analyze one before/after pair; never opens a database
    Analyze,
    /// Apply active personal rules once to stdin text (read-only)
    Correct,
    /// Commit one terminal utterance learning request (transactional)
    Learn,
    /// Show learning statistics (read-only)
    Stats,
    /// Compare fixed and dynamic learning strategies (read-only)
    Evaluate,
    /// Explain why one source word did or did not become a rule (read-only)
    Explain {
        #[arg(long)]
        source: String,
    },
    /// Inspect experimental observations (read-only)
    Observations {
        #[command(subcommand)]
        command: ObservationsCommand,
    },
    /// Print agent-friendly installation and setup instructions (read-only, no database)
    #[command(
        long_about = "Print agent-friendly installation and setup instructions without opening or creating a database.\n\nIncludes:\n- current binary version/executable and install/verify commands\n- skill names, source paths, global targets, and copy commands\n- explicit database initialization, policy rollout, and verification commands\n- safety notes for schema upgrades, auto policy, and isolated test data directories"
    )]
    Setup,
    /// Manage personal terminology memory
    Memory {
        #[command(subcommand)]
        command: MemoryCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum ObservationsCommand {
    /// List aggregated observations; word forms are hidden unless --show-words
    List {
        #[arg(long)]
        show_words: bool,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
}

#[derive(Debug, Subcommand)]
pub enum MemoryCommand {
    /// Create the private directory and database, keeping db_generation on repeat
    Init,
    /// List rules
    List {
        #[arg(long)]
        state: Option<String>,
    },
    /// List pending and paused rules for review (optionally grouped by target term)
    Review {
        #[arg(long, alias = "grouped", alias = "by-target")]
        group_by_term: bool,
    },
    /// Approve a rule (explicitly confirm active conflicts with --confirm-conflict)
    Approve {
        id: String,
        #[arg(long)]
        confirm_conflict: bool,
        #[arg(long)]
        expected_revision: Option<u64>,
    },
    /// Approve explicitly selected rules with expected revisions in one transaction
    ApproveBatch {
        #[arg(long)]
        confirm_conflict: bool,
    },
    /// Reject a rule and keep its suppression record
    Reject { id: String },
    /// Disable a rule
    Disable { id: String },
    /// Delete a rule and its evidence (requires --yes)
    Delete {
        id: String,
        #[arg(long)]
        yes: bool,
    },
    /// Delete all rules/evidence and rotate db_generation (requires --yes)
    Clear {
        #[arg(long)]
        yes: bool,
    },
    /// Add a manual rule
    Add {
        #[arg(long)]
        source: String,
        #[arg(long)]
        target: String,
        #[arg(long, default_value = "personal")]
        scope: String,
        #[arg(long, default_value = "active")]
        state: String,
        #[arg(long)]
        confirm_conflict: bool,
    },
    /// Edit a rule, incrementing its revision
    Edit {
        id: String,
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        confirm_conflict: bool,
    },
    /// Export only rules and revisions as versioned JSON
    Export {
        #[arg(long)]
        output: PathBuf,
    },
    /// Export deduplicated confirmed active target terms as a hotword text file
    #[command(alias = "hotwords")]
    ExportHotwords {
        #[arg(long)]
        output: PathBuf,
    },
    /// Validate an export and preview conflicts; --apply imports as pending
    Import {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        apply: bool,
    },
    /// Remove expired pending rules/evidence, observations, and old deduplication records
    Cleanup,
    /// Read or change the database learning policy (legacy, shadow, auto)
    Policy {
        #[arg(long)]
        mode: Option<String>,
        #[arg(long)]
        confirm_version: Option<String>,
    },
}

pub fn run(cli: &Cli) -> Result<Value, CliError> {
    match &cli.command {
        Command::Analyze => analyze_command(),
        Command::Correct => correct_command(cli),
        Command::Learn => learn_command(cli),
        Command::Stats => stats_command(cli),
        Command::Evaluate => evaluate_command(cli),
        Command::Explain { source } => explain_command(cli, source),
        Command::Observations { command } => observations_command(cli, command),
        Command::Setup => setup_command(),
        Command::Memory { command } => memory_command(cli, command),
    }
}

fn with_ok<T: serde::Serialize>(value: T) -> Result<Value, CliError> {
    let mut value =
        serde_json::to_value(value).map_err(|_| CliError::Protocol("internal_error"))?;
    if let Value::Object(map) = &mut value {
        map.insert("v".to_string(), json!(PROTOCOL_VERSION));
        map.insert("ok".to_string(), json!(true));
    }
    Ok(value)
}

fn open_readonly_command(cli: &Cli) -> Result<ReadOnlyStore, CliError> {
    let data_dir = resolve_data_dir(cli.data_dir.clone())?;
    match open_readonly(&data_dir)? {
        Some(store) => Ok(store),
        None => Err(CliError::Storage(
            memory_storage::StorageError::NotInitialized,
        )),
    }
}

fn stats_command(cli: &Cli) -> Result<Value, CliError> {
    let now = env_clock()?;
    let store = open_readonly_command(cli)?;
    with_ok(store.stats(now)?)
}

fn evaluate_command(cli: &Cli) -> Result<Value, CliError> {
    let now = env_clock()?;
    let store = open_readonly_command(cli)?;
    with_ok(store.evaluate(now)?)
}

fn explain_command(cli: &Cli, source: &str) -> Result<Value, CliError> {
    let now = env_clock()?;
    let store = open_readonly_command(cli)?;
    with_ok(store.explain(now, source)?)
}

fn observations_command(cli: &Cli, command: &ObservationsCommand) -> Result<Value, CliError> {
    match command {
        ObservationsCommand::List {
            show_words,
            category,
            limit,
        } => {
            let now = env_clock()?;
            let store = open_readonly_command(cli)?;
            with_ok(store.observations(now, *show_words, category.as_deref(), *limit)?)
        }
    }
}

fn analyze_command() -> Result<Value, CliError> {
    let request: AnalyzeRequest = parse_protocol_stdin()?;
    let analysis = analyze(&request.before, &request.after, &request.applied)?;
    Ok(json!({
        "v": PROTOCOL_VERSION,
        "raw_changes": analysis.raw_changes,
        "decisions": analysis.decisions,
    }))
}

fn correct_command(cli: &Cli) -> Result<Value, CliError> {
    let request: CorrectRequest = parse_protocol_stdin()?;
    let data_dir = resolve_data_dir(cli.data_dir.clone())?;
    match open_readonly(&data_dir) {
        Ok(Some(store)) => match store.active_snapshot() {
            Ok((generation, rules)) => {
                if request.observe {
                    return Ok(json!({
                        "v": PROTOCOL_VERSION,
                        "text": request.text,
                        "applied": [],
                        "db_generation": generation,
                        "not_ready": false,
                    }));
                }
                let corrected = correct(&request.text, &rules);
                Ok(json!({
                    "v": PROTOCOL_VERSION,
                    "text": corrected.text,
                    "applied": corrected.applied,
                    "db_generation": generation,
                    "not_ready": false,
                }))
            }
            Err(err) => Ok(degraded_correct(request.text, err.code())),
        },
        Ok(None) => Ok(degraded_correct(request.text, "not_ready")),
        Err(err) => Ok(degraded_correct(request.text, err.code())),
    }
}

fn degraded_correct(text: String, code: &str) -> Value {
    eprintln!("s2t-memory: {code}");
    json!({
        "v": PROTOCOL_VERSION,
        "text": text,
        "applied": [],
        "db_generation": Value::Null,
        "not_ready": true,
    })
}

fn setup_command() -> Result<Value, CliError> {
    let executable = std::env::current_exe()
        .ok()
        .and_then(|path| path.to_str().map(str::to_string));
    let skills = json!([
        {
            "name": "s2t-memory-analyze",
            "source": ".agents/skills/s2t-memory-analyze",
            "targets": [
                "~/.agents/skills/s2t-memory-analyze",
                "~/.claude/skills/s2t-memory-analyze"
            ],
            "purpose": "Read-only learning statistics, evaluation, targeted explain, and synthetic drafts"
        },
        {
            "name": "s2t-memory-setup",
            "source": ".agents/skills/s2t-memory-setup",
            "targets": [
                "~/.agents/skills/s2t-memory-setup",
                "~/.claude/skills/s2t-memory-setup"
            ],
            "purpose": "Agent installation, upgrade, skill copy, and safe database setup workflow"
        }
    ]);
    let skill_install_commands = json!([
        "install -d ~/.agents/skills ~/.claude/skills",
        "rm -rf ~/.agents/skills/s2t-memory-analyze && cp -R .agents/skills/s2t-memory-analyze ~/.agents/skills/",
        "rm -rf ~/.claude/skills/s2t-memory-analyze && cp -R .agents/skills/s2t-memory-analyze ~/.claude/skills/",
        "rm -rf ~/.agents/skills/s2t-memory-setup && cp -R .agents/skills/s2t-memory-setup ~/.agents/skills/",
        "rm -rf ~/.claude/skills/s2t-memory-setup && cp -R .agents/skills/s2t-memory-setup ~/.claude/skills/"
    ]);
    Ok(json!({
        "v": PROTOCOL_VERSION,
        "ok": true,
        "setup": {
            "binary": {
                "version": VERSION_STRING,
                "protocol_version": PROTOCOL_VERSION,
                "schema_version": 3,
                "policy_version": CURRENT_POLICY_VERSION,
                "current_executable": executable,
                "recommended_install_path": "~/.local/bin/s2t-memory",
                "build_command": "cargo build --release --locked -p memory-cli --bin s2t-memory",
                "install_command": "install -m 0755 target/release/s2t-memory ~/.local/bin/s2t-memory",
                "verify_command": "s2t-memory --version"
            },
            "skills": skills,
            "skill_install_commands": skill_install_commands,
            "skill_verify_command": "test -f ~/.agents/skills/s2t-memory-analyze/SKILL.md && test -f ~/.agents/skills/s2t-memory-setup/SKILL.md",
            "database": [
                {
                    "step": "initialize_explicit_data_dir",
                    "command": "s2t-memory --data-dir <DIR> memory init",
                    "notes": "Only initialize a data directory the user chose. Never touch the platform default during tests."
                },
                {
                    "step": "optional_shadow_experiment",
                    "command": "s2t-memory --data-dir <DIR> memory policy --mode shadow",
                    "notes": "Default after upgrade/new init is legacy. Shadow never changes displayed text."
                },
                {
                    "step": "read_only_verification",
                    "command": "s2t-memory --data-dir <DIR> stats",
                    "notes": "Read commands never create or migrate a database."
                },
                {
                    "step": "enable_auto_only_after_review",
                    "command": "s2t-memory --data-dir <DIR> memory policy --mode auto --confirm-version dynamic-v2",
                    "notes": "Requires decided shadow samples and explicit version confirmation; observe mode still does not change displayed text."
                }
            ],
            "safety": [
                "Existing schema 1 or 2 databases are not migrated by read-only correct; explicit memory init creates memory.sqlite3.bak.v<old> with mode 0600.",
                "Deploy a schema-3-compatible client before upgrading a real database; old clients must not write schema 3.",
                "Keep observe mode when unsure; auto still updates stored rules even when the plugin display mode is observe.",
                "Use isolated temporary --data-dir paths for tests and evaluation; do not copy real transcripts into fixtures."
            ],
            "agent_skill": {
                "name": "s2t-memory-setup",
                "trigger_examples": [
                    "install s2t-memory",
                    "安装 s2t-memory",
                    "setup s2t-memory skill",
                    "帮助 agent install s2t-memory"
                ]
            }
        }
    }))
}

fn learn_command(cli: &Cli) -> Result<Value, CliError> {
    let request: LearnRequestJson = parse_protocol_stdin()?;
    let now = env_clock()?;
    let data_dir = resolve_data_dir(cli.data_dir.clone())?;
    let store = open_store(&data_dir, now)?;
    let outcome = store.learn(&LearnRequest {
        event_id: request.event_id,
        created_at: request.created_at,
        utterance_id: request.utterance_id,
        db_generation: request.db_generation,
        segments: request.segments,
    })?;
    Ok(json!({
        "v": PROTOCOL_VERSION,
        "duplicate": outcome.duplicate,
        "stale_generation": outcome.stale_generation,
        "stale_event": outcome.stale_event,
        "candidates": outcome.candidates,
        "paused": outcome.paused,
        "conflicts": outcome.conflicts,
        "feedback": outcome.feedback,
        "skipped": outcome.skipped,
    }))
}

fn open_write_store(cli: &Cli) -> Result<Store, CliError> {
    let now = env_clock()?;
    let data_dir = resolve_data_dir(cli.data_dir.clone())?;
    Ok(open_store(&data_dir, now)?)
}

fn rule_response(rule: RuleRecord) -> Value {
    json!({
        "v": PROTOCOL_VERSION,
        "ok": true,
        "rule": rule,
    })
}

fn memory_command(cli: &Cli, command: &MemoryCommand) -> Result<Value, CliError> {
    match command {
        MemoryCommand::Init => {
            let data_dir = resolve_data_dir(cli.data_dir.clone())?;
            let generation_override = env_generation_override();
            let result = init(&data_dir, generation_override.as_deref())?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "binary_version": BINARY_VERSION,
                "protocol_version": PROTOCOL_VERSION,
                "schema_version": result.schema_version,
                "policy_version": CURRENT_POLICY_VERSION,
                "data_dir": result.data_dir.to_string_lossy(),
                "db_path": result.db_path.to_string_lossy(),
                "db_generation": result.db_generation,
                "created": result.created,
                "migrated_from": result.migrated_from,
            }))
        }
        MemoryCommand::List { state } => {
            let store = open_write_store(cli)?;
            let rules = store.list_rules(state.as_deref())?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "rules": rules,
            }))
        }
        MemoryCommand::Review { group_by_term } => {
            let store = open_write_store(cli)?;
            if *group_by_term {
                let now = env_clock()?;
                let groups = store.review_rules_grouped(now)?;
                Ok(json!({
                    "v": PROTOCOL_VERSION,
                    "ok": true,
                    "groups": groups,
                }))
            } else {
                let rules = store.review_rules()?;
                Ok(json!({
                    "v": PROTOCOL_VERSION,
                    "ok": true,
                    "rules": rules,
                }))
            }
        }
        MemoryCommand::Approve {
            id,
            confirm_conflict,
            expected_revision,
        } => {
            let store = open_write_store(cli)?;
            let rule = match expected_revision {
                Some(expected) => store
                    .approve_rules_batch(&[(id.clone(), *expected)], *confirm_conflict)?
                    .into_iter()
                    .next()
                    .ok_or_else(|| CliError::Storage(memory_storage::StorageError::NotFound))?,
                None => store.approve_rule(id, *confirm_conflict)?,
            };
            Ok(rule_response(rule))
        }
        MemoryCommand::ApproveBatch { confirm_conflict } => {
            let request: ApproveBatchRequest = parse_protocol_stdin()?;
            let store = open_write_store(cli)?;
            let items: Vec<(String, u64)> = request
                .items
                .into_iter()
                .map(|item| (item.id, item.expected_revision))
                .collect();
            let approved =
                store.approve_rules_batch(&items, *confirm_conflict || request.confirm_conflict)?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "approved": approved,
            }))
        }
        MemoryCommand::Reject { id } => {
            let store = open_write_store(cli)?;
            Ok(rule_response(store.reject_rule(id)?))
        }
        MemoryCommand::Disable { id } => {
            let store = open_write_store(cli)?;
            Ok(rule_response(store.disable_rule(id)?))
        }
        MemoryCommand::Delete { id, yes } => {
            if !*yes {
                return Err(CliError::Storage(
                    memory_storage::StorageError::ConfirmationRequired,
                ));
            }
            let store = open_write_store(cli)?;
            let rule = store.delete_rule(id, true)?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "deleted": rule,
            }))
        }
        MemoryCommand::Clear { yes } => {
            if !*yes {
                return Err(CliError::Storage(
                    memory_storage::StorageError::ConfirmationRequired,
                ));
            }
            let store = open_write_store(cli)?;
            let generation = store.clear(true)?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "db_generation": generation,
            }))
        }
        MemoryCommand::Add {
            source,
            target,
            scope,
            state,
            confirm_conflict,
        } => {
            if scope != SCOPE_PERSONAL {
                return Err(CliError::Storage(
                    memory_storage::StorageError::InvalidRule("invalid_scope"),
                ));
            }
            if state != STATE_ACTIVE && state != STATE_PENDING {
                return Err(CliError::Storage(
                    memory_storage::StorageError::InvalidRule("invalid_state"),
                ));
            }
            let store = open_write_store(cli)?;
            let rule = store.add_rule(source, target, state, *confirm_conflict)?;
            Ok(rule_response(rule))
        }
        MemoryCommand::Edit {
            id,
            source,
            target,
            confirm_conflict,
        } => {
            let store = open_write_store(cli)?;
            let rule =
                store.edit_rule(id, source.as_deref(), target.as_deref(), *confirm_conflict)?;
            Ok(rule_response(rule))
        }
        MemoryCommand::Export { output } => {
            let store = open_write_store(cli)?;
            let document = store.export_document()?;
            let mut bytes =
                serde_json::to_vec(&document).map_err(|_| CliError::Protocol("invalid_export"))?;
            bytes.push(b'\n');
            write_private_file(output, &bytes)?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "path": output.to_string_lossy(),
                "rules": document.rules.len(),
                "export_version": document.v,
            }))
        }
        MemoryCommand::ExportHotwords { output } => {
            let store = open_write_store(cli)?;
            let export = store.export_hotwords()?;
            let mut bytes = Vec::new();
            for target in &export.targets {
                bytes.extend_from_slice(target.as_bytes());
                bytes.push(b'\n');
            }
            write_private_file(output, &bytes)?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "path": output.to_string_lossy(),
                "terms": export.targets.len(),
            }))
        }
        MemoryCommand::Import { input, apply } => {
            let bytes = std::fs::read(input)?;
            let text =
                String::from_utf8(bytes).map_err(|_| CliError::Protocol("invalid_export"))?;
            let document: ExportDocument =
                serde_json::from_str(&text).map_err(|_| CliError::Protocol("invalid_export"))?;
            let store = open_write_store(cli)?;
            let report = store.import_document(&document, *apply)?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "applied": report.applied,
                "total": report.total,
                "valid": report.valid,
                "to_import": report.to_import,
                "imported": report.imported,
                "duplicates": report.duplicates,
                "conflicts": report.conflicts,
            }))
        }
        MemoryCommand::Cleanup => {
            let now = env_clock()?;
            let data_dir = resolve_data_dir(cli.data_dir.clone())?;
            let store = open_store_without_cleanup(&data_dir, now)?;
            let report = store.cleanup()?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "removed_pending": report.removed_pending,
                "removed_evidence": report.removed_evidence,
                "removed_observations": report.removed_observations,
                "removed_competitions": report.removed_competitions,
                "removed_feedback": report.removed_feedback,
                "removed_commits": report.removed_commits,
            }))
        }
        MemoryCommand::Policy {
            mode,
            confirm_version,
        } => match mode {
            None => {
                let store = open_readonly_command(cli)?;
                Ok(json!({
                    "v": PROTOCOL_VERSION,
                    "ok": true,
                    "policy": store.policy_state()?,
                }))
            }
            Some(mode) => {
                let store = open_write_store(cli)?;
                let change = store.set_policy_mode(mode, confirm_version.as_deref())?;
                let mut response = json!({
                    "v": PROTOCOL_VERSION,
                    "ok": true,
                    "policy": change.state,
                    "demoted": change.demoted,
                });
                if let Some(notice) = change.notice {
                    response["notice"] = json!(notice);
                }
                Ok(response)
            }
        },
    }
}
