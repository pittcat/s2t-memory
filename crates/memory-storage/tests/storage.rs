use std::fs;
use std::os::unix::fs::PermissionsExt;

use memory_core::{AppliedRef, ByteRange};
use memory_storage::repository::{
    ExportDocument, ExportRule, LearnRequest, LearnSegment, Store, EXPORT_KIND,
};
use memory_storage::{
    db_path_in, init, open_readonly, open_store, parse_time, CleanupReport, StorageError,
    ORIGIN_MANUAL, STATE_ACTIVE, STATE_DISABLED, STATE_PAUSED, STATE_PENDING, STATE_REJECTED,
};
use rusqlite::Connection;
use tempfile::TempDir;

fn fixed_now() -> time::OffsetDateTime {
    parse_time("2026-12-20T02:01:00Z").unwrap()
}

fn init_store(dir: &TempDir) -> Store {
    init(dir.path(), Some("g-test")).unwrap();
    open_store(dir.path(), fixed_now()).unwrap()
}

fn segment(stage: &str, before: &str, after: &str) -> LearnSegment {
    LearnSegment {
        stage: stage.to_string(),
        before: before.to_string(),
        after: after.to_string(),
        applied: vec![],
    }
}

fn request(
    event: &str,
    utterance: &str,
    generation: &str,
    segments: Vec<LearnSegment>,
) -> LearnRequest {
    LearnRequest {
        event_id: event.to_string(),
        created_at: "2026-12-20T02:00:00Z".to_string(),
        utterance_id: utterance.to_string(),
        db_generation: generation.to_string(),
        segments,
    }
}

fn query_count(dir: &TempDir, sql: &str) -> i64 {
    let conn = Connection::open(db_path_in(dir.path())).unwrap();
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn query_evidence(dir: &TempDir) -> Vec<(String, String, i64, String)> {
    let conn = Connection::open(db_path_in(dir.path())).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT rule_id, utterance_id, occurrences, kind FROM evidence ORDER BY created_at, utterance_id",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap();
    rows.map(|row| row.unwrap()).collect()
}

fn mode(path: &std::path::Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn init_is_idempotent_private_and_readonly_snapshot_works() {
    let dir = TempDir::new().unwrap();
    let first = init(dir.path(), Some("g-test")).unwrap();
    assert!(first.created);
    assert_eq!(first.schema_version, 2);
    assert_eq!(first.db_generation, "g-test");
    assert_eq!(first.migrated_from, None);
    assert_eq!(mode(dir.path()), 0o700);
    assert_eq!(mode(&first.db_path), 0o600);

    let second = init(dir.path(), Some("g-other")).unwrap();
    assert!(!second.created);
    assert_eq!(second.db_generation, "g-test");

    let ro = open_readonly(dir.path()).unwrap().unwrap();
    let (generation, rules) = ro.active_snapshot().unwrap();
    assert_eq!(generation, "g-test");
    assert!(rules.is_empty());
}

#[test]
fn init_missing_dir_is_not_ready_for_readonly() {
    let dir = TempDir::new().unwrap();
    let nested = dir.path().join("missing");
    assert!(open_readonly(&nested).unwrap().is_none());
    assert!(matches!(
        open_store(&nested, fixed_now()),
        Err(StorageError::NotInitialized)
    ));
}

#[test]
fn migration_backup_failure_rolls_back_and_does_not_overwrite_corrupt_db() {
    let dir = TempDir::new().unwrap();
    let db_path = db_path_in(dir.path());
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE rules (wrong TEXT); PRAGMA user_version = 0;")
            .unwrap();
    }
    let original_len = fs::metadata(&db_path).unwrap().len();
    let err = init(dir.path(), None).unwrap_err();
    assert_eq!(err.code(), "migration_failed");
    let backup = db_path.with_file_name("memory.sqlite3.bak.v0");
    assert!(backup.exists());
    assert_eq!(mode(&backup), 0o600);
    assert!(fs::metadata(&backup).unwrap().len() >= original_len);
    {
        let conn = Connection::open(&db_path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 0, "failed migration must roll back schema version");
    }

    // A corrupt database must be reported, never silently replaced.
    let corrupt_dir = TempDir::new().unwrap();
    let corrupt_path = db_path_in(corrupt_dir.path());
    let garbage = b"not a sqlite database at all";
    fs::write(&corrupt_path, garbage).unwrap();
    let err = init(corrupt_dir.path(), None).unwrap_err();
    assert_eq!(err.code(), "db_corrupt");
    assert_eq!(fs::read(&corrupt_path).unwrap(), garbage);

    // A newer schema is rejected on both write and read paths.
    let newer_dir = TempDir::new().unwrap();
    init(newer_dir.path(), Some("g-new")).unwrap();
    {
        let conn = Connection::open(db_path_in(newer_dir.path())).unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
    }
    assert_eq!(
        init(newer_dir.path(), None).unwrap_err().code(),
        "schema_too_new"
    );
    match open_readonly(newer_dir.path()) {
        Err(err) => assert_eq!(err.code(), "schema_too_new"),
        Ok(_) => panic!("expected schema_too_new"),
    }
}

#[test]
fn old_schema_backup_is_created_before_migration() {
    let dir = TempDir::new().unwrap();
    let db_path = db_path_in(dir.path());
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch("CREATE TABLE placeholder (x TEXT); PRAGMA user_version = 0;")
            .unwrap();
    }
    let result = init(dir.path(), Some("g-migrated")).unwrap();
    assert_eq!(result.schema_version, 2);
    assert_eq!(result.db_generation, "g-migrated");
    let backup = db_path.with_file_name("memory.sqlite3.bak.v0");
    assert!(backup.exists());
    assert_eq!(mode(&backup), 0o600);
    assert_eq!(mode(&db_path), 0o600);
}

