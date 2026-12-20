use std::path::PathBuf;

use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use memory_core::model::PROTOCOL_VERSION;
use memory_core::policy::CURRENT_POLICY_VERSION;
use memory_core::{analyze, correct};
use memory_storage::{
    env_clock, env_generation_override, init, open_readonly, open_store, resolve_data_dir,
    write_private_file, ExportDocument, LearnRequest, ReadOnlyStore, RuleRecord, Store,
    SCOPE_PERSONAL, STATE_ACTIVE, STATE_PENDING,
};

use crate::protocol::{
    parse_protocol_stdin, AnalyzeRequest, CliError, CorrectRequest, LearnRequestJson,
};

pub const BINARY_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const VERSION_STRING: &str = concat!(env!("CARGO_PKG_VERSION"), " (protocol 1, schema 2)");

#[derive(Debug, Parser)]
#[command(
    name = "s2t-memory",
    version = VERSION_STRING,
    about = "Local personal terminology memory for S2T"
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
    /// List pending and paused rules for review
    Review,
    /// Approve a rule (explicitly confirm active conflicts with --confirm-conflict)
    Approve {
        id: String,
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
        MemoryCommand::Review => {
            let store = open_write_store(cli)?;
            let rules = store.review_rules()?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "rules": rules,
            }))
        }
        MemoryCommand::Approve {
            id,
            confirm_conflict,
        } => {
            let store = open_write_store(cli)?;
            let rule = store.approve_rule(id, *confirm_conflict)?;
            Ok(rule_response(rule))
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
            let store = open_write_store(cli)?;
            let report = store.cleanup()?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "removed_pending": report.removed_pending,
                "removed_evidence": report.removed_evidence,
                "removed_observations": report.removed_observations,
                "removed_competitions": report.removed_competitions,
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
