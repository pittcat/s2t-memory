mod lexicon;
mod packs;
mod phones;
mod pipeline;

use std::io::Read;
use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use crate::packs::{
    default_pack_root, install_pack, list_packs, load_enabled_packs, remove_pack, set_pack_enabled,
    DictionaryPack, PackError, PackMeta,
};
use crate::pipeline::{suggest, SuggestConfig};
use memory_storage::SuggestionSnapshot;

#[derive(Debug, Parser)]
#[command(
    name = "memory-suggest",
    version = env!("CARGO_PKG_VERSION"),
    about = "Independent experiment tool for suggest-only terminology inference and dictionary packs"
)]
struct Cli {
    /// Explicit directory for standalone dictionary packs (never the personal memory DB).
    /// Suggest/replay only read packs when this flag is provided.
    #[arg(long, global = true, value_name = "PATH")]
    packs_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Manage local sourced dictionary packs
    Packs {
        #[command(subcommand)]
        command: PacksCommand,
    },
    /// Suggest up to three candidate terms for unfamiliar spellings (read-only)
    Suggest {
        /// Personal memory data dir; omitted means no personal snapshot
        #[arg(long)]
        data_dir: Option<PathBuf>,
        #[arg(long)]
        disable_alias: bool,
        #[arg(long)]
        disable_variants: bool,
        #[arg(long)]
        disable_phonetic: bool,
        #[arg(long)]
        disable_context: bool,
    },
    /// Replay synthetic text cases through the suggestion pipeline (read-only)
    Replay {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        data_dir: Option<PathBuf>,
        #[arg(long)]
        disable_alias: bool,
        #[arg(long)]
        disable_variants: bool,
        #[arg(long)]
        disable_phonetic: bool,
        #[arg(long)]
        disable_context: bool,
    },
}

#[derive(Debug, Subcommand)]
enum PacksCommand {
    /// Validate and atomically install a local JSON pack
    Install {
        #[arg(long)]
        pack: PathBuf,
    },
    /// List installed packs and metadata
    List,
    /// Disable a pack without deleting it
    Disable { name: String },
    /// Enable an installed pack
    Enable { name: String },
    /// Remove a pack and its installed files
    Remove { name: String },
}

#[derive(Debug)]
struct CliError {
    code: &'static str,
    detail: Option<String>,
}

impl CliError {
    fn new(code: &'static str) -> Self {
        Self { code, detail: None }
    }
    fn storage(err: memory_storage::StorageError) -> Self {
        Self {
            code: err.code(),
            detail: None,
        }
    }
}

impl From<PackError> for CliError {
    fn from(err: PackError) -> Self {
        Self {
            code: err.code,
            detail: Some(err.to_string()),
        }
    }
}

fn emit_error(code: &str, detail: Option<&str>) {
    let payload = match detail {
        Some(detail) => json!({"v": 1, "error": {"code": code, "message": detail}}),
        None => json!({"v": 1, "error": {"code": code}}),
    };
    println!("{}", serde_json::to_string(&payload).unwrap_or_default());
    eprintln!("memory-suggest: {code}");
}

fn load_personal_snapshot(data_dir: Option<&Path>) -> Result<Option<SuggestionSnapshot>, CliError> {
    let Some(dir) = data_dir else {
        return Ok(None);
    };
    let store = memory_storage::open_readonly(dir).map_err(CliError::storage)?;
    let Some(store) = store else {
        return Err(CliError::new("not_ready"));
    };
    let snapshot = store.suggestion_snapshot().map_err(CliError::storage)?;
    Ok(Some(snapshot))
}

fn load_inference_packs(cli: &Cli) -> Result<Vec<(DictionaryPack, PackMeta)>, CliError> {
    match &cli.packs_dir {
        Some(root) => Ok(load_enabled_packs(root)?),
        None => Ok(Vec::new()),
    }
}

fn config_from_flags(
    disable_alias: bool,
    disable_variants: bool,
    disable_phonetic: bool,
    disable_context: bool,
) -> SuggestConfig {
    SuggestConfig {
        enable_alias: !disable_alias,
        enable_variants: !disable_variants,
        enable_phonetic: !disable_phonetic,
        enable_context: !disable_context,
    }
}