#[test]
fn learn_accepts_example_once_and_aggregates_occurrences_per_utterance() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let first = request(
        "e-01",
        "u-01",
        &generation,
        vec![
            segment("asr", "用牛维姆。", "用Neovim。"),
            segment("polish_1", "请使用Neovim。", "请使用Neovim。"),
        ],
    );
    let outcome = store.learn(&first).unwrap();
    assert!(!outcome.duplicate);
    assert_eq!(outcome.candidates, 1);
    assert_eq!(outcome.paused, 0);
    let rules = store.list_rules(Some(STATE_PENDING)).unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].source, "牛维姆");
    assert_eq!(rules[0].target, "Neovim");
    assert_eq!(rules[0].origin, "learned");
    assert_eq!(rules[0].revision, 1);

    for _ in 0..20 {
        let replay = store.learn(&first).unwrap();
        assert!(replay.duplicate);
        assert_eq!(replay.candidates, 0);
    }
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM commits"), 1);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM evidence"), 1);

    // Same utterance with new event id is still a duplicate; new utterance
    // aggregates three occurrences into one independent evidence row.
    let same_utterance = request(
        "e-02",
        "u-01",
        &generation,
        vec![segment("asr", "用牛维姆。", "用Neovim。")],
    );
    assert!(store.learn(&same_utterance).unwrap().duplicate);

    let three = request(
        "e-03",
        "u-03",
        &generation,
        vec![segment(
            "asr",
            "用牛维姆，再牛维姆，最后牛维姆",
            "用Neovim，再Neovim，最后Neovim",
        )],
    );
    let outcome = store.learn(&three).unwrap();
    assert_eq!(
        outcome.candidates, 1,
        "three decisions share one candidate rule"
    );
    let rules = store.list_rules(Some(STATE_PENDING)).unwrap();
    assert_eq!(rules.len(), 1, "same from/to must not create a second rule");
    let evidence = query_evidence(&dir);
    assert_eq!(evidence.len(), 2);
    assert_eq!(evidence[0].1, "u-01");
    assert_eq!(evidence[0].2, 1);
    assert_eq!(evidence[1].1, "u-03");
    assert_eq!(evidence[1].2, 3);
    assert!(evidence.iter().all(|row| row.3 == "correction"));
}

