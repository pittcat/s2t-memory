pub mod db;
pub mod dictionary;
pub mod error;
pub mod experiment;
pub mod match_preview;
pub mod migration;
pub mod project;
pub mod repository;

pub use db::{
    date_cutoff, db_path_in, env_clock, env_generation_override, format_date, format_time, init,
    open_readonly, open_store, open_store_without_cleanup, parse_time, resolve_data_dir,
    write_private_file, InitResult, DB_FILE_NAME,
};
pub use dictionary::{
    validate_dictionary_name, DictionaryApplyResult, DictionaryDetail, DictionaryDiffItem,
    DictionaryHotwordExport, DictionaryImportInput, DictionaryIndexEntryInput, DictionaryIndexRow,
    DictionaryIssue, DictionaryMutationResult, DictionaryPreview, DictionarySnapshot,
    DictionarySummary, DictionaryTermInput, DictionaryTermRecord, DictionaryVersionRecord,
    DICTIONARY_FORMAT_VERSION, DICTIONARY_INDEX_VERSION, DICTIONARY_KIND, MAX_DICTIONARY_ENTRIES,
};
pub use error::StorageError;
pub use experiment::{
    CategoryEvaluation, CategoryQualification, EvaluateReport, ExcludedBreakdown, ExplainPair,
    ExplainReport, ExplainRule, FeedbackTotals, ObservationRecord, ObservationTotals,
    ObservationsReport, PolicyChange, PolicyState, RuleCounts, StatsReport, StrategyEvaluation,
    WindowInfo, MODE_AUTO, MODE_LEGACY, MODE_SHADOW,
};
pub use match_preview::{
    ModeAppliedEntry, ModeApplyReport, ModeConflictEntry, ModeManifest, ModeManifestEntry,
    ModeSkippedEntry, PreviewSide, RuleConflict, RulePreviewReport, SampleDiffDetail, SampleInput,
    SampleReplaySummary, SplitApplyReport, SplitBlocker, SplitDescriptor, SplitPreviewReport,
    SplitRuleSide, SPLIT_OP_EXPAND, SPLIT_OP_RESTORE,
};
pub use memory_core::MatchMode;
pub use project::{
    validate_project_id, validate_project_pack, ExperienceSnapshot, ProjectInfo,
    ProjectMutationResult, ProjectPackInput, ProjectPackRecord, ProjectRejectResult,
    ProjectSnapshot, ProjectTermInput, ProjectTermRecord, PROJECT_PACK_FORMAT_VERSION,
};
pub use repository::{
    ApproveBatchItem, CleanupReport, ConfirmAction, ConfirmRequest, CsvImportPreview,
    ExportDocument, ExportRule, FeedbackEventCounts, HotwordExport, ImportIssue, ImportReport,
    LearnOptions, LearnOutcome, LearnRequest, LearnRuleSuggestion, LearnSegment,
    LearnSplitSuggestion, MemorySnapshot, ReadOnlyStore, ReviewAlias, ReviewConflict,
    ReviewTermGroup, RuleRecord, RuleRevisionRef, SnapshotRule, Store, SuggestionAlias,
    SuggestionSnapshot, EXPORT_KIND, ORIGIN_IMPORTED, ORIGIN_LEARNED, ORIGIN_MANUAL,
    SCOPE_PERSONAL, STATE_ACTIVE, STATE_DISABLED, STATE_PAUSED, STATE_PENDING, STATE_REJECTED,
};
