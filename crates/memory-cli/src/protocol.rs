use std::io::Read;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use memory_core::model::PROTOCOL_VERSION;
use memory_core::{AppliedRef, CoreError};
use memory_storage::{LearnSegment, RuleRevisionRef, StorageError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    #[default]
    Suggest,
    Protect,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Suggest => "suggest",
            Self::Protect => "protect",
        }
    }

    pub fn enhancement_requested(self) -> bool {
        !matches!(self, Self::Off)
    }
}

#[derive(Debug)]
pub enum CliError {
    Protocol(&'static str),
    Core(CoreError),
    Storage(StorageError),
    Io,
}

impl CliError {
    pub fn code(&self) -> &'static str {
        match self {
            CliError::Protocol(code) => code,
            CliError::Core(err) => err.code(),
            CliError::Storage(err) => err.code(),
            CliError::Io => "io_error",
        }
    }
}

impl From<CoreError> for CliError {
    fn from(value: CoreError) -> Self {
        CliError::Core(value)
    }
}

impl From<StorageError> for CliError {
    fn from(value: StorageError) -> Self {
        CliError::Storage(value)
    }
}

impl From<std::io::Error> for CliError {
    fn from(_: std::io::Error) -> Self {
        CliError::Io
    }
}

#[derive(Debug, Deserialize)]
pub struct AnalyzeRequest {
    #[allow(dead_code)]
    pub v: u32,
    #[serde(default)]
    pub mode: Mode,
    pub before: String,
    pub after: String,
    #[serde(default)]
    pub applied: Vec<AppliedRef>,
}

#[derive(Debug, Deserialize)]
pub struct CorrectRequest {
    #[allow(dead_code)]
    pub v: u32,
    #[serde(default)]
    pub mode: Mode,
    pub text: String,
    #[serde(default)]
    pub observe: bool,
}

#[derive(Debug, Deserialize)]
pub struct ApproveBatchItem {
    pub id: String,
    pub expected_revision: u64,
}

#[derive(Debug, Deserialize)]
pub struct ApproveBatchRequest {
    #[allow(dead_code)]
    pub v: u32,
    #[serde(default)]
    pub confirm_conflict: bool,
    pub items: Vec<ApproveBatchItem>,
}

#[derive(Debug, Deserialize)]
pub struct LearnRequestJson {
    #[allow(dead_code)]
    pub v: u32,
    #[serde(default)]
    pub mode: Mode,
    pub event_id: String,
    pub created_at: String,
    pub utterance_id: String,
    pub db_generation: String,
    pub segments: Vec<LearnSegment>,
}

pub fn read_stdin_value() -> Result<Value, CliError> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|_| CliError::Io)?;
    let text = String::from_utf8(bytes).map_err(|_| CliError::Protocol("invalid_utf8"))?;
    serde_json::from_str::<Value>(&text).map_err(|_| CliError::Protocol("invalid_json"))
}

pub fn check_version(value: &Value) -> Result<(), CliError> {
    match value.get("v").and_then(|v| v.as_u64()) {
        Some(v) if v == u64::from(PROTOCOL_VERSION) => Ok(()),
        _ => Err(CliError::Protocol("version_mismatch")),
    }
}

pub fn parse_request<T: DeserializeOwned>(value: Value) -> Result<T, CliError> {
    serde_json::from_value(value).map_err(|_| CliError::Protocol("invalid_request"))
}

pub fn parse_protocol_stdin<T: DeserializeOwned>() -> Result<T, CliError> {
    let value = read_stdin_value()?;
    check_version(&value)?;
    parse_request(value)
}

#[derive(Debug, Deserialize)]
pub struct ConfirmRequestJson {
    #[allow(dead_code)]
    pub v: u32,
    pub db_generation: String,
    pub action: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub rule_id: Option<String>,
    #[serde(default)]
    pub expected_revision: Option<u64>,
    #[serde(default)]
    pub expected_source: Option<String>,
    #[serde(default)]
    pub expected_target: Option<String>,
    #[serde(default)]
    pub confirm_conflict: bool,
    #[serde(default)]
    pub related_rules: Vec<RuleRevisionRef>,
}