#[test]
fn learn_reverts_pauses_and_never_creates_reverse_rule() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let rule = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();

    let revert_request = LearnRequest {
        event_id: "e-revert".into(),
        created_at: "2026-12-20T02:00:00Z".into(),
        utterance_id: "u-revert".into(),
        db_generation: generation.clone(),
        segments: vec![LearnSegment {
            stage: "asr".into(),
            before: "用Neovim打开".into(),
            after: "用牛维姆打开".into(),
            applied: vec![AppliedRef {
                occurrence_id: "occ-1".into(),
                rule_id: rule.id.clone(),
                revision: 1,
                from: "牛维姆".into(),
                to: "Neovim".into(),
                source_bytes: ByteRange::new(3, 9),
                display_bytes: ByteRange::new(3, 9),
            }],
        }],
    };
    let outcome = store.learn(&revert_request).unwrap();
    assert_eq!(outcome.paused, 1);
    assert_eq!(outcome.candidates, 0);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules.len(), 1, "no reverse candidate may be created");
    assert_eq!(rules[0].state, STATE_PAUSED);
    assert_eq!(rules[0].revision, 2);
    assert!(store.active_rules().unwrap().is_empty());
    let evidence = query_evidence(&dir);
    assert!(evidence.iter().any(|row| row.3 == "reverted"));

    // A stale revision must not pause the new revision.
    let approved = store.approve_rule(&rule.id, false).unwrap();
    assert_eq!(approved.state, STATE_ACTIVE);
    assert_eq!(approved.revision, 3);
    let stale_request = LearnRequest {
        event_id: "e-stale-rev".into(),
        created_at: "2026-12-20T02:00:00Z".into(),
        utterance_id: "u-stale-rev".into(),
        db_generation: generation.clone(),
        segments: vec![LearnSegment {
            stage: "asr".into(),
            before: "用Neovim打开".into(),
            after: "用牛维姆打开".into(),
            applied: vec![AppliedRef {
                occurrence_id: "occ-2".into(),
                rule_id: rule.id.clone(),
                revision: 1,
                from: "牛维姆".into(),
                to: "Neovim".into(),
                source_bytes: ByteRange::new(3, 9),
                display_bytes: ByteRange::new(3, 9),
            }],
        }],
    };
    let outcome = store.learn(&stale_request).unwrap();
    assert_eq!(outcome.paused, 0);
    assert_eq!(outcome.skipped.get("stale_revision"), Some(&1));
    assert_eq!(
        store.list_rules(None).unwrap()[0].state,
        STATE_ACTIVE,
        "stale feedback must not affect the current rule"
    );
}

#[test]
fn rejected_and_disabled_rules_stay_suppressed_until_deleted() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let pending = store
        .add_rule("牛维姆", "Neovim", STATE_PENDING, false)
        .unwrap();
    let rejected = store.reject_rule(&pending.id).unwrap();
    assert_eq!(rejected.state, STATE_REJECTED);

    let req = request(
        "e-1",
        "u-1",
        &generation,
        vec![segment("asr", "用牛维姆。", "用Neovim。")],
    );
    let outcome = store.learn(&req).unwrap();
    assert_eq!(outcome.candidates, 0);
    assert_eq!(outcome.skipped.get("rejected_suppressed"), Some(&1));
    assert_eq!(store.list_rules(None).unwrap().len(), 1);

    // Deleting the rejection record allows future learning.
    store.delete_rule(&pending.id, true).unwrap();
    assert_eq!(
        store.delete_rule(&pending.id, true).unwrap_err().code(),
        "not_found"
    );
    let req2 = request(
        "e-2",
        "u-2",
        &generation,
        vec![segment("asr", "用牛维姆。", "用Neovim。")],
    );
    let outcome = store.learn(&req2).unwrap();
    assert_eq!(outcome.candidates, 1);
    let created = store.list_rules(None).unwrap();
    assert_eq!(created.len(), 1);
    assert_ne!(created[0].id, pending.id);

    // Disabled rules suppress new observations too.
    let disabled = store.disable_rule(&created[0].id).unwrap();
    assert_eq!(disabled.state, STATE_DISABLED);
    let req3 = request(
        "e-3",
        "u-3",
        &generation,
        vec![segment("asr", "用牛维姆。", "用Neovim。")],
    );
    let outcome = store.learn(&req3).unwrap();
    assert_eq!(outcome.skipped.get("disabled_suppressed"), Some(&1));
}

#[test]
fn clear_rotates_generation_and_late_events_do_not_restore_data() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    assert_eq!(
        store.clear(false).unwrap_err().code(),
        "confirmation_required"
    );
    let new_generation = store.clear(true).unwrap();
    assert_ne!(new_generation, generation);
    assert!(store.list_rules(None).unwrap().is_empty());
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM commits"), 0);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM evidence"), 0);
    assert_eq!(
        open_readonly(dir.path())
            .unwrap()
            .unwrap()
            .active_snapshot()
            .unwrap()
            .0,
        new_generation
    );

    let late = request(
        "e-late",
        "u-late",
        &generation,
        vec![segment("asr", "用牛维姆。", "用Neovim。")],
    );
    let outcome = store.learn(&late).unwrap();
    assert!(outcome.stale_generation);
    assert_eq!(outcome.skipped.get("stale_generation"), Some(&1));
    assert!(store.list_rules(None).unwrap().is_empty());
}

#[test]
fn stale_event_outside_accept_window_is_rejected() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let mut stale = request(
        "e-stale",
        "u-stale",
        &generation,
        vec![segment("asr", "用牛维姆。", "用Neovim。")],
    );
    stale.created_at = "2026-12-18T02:00:00Z".into();
    let outcome = store.learn(&stale).unwrap();
    assert!(outcome.stale_event);
    assert_eq!(outcome.skipped.get("stale_event"), Some(&1));
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM commits"), 0);

    let mut future = request(
        "e-future",
        "u-future",
        &generation,
        vec![segment("asr", "用牛维姆。", "用Neovim。")],
    );
    future.created_at = "2026-12-20T04:00:00Z".into();
    assert!(store.learn(&future).unwrap().stale_event);
}

