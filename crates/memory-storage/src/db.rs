use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration as StdDuration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime, UtcOffset};

use crate::error::StorageError;
use crate::migration::{self, CURRENT_SCHEMA_VERSION};
use crate::repository::{ReadOnlyStore, Store};

pub const DB_FILE_NAME: &str = "memory.sqlite3";
pub const LOCK_TIMEOUT_MS: u64 = 2000;
pub const ACCEPT_WINDOW_HOURS: i64 = 24;
pub const RETENTION_DAYS: i64 = 30;

#[derive(Debug, Clone)]
pub struct InitResult {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub db_generation: String,
    pub schema_version: i64,
    pub created: bool,
    pub migrated_from: Option<i64>,
}

pub fn resolve_data_dir(explicit: Option<PathBuf>) -> Result<PathBuf, StorageError> {
    if let Some(path) = explicit {
        if path.as_os_str().is_empty() {
            return Err(StorageError::InvalidRequest("empty_data_dir"));
        }
        return Ok(path);
    }
    if let Some(value) = std::env::var_os("S2T_MEMORY_DATA_DIR") {
        if !value.is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or(StorageError::InvalidRequest("missing_home"))?;
    if cfg!(target_os = "macos") {
        Ok(home
            .join("Library")
            .join("Application Support")
            .join("s2t-memory"))
    } else {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            if !xdg.is_empty() {
                return Ok(PathBuf::from(xdg).join("s2t-memory"));
            }
        }
        Ok(home.join(".local").join("share").join("s2t-memory"))
    }
}

pub fn db_path_in(data_dir: &Path) -> PathBuf {
    data_dir.join(DB_FILE_NAME)
}

pub fn parse_time(value: &str) -> Result<OffsetDateTime, StorageError> {
    OffsetDateTime::parse(value, &Rfc3339).map_err(|_| StorageError::InvalidTime)
}

pub fn format_time(value: OffsetDateTime) -> String {
    let value = value.to_offset(UtcOffset::UTC);
    let value = value.replace_nanosecond(0).unwrap_or(value);
    value
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
}

pub fn set_private_dir(path: &Path) -> Result<(), StorageError> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn set_private_file(path: &Path) -> Result<(), StorageError> {
    if path.exists() {
        #[cfg(unix)]
        {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(())
}

fn symlink_rejected() -> StorageError {
    StorageError::Io(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "symlink rejected",
    ))
}

fn reject_symlink(path: &Path) -> Result<(), StorageError> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(symlink_rejected());
        }
    }
    Ok(())
}

fn create_private_temp(parent: &Path, name: &str) -> Result<(PathBuf, fs::File), StorageError> {
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for attempt in 0..32u32 {
        let temp = parent.join(format!(".{name}.tmp-{pid}-{nanos}-{attempt}"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.into()),
        }
    }
    Err(StorageError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "temporary file collision",
    )))
}

