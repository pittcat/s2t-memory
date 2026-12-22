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
    assert_eq!(first.schema_version, 6);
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
    assert_eq!(result.schema_version, 6);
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
                match_mode: Default::default(),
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
                match_mode: Default::default(),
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
        match_mode: Default::default(),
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
                match_mode: Default::default(),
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
                match_mode: Default::default(),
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
    assert_eq!(result.schema_version, 6);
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

fn applied_ref(
    occurrence: &str,
    rule: &memory_storage::RuleRecord,
    revision: u64,
    from: &str,
    to: &str,
    display_start: usize,
) -> AppliedRef {
    AppliedRef {
        occurrence_id: occurrence.to_string(),
        rule_id: rule.id.clone(),
        revision,
        from: from.to_string(),
        to: to.to_string(),
        source_bytes: ByteRange::new(display_start, display_start + to.len()),
        display_bytes: ByteRange::new(display_start, display_start + to.len()),
    }
}

#[test]
fn feedback_keep_is_display_only_and_revert_pauses_current_revision() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let rule = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let start = "用Neovim打开".find("Neovim").unwrap();
    for i in 0..10 {
        let outcome = store
            .learn(&LearnRequest {
                event_id: format!("fb-keep-{i}"),
                created_at: "2026-12-20T02:00:00Z".into(),
                utterance_id: format!("fb-keep-u{i}"),
                db_generation: generation.clone(),
                segments: vec![LearnSegment {
                    stage: "asr".into(),
                    before: "用Neovim打开".into(),
                    after: "用Neovim打开".into(),
                    applied: vec![applied_ref(
                        &format!("occ-keep-{i}"),
                        &rule,
                        1,
                        "牛维姆",
                        "Neovim",
                        start,
                    )],
                }],
            })
            .unwrap();
        assert_eq!(outcome.feedback.kept, 1);
        assert_eq!(outcome.feedback.reverted, 0);
        assert_eq!(outcome.paused, 0);
    }
    let stats = store.stats(fixed_now()).unwrap();
    assert_eq!(stats.feedback.kept, 10);
    assert_eq!(stats.feedback.reverted, 0);
    assert_eq!(stats.feedback.attributable, 10);
    assert_eq!(stats.feedback.explicit_negative_rate, Some(0.0));
    assert_eq!(
        store
            .observations(fixed_now(), true, None, None)
            .unwrap()
            .observations
            .len(),
        0,
        "kept feedback is display-only and never adds manual votes"
    );
    let active = store.active_rules().unwrap();
    assert_eq!(
        memory_core::correct("用Neovim打开", &active).text,
        "用Neovim打开"
    );

    // The deterministic occurrence id is scoped per utterance: an independent
    // recording at the same display range must count as new feedback.
    let replay = store
        .learn(&LearnRequest {
            event_id: "fb-keep-replay".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-keep-replay-u".into(),
            db_generation: generation.clone(),
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用Neovim打开".into(),
                applied: vec![applied_ref(
                    "occ-keep-0",
                    &rule,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    assert_eq!(replay.feedback.kept, 1);
    assert_eq!(store.stats(fixed_now()).unwrap().feedback.kept, 11);

    let revert = store
        .learn(&LearnRequest {
            event_id: "fb-revert".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-revert-u".into(),
            db_generation: generation,
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用牛维姆打开".into(),
                applied: vec![applied_ref(
                    "occ-revert",
                    &rule,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    assert_eq!(revert.feedback.reverted, 1);
    assert_eq!(revert.paused, 1);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules.len(), 1, "revert must not create a reverse rule");
    assert_eq!(rules[0].state, STATE_PAUSED);
    assert_eq!(rules[0].revision, 2);
    let stats = store.stats(fixed_now()).unwrap();
    assert_eq!(stats.feedback.kept, 11);
    assert_eq!(stats.feedback.reverted, 1);
    assert_eq!(stats.feedback.attributable, 12);
    let rate = stats.feedback.explicit_negative_rate.unwrap();
    assert!((rate - 1.0 / 12.0).abs() < 1e-9);
    let explain = store.explain(fixed_now(), "牛维姆").unwrap();
    assert_eq!(explain.rules[0].revision, 2);
    assert_eq!(
        explain.rules[0].feedback,
        memory_storage::FeedbackTotals::default(),
        "feedback is scoped to the current rule revision; revision 1 feedback must not leak"
    );
}

#[test]
fn feedback_third_word_is_attributed_to_original_source_and_pauses_only_auto_rules() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let manual = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let start = "用Neovim打开".find("Neovim").unwrap();
    let outcome = store
        .learn(&LearnRequest {
            event_id: "fb-manual-comp".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-manual-comp-u".into(),
            db_generation: generation.clone(),
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用Claude打开".into(),
                applied: vec![applied_ref(
                    "occ-manual-comp",
                    &manual,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    assert_eq!(outcome.feedback.competing, 1);
    assert_eq!(outcome.conflicts, 1);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules.len(), 1, "no reverse rule or Claude human source");
    assert_eq!(rules[0].state, STATE_ACTIVE);
    let explain = store.explain(fixed_now(), "牛维姆").unwrap();
    assert!(explain.competing_targets.contains(&"Claude".to_string()));
    assert!(explain.rules[0].feedback.competing == 1);

    // Mark the same rule as auto-attributed; a new third-word change pauses it.
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute(
            "UPDATE rule_meta SET auto_policy_version = 'dynamic-v1', auto_revision = 1 WHERE rule_id = ?1",
            [&manual.id],
        )
        .unwrap();
    }
    let outcome = store
        .learn(&LearnRequest {
            event_id: "fb-auto-comp".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-auto-comp-u".into(),
            db_generation: generation,
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用Rust打开".into(),
                applied: vec![applied_ref(
                    "occ-auto-comp",
                    &manual,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    assert_eq!(outcome.feedback.competing, 1);
    assert_eq!(outcome.paused, 1);
    assert_eq!(outcome.conflicts, 0);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].state, STATE_PAUSED);
    assert_eq!(rules[0].revision, 2);
    assert_eq!(
        store
            .observations(fixed_now(), true, None, None)
            .unwrap()
            .observations
            .len(),
        0
    );
}

#[test]
fn stale_occurrences_and_failed_transaction_do_not_write_feedback() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let rule = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let start = "用Neovim打开".find("Neovim").unwrap();

    // Stale revision is excluded from feedback and never pauses the new version.
    let approved = store.edit_rule(&rule.id, None, None, false).unwrap();
    assert_eq!(approved.revision, 2);
    let stale = store
        .learn(&LearnRequest {
            event_id: "fb-stale".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-stale-u".into(),
            db_generation: generation.clone(),
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用牛维姆打开".into(),
                applied: vec![applied_ref(
                    "occ-stale",
                    &approved,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    assert_eq!(
        stale.feedback,
        memory_storage::FeedbackEventCounts::default()
    );
    assert_eq!(
        store.list_rules(None).unwrap()[0].state,
        STATE_ACTIVE,
        "stale revision must not pause current rule"
    );
    assert_eq!(store.stats(fixed_now()).unwrap().feedback.attributable, 0);

    // Inject a failure at the very end of the write transaction: all writes,
    // including feedback and commit markers, roll back so a retry is clean.
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER fail_feedback_daily BEFORE INSERT ON feedback_daily
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
        )
        .unwrap();
    }
    let failed = store.learn(&LearnRequest {
        event_id: "fb-retry".into(),
        created_at: "2026-12-20T02:00:00Z".into(),
        utterance_id: "fb-retry-u".into(),
        db_generation: generation.clone(),
        segments: vec![LearnSegment {
            stage: "asr".into(),
            before: "用Neovim打开".into(),
            after: "用Neovim打开".into(),
            applied: vec![applied_ref(
                "occ-retry",
                &approved,
                approved.revision,
                "牛维姆",
                "Neovim",
                start,
            )],
        }],
    });
    assert!(failed.is_err());
    assert_eq!(
        query_count(&dir, "SELECT COUNT(*) FROM commits"),
        1,
        "failed learn must roll back its commit marker (stale event kept 1)"
    );
    assert_eq!(
        query_count(&dir, "SELECT COUNT(*) FROM feedback_occurrences"),
        0
    );
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM feedback_daily"), 0);
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute_batch("DROP TRIGGER fail_feedback_daily;")
            .unwrap();
    }
    let retried = store
        .learn(&LearnRequest {
            event_id: "fb-retry".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-retry-u".into(),
            db_generation: generation,
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用Neovim打开".into(),
                applied: vec![applied_ref(
                    "occ-retry",
                    &approved,
                    approved.revision,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    assert_eq!(retried.feedback.kept, 1);
    assert_eq!(store.stats(fixed_now()).unwrap().feedback.kept, 1);
}

#[test]
fn cleanup_clear_and_delete_remove_feedback_history() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let rule = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let start = "用Neovim打开".find("Neovim").unwrap();
    let keep = store
        .learn(&LearnRequest {
            event_id: "fb-clean-e".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-clean-u".into(),
            db_generation: generation.clone(),
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用Neovim打开".into(),
                applied: vec![applied_ref(
                    "occ-clean",
                    &rule,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    assert_eq!(keep.feedback.kept, 1);
    // Age feedback rows beyond retention (without aging the active rule).
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute(
            "UPDATE feedback_occurrences SET received_at = '2026-01-01T00:00:00Z'",
            [],
        )
        .unwrap();
        conn.execute("UPDATE feedback_daily SET day = '2026-01-01'", [])
            .unwrap();
    }
    let report = store.cleanup().unwrap();
    assert_eq!(report.removed_feedback, 2);
    assert_eq!(
        query_count(&dir, "SELECT COUNT(*) FROM feedback_occurrences"),
        0
    );
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM feedback_daily"), 0);
    assert_eq!(
        store.list_rules(None).unwrap().len(),
        1,
        "active rule stays"
    );

    // A new feedback row is removed by clear and by rule deletion cascade.
    store
        .learn(&LearnRequest {
            event_id: "fb-clean-e2".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-clean-u2".into(),
            db_generation: generation.clone(),
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用Neovim打开".into(),
                applied: vec![applied_ref(
                    "occ-clean-2",
                    &rule,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    store.delete_rule(&rule.id, true).unwrap();
    assert_eq!(
        query_count(&dir, "SELECT COUNT(*) FROM feedback_occurrences"),
        0
    );
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM feedback_daily"), 0);

    let rule2 = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    store
        .learn(&LearnRequest {
            event_id: "fb-clean-e3".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "fb-clean-u3".into(),
            db_generation: generation,
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用Neovim打开".into(),
                applied: vec![applied_ref(
                    "occ-clean-3",
                    &rule2,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    store.clear(true).unwrap();
    assert_eq!(
        query_count(&dir, "SELECT COUNT(*) FROM feedback_occurrences"),
        0
    );
    assert_eq!(query_count(&dir, "SELECT COUNT(*) FROM feedback_daily"), 0);
    assert_eq!(store.stats(fixed_now()).unwrap().feedback.attributable, 0);
}

#[test]
fn schema_two_upgrade_backs_up_and_creates_schema_three_feedback_tables() {
    let dir = TempDir::new().unwrap();
    let db_path = db_path_in(dir.path());
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        conn.execute_batch(include_str!("../migrations/0002_learning.sql"))
            .unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
        conn.execute(
            "INSERT INTO meta(key, value) VALUES ('db_generation', 'g-v2')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO rules(id, scope, source, target, state, origin, revision, created_at, updated_at)
             VALUES ('r-v2', 'personal', '旧词', 'OldTerm', 'pending', 'manual', 1, '2026-12-19T00:00:00Z', '2026-12-19T00:00:00Z')",
            [],
        )
        .unwrap();
    }
    let result = init(dir.path(), Some("ignored")).unwrap();
    assert_eq!(result.schema_version, 6);
    assert_eq!(result.migrated_from, Some(2));
    assert_eq!(
        mode(&db_path.with_file_name("memory.sqlite3.bak.v2")),
        0o600
    );
    assert_eq!(mode(&db_path), 0o600);
    let conn = Connection::open(&db_path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 6);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM feedback_daily", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM feedback_occurrences", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        0
    );
    assert!(conn
        .prepare("SELECT extra_hits FROM observations LIMIT 1")
        .is_ok());
    let ro = open_readonly(dir.path()).unwrap().unwrap();
    assert_eq!(ro.active_snapshot().unwrap().1.len(), 0);
    let store = open_store(dir.path(), fixed_now()).unwrap();
    assert_eq!(store.list_rules(None).unwrap().len(), 1);
}

#[test]
fn synthetic_feedback_fixture_replays_all_declared_outcomes() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/learning/feedback.json"
    );
    let text = std::fs::read_to_string(path).expect("read feedback fixture");
    let file: serde_json::Value = serde_json::from_str(&text).expect("parse feedback fixture");
    assert_eq!(file["version"], 1);
    let cases = file["cases"].as_array().unwrap();
    assert!(cases.len() >= 3);
    for case in cases {
        let dir = TempDir::new().unwrap();
        init(dir.path(), Some("g-test")).unwrap();
        {
            let store = open_store(dir.path(), fixed_now()).unwrap();
            let mode = case["policy_mode"].as_str().unwrap_or("shadow");
            if mode != "legacy" {
                store.set_policy_mode(mode, None).unwrap();
            }
        }
        let mut refs: std::collections::BTreeMap<String, memory_storage::RuleRecord> =
            std::collections::BTreeMap::new();
        {
            let store = open_store(dir.path(), fixed_now()).unwrap();
            for rule in case["rules"].as_array().unwrap() {
                let state = rule["state"].as_str().unwrap();
                let created = store
                    .add_rule(
                        rule["source"].as_str().unwrap(),
                        rule["target"].as_str().unwrap(),
                        state,
                        false,
                    )
                    .unwrap();
                refs.insert(rule["ref"].as_str().unwrap().to_string(), created);
            }
        }
        for event in case["events"].as_array().unwrap() {
            let now = parse_time(event["received_at"].as_str().unwrap()).unwrap();
            let store = open_store(dir.path(), now).unwrap();
            let mut segments = Vec::new();
            for segment in event["segments"].as_array().unwrap() {
                let mut applied = Vec::new();
                for app in segment["applied"].as_array().unwrap() {
                    let rule = refs
                        .get(app["rule_ref"].as_str().unwrap())
                        .expect("rule ref")
                        .clone();
                    let delta = app
                        .get("revision_delta")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    let revision = (rule.revision as i64 + delta).max(0) as u64;
                    let source_bytes = app["source_bytes"].as_array().unwrap();
                    let display_bytes = app["display_bytes"].as_array().unwrap();
                    applied.push(AppliedRef {
                        occurrence_id: app["occurrence_id"].as_str().unwrap().to_string(),
                        rule_id: rule.id.clone(),
                        revision,
                        from: app["from"].as_str().unwrap().to_string(),
                        to: app["to"].as_str().unwrap().to_string(),
                        source_bytes: ByteRange::new(
                            source_bytes[0].as_u64().unwrap() as usize,
                            source_bytes[1].as_u64().unwrap() as usize,
                        ),
                        display_bytes: ByteRange::new(
                            display_bytes[0].as_u64().unwrap() as usize,
                            display_bytes[1].as_u64().unwrap() as usize,
                        ),
                    });
                }
                segments.push(LearnSegment {
                    stage: segment["stage"].as_str().unwrap().to_string(),
                    before: segment["before"].as_str().unwrap().to_string(),
                    after: segment["after"].as_str().unwrap().to_string(),
                    applied,
                });
            }
            let outcome = store
                .learn(&LearnRequest {
                    event_id: event["event_id"].as_str().unwrap().to_string(),
                    created_at: event["created_at"].as_str().unwrap().to_string(),
                    utterance_id: event["utterance_id"].as_str().unwrap().to_string(),
                    db_generation: "g-test".to_string(),
                    segments,
                })
                .unwrap_or_else(|err| panic!("{}: learn failed: {err}", case["name"]));
            assert_eq!(
                outcome.duplicate,
                event["expect_duplicate"].as_bool().unwrap(),
                "{} / {} duplicate",
                case["name"],
                event["event_id"]
            );
            if let Some(expected) = event.get("expect_feedback") {
                assert_eq!(
                    outcome.feedback.kept as u64,
                    expected["kept"].as_u64().unwrap(),
                    "{} / {} kept",
                    case["name"],
                    event["event_id"]
                );
                assert_eq!(
                    outcome.feedback.reverted as u64,
                    expected["reverted"].as_u64().unwrap(),
                    "{} / {} reverted",
                    case["name"],
                    event["event_id"]
                );
                assert_eq!(
                    outcome.feedback.competing as u64,
                    expected["competing"].as_u64().unwrap(),
                    "{} / {} competing",
                    case["name"],
                    event["event_id"]
                );
                assert_eq!(
                    outcome.feedback.unknown as u64,
                    expected["unknown"].as_u64().unwrap(),
                    "{} / {} unknown",
                    case["name"],
                    event["event_id"]
                );
            }
        }
        let store = open_store(dir.path(), fixed_now()).unwrap();
        let rules = store.list_rules(None).unwrap();
        if let Some(expected_rules) = case["events"]
            .as_array()
            .unwrap()
            .last()
            .and_then(|e| e.get("expect_rules"))
        {
            for expected in expected_rules.as_array().unwrap() {
                let rule = refs
                    .get(expected["ref"].as_str().unwrap())
                    .expect("rule ref");
                let current = rules.iter().find(|r| r.id == rule.id).unwrap();
                assert_eq!(
                    current.state,
                    expected["state"].as_str().unwrap(),
                    "{} rule state",
                    case["name"]
                );
            }
        }
        if case["events"].as_array().unwrap().iter().any(|e| {
            e.get("expect_no_positive_votes")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        }) {
            assert_eq!(store.stats(fixed_now()).unwrap().observations.votes, 0);
        }
        if let Some(first) = case["events"].as_array().unwrap().first() {
            if first
                .get("expect_no_reverse_rule")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                assert!(!rules
                    .iter()
                    .any(|r| r.source == "Neovim" || r.target == "牛维姆"));
            }
        }
    }
}

#[test]
fn protected_paths_and_inline_commands_produce_zero_observations() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    store
        .set_policy_mode(memory_storage::MODE_SHADOW, None)
        .unwrap();
    let generation = store.db_generation().to_string();
    let outcome = store
        .learn(&request(
            "prot-e1",
            "prot-u1",
            &generation,
            vec![segment(
                "asr",
                "打开 /tmp/派森 和 $ 派森 启动",
                "打开 /tmp/Python 和 $ Python 启动",
            )],
        ))
        .unwrap();
    assert_eq!(outcome.candidates, 0);
    assert_eq!(store.stats(fixed_now()).unwrap().observations.votes, 0);
    assert_eq!(
        store
            .observations(fixed_now(), true, None, None)
            .unwrap()
            .observations
            .len(),
        0
    );
    let skipped = store.stats(fixed_now()).unwrap().skipped;
    assert!(skipped
        .keys()
        .any(|reason| reason.starts_with("protected_")));
}

#[test]
fn grouped_review_orders_risk_and_batch_approves_selected_aliases() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let a = store.add_rule("A", "Neovim", STATE_PENDING, false).unwrap();
    let b = store.add_rule("B", "Neovim", STATE_PENDING, false).unwrap();
    let c = store.add_rule("C", "Neovim", STATE_PENDING, false).unwrap();
    let normal = store.add_rule("Xal", "Zed", STATE_PENDING, false).unwrap();
    store
        .add_rule("Shared", "OtherTerm", STATE_ACTIVE, false)
        .unwrap();
    store
        .add_rule("Shared", "Neovim", STATE_PENDING, false)
        .unwrap();
    let paused = store
        .add_rule("PausedAlias", "Neovim", STATE_PENDING, false)
        .unwrap();
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute(
            "UPDATE rules SET state = 'paused' WHERE id = ?1",
            [&paused.id],
        )
        .unwrap();
    }
    // Default review order remains created_at/id and does not expose groups.
    let plain = store.review_rules().unwrap();
    assert_eq!(plain.len(), 6, "pending/paused rules only");
    let groups = store.review_rules_grouped(fixed_now()).unwrap();
    assert_eq!(
        groups.len(),
        2,
        "Neovim risk group first, Zed normal second"
    );
    assert_eq!(groups[0].target, "Neovim");
    assert!(groups[0].risk);
    assert_eq!(groups[1].target, "Zed");
    assert!(!groups[1].risk);
    let aliases = &groups[0].aliases;
    assert!(
        aliases[0].risk_reasons.contains(&"paused".to_string()),
        "paused alias sorts first: {:?}",
        aliases[0]
    );
    assert!(aliases
        .iter()
        .any(|a| a.source == "Shared" && a.risk_reasons.contains(&"conflict".to_string())));
    assert!(groups[1].aliases.iter().any(|a| a.id == normal.id));
    // Same target aliases remain independent; approve only two of three.
    let approved = store
        .approve_rules_batch(
            &[(a.id.clone(), a.revision), (b.id.clone(), b.revision)],
            false,
        )
        .unwrap();
    assert_eq!(approved.len(), 2);
    assert!(approved.iter().all(|r| r.state == STATE_ACTIVE));
    assert!(approved.iter().all(|r| r.revision == 2));
    let c_after = store
        .list_rules(None)
        .unwrap()
        .into_iter()
        .find(|r| r.id == c.id)
        .unwrap();
    assert_eq!(c_after.state, STATE_PENDING);
    assert_eq!(c_after.revision, 1);
    // Rejection/disable of one alias does not affect the other approved alias.
    store.disable_rule(&a.id).unwrap();
    let b_after = store
        .list_rules(None)
        .unwrap()
        .into_iter()
        .find(|r| r.id == b.id)
        .unwrap();
    assert_eq!(b_after.state, STATE_ACTIVE);
}

#[test]
fn batch_approve_rolls_back_on_stale_revision_duplicate_source_and_conflict() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let a = store.add_rule("A", "Neovim", STATE_PENDING, false).unwrap();
    let b = store.add_rule("B", "Neovim", STATE_PENDING, false).unwrap();
    let s1 = store.add_rule("S", "T1", STATE_PENDING, false).unwrap();
    let s2 = store.add_rule("S", "T2", STATE_PENDING, false).unwrap();
    let old = store
        .add_rule("Src", "OldTarget", STATE_ACTIVE, false)
        .unwrap();
    let new = store
        .add_rule("Src", "NewTarget", STATE_PENDING, false)
        .unwrap();

    // Stale revision in one item rolls back the whole batch.
    let err = store
        .approve_rules_batch(&[(a.id.clone(), 1), (b.id.clone(), 99)], false)
        .unwrap_err();
    assert_eq!(err.code(), "revision_mismatch");
    assert!(store
        .list_rules(None)
        .unwrap()
        .iter()
        .all(|r| r.state == STATE_PENDING || r.state == STATE_ACTIVE));
    assert_eq!(
        store
            .list_rules(None)
            .unwrap()
            .into_iter()
            .find(|r| r.id == a.id)
            .unwrap()
            .state,
        STATE_PENDING
    );

    // Same source with different targets in one batch is rejected as conflict.
    let err = store
        .approve_rules_batch(&[(s1.id.clone(), 1), (s2.id.clone(), 1)], true)
        .unwrap_err();
    assert_eq!(err.code(), "conflict");
    assert_eq!(
        store
            .list_rules(None)
            .unwrap()
            .into_iter()
            .find(|r| r.id == s1.id)
            .unwrap()
            .state,
        STATE_PENDING
    );
    assert_eq!(
        store
            .list_rules(None)
            .unwrap()
            .into_iter()
            .find(|r| r.id == s2.id)
            .unwrap()
            .state,
        STATE_PENDING
    );

    // Unconfirmed active conflict fails; --confirm-conflict disables the old
    // active rule and approves the selected target atomically.
    let err = store
        .approve_rules_batch(&[(new.id.clone(), new.revision)], false)
        .unwrap_err();
    assert_eq!(err.code(), "conflict");
    let old_before = store
        .list_rules(None)
        .unwrap()
        .into_iter()
        .find(|r| r.id == old.id)
        .unwrap();
    assert_eq!(old_before.state, STATE_ACTIVE);
    assert_eq!(old_before.revision, 1);
    let approved = store
        .approve_rules_batch(&[(new.id.clone(), new.revision)], true)
        .unwrap();
    assert_eq!(approved[0].state, STATE_ACTIVE);
    assert_eq!(approved[0].revision, 2);
    let rules = store.list_rules(None).unwrap();
    let old_after = rules.iter().find(|r| r.id == old.id).unwrap();
    assert_eq!(old_after.state, STATE_DISABLED);
    assert_eq!(old_after.revision, 2);
    let active_for_source: Vec<_> = rules
        .iter()
        .filter(|r| r.source == "Src" && r.state == STATE_ACTIVE)
        .collect();
    assert_eq!(active_for_source.len(), 1);
}

#[test]
fn concurrent_batch_approve_never_leaves_dual_active() {
    use std::sync::{Arc, Barrier};

    let dir = TempDir::new().unwrap();
    {
        let store = init_store(&dir);
        store
            .add_rule("Race", "NewTerm", STATE_PENDING, false)
            .unwrap();
    }
    let id = {
        let store = open_store(dir.path(), fixed_now()).unwrap();
        store.list_rules(None).unwrap()[0].id.clone()
    };
    let barrier = Arc::new(Barrier::new(2));
    let path = dir.path().to_path_buf();
    let mut handles = Vec::new();
    for _ in 0..2 {
        let barrier = barrier.clone();
        let path = path.clone();
        let id = id.clone();
        handles.push(std::thread::spawn(move || {
            let store = open_store(&path, fixed_now()).unwrap();
            barrier.wait();
            store.approve_rules_batch(&[(id, 1)], false)
        }));
    }
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let ok = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(ok, 1, "one expected-revision approval wins");
    let errors: Vec<_> = results.iter().filter_map(|r| r.as_ref().err()).collect();
    assert!(errors
        .iter()
        .all(|err| matches!(err.code(), "revision_mismatch" | "conflict")));
    let store = open_store(dir.path(), fixed_now()).unwrap();
    let rules = store.list_rules(None).unwrap();
    assert_eq!(
        rules
            .iter()
            .filter(|r| r.state == STATE_ACTIVE && r.source == "Race")
            .count(),
        1
    );
    assert_eq!(rules[0].revision, 2);
}

#[test]
fn hotword_export_deduplicates_sorts_and_excludes_unconfirmed_and_newline_targets() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    store
        .add_rule("纽维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    store
        .add_rule("ZedSrc", "Zed", STATE_ACTIVE, false)
        .unwrap();
    store
        .add_rule("AlphaSrc", "AlphaTerm", STATE_ACTIVE, false)
        .unwrap();
    let bad = store
        .add_rule("BadSrc", "Bad\nTarget", STATE_ACTIVE, false)
        .unwrap();
    let auto = store
        .add_rule("AutoSrc", "AutoTerm", STATE_ACTIVE, false)
        .unwrap();
    let paused = store
        .add_rule("PausedSrc", "PausedTerm", STATE_ACTIVE, false)
        .unwrap();
    let disabled = store
        .add_rule("DisabledSrc", "DisabledTerm", STATE_ACTIVE, false)
        .unwrap();
    {
        let conn = Connection::open(db_path_in(dir.path())).unwrap();
        conn.execute(
            "INSERT INTO rule_meta(rule_id, auto_policy_version, auto_revision, confirmed_revision)
             VALUES (?1, 'dynamic-v2', 1, NULL)
             ON CONFLICT(rule_id) DO UPDATE SET
               auto_policy_version = excluded.auto_policy_version,
               auto_revision = excluded.auto_revision,
               confirmed_revision = excluded.confirmed_revision",
            [&auto.id],
        )
        .unwrap();
        conn.execute(
            "UPDATE rules SET state = 'paused' WHERE id = ?1",
            [&paused.id],
        )
        .unwrap();
        conn.execute(
            "UPDATE rules SET state = 'disabled' WHERE id = ?1",
            [&disabled.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO commits(event_id, utterance_id, committed_at)
             VALUES ('h-e1','h-u1','2026-12-20T02:00:00Z'),
                    ('h-e2','h-u2','2026-12-20T02:00:00Z'),
                    ('h-e3','h-u3','2026-12-20T02:00:00Z')",
            [],
        )
        .unwrap();
        for (source, target, utterance) in [
            ("牛维姆", "Neovim", "h-u1"),
            ("牛维姆", "Neovim", "h-u2"),
            ("纽维姆", "Neovim", "h-u3"),
            ("ZedSrc", "Zed", "h-u1"),
        ] {
            conn.execute(
                "INSERT INTO observations(
                   scope, source, target, utterance_id, category, occurrences,
                   feature_version, received_at, received_date, extra_hits
                 ) VALUES ('personal', ?1, ?2, ?3, 'term_like', 1, ?4,
                           '2026-12-20T02:00:00Z', '2026-12-20', 0)",
                rusqlite::params![
                    source,
                    target,
                    utterance,
                    memory_core::features::FEATURE_VERSION
                ],
            )
            .unwrap();
        }
    }
    let export = store.export_hotwords().unwrap();
    assert_eq!(
        export.targets,
        vec![
            "Neovim".to_string(),
            "Zed".to_string(),
            "AlphaTerm".to_string()
        ],
        "votes desc, then recent use desc, then term asc; bad=excluded"
    );
    assert!(!export.targets.iter().any(|t| t.contains("AutoTerm")));
    assert!(!export.targets.iter().any(|t| t.contains("PausedTerm")));
    assert!(!export.targets.iter().any(|t| t.contains("DisabledTerm")));
    assert!(!export.targets.iter().any(|t| t.contains('\n')));
    let _ = bad;
}

#[test]
fn symlink_database_backup_and_private_file_paths_are_rejected() {
    let dir = TempDir::new().unwrap();
    let victim = dir.path().join("victim.txt");
    fs::write(&victim, b"keep").unwrap();
    let victim_mode = mode(&victim);
    let db_path = db_path_in(dir.path());
    std::os::unix::fs::symlink(&victim, &db_path).unwrap();
    let err = init(dir.path(), Some("g-symlink")).unwrap_err();
    assert_eq!(err.code(), "io_error");
    assert_eq!(fs::read(&victim).unwrap(), b"keep");
    assert_eq!(mode(&victim), victim_mode);
    std::fs::remove_file(&db_path).unwrap();

    let backup_dir = TempDir::new().unwrap();
    let backup_db = db_path_in(backup_dir.path());
    {
        let conn = Connection::open(&backup_db).unwrap();
        conn.execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
    }
    let backup_victim = backup_dir.path().join("backup-victim.txt");
    fs::write(&backup_victim, b"original").unwrap();
    std::os::unix::fs::symlink(
        &backup_victim,
        backup_db.with_file_name("memory.sqlite3.bak.v1"),
    )
    .unwrap();
    let err = init(backup_dir.path(), None).unwrap_err();
    assert_eq!(err.code(), "io_error");
    assert_eq!(fs::read(&backup_victim).unwrap(), b"original");

    let out_dir = TempDir::new().unwrap();
    let out = out_dir.path().join("export.json");
    memory_storage::write_private_file(&out, b"first").unwrap();
    assert_eq!(mode(&out), 0o600);
    let out_victim = out_dir.path().join("out-victim.txt");
    fs::write(&out_victim, b"safe").unwrap();
    let link = out_dir.path().join("link.json");
    std::os::unix::fs::symlink(&out_victim, &link).unwrap();
    assert!(memory_storage::write_private_file(&link, b"overwrite").is_err());
    assert_eq!(fs::read(&out_victim).unwrap(), b"safe");

    let empty_dir = TempDir::new().unwrap();
    let empty_db = db_path_in(empty_dir.path());
    fs::write(&empty_db, b"").unwrap();
    assert!(matches!(
        open_store(empty_dir.path(), fixed_now()),
        Err(StorageError::NotInitialized)
    ));
    assert_eq!(fs::metadata(&empty_db).unwrap().len(), 0);
}

#[test]
fn active_rule_edit_preserves_confirmation_and_scopes_feedback_to_revision() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let rule = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let start = "用Neovim打开".find("Neovim").unwrap();
    let keep = store
        .learn(&LearnRequest {
            event_id: "edit-fb-e".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "edit-fb-u".into(),
            db_generation: generation,
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用Neovim打开".into(),
                applied: vec![applied_ref(
                    "occ-edit-keep",
                    &rule,
                    1,
                    "牛维姆",
                    "Neovim",
                    start,
                )],
            }],
        })
        .unwrap();
    assert_eq!(keep.feedback.kept, 1);
    let edited = store.edit_rule(&rule.id, None, Some("Vim"), false).unwrap();
    assert_eq!(edited.revision, 2);
    let explain = store.explain(fixed_now(), "牛维姆").unwrap();
    assert_eq!(explain.rules[0].revision, 2);
    assert!(explain.rules[0].confirmed);
    assert_eq!(
        explain.rules[0].feedback,
        memory_storage::FeedbackTotals::default()
    );
    let hotwords = store.export_hotwords().unwrap();
    assert!(hotwords.targets.iter().any(|target| target == "Vim"));
    let readonly = open_readonly(dir.path()).unwrap().unwrap();
    let snapshot = readonly.suggestion_snapshot().unwrap();
    assert!(snapshot
        .confirmed_aliases
        .iter()
        .any(|alias| alias.source == "牛维姆" && alias.target == "Vim"));
    assert_eq!(store.stats(fixed_now()).unwrap().feedback.kept, 1);
}

#[test]
fn forged_applied_refs_and_invalid_legacy_coordinates_never_pause_or_learn_reverse() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let generation = store.db_generation().to_string();
    let rule = store
        .add_rule("牛维姆", "Neovim", STATE_ACTIVE, false)
        .unwrap();
    let forged = store
        .learn(&LearnRequest {
            event_id: "forge-e".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "forge-u".into(),
            db_generation: generation.clone(),
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Vim打开".into(),
                after: "用Emacs打开".into(),
                applied: vec![applied_ref("occ-forge", &rule, 1, "Emacs", "Vim", 3)],
            }],
        })
        .unwrap();
    assert_eq!(forged.paused, 0);
    let current = store.list_rules(None).unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].state, STATE_ACTIVE);
    assert_eq!(current[0].revision, 1);

    let invalid = store
        .learn(&LearnRequest {
            event_id: "invalid-coord-e".into(),
            created_at: "2026-12-20T02:00:00Z".into(),
            utterance_id: "invalid-coord-u".into(),
            db_generation: generation,
            segments: vec![LearnSegment {
                stage: "asr".into(),
                before: "用Neovim打开".into(),
                after: "用牛维姆打开".into(),
                applied: vec![AppliedRef {
                    occurrence_id: "occ-stale".into(),
                    rule_id: rule.id.clone(),
                    revision: 1,
                    from: "牛维姆".into(),
                    to: "Neovim".into(),
                    source_bytes: ByteRange::new(3, 12),
                    display_bytes: ByteRange::new(0, 3),
                }],
            }],
        })
        .unwrap();
    assert_eq!(invalid.candidates, 0);
    assert_eq!(invalid.skipped.get("applied_coordinate_invalid"), Some(&1));
    let rules = store.list_rules(None).unwrap();
    assert!(rules.iter().all(|rule| rule.source != "Neovim"));
}

#[test]
fn overturn_detection_checks_the_edited_occurrence_not_global_text() {
    for mode in ["legacy", "shadow"] {
        let dir = TempDir::new().unwrap();
        let store = init_store(&dir);
        if mode == "shadow" {
            store.set_policy_mode("shadow", None).unwrap();
        }
        let generation = store.db_generation().to_string();
        let outcome = store
            .learn(&request(
                &format!("overturn-{mode}-e"),
                &format!("overturn-{mode}-u"),
                &generation,
                vec![
                    segment("asr", "用牛维姆和NeoVim", "用NeoVim和NeoVim"),
                    segment("polish_1", "用NeoVim和NeoVim", "用牛维姆和NeoVim"),
                ],
            ))
            .unwrap();
        assert_eq!(outcome.candidates, 0, "{mode}");
        assert_eq!(outcome.skipped.get("overturned"), Some(&1), "{mode}");
        assert!(store.list_rules(None).unwrap().is_empty(), "{mode}");
    }
}

#[test]
fn explain_shows_extra_hits_veto_and_observation_limit_zero_is_empty() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    store.set_policy_mode("shadow", None).unwrap();
    let generation = store.db_generation().to_string();
    let outcome = store
        .learn(&request(
            "extra-hits-e",
            "extra-hits-u",
            &generation,
            vec![segment(
                "asr",
                "用Neovim打开，Neovim和Neovim",
                "用NeoVim打开，Neovim和Neovim",
            )],
        ))
        .unwrap();
    assert!(!outcome.skipped.contains_key("extra_hits_review_only"));
    let explain = store.explain(fixed_now(), "Neovim").unwrap();
    let pair = explain
        .pairs
        .iter()
        .find(|pair| pair.target == "NeoVim")
        .expect("Neovim -> NeoVim observation");
    assert!(
        pair.veto_reasons
            .iter()
            .any(|reason| reason == "extra_hits_review_only"),
        "{:?}",
        pair.veto_reasons
    );
    let zero = store
        .observations(fixed_now(), true, None, Some(0))
        .unwrap();
    assert!(zero.observations.is_empty());
}

#[test]
fn strategy_coverage_ratio_is_bounded_by_recordings() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    store.set_policy_mode("shadow", None).unwrap();
    let generation = store.db_generation().to_string();
    for i in 0..3 {
        store
            .learn(&request(
                &format!("coverage-e-{i}"),
                &format!("coverage-u-{i}"),
                &generation,
                vec![segment("asr", "用ruxt和牛维姆打开", "用ruSt和Node.js打开")],
            ))
            .unwrap();
    }
    let report = store.evaluate(fixed_now()).unwrap();
    assert!(report.recordings <= 3);
    for strategy in report.strategies {
        if let Some(ratio) = strategy.coverage_ratio {
            assert!(
                (0.0..=1.0).contains(&ratio),
                "{} coverage ratio {ratio} exceeds 1 (coverage {}, recordings {})",
                strategy.strategy,
                strategy.coverage,
                report.recordings
            );
        }
        assert!(strategy.coverage <= report.recordings);
    }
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