#[test]
fn failed_learn_rolls_back_and_retry_same_event_succeeds() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();

    // Invalid stage fails after the transaction starts.
    let mut broken = request(
        "e-retry",
        "u-retry",
        &generation,
        vec![LearnSegment {
            stage: String::new(),
            before: "用牛维姆。".into(),
            after: "用Neovim。".into(),
            applied: vec![],
        }],
    );
    assert_eq!(store.learn(&broken).unwrap_err().code(), "invalid_request");
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM commits"), 0);
    assert!(store.list_rules(None).unwrap().is_empty());

    // Oversized input aborts the batch without truncating or partial writes.
    let huge = "a".repeat(memory_core::model::MAX_SIDE_BYTES + 1);
    let mut oversized = request(
        "e-retry",
        "u-retry",
        &generation,
        vec![segment("asr", &huge, "短")],
    );
    assert_eq!(
        store.learn(&oversized).unwrap_err().code(),
        "input_too_large"
    );
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM commits"), 0);

    // Fix the request and reuse the same event id: it is not a duplicate.
    broken.segments[0].stage = "asr".into();
    let outcome = store.learn(&broken).unwrap();
    assert!(!outcome.duplicate);
    assert_eq!(outcome.candidates, 1);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM commits"), 1);

    // Too many stages is rejected before writes.
    oversized.segments = (0..9)
        .map(|_| segment("asr", "用牛维姆。", "用Neovim。"))
        .collect();
    assert_eq!(
        store.learn(&oversized).unwrap_err().code(),
        "invalid_request"
    );
}

#[test]
fn management_conflicts_edits_and_reviews() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let a = store
        .add_rule("牛维姆", "Neovim", STATE_PENDING, false)
        .unwrap();
    let b = store
        .add_rule("牛维姆", "NeoVim", STATE_PENDING, false)
        .unwrap();
    assert_eq!(store.review_rules().unwrap().len(), 2);
    assert_eq!(
        store
            .add_rule("牛维姆", "Neovim", STATE_PENDING, false)
            .unwrap_err()
            .code(),
        "duplicate"
    );
    assert_eq!(
        store
            .add_rule("", "x", STATE_PENDING, false)
            .unwrap_err()
            .code(),
        "invalid_rule"
    );
    assert_eq!(
        store
            .add_rule("牛维姆", "牛维姆", STATE_PENDING, false)
            .unwrap_err()
            .code(),
        "invalid_rule"
    );

    let active_a = store.approve_rule(&a.id, false).unwrap();
    assert_eq!(active_a.state, STATE_ACTIVE);
    assert_eq!(active_a.revision, 2);
    // Approving an already active rule is idempotent.
    assert_eq!(store.approve_rule(&a.id, false).unwrap().revision, 2);

    let conflict = store.approve_rule(&b.id, false).unwrap_err();
    assert_eq!(conflict.code(), "conflict");
    let active_b = store.approve_rule(&b.id, true).unwrap();
    assert_eq!(active_b.state, STATE_ACTIVE);
    assert_eq!(active_b.origin, "manual");
    let rules = store.list_rules(None).unwrap();
    let a_after = rules.iter().find(|r| r.id == a.id).unwrap();
    assert_eq!(a_after.state, STATE_DISABLED);
    assert_eq!(a_after.revision, 3);
    assert_eq!(store.active_rules().unwrap().len(), 1);

    let edited = store
        .edit_rule(&b.id, Some("牛维"), Some("NeoVim"), false)
        .unwrap();
    assert_eq!(edited.source, "牛维");
    assert_eq!(edited.revision, 3);
    let disabled = store.disable_rule(&b.id).unwrap();
    assert_eq!(disabled.state, STATE_DISABLED);
    let rejected = store.reject_rule(&b.id).unwrap();
    assert_eq!(rejected.state, STATE_REJECTED);
    assert_eq!(
        store
            .edit_rule("missing", None, Some("x"), false)
            .unwrap_err()
            .code(),
        "not_found"
    );
    assert_eq!(
        store.delete_rule(&b.id, false).unwrap_err().code(),
        "confirmation_required"
    );
    let deleted = store.delete_rule(&b.id, true).unwrap();
    assert_eq!(deleted.id, b.id);
    assert_eq!(store.list_rules(None).unwrap().len(), 1);
}

