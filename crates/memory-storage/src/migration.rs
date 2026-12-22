use rusqlite::Transaction;

use crate::db::map_sqlite_error;
use crate::error::StorageError;

pub const CURRENT_SCHEMA_VERSION: i64 = 6;

const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/0001_init.sql")),
    (2, include_str!("../migrations/0002_learning.sql")),
    (3, include_str!("../migrations/0003_feedback.sql")),
    (4, include_str!("../migrations/0004_projects.sql")),
    (5, include_str!("../migrations/0005_dictionaries.sql")),
    (6, include_str!("../migrations/0006_match_mode.sql")),
];

/// Apply each pending migration inside the caller's immediate transaction.
/// The caller holds the database write lock across the version check, backup
/// and all migrations, so concurrent starts serialize and failure restores the
/// original schema version atomically.
pub fn migrate_in_transaction(
    tx: &Transaction<'_>,
    from: i64,
    to: i64,
) -> Result<(), StorageError> {
    for (version, sql) in MIGRATIONS {
        if *version > from && *version <= to {
            tx.execute_batch(sql)
                .map_err(|e| StorageError::MigrationFailed(map_sqlite_error(e).to_string()))?;
            tx.pragma_update(None, "user_version", *version)
                .map_err(|e| StorageError::MigrationFailed(map_sqlite_error(e).to_string()))?;
        }
    }
    Ok(())
}