pub fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    reject_symlink(path)?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let (temp, mut file) = create_private_temp(parent, name)?;
    let result = (|| -> Result<(), StorageError> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)?;
        set_private_file(path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn create_backup(db_path: &Path, version: i64) -> Result<(), StorageError> {
    let backup_path = db_path.with_file_name(format!("{DB_FILE_NAME}.bak.v{version}"));
    reject_symlink(&backup_path)?;
    // Never delete or overwrite an existing pre-migration backup. A valid
    // same-source-schema backup left by an earlier rolled-back attempt may be
    // reused; any other existing file is preserved and migration refuses.
    if backup_path.exists() {
        let valid_backup = || -> bool {
            let Ok(conn) = Connection::open_with_flags(
                &backup_path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ) else {
                return false;
            };
            conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .map(|found| found == version)
                .unwrap_or(false)
        };
        if valid_backup() {
            return Ok(());
        }
        return Err(StorageError::MigrationFailed("backup_exists".to_string()));
    }
    let parent = db_path.parent().unwrap_or_else(|| Path::new("."));
    let name = backup_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("backup");
    let (temp, mut out) = create_private_temp(parent, name)?;
    let result = (|| -> Result<(), StorageError> {
        let mut input = fs::File::open(db_path)?;
        std::io::copy(&mut input, &mut out)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&temp, &backup_path)?;
        set_private_file(&backup_path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn map_sqlite_error(err: rusqlite::Error) -> StorageError {
    if let rusqlite::Error::SqliteFailure(inner, _) = &err {
        if inner.code == rusqlite::ErrorCode::DatabaseCorrupt
            || inner.code == rusqlite::ErrorCode::NotADatabase
        {
            return StorageError::Corrupt(err.to_string());
        }
    }
    StorageError::Sqlite(err)
}

fn configure_connection(conn: &Connection) -> Result<(), StorageError> {
    conn.busy_timeout(StdDuration::from_millis(LOCK_TIMEOUT_MS))
        .map_err(map_sqlite_error)?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(map_sqlite_error)?;
    Ok(())
}

struct Prepared {
    conn: Connection,
    db_path: PathBuf,
    existed_before: bool,
    old_version: i64,
}

/// Serialize schema checks/migrations and generation initialization across
/// processes by taking an advisory lock on the data directory itself (0700).
/// This prevents concurrent starts from opening SQLite connections before
/// another process's migration commits and caches a stale schema version.
fn lock_data_dir(data_dir: &Path) -> Result<fs::File, StorageError> {
    let dir = fs::File::open(data_dir)?;
    dir.lock()?;
    Ok(dir)
}

fn open_and_migrate(data_dir: &Path, create: bool) -> Result<Prepared, StorageError> {
    let db_path = db_path_in(data_dir);
    let metadata = match fs::symlink_metadata(&db_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(symlink_rejected());
            }
            Some(meta)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };
    let existed_before = metadata.is_some();
    if !existed_before && !create {
        return Err(StorageError::NotInitialized);
    }
    if existed_before
        && metadata
            .as_ref()
            .map(|meta| meta.len() == 0)
            .unwrap_or(false)
        && !create
    {
        // A zero-byte leftover is not a database; a non-init open must not
        // turn it into a store behind the caller's back.
        return Err(StorageError::NotInitialized);
    }
    set_private_dir(data_dir)?;
    if existed_before {
        set_private_file(&db_path)?;
    }
    let existed_nonempty =
        existed_before && fs::metadata(&db_path).map(|m| m.len() > 0).unwrap_or(true);
    let flags = if create {
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
    };
    let mut conn = Connection::open_with_flags(&db_path, flags).map_err(map_sqlite_error)?;
    if create {
        set_private_file(&db_path)?;
    }
    configure_connection(&conn)?;

    // Serialize version check, backup and migrations under one immediate
    // transaction so concurrent starts cannot replay DDL or mislabel backups.
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_sqlite_error)?;
    let version: i64 = tx
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(map_sqlite_error)?;
    if version > CURRENT_SCHEMA_VERSION {
        return Err(StorageError::SchemaTooNew {
            found: version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    if version < CURRENT_SCHEMA_VERSION {
        if existed_nonempty {
            create_backup(&db_path, version)?;
        }
        migration::migrate_in_transaction(&tx, version, CURRENT_SCHEMA_VERSION)?;
        if std::env::var("S2T_MEMORY_FAULT")
            .map(|value| {
                value
                    .split(',')
                    .any(|item| item.trim() == "migration_abort")
            })
            .unwrap_or(false)
        {
            return Err(StorageError::MigrationFailed("fault_injected".to_string()));
        }
    }
    tx.commit().map_err(map_sqlite_error)?;
    if version < CURRENT_SCHEMA_VERSION {
        configure_connection(&conn)?;
    }
    set_private_file(&db_path)?;

    Ok(Prepared {
        conn,
        db_path,
        existed_before,
        old_version: version,
    })
}

pub fn init(
    data_dir: &Path,
    generation_override: Option<&str>,
) -> Result<InitResult, StorageError> {
    set_private_dir(data_dir)?;
    let _lock = lock_data_dir(data_dir)?;
    let prepared = open_and_migrate(data_dir, true)?;
    let existing: Option<String> = prepared
        .conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'db_generation'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sqlite_error)?;

    let db_generation = match existing {
        Some(value) if !value.is_empty() => value,
        _ => {
            let generation = generation_override
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(generate_generation);
            prepared
                .conn
                .execute(
                    "INSERT INTO meta(key, value) VALUES ('db_generation', ?1)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    [&generation],
                )
                .map_err(map_sqlite_error)?;
            generation
        }
    };
    let now = env_clock().unwrap_or_else(|_| OffsetDateTime::now_utc());
    crate::experiment::reconcile_policy_version(&prepared.conn, &format_time(now))?;
    set_private_file(&prepared.db_path)?;

    Ok(InitResult {
        data_dir: data_dir.to_path_buf(),
        db_path: prepared.db_path,
        db_generation,
        schema_version: CURRENT_SCHEMA_VERSION,
        created: !prepared.existed_before,
        migrated_from: if prepared.old_version > 0 && prepared.old_version < CURRENT_SCHEMA_VERSION
        {
            Some(prepared.old_version)
        } else {
            None
        },
    })
}

pub fn open_store(data_dir: &Path, now: OffsetDateTime) -> Result<Store, StorageError> {
    open_store_inner(data_dir, now, true)
}

/// Open a writable store without performing the automatic retention cleanup.
/// Used by the explicit `memory cleanup` command so it can report what it
/// removed instead of observing an already-cleaned database.
pub fn open_store_without_cleanup(
    data_dir: &Path,
    now: OffsetDateTime,
) -> Result<Store, StorageError> {
    open_store_inner(data_dir, now, false)
}

fn open_store_inner(
    data_dir: &Path,
    now: OffsetDateTime,
    run_cleanup: bool,
) -> Result<Store, StorageError> {
    let _lock = if data_dir.is_dir() {
        Some(lock_data_dir(data_dir)?)
    } else {
        None
    };
    let prepared = open_and_migrate(data_dir, false)?;
    drop(_lock);
    let generation: Option<String> = prepared
        .conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'db_generation'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sqlite_error)?;
    let Some(generation) = generation.filter(|value| !value.is_empty()) else {
        return Err(StorageError::NotInitialized);
    };
    crate::experiment::reconcile_policy_version(&prepared.conn, &format_time(now))?;
    if run_cleanup {
        crate::repository::run_cleanup_on_connection(&prepared.conn, now)?;
    }
    Ok(Store::new(
        prepared.conn,
        data_dir.to_path_buf(),
        prepared.db_path,
        now,
        generation,
    ))
}

pub fn open_readonly(data_dir: &Path) -> Result<Option<ReadOnlyStore>, StorageError> {
    let db_path = db_path_in(data_dir);
    match fs::symlink_metadata(&db_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(symlink_rejected());
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    }
    let conn = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(map_sqlite_error)?;
    conn.busy_timeout(StdDuration::from_millis(LOCK_TIMEOUT_MS))
        .map_err(map_sqlite_error)?;
    conn.execute_batch("PRAGMA query_only = ON;")
        .map_err(map_sqlite_error)?;

    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(map_sqlite_error)?;
    if version > CURRENT_SCHEMA_VERSION {
        return Err(StorageError::SchemaTooNew {
            found: version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    if version < CURRENT_SCHEMA_VERSION {
        return Err(StorageError::NotInitialized);
    }
    let generation: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'db_generation'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sqlite_error)?;
    let Some(generation) = generation.filter(|value| !value.is_empty()) else {
        return Err(StorageError::NotInitialized);
    };
    Ok(Some(ReadOnlyStore::new(conn, generation)))
}

pub fn generate_generation() -> String {
    let mut bytes = [0u8; 16];
    let filled = fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ ((std::process::id() as u64) << 32);
        let mut x = seed;
        for chunk in bytes.chunks_mut(8) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let value = x.to_be_bytes();
            chunk.copy_from_slice(&value[..chunk.len()]);
        }
    }
    let mut out = String::from("g-");
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn new_rule_id() -> String {
    let generation = generate_generation();
    format!("r-{}", generation.trim_start_matches("g-"))
}

pub fn cutoff_time(now: OffsetDateTime, days: i64) -> String {
    format_time(now - Duration::days(days))
}

/// UTC calendar date (`YYYY-MM-DD`) for daily aggregation and windows.
pub fn format_date(value: OffsetDateTime) -> String {
    let text = format_time(value);
    text.get(..10).unwrap_or("1970-01-01").to_string()
}

pub fn date_cutoff(now: OffsetDateTime, days: i64) -> String {
    format_date(now - Duration::days(days))
}

pub fn accept_cutoff(now: OffsetDateTime) -> OffsetDateTime {
    now - Duration::hours(ACCEPT_WINDOW_HOURS)
}

/// Test clock hook: `S2T_MEMORY_NOW` fixes the clock to an RFC3339 timestamp.
pub fn env_clock() -> Result<OffsetDateTime, StorageError> {
    match std::env::var("S2T_MEMORY_NOW") {
        Ok(value) if !value.is_empty() => parse_time(&value),
        _ => Ok(OffsetDateTime::now_utc()),
    }
}

/// Test hook: `S2T_MEMORY_GENERATION` injects the initial db generation.
pub fn env_generation_override() -> Option<String> {
    std::env::var("S2T_MEMORY_GENERATION")
        .ok()
        .filter(|value| !value.is_empty())
}
