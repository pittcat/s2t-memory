mod packs;

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use crate::packs::{
    default_pack_root, install_pack, list_packs, remove_pack, set_pack_enabled, PackError,
};

#[derive(Debug, Parser)]
#[command(
    name = "memory-suggest",
    version = env!("CARGO_PKG_VERSION"),
    about = "Independent experiment tool for suggest-only terminology inference and dictionary packs"
)]
struct Cli {
    /// Directory for standalone dictionary packs (never the personal memory DB)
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

fn emit_error(code: &str, detail: Option<&str>) {
    let payload = match detail {
        Some(detail) => json!({"v": 1, "error": {"code": code, "message": detail}}),
        None => json!({"v": 1, "error": {"code": code}}),
    };
    println!("{}", serde_json::to_string(&payload).unwrap_or_default());
    eprintln!("memory-suggest: {code}");
}

fn run(cli: &Cli) -> Result<Value, PackError> {
    let root = cli.packs_dir.clone().unwrap_or_else(default_pack_root);
    match &cli.command {
        Command::Packs { command } => match command {
            PacksCommand::Install { pack } => {
                let meta = install_pack(&root, pack)?;
                Ok(json!({"v": 1, "ok": true, "pack": meta}))
            }
            PacksCommand::List => {
                let packs = list_packs(&root)?;
                Ok(json!({"v": 1, "ok": true, "packs": packs}))
            }
            PacksCommand::Disable { name } => {
                let meta = set_pack_enabled(&root, name, false)?;
                Ok(json!({"v": 1, "ok": true, "pack": meta}))
            }
            PacksCommand::Enable { name } => {
                let meta = set_pack_enabled(&root, name, true)?;
                Ok(json!({"v": 1, "ok": true, "pack": meta}))
            }
            PacksCommand::Remove { name } => {
                let meta = remove_pack(&root, name)?;
                Ok(json!({"v": 1, "ok": true, "removed": meta}))
            }
        },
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
            emit_error(err.code, Some(&err.to_string()));
            std::process::exit(2);
        }
    }
}
