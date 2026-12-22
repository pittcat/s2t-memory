use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use clap::{CommandFactory, Parser, Subcommand};
use serde_json::{json, Value};

use memory_core::model::PROTOCOL_VERSION;
use memory_core::policy::CURRENT_POLICY_VERSION;
use memory_core::{
    analyze, analyze_detailed, classify_decision, correct, correct_detailed,
    detect_split_term_edits, recommend_match_mode, suggest_rules_from_analysis, DecisionKind,
    MatchMode,
};
use memory_storage::{
    env_clock, env_generation_override, format_time, init, open_readonly, open_store,
    open_store_without_cleanup, resolve_data_dir, write_private_file, ApproveBatchItem,
    ConfirmAction, ConfirmRequest, ExportDocument, LearnOptions, LearnRequest, ModeManifest,
    ReadOnlyStore, RuleRecord, RuleRevisionRef, SampleInput, Store, SCOPE_PERSONAL, STATE_ACTIVE,
    STATE_PENDING,
};

use crate::nlp::alignment::{analyze_variant, Variant};
use crate::nlp::config::{Enhancements, SuggestionConfig};
use crate::nlp::confusion::ConfusionModel;
use crate::nlp::interception::apply_with_interception;
use crate::nlp::model::LexiconDoc;
use crate::nlp::personal::{FormKind, KnownForm, OriginKind, PersonalLexicon};
use crate::nlp::ranking::suggest_with_technical;
use crate::nlp::segment::{Lexicon, LightweightSegmenter};
use crate::nlp::technical::TechnicalDictionary;
use crate::protocol::{
    parse_protocol_stdin, parse_split_descriptor, validate_correct_experience,
    validate_learn_experience, AnalyzeRequest, ApproveBatchRequest, CliError, ConfirmRequestJson,
    CorrectExperience, CorrectRequest, FormatRequest, LearnRequestJson, Mode,
    ProjectAllowExportRequestJson, ProjectImportRequestJson, ProjectPairRequestJson,
    ProjectRollbackRequestJson, ProjectSaveRequestJson, ProjectToggleRequestJson,
    RejectSuggestionRequest,
};

pub const BINARY_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const VERSION_STRING: &str = concat!(env!("CARGO_PKG_VERSION"), " (protocol 1, schema 6)");

pub const BASE_AFTER_HELP: &str = "Setup help for users and agents:\n  s2t-memory setup          Print machine-readable install/upgrade instructions\n  s2t-memory help setup     Show detailed setup command help\n\nAgent install quick start:\n  1. Build and install this binary:\n     cargo build --release --locked -p memory-cli --bin s2t-memory\n     install -m 0755 target/release/s2t-memory ~/.local/bin/s2t-memory\n  2. Install all three project skills (s2t-memory-analyze, s2t-memory-setup,\n     s2t-memory-dictionary) at global or project level:\n     s2t-memory install-skills --scope global\n     s2t-memory install-skills --scope project --project-dir <PROJECT>\n     Global targets: ~/.agents/skills/ and ~/.claude/skills/; project targets:\n     <PROJECT>/.agents/skills/ and <PROJECT>/.claude/skills/.\n     Source resolution: --skills-dir > S2T_MEMORY_SKILLS_DIR > ./skills >\n     <binary dir>/skills (see `s2t-memory setup` for manual commands and verify).\n  3. Verify `s2t-memory --version` reports protocol 1, schema 6.\n  4. Configure the data directory (precedence: --data-dir <PATH> >\n     S2T_MEMORY_DATA_DIR > platform default; optional --resources-dir or\n     S2T_MEMORY_RESOURCES_DIR overrides the embedded lexicon).\n     Initialize only the chosen data dir: `s2t-memory --data-dir <DIR> memory init`.\n     Never initialize the default data dir during tests; default policy is legacy.\n  5. Configure S2T.nvim in <stdpath(data)>/s2t/config.json under \"memory\" (see\n     `s2t-memory setup` for setup.config with an example): bin is the installed\n     binary, data_dir matches --data-dir, mode starts \"off\" then \"observe\" then\n     \"active\" only after review, cli_mode is off|suggest|protect (default suggest),\n     enhance passes compiled options to correct --enhance, plus resources_dir,\n     timeout_ms/learn_timeout_ms/manage_timeout_ms and highlight.\n  6. analyze/correct/learn requests accept optional mode off|suggest|protect\n     (default suggest; suggestions are read-only and separate from applied;\n     protect filters risky current-revision auto rule hits).\n  7. Experience switches default on. Set individual `experience` switches\n     (context_v2, aliases_v2, technical, learning_guard, project_enabled,\n     document_enabled, session_enabled) to false to disable them. Project, document\n     and session suggestions require caller-supplied context (project_id,\n     document_terms, session_terms). `format` previews spacing edits, `memory\n     reject-suggestion` transactionally rejects unsaved personal/project pairs,\n     and `memory project` manages project-scoped candidate packs and Markdown\n     previews; per-rule split scope requires `memory split-preview` and confirmed\n     `memory split-apply` (reverse descriptor restores at a new revision); cross-language transliteration remains an independent experiment.";

fn parse_match_mode_arg(value: &str) -> Result<String, String> {
    match MatchMode::parse(value) {
        Some(mode) => Ok(mode.as_str().to_string()),
        None => Err("expected exact, case_insensitive, or normalized".to_string()),
    }
}

fn mode_from_arg(value: &str) -> Result<MatchMode, CliError> {
    MatchMode::parse(value).ok_or(CliError::Protocol("bad_arguments"))
}

pub fn command() -> clap::Command {
    let compiled = Enhancements::compiled_names();
    let options = if compiled.is_empty() {
        "none (rebuild with --features unicode,pinyin,spelling,index as needed)".to_string()
    } else {
        compiled.join(",")
    };
    let extra = format!(
        "  8. `correct --enhance <LIST>` enables compiled suggestion enhancements only\n     (compiled: {options}); omitted/empty means baseline suggestions; mode=off|protect\n     ignores valid enhancement lists; unknown/uncompiled items return bad_arguments."
    );
    Cli::command().after_help(format!("{BASE_AFTER_HELP}\n{extra}"))
}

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
    /// Optional external lexicon resource directory overriding the embedded lexicon
    #[arg(long, global = true, value_name = "PATH")]
    pub resources_dir: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Analyze one before/after pair; never opens a database
    Analyze,
    /// Apply active personal rules once to stdin text (read-only)
    Correct {
        /// Optional comma list of compiled suggestion enhancements
        #[arg(long, value_name = "LIST")]
        enhance: Option<String>,
    },
    /// Commit one terminal utterance learning request (transactional)
    Learn,
    /// Preview reversible CJK/Latin spacing (read-only, no database)
    Format,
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
        long_about = "Print agent-friendly installation and setup instructions without opening or creating a database.\n\nIncludes:\n- current binary version/executable and install/verify commands\n- skill names, source paths under skills/, global targets, and copy commands\n- configuration: data directory precedence, environment variables, and S2T.nvim memory config example\n- explicit database initialization, policy rollout, and verification commands\n- safety notes for schema upgrades, auto policy, and isolated test data directories"
    )]
    Setup,
    /// Install agent skills globally or into a project (writes skill directories only)
    #[command(
        long_about = "Copy the three s2t-memory agent skills into agent skill directories without opening or creating a database.\n\nScopes:\n- global: $HOME/.agents/skills and $HOME/.claude/skills\n- project: <PROJECT>/.agents/skills and <PROJECT>/.claude/skills (project root must already exist)\n\nSource resolution: --skills-dir > S2T_MEMORY_SKILLS_DIR > ./skills > <binary dir>/skills.\nAll three skills are validated before any target is written; unrelated skills are left untouched."
    )]
    InstallSkills {
        /// Installation scope: global or project
        #[arg(long, value_name = "SCOPE", value_parser = ["global", "project"])]
        scope: String,
        /// Existing project root for --scope project
        #[arg(long, value_name = "PATH")]
        project_dir: Option<PathBuf>,
        /// Source skills directory containing s2t-memory-analyze/setup/dictionary
        #[arg(long, value_name = "PATH")]
        skills_dir: Option<PathBuf>,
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
        #[arg(long, value_parser = parse_match_mode_arg)]
        match_mode: Option<String>,
        #[arg(long)]
        preview_token: Option<String>,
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
        #[arg(long, default_value = "exact", value_parser = parse_match_mode_arg)]
        match_mode: String,
        #[arg(long)]
        preview_token: Option<String>,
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
        #[arg(long, value_parser = parse_match_mode_arg)]
        match_mode: Option<String>,
        #[arg(long)]
        expected_revision: Option<u64>,
        #[arg(long)]
        preview_token: Option<String>,
        #[arg(long)]
        confirm_conflict: bool,
    },
    /// Preview real or simulated rule matches against current and proposed rule sets (read-only)
    Preview {
        #[arg(long)]
        source: String,
        #[arg(long)]
        target: String,
        #[arg(long, default_value = "exact", value_parser = parse_match_mode_arg)]
        match_mode: String,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        rule_id: Option<String>,
    },
    /// Preview per-rule ASR split expansion or restore for one rule (read-only)
    SplitPreview {
        /// Target personal rule ID (forward split expansion)
        #[arg(long, conflicts_with = "restore", required_unless_present = "restore")]
        id: Option<String>,
        /// Reverse/restore SplitDescriptor JSON from an earlier split-apply
        #[arg(long)]
        restore: Option<String>,
        /// Optional sample text to simulate before/after correction
        #[arg(long)]
        text: Option<String>,
    },
    /// Apply one confirmed per-rule split expansion or restore in one transaction
    SplitApply {
        /// Target personal rule ID (default: restore descriptor rule_id)
        #[arg(long, conflicts_with = "restore")]
        id: Option<String>,
        /// Expected current rule revision (default: restore descriptor expected_revision)
        #[arg(long, conflicts_with = "restore")]
        expected_revision: Option<u64>,
        /// Bound preview token from `memory split-preview` (always required)
        #[arg(long)]
        preview_token: Option<String>,
        /// Reverse/restore SplitDescriptor JSON from an earlier split-apply
        #[arg(long)]
        restore: Option<String>,
        /// Optional expected db_generation guard
        #[arg(long)]
        db_generation: Option<String>,
    },
    /// Build a reviewable batch match-mode change manifest (read-only)
    ModePreview {
        /// Explicit comma-separated rule IDs
        #[arg(long)]
        ids: String,
        /// Explicit target mode for selected rules (default: recommendation)
        #[arg(long, value_parser = parse_match_mode_arg)]
        to_mode: Option<String>,
        /// Optional local JSONL samples ({text, expected?}) for replay summary
        #[arg(long)]
        samples: Option<PathBuf>,
        /// Include per-line detail diffs in the sample replay summary
        #[arg(long)]
        details: bool,
        /// Optional 0600 file path to write the manifest JSON
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Apply selected entries of a mode manifest transactionally
    ModeApply {
        #[arg(long)]
        manifest: PathBuf,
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
        /// Explicit ordering: legacy (default) or relevance
        #[arg(long, default_value = "legacy")]
        sort: String,
        /// Maximum exported target terms
        #[arg(long)]
        limit: Option<usize>,
        /// Include explicitly export-approved terms for this project
        #[arg(long)]
        project_id: Option<String>,
        /// Export only authorized current-version targets from a named dictionary
        #[arg(long)]
        dictionary: Option<String>,
        /// Explicit dictionary scope for --dictionary: personal or project
        #[arg(long)]
        scope: Option<String>,
    },
    /// Validate an export and preview conflicts; --apply imports as pending
    Import {
        #[arg(long)]
        input: PathBuf,
        /// Import format: json (legacy export default) or csv
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long)]
        apply: bool,
        /// Preview token required together with --apply for CSV imports
        #[arg(long)]
        preview_token: Option<String>,
    },
    /// Remove expired pending rules/evidence, observations, and old deduplication records
    Cleanup,
    /// Atomically confirm a suggestion with db_generation and related rule revisions (stdin)
    Confirm,
    /// Transactionally reject an unsaved suggestion pair in personal or project scope (stdin)
    RejectSuggestion,
    /// Manage project-scoped candidate packs and on-demand Markdown previews (stdin)
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Manage versioned personal/project candidate dictionaries
    Dictionary {
        #[command(subcommand)]
        command: DictionaryCommand,
    },
    /// Read or change the database learning policy (legacy, shadow, auto)
    Policy {
        #[arg(long)]
        mode: Option<String>,
        #[arg(long)]
        confirm_version: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// Read-only on-demand Markdown preview and term extraction (stdin)
    Preview,
    /// Validate pinned document configuration (stdin; adapter-managed)
    Pin,
    /// Force re-read selected Markdown documents and update preview state (stdin)
    Refresh,
    /// Forget transient document cache state (stdin; no database)
    Forget,
    /// Validate and atomically import a project dictionary pack version (stdin)
    Import,
    /// Enable a project pack (stdin)
    Enable,
    /// Disable a project pack without deleting data (stdin)
    Disable,
    /// Roll a project pack back to an earlier version (stdin)
    Rollback,
    /// Save a manual project candidate term (candidate only, never active) (stdin)
    Save,
    /// Remove an explicit project rejection (stdin)
    Unreject,
    /// Explicitly approve a project term target for hotword export (stdin)
    AllowExport,
}

