use std::io::Read;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use memory_core::model::PROTOCOL_VERSION;
use memory_core::{AppliedRef, CoreError, MatchMode};
use memory_storage::{
    LearnSegment, ProjectPackInput, RuleRevisionRef, SplitDescriptor, StorageError,
};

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

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalyzeExperience {
    #[serde(default = "default_true")]
    pub learning_guard: bool,
}

impl Default for AnalyzeExperience {
    fn default() -> Self {
        Self {
            learning_guard: true,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearnExperience {
    #[serde(default = "default_true")]
    pub learning_guard: bool,
    #[serde(default = "default_true")]
    pub project_enabled: bool,
    #[serde(default)]
    pub project_id: Option<String>,
}

impl Default for LearnExperience {
    fn default() -> Self {
        Self {
            learning_guard: true,
            project_enabled: true,
            project_id: None,
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct DocumentTermJson {
    pub target: String,
    #[serde(default)]
    pub alias: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SessionTermJson {
    pub source: String,
    pub target: String,
    pub age_seconds: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectExperience {
    #[serde(default = "default_true")]
    pub context_v2: bool,
    #[serde(default = "default_true")]
    pub aliases_v2: bool,
    #[serde(default = "default_true")]
    pub technical: bool,
    #[serde(default = "default_true")]
    pub project_enabled: bool,
    #[serde(default = "default_true")]
    pub document_enabled: bool,
    #[serde(default = "default_true")]
    pub session_enabled: bool,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub project_revision: Option<u64>,
    #[serde(default)]
    pub document_terms: Vec<DocumentTermJson>,
    #[serde(default)]
    pub session_terms: Vec<SessionTermJson>,
    #[serde(default)]
    pub dictionary_diagnostics: bool,
}

impl Default for CorrectExperience {
    fn default() -> Self {
        Self {
            context_v2: true,
            aliases_v2: true,
            technical: true,
            project_enabled: true,
            document_enabled: true,
            session_enabled: true,
            project_id: None,
            project_revision: None,
            document_terms: Vec::new(),
            session_terms: Vec::new(),
            dictionary_diagnostics: false,
        }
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
    #[serde(default)]
    pub experience: AnalyzeExperience,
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
    #[serde(default)]
    pub experience: CorrectExperience,
    #[serde(default)]
    pub diagnostics: bool,
}

#[derive(Debug, Deserialize)]
pub struct FormatRequest {
    #[allow(dead_code)]
    pub v: u32,
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct ApproveBatchItem {
    pub id: String,
    pub expected_revision: u64,
    #[serde(default)]
    pub match_mode: Option<MatchMode>,
    #[serde(default)]
    pub preview_token: Option<String>,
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
    #[serde(default)]
    pub experience: LearnExperience,
}

#[derive(Debug, Deserialize)]
pub struct RejectSuggestionRequest {
    #[allow(dead_code)]
    pub v: u32,
    pub db_generation: String,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub project_revision: Option<u64>,
    #[serde(default)]
    pub related_rules: Vec<RuleRevisionRef>,
}

#[derive(Debug, Deserialize)]
pub struct ProjectImportRequestJson {
    #[allow(dead_code)]
    pub v: u32,
    pub db_generation: String,
    pub project_id: String,
    #[serde(default)]
    pub project_revision: u64,
    pub pack: ProjectPackInput,
}

#[derive(Debug, Deserialize)]
pub struct ProjectToggleRequestJson {
    #[allow(dead_code)]
    pub v: u32,
    pub db_generation: String,
    pub project_id: String,
    pub project_revision: u64,
    #[serde(default)]
    pub pack_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ProjectRollbackRequestJson {
    #[allow(dead_code)]
    pub v: u32,
    pub db_generation: String,
    pub project_id: String,
    pub project_revision: u64,
    pub pack_id: String,
    #[serde(default)]
    pub to_version: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct ProjectSaveRequestJson {
    #[allow(dead_code)]
    pub v: u32,
    pub db_generation: String,
    pub project_id: String,
    pub project_revision: u64,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub state: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ProjectPairRequestJson {
    #[allow(dead_code)]
    pub v: u32,
    pub db_generation: String,
    pub project_id: String,
    pub project_revision: u64,
    pub source: String,
    pub target: String,
}

#[derive(Debug, Deserialize)]
pub struct ProjectAllowExportRequestJson {
    #[allow(dead_code)]
    pub v: u32,
    pub db_generation: String,
    pub project_id: String,
    pub project_revision: u64,
    pub target: String,
    pub source: String,
    #[serde(default)]
    pub pack_id: Option<String>,
    #[serde(default)]
    pub pack_version: Option<u64>,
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
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub project_revision: Option<u64>,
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
    #[serde(default)]
    pub match_mode: Option<MatchMode>,
    #[serde(default)]
    pub preview_token: Option<String>,
}

pub fn validate_correct_experience(exp: &CorrectExperience) -> Result<(), CliError> {
    if exp.document_terms.len() > 32 || exp.session_terms.len() > 64 {
        return Err(CliError::Protocol("invalid_request"));
    }
    for term in &exp.document_terms {
        validate_term_field(&term.target)?;
        if let Some(alias) = &term.alias {
            validate_term_field(alias)?;
            if alias == &term.target {
                return Err(CliError::Protocol("invalid_request"));
            }
        }
    }
    for term in &exp.session_terms {
        validate_term_field(&term.source)?;
        validate_term_field(&term.target)?;
        if term.source == term.target {
            return Err(CliError::Protocol("invalid_request"));
        }
    }
    if let Some(project_id) = &exp.project_id {
        memory_storage::validate_project_id(project_id)
            .map_err(|_| CliError::Protocol("invalid_request"))?;
    }
    Ok(())
}

pub fn validate_learn_experience(exp: &LearnExperience) -> Result<(), CliError> {
    if let Some(project_id) = &exp.project_id {
        memory_storage::validate_project_id(project_id)
            .map_err(|_| CliError::Protocol("invalid_request"))?;
    }
    Ok(())
}

fn validate_term_field(value: &str) -> Result<(), CliError> {
    if value.is_empty()
        || value.len() > 256
        || value.trim() != value
        || value.chars().any(|c| c.is_control())
    {
        return Err(CliError::Protocol("invalid_request"));
    }
    Ok(())
}

pub fn parse_split_descriptor(raw: &str) -> Result<SplitDescriptor, CliError> {
    let descriptor: SplitDescriptor =
        serde_json::from_str(raw).map_err(|_| CliError::Protocol("invalid_request"))?;
    if descriptor.rule_id.trim().is_empty()
        || descriptor.source.trim().is_empty()
        || descriptor.target.trim().is_empty()
    {
        return Err(CliError::Protocol("invalid_request"));
    }
    Ok(descriptor)
}
