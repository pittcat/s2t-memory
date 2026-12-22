use memory_storage::{
    init, open_readonly, open_store, ApproveBatchItem, ConfirmAction, ConfirmRequest,
    ExportDocument, ExportRule, LearnRequest, LearnSegment, MatchMode, ModeManifest, Store,
    STATE_ACTIVE, STATE_PENDING,
};
use tempfile::TempDir;
fn fixed_now() -> time::OffsetDateTime {
    time::OffsetDateTime::from_unix_timestamp(1797904800).unwrap()
}

fn init_store(dir: &TempDir) -> Store {
    init(dir.path(), Some("g-match-mode-test")).unwrap();
    open_store(dir.path(), fixed_now()).unwrap()
}

#[test]
fn rule_modes_validate_persist_edit_approve_and_preview_tokens() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let rule = store
        .add_rule_with_mode(
            "Open Code",
            "Opencode",
            STATE_ACTIVE,
            false,
            MatchMode::Normalized,
            None,
        )
        .unwrap();
    assert_eq!(rule.match_mode, MatchMode::Normalized);

    // Invalid normalized sources and modes are rejected with no writes.
    let err = store
        .add_rule_with_mode(
            "Open--Code",
            "Opencode",
            STATE_ACTIVE,
            false,
            MatchMode::Normalized,
            None,
        )
        .unwrap_err();
    assert_eq!(err.code(), "invalid_rule");

    // Edit only the mode: revision bumps and old mode is replaced.
    let edited = store
        .edit_rule_with_mode(
            &rule.id,
            None,
            None,
            Some(MatchMode::CaseInsensitive),
            false,
            None,
        )
        .unwrap();
    assert_eq!(edited.revision, 2);
    assert_eq!(edited.match_mode, MatchMode::CaseInsensitive);
    // Repeating the same mode is a no-op (no new revision).
    let same = store
        .edit_rule_with_mode(
            &rule.id,
            None,
            None,
            Some(MatchMode::CaseInsensitive),
            false,
            None,
        )
        .unwrap();
    assert_eq!(same.revision, 2);

    // Short-word relaxed mode requires a bound preview token.
    let err = store
        .add_rule_with_mode(
            "go",
            "Go",
            STATE_ACTIVE,
            false,
            MatchMode::CaseInsensitive,
            None,
        )
        .unwrap_err();
    assert_eq!(err.code(), "preview_required");
    let readonly = open_readonly(dir.path()).unwrap().unwrap();
    let preview = readonly
        .preview_rule_change(
            "go",
            "Go",
            MatchMode::CaseInsensitive,
            Some("please go"),
            None,
        )
        .unwrap();
    assert!(preview.preview_required);
    let token = preview.preview_token.clone().unwrap();
    // Preview is read-only and does not change rule count.
    assert_eq!(store.list_rules(None).unwrap().len(), 1);
    // Stale token fails, current token succeeds.
    let err = store
        .add_rule_with_mode(
            "go",
            "Go",
            STATE_ACTIVE,
            false,
            MatchMode::CaseInsensitive,
            Some("ptok-bad"),
        )
        .unwrap_err();
    assert_eq!(err.code(), "stale_suggestion");
    let added = store
        .add_rule_with_mode(
            "go",
            "Go",
            STATE_ACTIVE,
            false,
            MatchMode::CaseInsensitive,
            Some(&token),
        )
        .unwrap();
    assert_eq!(added.match_mode, MatchMode::CaseInsensitive);

    // Approve batch carries modes and rolls back on stale revision.
    let pending = store
        .add_rule_with_mode(
            "Git Hub",
            "GitHub",
            STATE_PENDING,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let err = store
        .approve_rules_batch_with_modes(
            &[
                ApproveBatchItem {
                    id: pending.id.clone(),
                    expected_revision: pending.revision,
                    match_mode: Some(MatchMode::CaseInsensitive),
                    preview_token: None,
                },
                ApproveBatchItem {
                    id: "missing".into(),
                    expected_revision: 1,
                    match_mode: None,
                    preview_token: None,
                },
            ],
            false,
        )
        .unwrap_err();
    assert_eq!(err.code(), "not_found");
    assert_eq!(
        store
            .list_rules(None)
            .unwrap()
            .into_iter()
            .find(|r| r.id == pending.id)
            .unwrap()
            .state,
        STATE_PENDING
    );
    let approved = store
        .approve_rules_batch_with_modes(
            &[ApproveBatchItem {
                id: pending.id.clone(),
                expected_revision: pending.revision,
                match_mode: Some(MatchMode::Normalized),
                preview_token: None,
            }],
            false,
        )
        .unwrap();
    assert_eq!(approved[0].match_mode, MatchMode::Normalized);
    assert_eq!(approved[0].state, STATE_ACTIVE);
}