#[derive(Debug, Subcommand)]
pub enum DictionaryCommand {
    /// Validate/txt/json preview or apply a versioned candidate dictionary
    Import {
        #[arg(long)]
        input: PathBuf,
        /// Required input format: txt or json
        #[arg(long)]
        format: String,
        #[arg(long)]
        name: String,
        /// Explicit scope: personal or project
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
        /// Required source metadata for TXT input
        #[arg(long)]
        source: Option<String>,
        /// Required license metadata for TXT input
        #[arg(long)]
        license: Option<String>,
        /// Term source type for TXT input (default user)
        #[arg(long)]
        source_type: Option<String>,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        preview_token: Option<String>,
    },
    /// List dictionaries in an explicit scope (read-only)
    List {
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
    },
    /// Show one dictionary version and its editable terms (read-only)
    Show {
        #[arg(long)]
        name: String,
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
        #[arg(long)]
        version: Option<u64>,
    },
    /// Enable a dictionary at its expected revision
    Enable {
        #[arg(long)]
        name: String,
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
        #[arg(long)]
        expected_revision: u64,
    },
    /// Disable a dictionary without deleting versions
    Disable {
        #[arg(long)]
        name: String,
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
        #[arg(long)]
        expected_revision: u64,
    },
    /// Roll a dictionary back to an earlier version (clears export grants)
    Rollback {
        #[arg(long)]
        name: String,
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        to_version: Option<u64>,
    },
    /// Delete a dictionary and all versions/index (requires --yes)
    Delete {
        #[arg(long)]
        name: String,
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        yes: bool,
    },
    /// Explicitly authorize one standard term for current-version hotword export
    AllowExport {
        #[arg(long)]
        name: String,
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        target: String,
        #[arg(long)]
        version: Option<u64>,
    },
    /// Revoke a standard-term export authorization
    RevokeExport {
        #[arg(long)]
        name: String,
        #[arg(long)]
        scope: String,
        #[arg(long)]
        project_id: Option<String>,
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        target: String,
        #[arg(long)]
        version: Option<u64>,
    },
}

