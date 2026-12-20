use rusqlite::Connection;

use crate::db::map_sqlite_error;
use crate::error::StorageError;

pub const CURRENT_SCHEMA_VERSION: i64 = 3;

const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/0001_init.sql")),
    (2, include_str!("../migrations/0002_learning.sql")),
    (3, include_str!("../migrations/0003_feedback.sql")),
];

/// Apply each pending migration inside its own transaction. On failure the
/// failing migration is rolled back and the original schema version remains.
pub fn migrate(conn: &mut Connection, from: i64, to: i64) -> Result<(), StorageError> {
    for (version, sql) in MIGRATIONS {
        if *version > from && *version <= to {
            let tx = conn
                .transaction()
                .map_err(|e| StorageError::MigrationFailed(map_sqlite_error(e).to_string()))?;
            tx.execute_batch(sql)
                .map_err(|e| StorageError::MigrationFailed(map_sqlite_error(e).to_string()))?;
            tx.pragma_update(None, "user_version", *version)
                .map_err(|e| StorageError::MigrationFailed(map_sqlite_error(e).to_string()))?;
            tx.commit()
                .map_err(|e| StorageError::MigrationFailed(map_sqlite_error(e).to_string()))?;
        }
    }
    Ok(())
}