#[test]
fn cleanup_respects_retention_and_active_evidence() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();

    let active = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let pending = store
        .add_rule("克劳德扣", "Claude Code", STATE_PENDING, false)
        .unwrap();

    let req_active = request(
        "e-active",
        "u-active",
        &generation,
        vec![segment("asr", "用牛维姆。", "用Neovim。")],
    );
    store.learn(&req_active).unwrap();
    let req_pending = request(
        "e-pending",
        "u-pending",
        &generation,
        vec![segment("asr", "克劳德扣。", "Claude Code。")],
    );
    store.learn(&req_pending).unwrap();
    drop(store);

    // Age everything beyond both the 30-day cleanup and 24-hour accept window.
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute_batch(
            "UPDATE rules SET created_at = '2026-10-01T00:00:00Z', updated_at = '2026-10-01T00:00:00Z';
             UPDATE evidence SET created_at = '2026-10-01T00:00:00Z';
             UPDATE commits SET committed_at = '2026-10-01T00:00:00Z';",
        )
        .unwrap();
    }

    let reopened = open_store(dir.path(), fixed_now()).unwrap();
    let rules = reopened.list_rules(None).unwrap();
    assert_eq!(rules.len(), 1, "active rules survive cleanup");
    assert_eq!(rules[0].id, active.id);
    assert!(rules.iter().all(|r| r.id != pending.id));
    let evidence = query_evidence(&dir);
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0].1, "u-active");
    assert_eq!(
        query_count(
            &dir,
            "SELECT COUNT(*) FROM commits WHERE event_id = 'e-active'"
        ),
        1
    );
    assert_eq!(
        query_count(
            &dir,
            "SELECT COUNT(*) FROM commits WHERE event_id = 'e-pending'"
        ),
        0
    );
    let report: CleanupReport = reopened.cleanup().unwrap();
    assert_eq!(report, CleanupReport::default());
}

#[test]
fn export_is_versioned_and_import_validates_before_writing() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let pending = store
        .add_rule("牛维姆", "Neovim", STATE_PENDING, false)
        .unwrap();
    let doc = store.export_document().unwrap();
    assert_eq!(doc.v, 1);
    assert_eq!(doc.kind, EXPORT_KIND);
    assert_eq!(doc.rules.len(), 1);
    assert_eq!(doc.rules[0].source, "牛维姆");
    assert_eq!(doc.rules[0].target, "Neovim");
    assert_eq!(doc.rules[0].state, STATE_PENDING);

    // Preview does not write and reports duplicates/conflicts.
    let preview = store.import_document(&doc, false).unwrap();
    assert!(!preview.applied);
    assert_eq!(preview.imported, 0);
    assert_eq!(preview.duplicates.len(), 1);
    assert_eq!(preview.duplicates[0].reason, "already_exists");
    assert_eq!(store.list_rules(None).unwrap().len(), 1);

    let mut incoming = ExportDocument {
        v: 1,
        kind: EXPORT_KIND.into(),
        exported_at: "2026-12-20T02:00:00Z".into(),
        rules: vec![
            ExportRule {
                scope: "personal".into(),
                source: "克劳德扣".into(),
                target: "Claude Code".into(),
                state: STATE_ACTIVE.into(),
                origin: ORIGIN_MANUAL.into(),
                revision: 5,
                created_at: "2026-12-19T00:00:00Z".into(),
                updated_at: "2026-12-19T00:00:00Z".into(),
            },
            ExportRule {
                scope: "personal".into(),
                source: "克劳德扣".into(),
                target: "ClaudeCode".into(),
                state: STATE_PENDING.into(),
                origin: ORIGIN_MANUAL.into(),
                revision: 1,
                created_at: "2026-12-19T00:00:00Z".into(),
                updated_at: "2026-12-19T00:00:00Z".into(),
            },
        ],
    };
    // Import defaults to pending regardless of input state.
    let applied = store.import_document(&incoming, true).unwrap();
    assert!(applied.applied);
    assert_eq!(applied.to_import, 2);
    assert_eq!(applied.imported, 2);
    let rules = store.list_rules(Some(STATE_PENDING)).unwrap();
    assert_eq!(rules.len(), 3);
    assert!(rules
        .iter()
        .filter(|r| r.source == "克劳德扣")
        .all(|r| r.origin == "imported" && r.state == STATE_PENDING));
    let _ = pending;

    // Invalid documents fail completely with no partial writes.
    let before = store.list_rules(None).unwrap().len();
    incoming.rules.push(ExportRule {
        scope: "personal".into(),
        source: "".into(),
        target: "x".into(),
        state: STATE_PENDING.into(),
        origin: ORIGIN_MANUAL.into(),
        revision: 1,
        created_at: "2026-12-19T00:00:00Z".into(),
        updated_at: "2026-12-19T00:00:00Z".into(),
    });
    assert_eq!(
        store.import_document(&incoming, true).unwrap_err().code(),
        "invalid_export"
    );
    assert_eq!(store.list_rules(None).unwrap().len(), before);

    let mut wrong_version = doc.clone();
    wrong_version.v = 2;
    assert_eq!(
        store
            .import_document(&wrong_version, true)
            .unwrap_err()
            .code(),
        "invalid_export"
    );
    assert_eq!(store.import_document(&doc, true).unwrap().imported, 0);
}