fn run_packs(root: &Path, command: &PacksCommand) -> Result<Value, CliError> {
    match command {
        PacksCommand::Install { pack } => {
            let meta = install_pack(root, pack)?;
            Ok(json!({"v": 1, "ok": true, "pack": meta}))
        }
        PacksCommand::List => {
            let packs = list_packs(root)?;
            Ok(json!({"v": 1, "ok": true, "packs": packs}))
        }
        PacksCommand::Disable { name } => {
            let meta = set_pack_enabled(root, name, false)?;
            Ok(json!({"v": 1, "ok": true, "pack": meta}))
        }
        PacksCommand::Enable { name } => {
            let meta = set_pack_enabled(root, name, true)?;
            Ok(json!({"v": 1, "ok": true, "pack": meta}))
        }
        PacksCommand::Remove { name } => {
            let meta = remove_pack(root, name)?;
            Ok(json!({"v": 1, "ok": true, "removed": meta}))
        }
    }
}

fn read_stdin_value() -> Result<Value, CliError> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|_| CliError::new("io_error"))?;
    let text = String::from_utf8(bytes).map_err(|_| CliError::new("invalid_utf8"))?;
    serde_json::from_str(&text).map_err(|_| CliError::new("invalid_json"))
}

fn run(cli: &Cli) -> Result<Value, CliError> {
    match &cli.command {
        Command::Packs { command } => {
            let root = cli.packs_dir.clone().unwrap_or_else(default_pack_root);
            run_packs(&root, command)
        }
        Command::Suggest {
            data_dir,
            disable_alias,
            disable_variants,
            disable_phonetic,
            disable_context,
        } => {
            let value = read_stdin_value()?;
            if value.get("v").and_then(Value::as_u64) != Some(1) {
                return Err(CliError::new("version_mismatch"));
            }
            let text = value
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| CliError::new("invalid_request"))?
                .to_string();
            let snapshot = load_personal_snapshot(data_dir.as_deref())?;
            let enabled_packs = load_inference_packs(cli)?;
            let config = config_from_flags(
                *disable_alias,
                *disable_variants,
                *disable_phonetic,
                *disable_context,
            );
            let output = suggest(&text, snapshot.as_ref(), &enabled_packs, &config);
            serde_json::to_value(output).map_err(|_| CliError::new("internal_error"))
        }
        Command::Replay {
            input,
            data_dir,
            disable_alias,
            disable_variants,
            disable_phonetic,
            disable_context,
        } => {
            let bytes = std::fs::read(input).map_err(|_| CliError::new("io_error"))?;
            let value: Value =
                serde_json::from_slice(&bytes).map_err(|_| CliError::new("invalid_request"))?;
            if value.get("v").and_then(Value::as_u64) != Some(1) {
                return Err(CliError::new("version_mismatch"));
            }
            let cases = value
                .get("cases")
                .and_then(Value::as_array)
                .ok_or_else(|| CliError::new("invalid_request"))?;
            let snapshot = load_personal_snapshot(data_dir.as_deref())?;
            let enabled_packs = load_inference_packs(cli)?;
            let config = config_from_flags(
                *disable_alias,
                *disable_variants,
                *disable_phonetic,
                *disable_context,
            );
            let mut results = Vec::new();
            for (index, case) in cases.iter().enumerate() {
                let (id, text) = match case {
                    Value::Object(map) => {
                        let text = map
                            .get("text")
                            .and_then(Value::as_str)
                            .ok_or_else(|| CliError::new("invalid_request"))?
                            .to_string();
                        let id = map
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("case-{index}"));
                        (id, text)
                    }
                    Value::String(text) => (format!("case-{index}"), text.clone()),
                    _ => return Err(CliError::new("invalid_request")),
                };
                let output = suggest(&text, snapshot.as_ref(), &enabled_packs, &config);
                results.push(json!({
                    "id": id,
                    "text": text,
                    "suggestions": output.suggestions,
                    "abstentions": output.abstentions,
                }));
            }
            Ok(json!({"v": 1, "results": results}))
        }
    }
}

fn main() {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            use clap::error::ErrorKind;
            match err.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                    let _ = err.print();
                    std::process::exit(0);
                }
                _ => {
                    emit_error("bad_arguments", None);
                    std::process::exit(2);
                }
            }
        }
    };
    match run(&cli) {
        Ok(value) => {
            println!("{}", serde_json::to_string(&value).unwrap_or_default());
        }
        Err(err) => {
            // Entry bodies are never included in errors.
            emit_error(err.code, err.detail.as_deref());
            std::process::exit(2);
        }
    }
}
