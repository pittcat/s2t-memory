use memory_core::CoreError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database is not initialized")]
    NotInitialized,
    #[error("database schema {found} is newer than supported {supported}")]
    SchemaTooNew { found: i64, supported: i64 },
    #[error("database is corrupt or unreadable: {0}")]
    Corrupt(String),
    #[error("migration failed: {0}")]
    MigrationFailed(String),
    #[error("rule conflict with {existing_id}")]
    Conflict {
        existing_id: String,
        existing_target: String,
    },
    #[error("rule not found")]
    NotFound,
    #[error("duplicate rule")]
    Duplicate,
    #[error("rule revision mismatch for {id}: expected {expected}, actual {actual}")]
    RevisionMismatch {
        id: String,
        expected: u64,
        actual: u64,
    },
    #[error("invalid rule: {0}")]
    InvalidRule(&'static str),
    #[error("invalid request: {0}")]
    InvalidRequest(&'static str),
    #[error("invalid policy mode")]
    InvalidPolicyMode,
    #[error("policy version was not evaluated")]
    PolicyNotEvaluated,
    #[error("policy version mismatch")]
    PolicyVersionMismatch,
    #[error("confirmation required")]
    ConfirmationRequired,
    #[error("stale database generation")]
    StaleGeneration,
    #[error("stale suggestion")]
    StaleSuggestion,
    #[error("preview required")]
    PreviewRequired,
    #[error("rule pair or source is suppressed")]
    Suppressed,
    #[error("invalid timestamp")]
    InvalidTime,
    #[error("invalid export: {0}")]
    InvalidExport(&'static str),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("fault injected: {0}")]
    FaultInjected(&'static str),
    #[error("core error: {0}")]
    Core(#[from] CoreError),
}

impl StorageError {
    pub fn code(&self) -> &'static str {
        match self {
            StorageError::NotInitialized => "not_ready",
            StorageError::SchemaTooNew { .. } => "schema_too_new",
            StorageError::Corrupt(_) => "db_corrupt",
            StorageError::MigrationFailed(_) => "migration_failed",
            StorageError::Conflict { .. } => "conflict",
            StorageError::NotFound => "not_found",
            StorageError::Duplicate => "duplicate",
            StorageError::RevisionMismatch { .. } => "revision_mismatch",
            StorageError::InvalidRule(_) => "invalid_rule",
            StorageError::InvalidRequest(_) => "invalid_request",
            StorageError::InvalidPolicyMode => "invalid_policy_mode",
            StorageError::PolicyNotEvaluated => "policy_not_evaluated",
            StorageError::PolicyVersionMismatch => "policy_version_mismatch",
            StorageError::ConfirmationRequired => "confirmation_required",
            StorageError::StaleGeneration => "stale_generation",
            StorageError::StaleSuggestion => "stale_suggestion",
            StorageError::PreviewRequired => "preview_required",
            StorageError::Suppressed => "suppressed",
            StorageError::InvalidTime => "invalid_time",
            StorageError::InvalidExport(_) => "invalid_export",
            StorageError::Io(_) => "io_error",
            StorageError::Sqlite(_) => "db_error",
            StorageError::FaultInjected(_) => "fault_injected",
            StorageError::Core(e) => e.code(),
        }
    }
}