#[test]
fn import_previews_conflict_for_existing_source_multiple_targets() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let incoming = ExportDocument {
        v: 1,
        kind: EXPORT_KIND.into(),
        exported_at: "2026-12-20T02:00:00Z".into(),
        rules: vec![
            ExportRule {
                scope: "personal".into(),
                source: "牛维姆".into(),
                target: "NeoVim".into(),
                state: STATE_PENDING.into(),
                origin: ORIGIN_MANUAL.into(),
                revision: 1,
                created_at: "2026-12-19T00:00:00Z".into(),
                updated_at: "2026-12-19T00:00:00Z".into(),
            },
            ExportRule {
                scope: "personal".into(),
                source: "牛维姆".into(),
                target: "NeoVim".into(),
                state: STATE_PENDING.into(),
                origin: ORIGIN_MANUAL.into(),
                revision: 1,
                created_at: "2026-12-19T00:00:00Z".into(),
                updated_at: "2026-12-19T00:00:00Z".into(),
            },
        ],
    };
    let preview = store.import_document(&incoming, false).unwrap();
    assert_eq!(preview.total, 2);
    assert_eq!(preview.to_import, 1);
    assert_eq!(preview.duplicates.len(), 1);
    assert_eq!(preview.duplicates[0].reason, "duplicate_in_file");
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].reason, "active_conflict");
    assert_eq!(preview.imported, 0);
    assert_eq!(store.list_rules(None).unwrap().len(), 1);
}

#[test]
fn schema_one_upgrade_backs_up_and_preserves_rules_without_implicit_confirmation() {
    let dir = TempDir::new().unwrap();
    let db_path = db_path_in(dir.path());
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO meta(key, value) VALUES ('db_generation', 'g-v1')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
             VALUES ('r-old', 'personal', '旧词', 'OldTerm', 'active', 'manual', 2, '2026-12-19T00:00:00Z', '2026-12-19T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
             VALUES ('r-pending', 'personal', '牛维姆', 'Neovim', 'pending', 'learned', 1, '2026-12-19T00:00:00Z', '2026-12-19T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    let result = init(dir.path(), Some("ignored")).unwrap();
    assert_eq!(result.schema_version, 2);
    assert_eq!(result.migrated_from, Some(1));
    assert_eq!(result.db_generation, "g-v1");
    assert_eq!(
        mode(&db_path.with_file_name("memory.sqlite3.bak.v1")),
        0o600
    );
    let ro = open_readonly(dir.path()).unwrap().unwrap();
    let policy = ro.policy_state().unwrap();
    assert_eq!(policy.mode, "legacy");
    assert_eq!(policy.version, memory_core::policy::CURRENT_POLICY_VERSION);
    let rules = ro.active_snapshot().unwrap().1;
    assert_eq!(rules.len(), 1);
    let explain = ro
        .explain(parse_time("2026-12-20T02:01:00Z").unwrap(), "旧词")
        .unwrap();
    assert_eq!(explain.status, "active");
    assert_eq!(explain.rules.len(), 1);
    assert!(
        !explain.rules[0].confirmed,
        "migrated active rules cannot be treated as explicitly confirmed"
    );
    let store = open_store(dir.path(), fixed_now()).unwrap();
    assert_eq!(store.list_rules(None).unwrap().len(), 2);
}

#[test]
fn shadow_delete_and_clear_remove_pair_history_and_reset_policy() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    store
        .set_policy_mode(memory_storage::MODE_SHADOW, None)
        .unwrap();
    store.add_rule("Kmax", "Cmux", STATE_ACTIVE, true).unwrap();
    let generation = store.db_generation().to_string();
    for (event, utterance) in [("e1", "u1"), ("e2", "u2")] {
        store
            .learn(&request(
                event,
                utterance,
                &generation,
                vec![segment("asr", "用Cmax打开", "用Cmux打开")],
            ))
            .unwrap();
    }
    let observations = store.observations(fixed_now(), true, None, None).unwrap();
    assert_eq!(observations.observations.len(), 1);
    assert_eq!(observations.observations[0].votes, 2);
    let rule = store
        .list_rules(None)
        .unwrap()
        .into_iter()
        .find(|r| r.source == "Cmax" && r.target == "Cmux")
        .unwrap();
    assert_eq!(rule.state, STATE_PENDING);

    // Export still contains only rules; observations and recording IDs stay out.
    let export = store.export_document().unwrap();
    let export_json = serde_json::to_string(&export).unwrap();
    assert!(!export_json.contains("observations"));
    assert!(!export_json.contains("utterance_id"));
    assert!(!export_json.contains("\"stats\""));
    assert!(!export_json.contains("e1"));

    store.delete_rule(&rule.id, true).unwrap();
    let observations = store.observations(fixed_now(), true, None, None).unwrap();
    assert!(
        observations.observations.is_empty(),
        "deleting a rule clears that pair's observation history"
    );

    // Add a fresh observation, then clear everything and reset policy state.
    store
        .learn(&request(
            "e3",
            "u3",
            &generation,
            vec![segment("asr", "用牛维姆打开", "用牛威姆打开")],
        ))
        .unwrap();
    assert!(!store
        .observations(fixed_now(), true, None, None)
        .unwrap()
        .observations
        .is_empty());
    let new_generation = store.clear(true).unwrap();
    assert_ne!(new_generation, generation);
    let policy = store.policy_state().unwrap();
    assert_eq!(policy.mode, "legacy");
    assert_eq!(policy.version, memory_core::policy::CURRENT_POLICY_VERSION);
    assert_eq!(policy.auto_confirmed_version, None);
    assert!(store
        .observations(fixed_now(), true, None, None)
        .unwrap()
        .observations
        .is_empty());
    let stats = store.stats(fixed_now()).unwrap();
    assert_eq!(stats.recordings, 0);
    assert_eq!(stats.observations.votes, 0);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM observations"), 0);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM daily_stats"), 0);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM skip_daily"), 0);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM competitions"), 0);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM rule_meta"), 0);

    let late = request(
        "e-late",
        "u-late",
        &generation,
        vec![segment("asr", "用牛维姆打开", "用牛威姆打开")],
    );
    let outcome = store.learn(&late).unwrap();
    assert!(outcome.stale_generation);
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM observations"), 0);
}