pub fn run(cli: &Cli) -> Result<Value, CliError> {
    match &cli.command {
        Command::Analyze => analyze_command(cli),
        Command::Format => format_command(),
        Command::Correct { enhance } => correct_command(cli, enhance.as_deref()),
        Command::Learn => learn_command(cli),
        Command::Stats => stats_command(cli),
        Command::Evaluate => evaluate_command(cli),
        Command::Explain { source } => explain_command(cli, source),
        Command::Observations { command } => observations_command(cli, command),
        Command::Setup => setup_command(),
        Command::InstallSkills {
            scope,
            project_dir,
            skills_dir,
        } => install_skills_command(scope, project_dir.as_deref(), skills_dir.as_deref()),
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

fn load_capability_lexicon(cli: &Cli) -> Option<Lexicon> {
    let explicit = cli.resources_dir.clone().or_else(|| {
        std::env::var("S2T_MEMORY_RESOURCES_DIR")
            .ok()
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    });
    let text = if let Some(dir) = explicit {
        std::fs::read_to_string(dir.join("lexicon.json")).ok()?
    } else {
        include_str!("../resources/lexicon.json").to_string()
    };
    let doc: LexiconDoc = serde_json::from_str(&text).ok()?;
    Some(Lexicon::from_doc(&doc))
}

fn merged_lexicon(base: &Lexicon, personal: &PersonalLexicon) -> Lexicon {
    let mut entries = base.entries.clone();
    let mut seen: BTreeSet<String> = entries.iter().map(|(word, _)| word.clone()).collect();
    for form in personal.all_known_forms() {
        if form.form.is_empty() || !seen.insert(form.form.clone()) {
            continue;
        }
        let freq = match form.kind {
            crate::nlp::personal::FormKind::Alias => 800,
            crate::nlp::personal::FormKind::Target => 1000,
        };
        entries.push((form.form.clone(), freq));
    }
    Lexicon::from_entries(entries)
}

fn guard_counts_core(decisions: &[memory_core::Decision]) -> Value {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for decision in decisions {
        let range = memory_core::DecisionRange {
            before: Default::default(),
            after: Default::default(),
            protected: false,
        };
        let classified = classify_decision(decision, &range);
        *counts
            .entry(memory_core::guard_reason(classified.class).to_string())
            .or_insert(0) += 1;
    }
    json!(counts)
}

fn core_analyze_response(
    before: &str,
    after: &str,
    applied: &[memory_core::AppliedRef],
    enhancement: &str,
    mode: Mode,
    guard: bool,
) -> Result<Value, CliError> {
    let analysis = analyze(before, after, applied)?;
    let mut response = json!({
        "v": PROTOCOL_VERSION,
        "mode": mode.label(),
        "enhancement": enhancement,
        "raw_changes": analysis.raw_changes,
        "decisions": analysis.decisions,
    });
    if guard {
        response["guard"] = guard_counts_core(&analysis.decisions);
        if enhancement == "available" && mode != Mode::Off {
            let detailed = analyze_detailed(before, after, applied)?;
            let suggestions = suggest_rules_from_analysis(before, after, &detailed);
            response["rule_suggestions"] = json!(suggestions);
            let splits = detect_split_term_edits(before, after, &detailed);
            response["split_suggestions"] = json!(splits);
        }
    }
    Ok(response)
}

fn analyze_command(cli: &Cli) -> Result<Value, CliError> {
    let request: AnalyzeRequest = parse_protocol_stdin()?;
    let guard = request.experience.learning_guard;
    if request.mode == Mode::Off {
        return core_analyze_response(
            &request.before,
            &request.after,
            &request.applied,
            "off",
            Mode::Off,
            guard,
        );
    }
    let Some(lexicon) = load_capability_lexicon(cli) else {
        return core_analyze_response(
            &request.before,
            &request.after,
            &request.applied,
            "unavailable",
            request.mode,
            guard,
        );
    };
    if !request.applied.is_empty() {
        return core_analyze_response(
            &request.before,
            &request.after,
            &request.applied,
            "available",
            request.mode,
            guard,
        );
    }
    let segmenter = LightweightSegmenter::new(lexicon.clone());
    let analysis = analyze_variant(
        &request.before,
        &request.after,
        Variant::C,
        Some(&segmenter),
        Some(&lexicon),
    )?;
    let decisions: Vec<Value> = analysis
        .decisions
        .iter()
        .map(|d| {
            json!({
                "change_ids": d.change_ids,
                "kind": d.kind,
                "from": d.from,
                "to": d.to,
                "reason": d.reason,
                "before_bytes": d.before_range,
                "after_bytes": d.after_range,
                "protected": d.protected,
                "boundary_confirmed": d.boundary_confirmed,
            })
        })
        .collect();
    let mut response = json!({
        "v": PROTOCOL_VERSION,
        "mode": request.mode.label(),
        "enhancement": "available",
        "raw_changes": analysis.raw_changes,
        "decisions": decisions,
    });
    if guard {
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        for d in &analysis.decisions {
            let decision = memory_core::Decision {
                change_ids: d.change_ids.clone(),
                kind: d.kind,
                from: d.from.clone(),
                to: d.to.clone(),
                reason: d.reason.clone(),
                rule_id: None,
                revision: None,
            };
            let range = memory_core::DecisionRange {
                before: d.before_range,
                after: d.after_range,
                protected: d.protected,
            };
            let classified = classify_decision(&decision, &range);
            *counts
                .entry(memory_core::guard_reason(classified.class).to_string())
                .or_insert(0) += 1;
        }
        response["guard"] = json!(counts);
        let detailed = analyze_detailed(&request.before, &request.after, &request.applied)?;
        let suggestions = suggest_rules_from_analysis(&request.before, &request.after, &detailed);
        response["rule_suggestions"] = json!(suggestions);
        let splits = detect_split_term_edits(&request.before, &request.after, &detailed);
        response["split_suggestions"] = json!(splits);
    }
    Ok(response)
}

#[allow(clippy::too_many_arguments)]
fn correct_response(
    mode: Mode,
    text: &str,
    applied: Vec<memory_core::AppliedRef>,
    generation: Option<&str>,
    not_ready: bool,
    enhancement: &str,
    suggestions: Value,
    warnings: Value,
    interceptions: Value,
    diagnostics: Option<Value>,
) -> Value {
    let mut response = json!({
        "v": PROTOCOL_VERSION,
        "mode": mode.label(),
        "text": text,
        "applied": applied,
        "db_generation": generation,
        "not_ready": not_ready,
        "enhancement": enhancement,
        "suggestions": suggestions,
        "warnings": warnings,
        "interceptions": interceptions,
    });
    if let Some(diagnostics) = diagnostics {
        response["diagnostics"] = diagnostics;
    }
    response
}

fn diagnostics_for(text: &str, rules: &[memory_core::ActiveRule], enabled: bool) -> Option<Value> {
    if !enabled {
        return None;
    }
    let detailed = correct_detailed(text, rules);
    Some(json!(detailed.diagnostics))
}

const SESSION_TTL_SECONDS: u64 = 1800;

fn explicit_resources_dir(cli: &Cli) -> Option<PathBuf> {
    cli.resources_dir.clone().or_else(|| {
        std::env::var("S2T_MEMORY_RESOURCES_DIR")
            .ok()
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    })
}

fn experience_form(form: &str, target: &str, kind: FormKind, origin: OriginKind) -> KnownForm {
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

struct ExperienceForms {
    additions: Vec<KnownForm>,
    project_suppressed: BTreeSet<(String, String)>,
}

fn collect_experience_forms(
    experience: &CorrectExperience,
    project: Option<&memory_storage::ProjectSnapshot>,
) -> ExperienceForms {
    let mut additions = Vec::new();
    let mut project_suppressed = BTreeSet::new();
    if let Some(project) = project {
        for term in &project.terms {
            if term.status != "candidate" {
                continue;
            }
            additions.push(experience_form(
                &term.source,
                &term.target,
                FormKind::Alias,
                OriginKind::Project,
            ));
            additions.push(experience_form(
                &term.target,
                &term.target,
                FormKind::Target,
                OriginKind::Project,
            ));
        }
        for pair in &project.rejections {
            project_suppressed.insert(pair.clone());
        }
    }
    for term in experience
        .document_terms
        .iter()
        .filter(|_| experience.document_enabled)
    {
        if let Some(alias) = &term.alias {
            additions.push(experience_form(
                alias,
                &term.target,
                FormKind::Alias,
                OriginKind::Document,
            ));
        }
        additions.push(experience_form(
            &term.target,
            &term.target,
            FormKind::Target,
            OriginKind::Document,
        ));
    }
    for term in experience
        .session_terms
        .iter()
        .filter(|_| experience.session_enabled)
    {
        if term.age_seconds >= SESSION_TTL_SECONDS {
            continue;
        }
        additions.push(experience_form(
            &term.source,
            &term.target,
            FormKind::Alias,
            OriginKind::Session,
        ));
        additions.push(experience_form(
            &term.target,
            &term.target,
            FormKind::Target,
            OriginKind::Session,
        ));
    }
    ExperienceForms {
        additions,
        project_suppressed,
    }
}

fn format_command() -> Result<Value, CliError> {
    let request: FormatRequest = parse_protocol_stdin()?;
    if request.text.len() > memory_core::model::MAX_SIDE_BYTES {
        return Err(CliError::Protocol("input_too_large"));
    }
    let engine_disabled = std::env::var("S2T_MEMORY_FORMAT_ENGINE")
        .map(|value| value == "off" || value == "unavailable")
        .unwrap_or(false);
    let outcome = if engine_disabled {
        crate::format::unavailable_outcome(&request.text)
    } else {
        crate::format::format_text(&request.text)
    };
    Ok(json!({
        "v": PROTOCOL_VERSION,
        "status": outcome.status,
        "text": outcome.text,
        "edits": outcome.edits,
    }))
}

fn correct_command(cli: &Cli, enhance: Option<&str>) -> Result<Value, CliError> {
    let request: CorrectRequest = parse_protocol_stdin()?;
    validate_correct_experience(&request.experience)?;
    let enhancements = match enhance {
        Some(list) => {
            Enhancements::parse_list(list).map_err(|_| CliError::Protocol("bad_arguments"))?
        }
        None => Enhancements::default(),
    };
    let data_dir = resolve_data_dir(cli.data_dir.clone())?;
    let capability_lexicon = if request.mode.enhancement_requested() {
        load_capability_lexicon(cli)
    } else {
        None
    };
    let enhancement = match request.mode {
        Mode::Off => "off",
        _ if capability_lexicon.is_some() => "available",
        _ => "unavailable",
    };
    let exact_only = request.mode == Mode::Off || capability_lexicon.is_none();
    if exact_only {
        return match open_readonly(&data_dir) {
            Ok(Some(store)) => match store.active_snapshot() {
                Ok((generation, rules)) => {
                    if request.observe {
                        Ok(correct_response(
                            request.mode,
                            &request.text,
                            Vec::new(),
                            Some(&generation),
                            false,
                            enhancement,
                            json!([]),
                            json!([]),
                            json!([]),
                            diagnostics_for(&request.text, &rules, request.diagnostics),
                        ))
                    } else {
                        let corrected = correct(&request.text, &rules);
                        Ok(correct_response(
                            request.mode,
                            &corrected.text,
                            corrected.applied,
                            Some(&generation),
                            false,
                            enhancement,
                            json!([]),
                            json!([]),
                            json!([]),
                            diagnostics_for(&request.text, &rules, request.diagnostics),
                        ))
                    }
                }
                Err(err) => Ok(degraded_correct(
                    request.mode,
                    request.text,
                    err.code(),
                    enhancement,
                )),
            },
            Ok(None) => Ok(degraded_correct(
                request.mode,
                request.text,
                "not_ready",
                enhancement,
            )),
            Err(err) => Ok(degraded_correct(
                request.mode,
                request.text,
                err.code(),
                enhancement,
            )),
        };
    }
    match open_readonly(&data_dir) {
        Ok(Some(store)) => {
            let project_id = request
                .experience
                .project_id
                .as_deref()
                .filter(|_| request.experience.project_enabled);
            let dictionary_channels = if request.mode == Mode::Suggest {
                crate::dictionary::requested_index_channels(enhancements)
            } else {
                Vec::new()
            };
            let snapshot_text = if request.mode == Mode::Suggest {
                request.text.as_str()
            } else {
                ""
            };
            let snapshot = match store.experience_snapshot_for_correct(
                project_id,
                snapshot_text,
                &dictionary_channels,
            ) {
                Ok(snapshot) => snapshot,
                Err(err) => {
                    return Ok(degraded_correct(
                        request.mode,
                        request.text,
                        err.code(),
                        enhancement,
                    ))
                }
            };
            if let Some(project_id) = project_id {
                let has_project_dictionary = snapshot.dictionaries.iter().any(|item| {
                    item.scope == "project" && item.project_id.as_deref() == Some(project_id)
                });
                let Some(project) = snapshot.project.as_ref() else {
                    if !has_project_dictionary {
                        return Err(CliError::Storage(memory_storage::StorageError::NotFound));
                    }
                    if request.experience.project_revision.is_some() {
                        return Err(CliError::Storage(memory_storage::StorageError::NotFound));
                    }
                    // 项目快照缺失但项目词库存在时仍允许只读建议。
                    let personal = PersonalLexicon::from_snapshot(&snapshot.memory);
                    let forms = collect_experience_forms(&request.experience, None);
                    return run_suggest_with_snapshot(
                        cli,
                        &request,
                        &snapshot,
                        &personal,
                        forms,
                        enhancements,
                        &dictionary_channels,
                        enhancement,
                    );
                };
                if let Some(expected) = request.experience.project_revision {
                    if expected != project.revision {
                        return Err(CliError::Storage(
                            memory_storage::StorageError::StaleSuggestion,
                        ));
                    }
                }
            }
            let personal = PersonalLexicon::from_snapshot(&snapshot.memory);
            let forms = collect_experience_forms(&request.experience, snapshot.project.as_ref());
            match request.mode {
                Mode::Suggest => {
                    let mut forms = forms;
                    let mut suggestions_cfg =
                        SuggestionConfig::final_config().with_enhancements(enhancements);
                    suggestions_cfg.context_v2 = request.experience.context_v2;
                    suggestions_cfg.aliases_v2 = request.experience.aliases_v2;
                    suggestions_cfg.technical_enabled = request.experience.technical;
                    let (dictionary_forms, dictionary_report) =
                        crate::dictionary::retrieve_dictionary_forms(
                            &request.text,
                            &snapshot.dictionaries,
                            &dictionary_channels,
                            &suggestions_cfg,
                        );
                    forms.additions.extend(dictionary_forms);
                    let extended_lexicon;
                    let lexicon: &PersonalLexicon =
                        if forms.additions.is_empty() && forms.project_suppressed.is_empty() {
                            &personal
                        } else {
                            extended_lexicon = personal
                                .with_experience_data(forms.additions, forms.project_suppressed);
                            &extended_lexicon
                        };
                    let confusion = ConfusionModel::from_lexicon(lexicon);
                    let technical_dictionary = if suggestions_cfg.technical_enabled {
                        match TechnicalDictionary::load(explicit_resources_dir(cli).as_deref()) {
                            Ok(dictionary) => Some(dictionary),
                            Err(_) => {
                                suggestions_cfg.technical_enabled = false;
                                None
                            }
                        }
                    } else {
                        None
                    };
                    let outcome = suggest_with_technical(
                        &request.text,
                        lexicon,
                        &confusion,
                        &suggestions_cfg,
                        technical_dictionary.as_ref(),
                    );
                    let dictionary_diagnostics = if request.experience.dictionary_diagnostics {
                        let mut dictionary_targets: BTreeSet<String> = BTreeSet::new();
                        for candidate in &outcome.candidates {
                            if candidate.origin == OriginKind::Dictionary {
                                dictionary_targets.insert(candidate.target.clone());
                            }
                        }
                        let mut suggested_targets: Vec<String> = outcome
                            .suggestions
                            .iter()
                            .map(|suggestion| suggestion.target.clone())
                            .collect();
                        suggested_targets.sort();
                        suggested_targets.dedup();
                        Some(json!({
                            "dictionary_candidates": dictionary_targets.into_iter().collect::<Vec<_>>(),
                            "suggested_targets": suggested_targets,
                            "candidate_count": outcome.candidates.len(),
                        }))
                    } else {
                        None
                    };
                    let suggestions = json!(outcome.suggestions);
                    let response = if request.observe {
                        correct_response(
                            request.mode,
                            &request.text,
                            Vec::new(),
                            Some(&snapshot.memory.generation),
                            false,
                            enhancement,
                            suggestions,
                            json!([]),
                            json!([]),
                            None,
                        )
                    } else {
                        let corrected = correct(&request.text, &personal.active_rules);
                        correct_response(
                            request.mode,
                            &corrected.text,
                            corrected.applied,
                            Some(&snapshot.memory.generation),
                            false,
                            enhancement,
                            suggestions,
                            json!([]),
                            json!([]),
                            None,
                        )
                    };
                    let mut response = response;
                    if let Some(project) = snapshot.project.as_ref() {
                        response["project_revision"] = json!(project.revision);
                    }
                    if !snapshot.dictionaries.is_empty() {
                        response["dictionary_report"] = dictionary_report;
                    }
                    if let Some(diagnostics) = dictionary_diagnostics {
                        response["dictionary_diagnostics"] = diagnostics;
                    }
                    Ok(response)
                }
                Mode::Protect => {
                    if request.observe {
                        Ok(correct_response(
                            request.mode,
                            &request.text,
                            Vec::new(),
                            Some(&snapshot.memory.generation),
                            false,
                            enhancement,
                            json!([]),
                            json!([]),
                            json!([]),
                            None,
                        ))
                    } else {
                        let outcome = apply_with_interception(&request.text, &personal);
                        Ok(correct_response(
                            request.mode,
                            &outcome.text,
                            outcome.applied,
                            Some(&snapshot.memory.generation),
                            false,
                            enhancement,
                            json!([]),
                            json!(outcome.warnings),
                            json!(outcome.interceptions),
                            None,
                        ))
                    }
                }
                Mode::Off => unreachable!(),
            }
        }
        Ok(None) => Ok(degraded_correct(
            request.mode,
            request.text,
            "not_ready",
            enhancement,
        )),
        Err(err) => Ok(degraded_correct(
            request.mode,
            request.text,
            err.code(),
            enhancement,
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_suggest_with_snapshot(
    cli: &Cli,
    request: &CorrectRequest,
    snapshot: &memory_storage::ExperienceSnapshot,
    personal: &PersonalLexicon,
    mut forms: ExperienceForms,
    enhancements: Enhancements,
    dictionary_channels: &[String],
    enhancement: &str,
) -> Result<Value, CliError> {
    let mut suggestions_cfg = SuggestionConfig::final_config().with_enhancements(enhancements);
    suggestions_cfg.context_v2 = request.experience.context_v2;
    suggestions_cfg.aliases_v2 = request.experience.aliases_v2;
    suggestions_cfg.technical_enabled = request.experience.technical;
    let (dictionary_forms, dictionary_report) = crate::dictionary::retrieve_dictionary_forms(
        &request.text,
        &snapshot.dictionaries,
        dictionary_channels,
        &suggestions_cfg,
    );
    forms.additions.extend(dictionary_forms);
    let extended_lexicon;
    let lexicon: &PersonalLexicon = if forms.additions.is_empty()
        && forms.project_suppressed.is_empty()
    {
        personal
    } else {
        extended_lexicon = personal.with_experience_data(forms.additions, forms.project_suppressed);
        &extended_lexicon
    };
    let confusion = ConfusionModel::from_lexicon(lexicon);
    let technical_dictionary = if suggestions_cfg.technical_enabled {
        match TechnicalDictionary::load(explicit_resources_dir(cli).as_deref()) {
            Ok(dictionary) => Some(dictionary),
            Err(_) => {
                suggestions_cfg.technical_enabled = false;
                None
            }
        }
    } else {
        None
    };
    let outcome = suggest_with_technical(
        &request.text,
        lexicon,
        &confusion,
        &suggestions_cfg,
        technical_dictionary.as_ref(),
    );
    let dictionary_diagnostics = if request.experience.dictionary_diagnostics {
        let mut dictionary_targets: BTreeSet<String> = BTreeSet::new();
        for candidate in &outcome.candidates {
            if candidate.origin == OriginKind::Dictionary {
                dictionary_targets.insert(candidate.target.clone());
            }
        }
        let mut suggested_targets: Vec<String> = outcome
            .suggestions
            .iter()
            .map(|suggestion| suggestion.target.clone())
            .collect();
        suggested_targets.sort();
        suggested_targets.dedup();
        Some(json!({
            "dictionary_candidates": dictionary_targets.into_iter().collect::<Vec<_>>(),
            "suggested_targets": suggested_targets,
            "candidate_count": outcome.candidates.len(),
        }))
    } else {
        None
    };
    let suggestions = json!(outcome.suggestions);
    let corrected = correct(&request.text, &personal.active_rules);
    let mut response = if request.observe {
        correct_response(
            request.mode,
            &request.text,
            Vec::new(),
            Some(&snapshot.memory.generation),
            false,
            enhancement,
            suggestions,
            json!([]),
            json!([]),
            None,
        )
    } else {
        correct_response(
            request.mode,
            &corrected.text,
            corrected.applied,
            Some(&snapshot.memory.generation),
            false,
            enhancement,
            suggestions,
            json!([]),
            json!([]),
            None,
        )
    };
    if !snapshot.dictionaries.is_empty() {
        response["dictionary_report"] = dictionary_report;
    }
    if let Some(diagnostics) = dictionary_diagnostics {
        response["dictionary_diagnostics"] = diagnostics;
    }
    Ok(response)
}

fn degraded_correct(mode: Mode, text: String, code: &str, enhancement: &str) -> Value {
    eprintln!("s2t-memory: {code}");
    correct_response(
        mode,
        &text,
        Vec::new(),
        None,
        true,
        enhancement,
        json!([]),
        json!([]),
        json!([]),
        None,
    )
}

const SKILL_NAMES: [&str; 3] = [
    "s2t-memory-analyze",
    "s2t-memory-setup",
    "s2t-memory-dictionary",
];

fn skills_source_is_valid(dir: &Path) -> bool {
    SKILL_NAMES
        .iter()
        .all(|name| dir.join(name).join("SKILL.md").is_file())
}

fn resolve_skills_source(explicit: Option<&Path>) -> Result<PathBuf, CliError> {
    if let Some(dir) = explicit {
        if skills_source_is_valid(dir) {
            return Ok(dir.to_path_buf());
        }
        return Err(CliError::Protocol("skills_not_found"));
    }
    if let Some(dir) = std::env::var_os("S2T_MEMORY_SKILLS_DIR") {
        if !dir.is_empty() {
            let dir = PathBuf::from(dir);
            if skills_source_is_valid(&dir) {
                return Ok(dir);
            }
            return Err(CliError::Protocol("skills_not_found"));
        }
    }
    let local = PathBuf::from("skills");
    if skills_source_is_valid(&local) {
        return Ok(local);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let sibling = parent.join("skills");
            if skills_source_is_valid(&sibling) {
                return Ok(sibling);
            }
        }
    }
    Err(CliError::Protocol("skills_not_found"))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), CliError> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), &target)?;
        } else {
            return Err(CliError::Protocol("skills_not_found"));
        }
    }
    Ok(())
}

fn replace_skill_dir(src: &Path, dst: &Path) -> Result<(), CliError> {
    let parent = dst.parent().ok_or(CliError::Io)?;
    fs::create_dir_all(parent)?;
    let name = dst
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(CliError::Io)?;
    let staging = parent.join(format!(".{name}.tmp-{}", std::process::id()));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    copy_dir_recursive(src, &staging)?;
    if dst.exists() {
        fs::remove_dir_all(dst)?;
    }
    fs::rename(&staging, dst)?;
    Ok(())
}

fn install_skills_command(
    scope: &str,
    project_dir: Option<&Path>,
    skills_dir: Option<&Path>,
) -> Result<Value, CliError> {
    let source = resolve_skills_source(skills_dir)?;
    let (root_label, bases) = match scope {
        "global" => {
            if project_dir.is_some() {
                return Err(CliError::Protocol("bad_arguments"));
            }
            let home = std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .ok_or(CliError::Io)?;
            (
                home.display().to_string(),
                vec![home.join(".agents/skills"), home.join(".claude/skills")],
            )
        }
        "project" => {
            let root = project_dir.ok_or(CliError::Protocol("bad_arguments"))?;
            if !root.is_dir() {
                return Err(CliError::Protocol("not_found"));
            }
            (
                root.display().to_string(),
                vec![root.join(".agents/skills"), root.join(".claude/skills")],
            )
        }
        _ => return Err(CliError::Protocol("bad_arguments")),
    };

    let mut installed = Vec::new();
    for name in SKILL_NAMES {
        let src = source.join(name);
        let mut targets = Vec::new();
        for base in &bases {
            let dst = base.join(name);
            replace_skill_dir(&src, &dst)?;
            targets.push(dst.display().to_string());
        }
        installed.push(json!({
            "name": name,
            "targets": targets,
        }));
    }

    let targets: Vec<String> = bases.iter().map(|p| p.display().to_string()).collect();
    let verify_commands: Vec<String> = bases
        .iter()
        .map(|base| {
            SKILL_NAMES
                .iter()
                .map(|name| format!("test -f \"{}/{}/SKILL.md\"", base.display(), name))
                .collect::<Vec<_>>()
                .join(" && ")
        })
        .collect();
    Ok(json!({
        "v": PROTOCOL_VERSION,
        "ok": true,
        "install_skills": {
            "scope": scope,
            "root": root_label,
            "source": source.display().to_string(),
            "skills": SKILL_NAMES,
            "targets": targets,
            "installed": installed,
            "verify_commands": verify_commands,
            "next_steps": [
                "Start a new agent session to discover newly installed skills.",
                "Run `s2t-memory setup` for data-directory and S2T.nvim configuration guidance."
            ],
            "notice": "Only s2t-memory-* skill directories were replaced; no database or data directory was touched."
        }
    }))
}

fn setup_command() -> Result<Value, CliError> {
    let executable = std::env::current_exe()
        .ok()
        .and_then(|path| path.to_str().map(str::to_string));
    let skills = json!([
        {
            "name": "s2t-memory-analyze",
            "source": "skills/s2t-memory-analyze",
            "targets": [
                "~/.agents/skills/s2t-memory-analyze",
                "~/.claude/skills/s2t-memory-analyze"
            ],
            "project_targets": [
                ".agents/skills/s2t-memory-analyze",
                ".claude/skills/s2t-memory-analyze"
            ],
            "purpose": "Read-only learning statistics, evaluation, targeted explain, and synthetic drafts"
        },
        {
            "name": "s2t-memory-setup",
            "source": "skills/s2t-memory-setup",
            "targets": [
                "~/.agents/skills/s2t-memory-setup",
                "~/.claude/skills/s2t-memory-setup"
            ],
            "project_targets": [
                ".agents/skills/s2t-memory-setup",
                ".claude/skills/s2t-memory-setup"
            ],
            "purpose": "Agent installation, upgrade, skill copy, and safe database setup workflow"
        },
        {
            "name": "s2t-memory-dictionary",
            "source": "skills/s2t-memory-dictionary",
            "targets": [
                "~/.agents/skills/s2t-memory-dictionary",
                "~/.claude/skills/s2t-memory-dictionary"
            ],
            "project_targets": [
                ".agents/skills/s2t-memory-dictionary",
                ".claude/skills/s2t-memory-dictionary"
            ],
            "purpose": "On-demand dictionary draft generation, project extraction, incremental refresh, and preview/apply workflow"
        }
    ]);
    let skill_install_commands = json!([
        "install -d ~/.agents/skills ~/.claude/skills",
        "rm -rf ~/.agents/skills/s2t-memory-analyze && cp -R skills/s2t-memory-analyze ~/.agents/skills/",
        "rm -rf ~/.claude/skills/s2t-memory-analyze && cp -R skills/s2t-memory-analyze ~/.claude/skills/",
        "rm -rf ~/.agents/skills/s2t-memory-setup && cp -R skills/s2t-memory-setup ~/.agents/skills/",
        "rm -rf ~/.claude/skills/s2t-memory-setup && cp -R skills/s2t-memory-setup ~/.claude/skills/",
        "rm -rf ~/.agents/skills/s2t-memory-dictionary && cp -R skills/s2t-memory-dictionary ~/.agents/skills/",
        "rm -rf ~/.claude/skills/s2t-memory-dictionary && cp -R skills/s2t-memory-dictionary ~/.claude/skills/"
    ]);
    Ok(json!({
        "v": PROTOCOL_VERSION,
        "ok": true,
        "setup": {
            "binary": {
                "version": VERSION_STRING,
                "protocol_version": PROTOCOL_VERSION,
                "schema_version": 6,
                "policy_version": CURRENT_POLICY_VERSION,
                "current_executable": executable,
                "recommended_install_path": "~/.local/bin/s2t-memory",
                "build_command": "cargo build --release --locked -p memory-cli --bin s2t-memory",
                "baseline_build_command": "cargo build --release --locked -p memory-cli --bin s2t-memory --no-default-features",
                "install_command": "install -m 0755 target/release/s2t-memory ~/.local/bin/s2t-memory",
                "verify_command": "s2t-memory --version"
            },
            "enhancement": {
                "modes": ["off", "suggest", "protect"],
                "default_mode": "suggest",
                "request_field": "mode",
                "lexicon": "embedded (crates/memory-cli/resources/lexicon.json; optional --resources-dir override)",
                "suggestions_separate_from_applied": true,
                "enhance_options": Enhancements::compiled_names(),
                "qualified_options": ["unicode", "pinyin", "spelling"],
                "experimental_options": ["index"],
                "enhance_flag": "correct --enhance <comma-list>",
                "qualified_build_command": "cargo build --release --locked -p memory-cli --bin s2t-memory --features unicode,pinyin,spelling",
                "experimental_build_command": "cargo build --release --locked -p memory-cli --bin s2t-memory --features unicode,pinyin,spelling,index",
                "enhance_notes": [
                    "Default build compiles unicode, pinyin and spelling; --enhance remains runtime opt-in and an omitted or empty list is the baseline empty set.",
                    "A --no-default-features build is the minimal baseline binary with no compiled enhancements.",
                    "Only options compiled into this binary are accepted; unknown or uncompiled items return bad_arguments.",
                    "Duplicate items are deduplicated; empty string is the baseline empty set; mode=off|protect ignores valid enhancement lists.",
                    "Enhancement switches never change text, applied, learning, undo or database state.",
                    "unicode, pinyin and spelling passed qualification; index is experimental and excluded from the qualified build (no whole-process P95 gain)."
                ],
                "confirm_command": "s2t-memory --data-dir <DIR> memory confirm < request.json",
                "confirm_requires": ["db_generation", "related_rules revisions"],
                "notes": [
                    "analyze/correct/learn accept optional mode off|suggest|protect; default suggest does not change text or applied.",
                    "off skips lexicon loading; missing explicit --resources-dir falls back to exact behavior with enhancement unavailable.",
                    "protect only intercepts current-revision auto-active rule risky hits; manual rules keep exact output with warnings."
                ]
            },
            "skills": skills,
            "skill_install_commands": skill_install_commands,
            "skill_verify_command": "test -f ~/.agents/skills/s2t-memory-analyze/SKILL.md && test -f ~/.agents/skills/s2t-memory-setup/SKILL.md && test -f ~/.agents/skills/s2t-memory-dictionary/SKILL.md",
            "skill_install": {
                "command": "s2t-memory install-skills --scope <global|project> [--project-dir <PROJECT>] [--skills-dir <DIR>]",
                "source_precedence": [
                    "--skills-dir <DIR>",
                    "S2T_MEMORY_SKILLS_DIR",
                    "./skills",
                    "<binary dir>/skills"
                ],
                "global": {
                    "command": "s2t-memory install-skills --scope global",
                    "targets": [
                        "~/.agents/skills",
                        "~/.claude/skills"
                    ],
                    "verify_command": "test -f ~/.agents/skills/s2t-memory-analyze/SKILL.md && test -f ~/.claude/skills/s2t-memory-analyze/SKILL.md"
                },
                "project": {
                    "command": "s2t-memory install-skills --scope project --project-dir <PROJECT>",
                    "targets": [
                        "<PROJECT>/.agents/skills",
                        "<PROJECT>/.claude/skills"
                    ],
                    "verify_command": "test -f <PROJECT>/.agents/skills/s2t-memory-analyze/SKILL.md && test -f <PROJECT>/.claude/skills/s2t-memory-analyze/SKILL.md"
                },
                "notes": [
                    "All three skill sources are validated (SKILL.md present) before any target is written.",
                    "Only s2t-memory-analyze/setup/dictionary directories are replaced; unrelated skills are left untouched.",
                    "Project scope requires --project-dir to be an existing directory; global scope requires HOME.",
                    "Installation never opens or creates a database or data directory.",
                    "Start a new agent session after installing to discover the skills."
                ]
            },
            "config": {
                "data_dir_precedence": [
                    "--data-dir <PATH>",
                    "S2T_MEMORY_DATA_DIR",
                    "platform default (macOS ~/Library/Application Support/s2t-memory/; Linux ${XDG_DATA_HOME:-~/.local/share}/s2t-memory/)"
                ],
                "environment_variables": {
                    "S2T_MEMORY_DATA_DIR": "Default data directory when --data-dir is omitted",
                    "S2T_MEMORY_RESOURCES_DIR": "Optional external lexicon resource directory overriding the embedded lexicon",
                    "S2T_MEMORY_NOW": "Deterministic test clock override",
                    "S2T_MEMORY_GENERATION": "Deterministic test generation override"
                },
                "s2t_nvim_config_file": "stdpath(\"data\")/s2t/config.json (for example ~/.local/share/nvim/s2t/config.json)",
                "s2t_nvim_config_example": {
                    "memory": {
                        "mode": "off",
                        "cli_mode": "suggest",
                        "bin": "s2t-memory",
                        "data_dir": "~/Library/Application Support/s2t-memory",
                        "enhance": "",
                        "resources_dir": "",
                        "timeout_ms": 100,
                        "learn_timeout_ms": 2000,
                        "manage_timeout_ms": 5000,
                        "highlight": true
                    }
                },
                "notes": [
                    "Start with mode off, then observe, then active only after the user reviews and approves rules.",
                    "cli_mode is off|suggest|protect and defaults to suggest; enhance passes compiled options to correct --enhance.",
                    "The plugin passes data_dir through --data-dir; manual commands must use the same directory.",
                    "The S2T.nvim configuration file is separate from the memory data directory."
                ]
            },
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
                    "step": "confirm_suggestion",
                    "command": "s2t-memory --data-dir <DIR> memory confirm < request.json",
                    "notes": "Carries db_generation and related rule revisions; stale, suppressed or conflicting confirmation rejects with zero writes."
                },
                {
                    "step": "enable_auto_only_after_review",
                    "command": "s2t-memory --data-dir <DIR> memory policy --mode auto --confirm-version dynamic-v2",
                    "notes": "Requires decided shadow samples and explicit version confirmation; observe mode still does not change displayed text."
                }
            ],
            "match_modes": {
                "values": ["exact", "case_insensitive", "normalized"],
                "default": "exact",
                "field": "match_mode",
                "commands": [
                    "memory preview --source S --target T --match-mode M [--text TEXT]",
                    "memory add|edit|approve --match-mode M",
                    "memory approve-batch (items include match_mode/preview_token)",
                    "memory confirm (action add|approve accepts match_mode/preview_token)",
                    "memory mode-preview --ids IDS [--samples FILE.jsonl]",
                    "memory mode-apply --manifest FILE",
                    "memory split-preview --id ID [--text TEXT]",
                    "memory split-preview --restore JSON [--text TEXT]",
                    "memory split-apply --id ID --expected-revision N --preview-token T [--db-generation G]",
                    "memory split-apply --restore JSON --preview-token T"
                ],
                "notes": [
                    "Old rules default to exact after schema 6 migration; no rule is auto-upgraded.",
                    "normalized accepts ASCII alphanumeric segments with allowed connectors (0-4 horizontal whitespace or one hyphen with optional single whitespace each side); invalid sources are rejected.",
                    "Two-character or shorter pure English sources stay exact by default and require a bound preview_token for relaxed modes.",
                    "Preview and mode-preview are read-only; apply validates generation, revisions, old modes and tokens transactionally.",
                    "Per-rule split expansion turns Cmax -> DemoTerm into source 'C max' with match_mode normalized only after explicit user confirmation; Cmax, C-max, C Max, width and 0-4 space variants match while C maximum / Cm ax / I am stay untouched.",
                    "analyze/learn optionally return read-only split_suggestions when learning_guard and enhancement are enabled; only learn links confirmed active non-auto personal rules and never creates pending/votes for linked edits.",
                    "split-apply always requires preview_token (missing -> preview_required, stale -> stale_suggestion, revision mismatch -> revision_mismatch); keep the returned reverse descriptor to restore old source/mode via split-preview --restore and split-apply --restore at a higher revision."
                ]
            },
            "experience_capabilities": {
                "protocol_version": PROTOCOL_VERSION,
                "schema_version": 6,
                "correct_experience": ["context_v2", "aliases_v2", "technical", "project_enabled", "document_enabled", "session_enabled", "project_id", "document_terms", "session_terms"],
                "learn_experience": ["learning_guard", "project_enabled", "project_id"],
                "analyze_experience": ["learning_guard"],
                "format_preview": true,
                "format_engine": "lightweight-spacing-v1",
                "project_pack_format": 1,
                "dictionary_format": 1,
                "dictionary_index_version": 1,
                "dictionary_limits": {
                    "max_terms_and_aliases": 10000,
                    "term_bytes": 256,
                    "csv_header": "source,target",
                    "json_kind": "s2t-memory-dictionary",
                    "json_format_version": 1,
                    "source_types": ["project", "document", "user", "inferred"]
                },
                "document_preview": true,
                "document_limits": {
                    "candidate_paths": 7,
                    "read_files": 5,
                    "file_bytes": 131072,
                    "total_bytes": 393216,
                    "initial_terms": 100,
                    "batch_terms": 10,
                    "table_terms": 500,
                    "request_terms": 32,
                    "term_graphemes": 64,
                    "term_bytes": 256,
                    "module_keys": 8192
                },
                "session_limits": {"ttl_seconds": 1800, "max_items": 64},
                "commands": [
                    "format",
                    "memory reject-suggestion",
                    "memory project preview",
                    "memory project pin",
                    "memory project refresh",
                    "memory project forget",
                    "memory project import",
                    "memory project enable",
                    "memory project disable",
                    "memory project rollback",
                    "memory project save",
                    "memory project unreject",
                    "memory project allow-export",
                    "memory import --format csv",
                    "memory dictionary import --format txt|json",
                    "memory dictionary list",
                    "memory dictionary show",
                    "memory dictionary enable",
                    "memory dictionary disable",
                    "memory dictionary rollback",
                    "memory dictionary delete --yes",
                    "memory dictionary allow-export",
                    "memory dictionary revoke-export",
                    "memory export-hotwords --dictionary NAME --scope personal|project --project-id ID"
                ],
                "default_enabled": {
                    "context_v2": true,
                    "aliases_v2": true,
                    "technical": true,
                    "learning_guard": true,
                    "project_enabled": true,
                    "document_enabled": true,
                    "session_enabled": true,
                    "opt_out": "send explicit false for any experience switch to restore prior behavior",
                    "rollback": "per-request explicit false for every switch, or previous schema-compatible binary with its pre-migration database backup"
                },
                "requires_caller_context": {
                    "project_enabled": "project_id of a locally stored project pack; no project terms are read without project_id",
                    "document_enabled": "document_terms (at most 32) extracted by the adapter; correct never scans project files",
                    "session_enabled": "session_terms (at most 64, age_seconds < 1800) from adapter-managed session memory",
                    "format": "explicit `format` preview command with user-visible cancel/undo support; suggestion-only output never auto-formats",
                    "markdown_preview": "explicit `memory project preview|refresh` request with trusted root, current file and pinned documents supplied by the adapter"
                },
                "experimental": [
                    "cross-language transliteration (scripts/translit_experiment.py) is not wired into the production CLI",
                    "correct --enhance index is excluded from the qualified default build",
                    "auto learning policy still requires qualification and explicit dynamic-v2 confirmation"
                ],
                "notes": [
                    "Experience switches default to true. Project/document/session suggestions require context supplied by the caller; Markdown preview and formatting are explicit commands. Translit remains an independent experiment.",
                    "Explicit false disables an individual switch; explicit false for all switches reproduces the pre-P0 request behavior.",
                    "Unknown or wrongly typed experience fields return invalid_request with no writes.",
                    "Project/document/session/technical suggestions are read-only and never produce active rules directly."
                ]
            },
            "safety": [
                "Existing schema 1-5 databases are not migrated by read-only correct; explicit memory init creates memory.sqlite3.bak.v<old> with mode 0600 (schema 5 upgrades to bak.v5).",
                "Deploy a schema-6-compatible client before upgrading a real database; old clients must not write schema 6.",
                "Keep observe mode when unsure; auto still updates stored rules even when the plugin display mode is observe.",
                "Use isolated temporary --data-dir paths for tests and evaluation; do not copy real transcripts into fixtures.",
                "Suggestions are read-only and separate from applied; confirming a suggestion never happens automatically."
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
    validate_learn_experience(&request.experience)?;
    let now = env_clock()?;
    let data_dir = resolve_data_dir(cli.data_dir.clone())?;
    let store = open_store(&data_dir, now)?;
    let effective_project_id = request
        .experience
        .project_id
        .clone()
        .filter(|_| request.experience.project_enabled);
    let outcome = store.learn_with_options(
        &LearnRequest {
            event_id: request.event_id.clone(),
            created_at: request.created_at.clone(),
            utterance_id: request.utterance_id.clone(),
            db_generation: request.db_generation.clone(),
            segments: request.segments.clone(),
        },
        &LearnOptions {
            learning_guard: request.experience.learning_guard,
            project_id: effective_project_id.clone(),
        },
    )?;
    let mut enhancement = if request.mode == Mode::Off {
        "off"
    } else {
        "unavailable"
    };
    let mut enhanced_candidates: Vec<Value> = Vec::new();
    if request.mode.enhancement_requested()
        && !(outcome.duplicate || outcome.stale_generation || outcome.stale_event)
    {
        if let Some(base_lexicon) = load_capability_lexicon(cli) {
            if let Ok(snapshot) = store.memory_snapshot() {
                let personal = PersonalLexicon::from_snapshot(&snapshot);
                let lexicon = merged_lexicon(&base_lexicon, &personal);
                let segmenter = LightweightSegmenter::new(lexicon.clone());
                // 防误学开启时只允许内存核分类为可靠术语的候选进入提示。
                let mut guard_allowed: BTreeSet<(String, String)> = BTreeSet::new();
                if request.experience.learning_guard {
                    for segment in &request.segments {
                        if segment.stage != "asr" {
                            continue;
                        }
                        let Ok(detailed) =
                            analyze_detailed(&segment.before, &segment.after, &segment.applied)
                        else {
                            continue;
                        };
                        for (i, decision) in detailed.analysis.decisions.iter().enumerate() {
                            let range = detailed.ranges[i];
                            let classified = classify_decision(decision, &range);
                            if classified.class != memory_core::GuardClass::ReliableTerm {
                                continue;
                            }
                            if let (Some(source), Some(target)) = (&decision.from, &decision.to) {
                                guard_allowed.insert((source.clone(), target.clone()));
                            }
                        }
                    }
                }
                let project_rejected: BTreeSet<(String, String)> =
                    match effective_project_id.as_deref() {
                        Some(project_id) => {
                            store.project_rejected_pairs(project_id).unwrap_or_default()
                        }
                        None => BTreeSet::new(),
                    };
                let mut pairs: BTreeMap<(String, String, String), u32> = BTreeMap::new();
                for segment in &request.segments {
                    if segment.stage != "asr"
                        || !segment.applied.is_empty()
                        || segment.before == segment.after
                    {
                        continue;
                    }
                    let Ok(analysis) = analyze_variant(
                        &segment.before,
                        &segment.after,
                        Variant::C,
                        Some(&segmenter),
                        Some(&lexicon),
                    ) else {
                        continue;
                    };
                    for decision in analysis.decisions {
                        if decision.kind != DecisionKind::Candidate {
                            continue;
                        }
                        let (Some(source), Some(target)) = (decision.from, decision.to) else {
                            continue;
                        };
                        if source.is_empty() || target.is_empty() || source == target {
                            continue;
                        }
                        if request.experience.learning_guard
                            && !guard_allowed.contains(&(source.clone(), target.clone()))
                        {
                            continue;
                        }
                        if project_rejected.contains(&(source.clone(), target.clone())) {
                            continue;
                        }
                        if personal.is_suppressed(&source, &target, None) {
                            continue;
                        }
                        if snapshot
                            .rules
                            .iter()
                            .any(|rule| rule.source == source && rule.target == target)
                        {
                            continue;
                        }
                        if let Some(last) = request.segments.last() {
                            if !last.after.contains(&target) {
                                continue;
                            }
                        }
                        *pairs.entry((source, target, decision.reason)).or_insert(0) += 1;
                    }
                }
                enhanced_candidates = pairs
                    .into_iter()
                    .map(|((source, target, reason), occurrences)| {
                        json!({
                            "source": source,
                            "target": target,
                            "reason": reason,
                            "occurrences": occurrences,
                        })
                    })
                    .collect();
                enhancement = "available";
            }
        }
    }
    let mut response = json!({
        "v": PROTOCOL_VERSION,
        "mode": request.mode.label(),
        "enhancement": enhancement,
        "duplicate": outcome.duplicate,
        "stale_generation": outcome.stale_generation,
        "stale_event": outcome.stale_event,
        "candidates": outcome.candidates,
        "paused": outcome.paused,
        "conflicts": outcome.conflicts,
        "feedback": outcome.feedback,
        "skipped": outcome.skipped,
        "enhanced_candidates": enhanced_candidates,
    });
    if request.experience.learning_guard {
        let diagnostics: BTreeMap<String, u32> = outcome
            .skipped
            .iter()
            .filter(|(key, _)| key.starts_with("guard_"))
            .map(|(key, value)| (key.clone(), *value))
            .collect();
        response["guard_diagnostics"] = json!(diagnostics);
        let mut preferences = Vec::new();
        for hint in &outcome.guard_hints {
            if let Some(rest) = hint.strip_prefix("format_preference:") {
                if let Some((source, target)) = rest.split_once("->") {
                    preferences.push(
                        json!({"source": source, "target": target, "kind": "format_preference"}),
                    );
                }
            }
        }
        response["format_preferences"] = json!(preferences);
        if request.mode.enhancement_requested() {
            response["rule_suggestions"] = json!(outcome.rule_suggestions);
            response["split_suggestions"] = json!(outcome.split_suggestions);
        }
    }
    Ok(response)
}

fn read_samples_jsonl(path: &Path) -> Result<Vec<SampleInput>, CliError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8(bytes).map_err(|_| CliError::Protocol("invalid_request"))?;
    let mut samples = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let sample: SampleInput =
            serde_json::from_str(trimmed).map_err(|_| CliError::Protocol("invalid_request"))?;
        samples.push(sample);
    }
    Ok(samples)
}

fn open_write_store(cli: &Cli) -> Result<Store, CliError> {
    let now = env_clock()?;
    let data_dir = resolve_data_dir(cli.data_dir.clone())?;
    Ok(open_store(&data_dir, now)?)
}

fn rule_records_with_recommendations(rules: &[RuleRecord]) -> Result<Vec<Value>, CliError> {
    let mut out = Vec::with_capacity(rules.len());
    for rule in rules {
        let recommendation = recommend_match_mode(&rule.source, &rule.target);
        let conflicts: Vec<Value> = rules
            .iter()
            .filter(|other| {
                other.id != rule.id
                    && other.scope == rule.scope
                    && other.source == rule.source
                    && other.target != rule.target
                    && matches!(
                        other.state.as_str(),
                        memory_storage::STATE_PENDING
                            | memory_storage::STATE_ACTIVE
                            | memory_storage::STATE_PAUSED
                    )
            })
            .map(|other| {
                json!({
                    "rule_id": other.id,
                    "source": other.source,
                    "target": other.target,
                    "state": other.state,
                    "revision": other.revision,
                    "match_mode": other.match_mode,
                })
            })
            .collect();
        let mut value =
            serde_json::to_value(rule).map_err(|_| CliError::Protocol("internal_error"))?;
        if let Value::Object(map) = &mut value {
            map.insert(
                "recommended_match_mode".to_string(),
                json!(recommendation.mode),
            );
            map.insert(
                "recommendation_reason".to_string(),
                json!(recommendation.reason),
            );
            if let Some(risk) = recommendation.risk {
                map.insert("recommendation_risk".to_string(), json!(risk));
            }
            map.insert(
                "coverage_examples".to_string(),
                json!(recommendation.coverage_examples),
            );
            map.insert(
                "not_covered_examples".to_string(),
                json!(recommendation.not_covered_examples),
            );
            map.insert("conflicts".to_string(), json!(conflicts));
        }
        out.push(value);
    }
    Ok(out)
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
            let rules = rule_records_with_recommendations(&rules)?;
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
                let rules = rule_records_with_recommendations(&rules)?;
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
            match_mode,
            preview_token,
        } => {
            let mode = match match_mode.as_deref() {
                Some(value) => Some(mode_from_arg(value)?),
                None => None,
            };
            let store = open_write_store(cli)?;
            let rule = match expected_revision {
                Some(expected) => store
                    .approve_rules_batch_with_modes(
                        &[ApproveBatchItem {
                            id: id.clone(),
                            expected_revision: *expected,
                            match_mode: mode,
                            preview_token: preview_token.clone(),
                        }],
                        *confirm_conflict,
                    )?
                    .into_iter()
                    .next()
                    .ok_or_else(|| CliError::Storage(memory_storage::StorageError::NotFound))?,
                None => store.approve_rule_with_mode(
                    id,
                    mode,
                    *confirm_conflict,
                    preview_token.as_deref(),
                )?,
            };
            Ok(rule_response(rule))
        }
        MemoryCommand::ApproveBatch { confirm_conflict } => {
            let request: ApproveBatchRequest = parse_protocol_stdin()?;
            let store = open_write_store(cli)?;
            let items: Vec<ApproveBatchItem> = request
                .items
                .into_iter()
                .map(|item| ApproveBatchItem {
                    id: item.id,
                    expected_revision: item.expected_revision,
                    match_mode: item.match_mode,
                    preview_token: item.preview_token,
                })
                .collect();
            let approved = store.approve_rules_batch_with_modes(
                &items,
                *confirm_conflict || request.confirm_conflict,
            )?;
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
            match_mode,
            preview_token,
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
            let mode = mode_from_arg(match_mode)?;
            let store = open_write_store(cli)?;
            let rule = store.add_rule_with_mode(
                source,
                target,
                state,
                *confirm_conflict,
                mode,
                preview_token.as_deref(),
            )?;
            Ok(rule_response(rule))
        }
        MemoryCommand::Edit {
            id,
            source,
            target,
            match_mode,
            expected_revision,
            preview_token,
            confirm_conflict,
        } => {
            let mode = match match_mode.as_deref() {
                Some(value) => Some(mode_from_arg(value)?),
                None => None,
            };
            let store = open_write_store(cli)?;
            let rule = store.edit_rule_with_mode_checked(
                id,
                source.as_deref(),
                target.as_deref(),
                mode,
                *confirm_conflict,
                preview_token.as_deref(),
                *expected_revision,
            )?;
            Ok(rule_response(rule))
        }
        MemoryCommand::Preview {
            source,
            target,
            match_mode,
            text,
            rule_id,
        } => {
            let mode = mode_from_arg(match_mode)?;
            let data_dir = resolve_data_dir(cli.data_dir.clone())?;
            let Some(store) = open_readonly(&data_dir)? else {
                return Err(CliError::Storage(
                    memory_storage::StorageError::NotInitialized,
                ));
            };
            let preview = store.preview_rule_change(
                source,
                target,
                mode,
                text.as_deref(),
                rule_id.as_deref(),
            )?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "preview": preview,
            }))
        }
        MemoryCommand::SplitPreview { id, restore, text } => {
            let data_dir = resolve_data_dir(cli.data_dir.clone())?;
            let Some(store) = open_readonly(&data_dir)? else {
                return Err(CliError::Storage(
                    memory_storage::StorageError::NotInitialized,
                ));
            };
            let preview = if let Some(raw) = restore {
                let descriptor = parse_split_descriptor(raw)?;
                store.preview_split_restore(&descriptor, text.as_deref())?
            } else {
                let rule_id = id.as_deref().ok_or(CliError::Protocol("invalid_request"))?;
                store.preview_split_rule(rule_id, text.as_deref())?
            };
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "preview": preview,
            }))
        }
        MemoryCommand::SplitApply {
            id,
            expected_revision,
            preview_token,
            restore,
            db_generation,
        } => {
            let parsed_restore = match restore {
                Some(raw) => Some(parse_split_descriptor(raw)?),
                None => None,
            };
            let rule_id = match (id.as_deref(), parsed_restore.as_ref()) {
                (Some(value), _) => value.to_string(),
                (None, Some(descriptor)) => descriptor.rule_id.clone(),
                (None, None) => return Err(CliError::Protocol("invalid_request")),
            };
            let revision = match (expected_revision, parsed_restore.as_ref()) {
                (Some(value), _) => *value,
                (None, Some(descriptor)) => descriptor.expected_revision,
                (None, None) => return Err(CliError::Protocol("invalid_request")),
            };
            let now = env_clock()?;
            let data_dir = resolve_data_dir(cli.data_dir.clone())?;
            let store = open_store_without_cleanup(&data_dir, now)?;
            let report = store.apply_split_rule(
                &rule_id,
                revision,
                preview_token.as_deref(),
                parsed_restore.as_ref(),
                db_generation.as_deref(),
            )?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "rule": report.rule,
                "previous_source": report.previous_source,
                "previous_match_mode": report.previous_match_mode,
                "previous_revision": report.previous_revision,
                "db_generation": report.db_generation,
                "reverse": report.reverse,
            }))
        }
        MemoryCommand::ModePreview {
            ids,
            to_mode,
            samples,
            details,
            output,
        } => {
            let parsed_ids: Vec<String> = ids
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect();
            if parsed_ids.is_empty() {
                return Err(CliError::Protocol("invalid_request"));
            }
            let to_mode = match to_mode.as_deref() {
                Some(value) => Some(mode_from_arg(value)?),
                None => None,
            };
            let sample_items = match samples {
                Some(path) => read_samples_jsonl(path)?,
                None => Vec::new(),
            };
            let data_dir = resolve_data_dir(cli.data_dir.clone())?;
            let Some(store) = open_readonly(&data_dir)? else {
                return Err(CliError::Storage(
                    memory_storage::StorageError::NotInitialized,
                ));
            };
            let now = env_clock()?;
            let manifest = store.build_mode_manifest(
                &format_time(now),
                &parsed_ids,
                to_mode,
                &sample_items,
                *details,
            )?;
            if let Some(path) = output {
                let mut bytes = serde_json::to_vec(&manifest)
                    .map_err(|_| CliError::Protocol("internal_error"))?;
                bytes.push(b'\n');
                write_private_file(path, &bytes)?;
            }
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "manifest": manifest,
            }))
        }
        MemoryCommand::ModeApply { manifest } => {
            let bytes = std::fs::read(manifest)?;
            let text =
                String::from_utf8(bytes).map_err(|_| CliError::Protocol("invalid_export"))?;
            let manifest: ModeManifest =
                serde_json::from_str(&text).map_err(|_| CliError::Protocol("invalid_export"))?;
            let now = env_clock()?;
            let data_dir = resolve_data_dir(cli.data_dir.clone())?;
            let store = open_store_without_cleanup(&data_dir, now)?;
            let report = store.apply_mode_manifest(&manifest)?;
            Ok(json!({
                "v": PROTOCOL_VERSION,
                "ok": true,
                "applied": report.applied,
                "reverse_manifest": report.reverse_manifest,
            }))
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
        MemoryCommand::ExportHotwords {
            output,
            sort,
            limit,
            project_id,
            dictionary,
            scope,
        } => {
            if *sort != "legacy" && *sort != "relevance" {
                return Err(CliError::Protocol("invalid_request"));
            }
            if let Some(dictionary) = dictionary {
                let scope = scope
                    .as_deref()
                    .filter(|value| !value.is_empty())
                    .ok_or(CliError::Protocol("invalid_request"))?;
                if scope != "personal" && scope != "project" {
                    return Err(CliError::Protocol("invalid_request"));
                }
                if scope == "personal" && project_id.is_some() {
                    return Err(CliError::Protocol("invalid_request"));
                }
                return crate::dictionary::export_hotwords_dictionary_command(
                    cli.data_dir.clone(),
                    output,
                    scope,
                    project_id.as_deref(),
                    dictionary,
                    sort,
                    *limit,
                );
            }
            let store = open_write_store(cli)?;
            let legacy_default = *sort == "legacy" && limit.is_none() && project_id.is_none();
            let export = if legacy_default {
                store.export_hotwords()?
            } else {
                store.export_hotwords_ranked(project_id.as_deref(), *limit)?
            };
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
                "sort": sort,
                "project_id": project_id,
            }))
        }
        MemoryCommand::Import {
            input,
            format,
            apply,
            preview_token,
        } => match format.as_str() {
            "csv" => crate::dictionary::csv_import_command(
                cli.data_dir.clone(),
                input,
                *apply,
                preview_token.as_deref(),
            ),
            "json" => {
                let bytes = std::fs::read(input)?;
                let text =
                    String::from_utf8(bytes).map_err(|_| CliError::Protocol("invalid_export"))?;
                let document: ExportDocument = serde_json::from_str(&text)
                    .map_err(|_| CliError::Protocol("invalid_export"))?;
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
            _ => Err(CliError::Protocol("bad_arguments")),
        },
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
        MemoryCommand::RejectSuggestion => {
            let request: RejectSuggestionRequest = parse_protocol_stdin()?;
            let scope = request
                .scope
                .clone()
                .unwrap_or_else(|| "personal".to_string());
            let store = open_write_store(cli)?;
            match scope.as_str() {
                "personal" => {
                    if request.project_id.is_some() || request.project_revision.is_some() {
                        return Err(CliError::Protocol("invalid_request"));
                    }
                    let rule = store.reject_personal_pair(
                        &request.db_generation,
                        &request.source,
                        &request.target,
                        &request.related_rules,
                    )?;
                    Ok(json!({
                        "v": PROTOCOL_VERSION,
                        "ok": true,
                        "scope": "personal",
                        "rule": rule,
                    }))
                }
                "project" => {
                    let project_id = request
                        .project_id
                        .ok_or(CliError::Protocol("invalid_request"))?;
                    let revision = request
                        .project_revision
                        .ok_or(CliError::Protocol("invalid_request"))?;
                    let result = store.project_reject(
                        &project_id,
                        &request.source,
                        &request.target,
                        revision,
                        &request.db_generation,
                    )?;
                    Ok(json!({
                        "v": PROTOCOL_VERSION,
                        "ok": true,
                        "scope": "project",
                        "project_id": result.project_id,
                        "revision": result.revision,
                        "source": result.source,
                        "target": result.target,
                    }))
                }
                _ => Err(CliError::Protocol("invalid_request")),
            }
        }
        MemoryCommand::Dictionary { command } => dictionary_command(cli, command),
        MemoryCommand::Project { command } => project_command(cli, command),
        MemoryCommand::Confirm => {
            let request: ConfirmRequestJson = parse_protocol_stdin()?;
            let action = match request.action.as_str() {
                "add" => {
                    let source = request
                        .source
                        .ok_or(CliError::Protocol("invalid_request"))?;
                    let target = request
                        .target
                        .ok_or(CliError::Protocol("invalid_request"))?;
                    ConfirmAction::Add {
                        source,
                        target,
                        state: request.state.unwrap_or_else(|| STATE_ACTIVE.to_string()),
                        match_mode: request.match_mode,
                        preview_token: request.preview_token.clone(),
                    }
                }
                "approve" => ConfirmAction::Approve {
                    rule_id: request
                        .rule_id
                        .ok_or(CliError::Protocol("invalid_request"))?,
                    expected_revision: request
                        .expected_revision
                        .ok_or(CliError::Protocol("invalid_request"))?,
                    expected_source: request
                        .expected_source
                        .ok_or(CliError::Protocol("invalid_request"))?,
                    expected_target: request
                        .expected_target
                        .ok_or(CliError::Protocol("invalid_request"))?,
                    match_mode: request.match_mode,
                    preview_token: request.preview_token,
                },
                _ => return Err(CliError::Protocol("invalid_request")),
            };
            let related_rules: Vec<RuleRevisionRef> = request.related_rules;
            let store = open_write_store(cli)?;
            let rule = store.confirm_suggestion_scoped(
                &ConfirmRequest {
                    db_generation: request.db_generation,
                    action,
                    confirm_conflict: request.confirm_conflict,
                    related_rules,
                },
                request.project_id.as_deref(),
                request.project_revision,
                request.scope.as_deref(),
            )?;
            Ok(rule_response(rule))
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

fn dictionary_command(cli: &Cli, command: &DictionaryCommand) -> Result<Value, CliError> {
    match command {
        DictionaryCommand::Import {
            input,
            format,
            name,
            scope,
            project_id,
            source,
            license,
            source_type,
            apply,
            preview_token,
        } => crate::dictionary::dictionary_import_command(
            cli.data_dir.clone(),
            &crate::dictionary::DictionaryImportArgs {
                input: input.clone(),
                format: format.clone(),
                name: name.clone(),
                scope: scope.clone(),
                project_id: project_id.clone(),
                source: source.clone(),
                license: license.clone(),
                source_type: source_type.clone(),
                apply: *apply,
                preview_token: preview_token.clone(),
            },
        ),
        DictionaryCommand::List { scope, project_id } => {
            crate::dictionary::dictionary_list_command(
                cli.data_dir.clone(),
                scope,
                project_id.as_deref(),
            )
        }
        DictionaryCommand::Show {
            name,
            scope,
            project_id,
            version,
        } => crate::dictionary::dictionary_show_command(
            cli.data_dir.clone(),
            scope,
            project_id.as_deref(),
            name,
            *version,
        ),
        DictionaryCommand::Enable {
            name,
            scope,
            project_id,
            expected_revision,
        } => crate::dictionary::dictionary_mutation_command(
            cli.data_dir.clone(),
            "enable",
            scope,
            project_id.as_deref(),
            name,
            *expected_revision,
            None,
            None,
            None,
            false,
        ),
        DictionaryCommand::Disable {
            name,
            scope,
            project_id,
            expected_revision,
        } => crate::dictionary::dictionary_mutation_command(
            cli.data_dir.clone(),
            "disable",
            scope,
            project_id.as_deref(),
            name,
            *expected_revision,
            None,
            None,
            None,
            false,
        ),
        DictionaryCommand::Rollback {
            name,
            scope,
            project_id,
            expected_revision,
            to_version,
        } => crate::dictionary::dictionary_mutation_command(
            cli.data_dir.clone(),
            "rollback",
            scope,
            project_id.as_deref(),
            name,
            *expected_revision,
            *to_version,
            None,
            None,
            false,
        ),
        DictionaryCommand::Delete {
            name,
            scope,
            project_id,
            expected_revision,
            yes,
        } => crate::dictionary::dictionary_mutation_command(
            cli.data_dir.clone(),
            "delete",
            scope,
            project_id.as_deref(),
            name,
            *expected_revision,
            None,
            None,
            None,
            *yes,
        ),
        DictionaryCommand::AllowExport {
            name,
            scope,
            project_id,
            expected_revision,
            target,
            version,
        } => crate::dictionary::dictionary_mutation_command(
            cli.data_dir.clone(),
            "allow-export",
            scope,
            project_id.as_deref(),
            name,
            *expected_revision,
            None,
            Some(target.as_str()),
            *version,
            false,
        ),
        DictionaryCommand::RevokeExport {
            name,
            scope,
            project_id,
            expected_revision,
            target,
            version,
        } => crate::dictionary::dictionary_mutation_command(
            cli.data_dir.clone(),
            "revoke-export",
            scope,
            project_id.as_deref(),
            name,
            *expected_revision,
            None,
            Some(target.as_str()),
            *version,
            false,
        ),
    }
}

fn project_command(cli: &Cli, command: &ProjectCommand) -> Result<Value, CliError> {
    match command {
        ProjectCommand::Preview => crate::documents::preview_command(false),
        ProjectCommand::Refresh => crate::documents::preview_command(true),
        ProjectCommand::Pin => crate::documents::pin_command(),
        ProjectCommand::Forget => crate::documents::forget_command(),
        ProjectCommand::Import => {
            let request: ProjectImportRequestJson = parse_protocol_stdin()?;
            let store = open_write_store(cli)?;
            let result = store.project_import(
                &request.project_id,
                request.project_revision,
                &request.db_generation,
                &request.pack,
            )?;
            let mut value =
                serde_json::to_value(result).map_err(|_| CliError::Protocol("internal_error"))?;
            if let Value::Object(map) = &mut value {
                map.insert("v".to_string(), json!(PROTOCOL_VERSION));
                map.insert("ok".to_string(), json!(true));
            }
            Ok(value)
        }
        ProjectCommand::Enable | ProjectCommand::Disable => {
            let request: ProjectToggleRequestJson = parse_protocol_stdin()?;
            let enabled = matches!(command, ProjectCommand::Enable);
            let store = open_write_store(cli)?;
            let result = store.project_set_enabled(
                &request.project_id,
                request.pack_id.as_deref(),
                enabled,
                request.project_revision,
                &request.db_generation,
            )?;
            let mut value =
                serde_json::to_value(result).map_err(|_| CliError::Protocol("internal_error"))?;
            if let Value::Object(map) = &mut value {
                map.insert("v".to_string(), json!(PROTOCOL_VERSION));
                map.insert("ok".to_string(), json!(true));
            }
            Ok(value)
        }
        ProjectCommand::Rollback => {
            let request: ProjectRollbackRequestJson = parse_protocol_stdin()?;
            let store = open_write_store(cli)?;
            let result = store.project_rollback(
                &request.project_id,
                &request.pack_id,
                request.to_version,
                request.project_revision,
                &request.db_generation,
            )?;
            let mut value =
                serde_json::to_value(result).map_err(|_| CliError::Protocol("internal_error"))?;
            if let Value::Object(map) = &mut value {
                map.insert("v".to_string(), json!(PROTOCOL_VERSION));
                map.insert("ok".to_string(), json!(true));
            }
            Ok(value)
        }
        ProjectCommand::Save => {
            let request: ProjectSaveRequestJson = parse_protocol_stdin()?;
            let store = open_write_store(cli)?;
            let result = store.project_save_term(
                &request.project_id,
                &request.source,
                &request.target,
                request.state.as_deref(),
                request.project_revision,
                &request.db_generation,
            )?;
            let mut value =
                serde_json::to_value(result).map_err(|_| CliError::Protocol("internal_error"))?;
            if let Value::Object(map) = &mut value {
                map.insert("v".to_string(), json!(PROTOCOL_VERSION));
                map.insert("ok".to_string(), json!(true));
            }
            Ok(value)
        }
        ProjectCommand::Unreject => {
            let request: ProjectPairRequestJson = parse_protocol_stdin()?;
            let store = open_write_store(cli)?;
            let result = store.project_unreject(
                &request.project_id,
                &request.source,
                &request.target,
                request.project_revision,
                &request.db_generation,
            )?;
            let mut value =
                serde_json::to_value(result).map_err(|_| CliError::Protocol("internal_error"))?;
            if let Value::Object(map) = &mut value {
                map.insert("v".to_string(), json!(PROTOCOL_VERSION));
                map.insert("ok".to_string(), json!(true));
            }
            Ok(value)
        }
        ProjectCommand::AllowExport => {
            let request: ProjectAllowExportRequestJson = parse_protocol_stdin()?;
            let store = open_write_store(cli)?;
            let result = store.project_allow_export(
                &request.project_id,
                &request.target,
                &request.source,
                request.pack_id.as_deref(),
                request.pack_version,
                request.project_revision,
                &request.db_generation,
            )?;
            let mut value =
                serde_json::to_value(result).map_err(|_| CliError::Protocol("internal_error"))?;
            if let Value::Object(map) = &mut value {
                map.insert("v".to_string(), json!(PROTOCOL_VERSION));
                map.insert("ok".to_string(), json!(true));
            }
            Ok(value)
        }
    }
}