#[test]
fn export_import_preserve_modes_and_legacy_json_defaults_exact() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    store
        .add_rule_with_mode(
            "Open Code",
            "Opencode",
            STATE_PENDING,
            false,
            MatchMode::Normalized,
            None,
        )
        .unwrap();
    let doc = store.export_document().unwrap();
    assert_eq!(doc.rules[0].match_mode, MatchMode::Normalized);
    let json = serde_json::to_string(&doc).unwrap();
    assert!(json.contains("\"match_mode\":\"normalized\""));

    // Legacy JSON without match_mode defaults to exact.
    let legacy: ExportDocument = serde_json::from_str(
        r#"{"v":1,"kind":"s2t-memory-export","exported_at":"2026-12-22T02:00:00Z","rules":[{"scope":"personal","source":"Git Hub","target":"GitHub","state":"pending","origin":"manual","revision":1,"created_at":"2026-12-22T02:00:00Z","updated_at":"2026-12-22T02:00:00Z"}]}"#,
    )
    .unwrap();
    assert_eq!(legacy.rules[0].match_mode, MatchMode::Exact);

    let dir2 = TempDir::new().unwrap();
    let store2 = init_store(&dir2);
    let report = store2.import_document(&doc, true).unwrap();
    assert_eq!(report.imported, 1);
    let imported = store2.list_rules(Some(STATE_PENDING)).unwrap();
    assert_eq!(imported[0].match_mode, MatchMode::Normalized);
    // Invalid normalized source is rejected before writing.
    let bad = ExportDocument {
        v: 1,
        kind: "s2t-memory-export".into(),
        exported_at: "2026-12-22T02:00:00Z".into(),
        rules: vec![ExportRule {
            scope: "personal".into(),
            source: "Open--Code".into(),
            target: "Opencode".into(),
            state: STATE_PENDING.into(),
            origin: "manual".into(),
            revision: 1,
            created_at: "2026-12-22T02:00:00Z".into(),
            updated_at: "2026-12-22T02:00:00Z".into(),
            match_mode: MatchMode::Normalized,
        }],
    };
    assert_eq!(
        store2.import_document(&bad, true).unwrap_err().code(),
        "invalid_export"
    );
}

#[test]
fn preview_mode_manifest_apply_and_reverse_restore_modes() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let rule = store
        .add_rule_with_mode(
            "Open Code",
            "Opencode",
            STATE_ACTIVE,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let readonly = open_readonly(dir.path()).unwrap().unwrap();
    let preview = readonly
        .preview_rule_change(
            "Open Code",
            "Opencode",
            MatchMode::Normalized,
            Some("用OPEN-CODE和Open Code"),
            None,
        )
        .unwrap();
    assert!(preview.proposed.applied.len() >= 2);
    assert_eq!(preview.baseline.applied.len(), 1);
    let manifest = readonly
        .build_mode_manifest(
            "2026-12-22T02:00:00Z",
            std::slice::from_ref(&rule.id),
            None,
            &[],
            false,
        )
        .unwrap();
    assert_eq!(manifest.entries.len(), 1);
    assert_eq!(manifest.entries[0].new_mode, MatchMode::Normalized);
    let report = store.apply_mode_manifest(&manifest).unwrap();
    assert_eq!(report.applied[0].new_mode, MatchMode::Normalized);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules[0].match_mode, MatchMode::Normalized);
    assert_eq!(rules[0].revision, 2);
    // Reverse manifest switches back to exact, bumping revision again.
    let reverse: ModeManifest = report.reverse_manifest;
    let reversed = store.apply_mode_manifest(&reverse).unwrap();
    assert_eq!(reversed.applied[0].new_mode, MatchMode::Exact);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules[0].match_mode, MatchMode::Exact);
    assert_eq!(rules[0].revision, 3);
    // Re-applying the stale first manifest is rejected with zero writes.
    let err = store.apply_mode_manifest(&manifest).unwrap_err();
    assert!(matches!(
        err.code(),
        "revision_mismatch" | "stale_suggestion"
    ));
    assert_eq!(store.list_rules(None).unwrap()[0].revision, 3);
}