#[test]
fn paused_expiry_clears_votes_and_relearning_starts_at_zero() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    store
        .set_policy_mode(memory_storage::MODE_SHADOW, None)
        .unwrap();
    let generation = store.db_generation().to_string();
    for i in 1..=3 {
        let req = request(
            &format!("h-e{i}"),
            &format!("h-u{i}"),
            &generation,
            vec![segment("asr", "用牛维姆打开", "用Neovim打开")],
        );
        store.learn(&req).unwrap();
    }
    let rule = store
        .list_rules(None)
        .unwrap()
        .into_iter()
        .find(|r| r.source == "牛维姆" && r.target == "Neovim")
        .unwrap();
    assert_eq!(rule.state, STATE_PENDING);
    let active = store.approve_rule(&rule.id, false).unwrap();
    assert_eq!(active.state, STATE_ACTIVE);
    let body_text = "用Neovim打开";
    let display_start = body_text.find("Neovim").unwrap();
    let revert = LearnRequest {
        event_id: "revert-1".into(),
        created_at: "2026-12-20T02:00:00Z".into(),
        utterance_id: "revert-u1".into(),
        db_generation: generation.clone(),
        segments: vec![LearnSegment {
            stage: "asr".into(),
            before: body_text.into(),
            after: "用牛维姆打开".into(),
            applied: vec![AppliedRef {
                occurrence_id: "occ-revert".into(),
                rule_id: rule.id.clone(),
                revision: active.revision,
                from: "牛维姆".into(),
                to: "Neovim".into(),
                source_bytes: ByteRange::new(display_start, display_start + "Neovim".len()),
                display_bytes: ByteRange::new(display_start, display_start + "Neovim".len()),
            }],
        }],
    };
    let outcome = store.learn(&revert).unwrap();
    assert_eq!(outcome.paused, 1);
    assert!(store
        .observations(fixed_now(), true, None, None)
        .unwrap()
        .observations
        .is_empty());

    // Paused rules suppress new votes and do not accumulate observations.
    let during_pause = request(
        "pause-e",
        "pause-u",
        &generation,
        vec![segment("asr", "用牛维姆打开", "用Neovim打开")],
    );
    let outcome = store.learn(&during_pause).unwrap();
    assert!(!outcome.duplicate);
    assert!(
        outcome
            .skipped
            .get("paused_suppressed")
            .copied()
            .unwrap_or(0)
            >= 1
    );
    assert!(store
        .observations(fixed_now(), true, None, None)
        .unwrap()
        .observations
        .is_empty());

    // Age everything past retention so the paused rule is deleted.
    drop(store);
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute_batch(
            "UPDATE rules SET updated_at = '2026-10-01T00:00:00Z';
             UPDATE evidence SET created_at = '2026-10-01T00:00:00Z';
             UPDATE commits SET committed_at = '2026-10-01T00:00:00Z';",
        )
        .unwrap();
    }
    let reopened = open_store(dir.path(), fixed_now()).unwrap();
    assert!(reopened.list_rules(None).unwrap().is_empty());
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM commits"), 0);

    // Relearning a different homophone pair after paused expiry starts at one
    // vote, not from the old source's history.
    let relearn = request(
        "relearn-e",
        "relearn-u",
        &generation,
        vec![segment("asr", "用牛维姆打开", "用牛威姆打开")],
    );
    reopened.learn(&relearn).unwrap();
    let observations = reopened
        .observations(fixed_now(), true, None, None)
        .unwrap();
    assert_eq!(observations.observations.len(), 1);
    assert_eq!(observations.observations[0].votes, 1);
    assert_eq!(observations.observations[0].occurrences, 1);
    assert!(reopened.list_rules(None).unwrap().is_empty());
}

