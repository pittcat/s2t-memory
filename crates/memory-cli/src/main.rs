mod commands;
mod dictionary;
mod documents;
mod format;
mod nlp;
mod protocol;

use clap::FromArgMatches;
use serde_json::json;

use memory_core::model::PROTOCOL_VERSION;

use crate::commands::{Cli, Command};
use crate::protocol::CliError;

fn emit_error(code: &str) {
    let payload = json!({
        "v": PROTOCOL_VERSION,
        "error": { "code": code },
    });
    println!(
        "{}",
        serde_json::to_string(&payload)
            .unwrap_or_else(|_| "{\"v\":1,\"error\":{\"code\":\"internal_error\"}}".to_string())
    );
    eprintln!("s2t-memory: {code}");
}

fn main() {
    let matches = match commands::command().try_get_matches() {
        Ok(matches) => matches,
        Err(err) => {
            use clap::error::ErrorKind;
            match err.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                    let _ = err.print();
                    std::process::exit(0);
                }
                _ => {
                    emit_error("bad_arguments");
                    std::process::exit(2);
                }
            }
        }
    };
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(_) => {
            emit_error("bad_arguments");
            std::process::exit(2);
        }
    };

    let result = commands::run(&cli);
    match result {
        Ok(value) => match serde_json::to_string(&value) {
            Ok(text) => println!("{text}"),
            Err(_) => {
                emit_error("internal_error");
                std::process::exit(2);
            }
        },
        Err(err) => {
            emit_error(err.code());
            std::process::exit(2);
        }
    }
}

#[allow(dead_code)]
fn _assert_error_type(_: CliError, _: Command) {}