#[test]
fn normalized_revert_and_feedback_attribute_original_rule() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let rule = store
        .add_rule_with_mode(
            "Open Code",
            "Opencode",
            STATE_ACTIVE,
            false,
            MatchMode::Normalized,
            None,
        )
        .unwrap();
    let generation = store.db_generation().to_string();
    // Save feedback for the variant OPEN-CODE; it must attribute to the rule
    // and must not create a case-variant alias rule.
    // Correct output in applied form for keep feedback.
    let keep = LearnRequest {
        event_id: "e-keep".into(),
        created_at: "2026-12-22T02:00:00Z".into(),
        utterance_id: "u-keep".into(),
        db_generation: generation.clone(),
        segments: vec![LearnSegment {
            stage: "asr".into(),
            before: "用Opencode写".into(),
            after: "用Opencode写".into(),
            applied: vec![memory_core::AppliedRef {
                occurrence_id: format!("occ-{}-3-11", rule.id),
                rule_id: rule.id.clone(),
                revision: 1,
                from: "OPEN-CODE".into(),
                to: "Opencode".into(),
                source_bytes: memory_core::ByteRange::new(3, 11),
                display_bytes: memory_core::ByteRange::new(3, 11),
            }],
        }],
    };
    let outcome = store.learn(&keep).unwrap();
    assert_eq!(outcome.feedback.kept, 1);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules.len(), 1, "no case-variant alias rule created");
    assert_eq!(rules[0].id, rule.id);

    // Legal variant revert pauses the rule once and adds reverted evidence.
    let revert = LearnRequest {
        event_id: "e-revert".into(),
        created_at: "2026-12-22T02:00:00Z".into(),
        utterance_id: "u-revert".into(),
        db_generation: generation.clone(),
        segments: vec![LearnSegment {
            stage: "asr".into(),
            before: "用Opencode写".into(),
            after: "用OPEN-CODE写".into(),
            applied: vec![memory_core::AppliedRef {
                occurrence_id: format!("occ-{}-3-11-rev", rule.id),
                rule_id: rule.id.clone(),
                revision: 1,
                from: "OPEN-CODE".into(),
                to: "Opencode".into(),
                source_bytes: memory_core::ByteRange::new(3, 11),
                display_bytes: memory_core::ByteRange::new(3, 11),
            }],
        }],
    };
    let outcome = store.learn(&revert).unwrap();
    assert_eq!(outcome.paused, 1);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules[0].state, "paused");
    assert_eq!(rules[0].revision, 2);

    // Invalid revert input with extra prefix must not pause an active rule.
    let rule2 = store
        .add_rule_with_mode(
            "Git Hub",
            "GitHub",
            STATE_ACTIVE,
            false,
            MatchMode::Normalized,
            None,
        )
        .unwrap();
    let bad_revert = LearnRequest {
        event_id: "e-bad".into(),
        created_at: "2026-12-22T02:00:00Z".into(),
        utterance_id: "u-bad".into(),
        db_generation: generation,
        segments: vec![LearnSegment {
            stage: "asr".into(),
            before: "用GitHub写".into(),
            after: "用xGit-Hub写".into(),
            applied: vec![memory_core::AppliedRef {
                occurrence_id: "occ-bad".into(),
                rule_id: rule2.id.clone(),
                revision: 1,
                from: "xGit-Hub".into(),
                to: "GitHub".into(),
                source_bytes: memory_core::ByteRange::new(3, 11),
                display_bytes: memory_core::ByteRange::new(3, 11),
            }],
        }],
    };
    let outcome = store.learn(&bad_revert).unwrap();
    assert_eq!(outcome.paused, 0);
    assert_eq!(
        store
            .list_rules(None)
            .unwrap()
            .into_iter()
            .find(|r| r.id == rule2.id)
            .unwrap()
            .state,
        STATE_ACTIVE
    );

    // Confirm add/approve accept modes with preview token binding.
    let gen2 = store.db_generation().to_string();
    let confirm = ConfirmRequest {
        db_generation: gen2,
        action: ConfirmAction::Add {
            source: "Neo Vim".into(),
            target: "Neovim".into(),
            state: STATE_ACTIVE.into(),
            match_mode: Some(MatchMode::Normalized),
            preview_token: None,
        },
        confirm_conflict: false,
        related_rules: vec![],
    };
    let confirmed = store.confirm_suggestion(&confirm).unwrap();
    assert_eq!(confirmed.match_mode, MatchMode::Normalized);
}