#[test]
fn memory_snapshot_exposes_confirmation_auto_and_suppression_metadata() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let manual = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let pending = store
        .add_rule("纽维姆", "Neovim", STATE_PENDING, false)
        .unwrap();
    let rejected = store
        .add_rule("旧词", "OldTarget", STATE_PENDING, false)
        .unwrap();
    store.reject_rule(&rejected.id).unwrap();
    let disabled = store
        .add_rule("禁用源", "DisabledTarget", STATE_ACTIVE, false)
        .unwrap();
    store.disable_rule(&disabled.id).unwrap();
    let auto = store
        .add_rule("自动源", "AutoTarget", STATE_PENDING, false)
        .unwrap();
    let paused = store
        .add_rule("暂停源", "PausedTarget", STATE_ACTIVE, false)
        .unwrap();
    // Simulate persisted auto-promotion and paused state, which the read
    // interface must expose without treating either as positive evidence.
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute_batch(&format!(
            "UPDATE rules SET state = 'active', origin = 'learned' WHERE id = '{}';
             UPDATE rule_meta SET confirmed_revision = NULL, auto_policy_version = 'dynamic-v1', auto_revision = 1 WHERE rule_id = '{}';
             UPDATE rules SET state = 'paused' WHERE id = '{}';",
            auto.id, auto.id, paused.id
        ))
        .unwrap();
    }

    let ro = open_readonly(dir.path()).unwrap().unwrap();
    let snapshot = ro.memory_snapshot().unwrap();
    assert_eq!(snapshot.generation, "g-test");
    assert_eq!(snapshot.generation, ro.db_generation());
    let find = |source: &str, target: &str| {
        snapshot
            .rules
            .iter()
            .find(|r| r.source == source && r.target == target)
            .unwrap()
    };
    let manual_rule = find("牛维姆", "Neovim");
    assert_eq!(manual_rule.id, manual.id);
    assert_eq!(manual_rule.revision, 1);
    assert!(manual_rule.is_confirmed_at_current_revision());
    assert!(manual_rule.is_positive_evidence());
    let pending_rule = find("纽维姆", "Neovim");
    assert_eq!(pending_rule.id, pending.id);
    assert!(pending_rule.is_confirmed_at_current_revision());
    assert!(!pending_rule.is_positive_evidence());
    assert_eq!(find("旧词", "OldTarget").state, STATE_REJECTED);
    assert!(!find("旧词", "OldTarget").is_positive_evidence());
    assert_eq!(find("禁用源", "DisabledTarget").state, STATE_DISABLED);
    let auto_rule = find("自动源", "AutoTarget");
    assert_eq!(auto_rule.state, STATE_ACTIVE);
    assert!(auto_rule.is_auto_at_current_revision());
    assert!(!auto_rule.is_confirmed_at_current_revision());
    assert!(!auto_rule.is_positive_evidence());
    assert_eq!(find("暂停源", "PausedTarget").state, STATE_PAUSED);
    assert!(!find("暂停源", "PausedTarget").is_positive_evidence());

    let store_snapshot = store.memory_snapshot().unwrap();
    assert_eq!(store_snapshot, snapshot);

    let generation = store.clear(true).unwrap();
    let after = open_readonly(dir.path())
        .unwrap()
        .unwrap()
        .memory_snapshot()
        .unwrap();
    assert_eq!(after.generation, generation);
    assert!(after.rules.is_empty());
}
