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

fn learn_guarded(store: &Store, req: &LearnRequest) -> memory_storage::LearnOutcome {
    store
        .learn_with_options(
            req,
            &memory_storage::LearnOptions {
                learning_guard: true,
                project_id: None,
            },
        )
        .unwrap()
}

fn learn_req(
    generation: &str,
    event: &str,
    utterance: &str,
    segments: Vec<LearnSegment>,
) -> LearnRequest {
    LearnRequest {
        event_id: event.into(),
        created_at: "2026-12-22T02:00:00Z".into(),
        utterance_id: utterance.into(),
        db_generation: generation.to_string(),
        segments,
    }
}

fn split_seg(before: &str, after: &str) -> LearnSegment {
    LearnSegment {
        stage: "asr".into(),
        before: before.into(),
        after: after.into(),
        applied: Vec::new(),
    }
}

#[test]
fn split_learn_links_confirmed_rule_without_duplicate_learning() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let rule = store
        .add_rule_with_mode(
            "Cmax",
            "DemoTerm",
            STATE_ACTIVE,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let gen = store.db_generation().to_string();

    // AE1: read-only link before confirmation; rule unchanged; no pending/vote.
    for n in 0..3 {
        let outcome = learn_guarded(
            &store,
            &learn_req(
                &gen,
                &format!("e-split-{n}"),
                &format!("u-split-{n}"),
                vec![split_seg("用 C max。", "用 DemoTerm。")],
            ),
        );
        assert_eq!(
            outcome.candidates, 0,
            "linked edit must not create votes/pending"
        );
        assert_eq!(outcome.split_suggestions.len(), 1);
        let s = &outcome.split_suggestions[0];
        assert_eq!(s.rule_id.as_deref(), Some(rule.id.as_str()));
        assert_eq!(s.expected_revision, Some(1));
        assert!(s.applicable);
        assert_eq!(s.source, "C max");
        assert_eq!(s.target, "DemoTerm");
        assert_eq!(s.before_bytes, memory_core::ByteRange::new(4, 9));
        assert_eq!(s.after_bytes, memory_core::ByteRange::new(4, 12));
        let unchanged = store.list_rules(None).unwrap();
        assert_eq!(unchanged.len(), 1);
        assert_eq!(unchanged[0].source, "Cmax");
        assert_eq!(unchanged[0].revision, 1);
        assert_eq!(unchanged[0].match_mode, MatchMode::Exact);

        // Same event remains deduplicated.
        let dup = learn_guarded(
            &store,
            &learn_req(
                &gen,
                &format!("e-split-{n}"),
                &format!("u-split-{n}"),
                vec![split_seg("用 C max。", "用 DemoTerm。")],
            ),
        );
        assert!(dup.duplicate);
        assert!(dup.split_suggestions.is_empty());
    }

    // Shadow and auto policy branches share linkage and exclusion.
    store.set_policy_mode("shadow", None).unwrap();
    for n in 3..5 {
        let outcome = learn_guarded(
            &store,
            &learn_req(
                &gen,
                &format!("e-split-{n}"),
                &format!("u-split-{n}"),
                vec![split_seg("用 C max。", "用 DemoTerm。")],
            ),
        );
        assert_eq!(outcome.candidates, 0);
        assert_eq!(outcome.split_suggestions.len(), 1);
        assert_eq!(
            outcome.split_suggestions[0].rule_id.as_deref(),
            Some(rule.id.as_str())
        );
        assert_eq!(store.list_rules(None).unwrap().len(), 1);
    }

    // learning_guard = false -> no suggestions.
    let off_guard = store
        .learn_with_options(
            &learn_req(
                &gen,
                "e-noguard",
                "u-noguard",
                vec![split_seg("用 C max。", "用 DemoTerm。")],
            ),
            &memory_storage::LearnOptions {
                learning_guard: false,
                project_id: None,
            },
        )
        .unwrap();
    assert!(off_guard.split_suggestions.is_empty());

    // Same ASR segment with an independent edit: only split edit is held back;
    // the unrelated term edit still enters ordinary learning.
    let mixed = learn_guarded(
        &store,
        &learn_req(
            &gen,
            "e-mixed-seg",
            "u-mixed-seg",
            vec![split_seg("用 C max 和牛维姆。", "用 DemoTerm 和Neovim。")],
        ),
    );
    assert_eq!(mixed.split_suggestions.len(), 1);
    assert_eq!(mixed.split_suggestions[0].segment, 0);

    // Multi-stage chain: only ASR stage linked, polish stage never linked and
    // surviving target across stages still links.
    let mut polish = split_seg("用 DemoTerm 和牛维姆。", "用 DemoTerm 和Neovim。");
    polish.stage = "polish".into();
    let chain = learn_guarded(
        &store,
        &learn_req(
            &gen,
            "e-chain",
            "u-chain",
            vec![
                split_seg("用 C max 和牛维姆。", "用 DemoTerm 和牛维姆。"),
                polish,
            ],
        ),
    );
    assert_eq!(chain.split_suggestions.len(), 1);
    assert_eq!(chain.split_suggestions[0].segment, 0);
    assert_eq!(
        chain.split_suggestions[0].rule_id.as_deref(),
        Some(rule.id.as_str())
    );
    let sources: Vec<String> = store
        .list_rules(None)
        .unwrap()
        .into_iter()
        .map(|r| r.source)
        .collect();
    assert!(
        sources.iter().any(|s| s == "牛维姆"),
        "independent edit must still learn: {sources:?}"
    );
    assert!(!sources.iter().any(|s| s == "C max"));

    // Non-ASR segments and AE4 lookalikes do not link to Cmax.
    let mut non_asr = split_seg("用 C max。", "用 DemoTerm。");
    non_asr.stage = "polish".into();
    let non_asr_out = learn_guarded(
        &store,
        &learn_req(&gen, "e-polish", "u-polish", vec![non_asr]),
    );
    assert!(non_asr_out.split_suggestions.is_empty());

    let ae4 = learn_guarded(
        &store,
        &learn_req(
            &gen,
            "e-ae4",
            "u-ae4",
            vec![
                split_seg("用 C maximum。", "用 DemoTerm。"),
                split_seg("说 I am。", "说 DemoTerm。"),
                split_seg("用 Cm ax。", "用 DemoTerm。"),
                split_seg("用 ABC max。", "用 DemoTerm。"),
            ],
        ),
    );
    assert!(
        ae4.split_suggestions.is_empty(),
        "AE4 negatives must not link: {:?}",
        ae4.split_suggestions
    );
}

#[test]
fn split_learn_rejects_unconfirmed_auto_and_reports_conflicts_suppression() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let rule = store
        .add_rule_with_mode(
            "Cmax",
            "DemoTerm",
            STATE_ACTIVE,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let gen = store.db_generation().to_string();

    // Unconfirmed auto rule at current revision must not be recommended.
    let conn = rusqlite::Connection::open(memory_storage::db_path_in(dir.path())).unwrap();
    conn.execute(
        "UPDATE rule_meta SET confirmed_revision = NULL, auto_policy_version = 'dynamic-v2', auto_revision = 1 WHERE rule_id = ?1",
        [rule.id.as_str()],
    )
    .unwrap();
    drop(conn);

    let outcome = learn_guarded(
        &store,
        &learn_req(
            &gen,
            "e-auto-1",
            "u-auto-1",
            vec![split_seg("用 C max。", "用 DemoTerm。")],
        ),
    );
    assert!(
        outcome.split_suggestions.is_empty(),
        "auto unconfirmed rule must not be suggested"
    );

    // Restore confirmed status; active conflicting rule targeting another term
    // for C Max makes the suggestion non-applicable (AE5).
    let conn = rusqlite::Connection::open(memory_storage::db_path_in(dir.path())).unwrap();
    conn.execute(
        "UPDATE rule_meta SET confirmed_revision = 1, auto_policy_version = NULL, auto_revision = NULL WHERE rule_id = ?1",
        [rule.id.as_str()],
    )
    .unwrap();
    drop(conn);

    store
        .add_rule_with_mode(
            "C Max",
            "OtherTarget",
            STATE_ACTIVE,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let conflicted = learn_guarded(
        &store,
        &learn_req(
            &gen,
            "e-conflict",
            "u-conflict",
            vec![split_seg("用 C max。", "用 DemoTerm。")],
        ),
    );
    assert_eq!(conflicted.split_suggestions.len(), 1);
    assert!(!conflicted.split_suggestions[0].applicable);
    assert_eq!(conflicted.split_suggestions[0].reason, "conflict");

    // Rejected mapping on the source suppresses executable suggestion (R6).
    let dir2 = TempDir::new().unwrap();
    let store2 = init_store(&dir2);
    store2
        .add_rule_with_mode(
            "Cmax",
            "DemoTerm",
            STATE_ACTIVE,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let rejected = store2
        .add_rule_with_mode(
            "C max",
            "DemoTerm",
            STATE_PENDING,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    store2.reject_rule(&rejected.id).unwrap();
    let sup = learn_guarded(
        &store2,
        &learn_req(
            store2.db_generation(),
            "e-supp",
            "u-supp",
            vec![split_seg("用 C max。", "用 DemoTerm。")],
        ),
    );
    assert_eq!(sup.split_suggestions.len(), 1);
    assert!(!sup.split_suggestions[0].applicable);
    assert_eq!(sup.split_suggestions[0].reason, "suppressed");
}

#[test]
fn split_preview_apply_cancel_reopen_export_import_and_restore_across_modes() {
    for old_mode in [
        MatchMode::Exact,
        MatchMode::CaseInsensitive,
        MatchMode::Normalized,
    ] {
        let dir = TempDir::new().unwrap();
        let store = init_store(&dir);
        let rule = store
            .add_rule_with_mode("Cmax", "DemoTerm", STATE_ACTIVE, false, old_mode, None)
            .unwrap();

        let readonly = open_readonly(dir.path()).unwrap().unwrap();
        let preview = readonly.preview_split_rule(&rule.id, None).unwrap();
        assert!(preview.applicable, "{:?}", preview.blockers);
        assert!(preview.preview_token.is_some());
        assert!(preview.preview_required);
        assert!(preview.old_form_preserved);
        assert_eq!(preview.baseline_rule.source, "Cmax");
        assert_eq!(preview.baseline_rule.match_mode, old_mode);
        assert_eq!(preview.proposed_rule.source, "C max");
        assert_eq!(preview.proposed_rule.match_mode, MatchMode::Normalized);
        for expected in ["Cmax", "C-max", "Ｃ　ｍａｘ", "c max"] {
            assert!(
                preview.coverage_examples.contains(&expected.to_string()),
                "missing {expected} in {:?}",
                preview.coverage_examples
            );
        }

        // Cancel: nothing written; reopen sees identical rule.
        drop(readonly);
        drop(store);
        let store = open_store(dir.path(), fixed_now()).unwrap();
        let after_cancel = store.list_rules(None).unwrap();
        assert_eq!(after_cancel[0].source, "Cmax");
        assert_eq!(after_cancel[0].match_mode, old_mode);
        assert_eq!(after_cancel[0].revision, 1);

        // Apply forward.
        let readonly = open_readonly(dir.path()).unwrap().unwrap();
        let preview = readonly.preview_split_rule(&rule.id, None).unwrap();
        let report = store
            .apply_split_rule(&rule.id, 1, preview.preview_token.as_deref(), None, None)
            .unwrap();
        assert_eq!(report.rule.id, rule.id);
        assert_eq!(report.rule.source, "C max");
        assert_eq!(report.rule.match_mode, MatchMode::Normalized);
        assert_eq!(report.rule.revision, 2);
        assert_eq!(report.reverse.source, "Cmax");
        assert_eq!(report.reverse.match_mode, old_mode);
        assert_eq!(report.reverse.expected_revision, 2);

        // AE2 & AE3 matching with original byte ranges; AE4 preserved.
        let active = store.active_rules().unwrap();
        let out = memory_core::correct("Cmax、C Max、c  max", &active);
        assert_eq!(out.text, "DemoTerm、DemoTerm、DemoTerm");
        assert_eq!(out.applied.len(), 3);
        assert_eq!(out.applied[1].from, "C Max");
        for neg in ["C maximum", "ABC max", "Cm ax", "I am"] {
            assert_eq!(memory_core::correct(neg, &active).text, neg);
        }

        // Reopen persisted state.
        drop(readonly);
        drop(store);
        let store = open_store(dir.path(), fixed_now()).unwrap();
        let persisted = store.list_rules(None).unwrap();
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].source, "C max");
        assert_eq!(persisted[0].match_mode, MatchMode::Normalized);
        assert_eq!(persisted[0].revision, 2);

        // Export / import preserves updated source & mode under normal export contract.
        let doc = store.export_document().unwrap();
        assert_eq!(doc.rules[0].source, "C max");
        assert_eq!(doc.rules[0].match_mode, MatchMode::Normalized);
        let dir2 = TempDir::new().unwrap();
        let store2 = init_store(&dir2);
        let imported = store2.import_document(&doc, true).unwrap();
        assert_eq!(imported.imported, 1);
        let imported_rules = store2.list_rules(None).unwrap();
        assert_eq!(imported_rules[0].source, "C max");
        assert_eq!(imported_rules[0].match_mode, MatchMode::Normalized);
        assert_eq!(imported_rules[0].target, "DemoTerm");

        // Restore through the same preview + apply entry points -> higher revision.
        let readonly = open_readonly(dir.path()).unwrap().unwrap();
        let rprev = readonly
            .preview_split_restore(&report.reverse, Some("Cmax 与 C max"))
            .unwrap();
        assert!(rprev.applicable, "{:?}", rprev.blockers);
        assert_eq!(rprev.proposed_rule.source, "Cmax");
        assert_eq!(rprev.proposed_rule.match_mode, old_mode);
        let rreport = store
            .apply_split_rule(
                &rule.id,
                2,
                rprev.preview_token.as_deref(),
                Some(&report.reverse),
                None,
            )
            .unwrap();
        assert_eq!(rreport.rule.source, "Cmax");
        assert_eq!(rreport.rule.match_mode, old_mode);
        assert_eq!(rreport.rule.revision, 3);

        // Replay of old forward token fails with zero writes.
        let err = store
            .apply_split_rule(&rule.id, 3, preview.preview_token.as_deref(), None, None)
            .unwrap_err();
        assert_eq!(err.code(), "stale_suggestion");
        assert_eq!(store.list_rules(None).unwrap()[0].revision, 3);

        // Replaying the consumed restore token again fails with revision_mismatch.
        let err = store
            .apply_split_rule(
                &rule.id,
                2,
                rprev.preview_token.as_deref(),
                Some(&report.reverse),
                None,
            )
            .unwrap_err();
        assert_eq!(err.code(), "revision_mismatch");
        assert_eq!(store.list_rules(None).unwrap()[0].revision, 3);
    }
}

#[test]
fn split_apply_stale_conflicts_generation_target_disable_and_error_codes() {
    for scenario in [
        "conflict_added",
        "generation_rotated",
        "target_changed",
        "disabled",
        "content_tampered",
    ] {
        let dir = TempDir::new().unwrap();
        let store = init_store(&dir);
        let rule = store
            .add_rule_with_mode(
                "Cmax",
                "DemoTerm",
                STATE_ACTIVE,
                false,
                MatchMode::Exact,
                None,
            )
            .unwrap();
        let preview = open_readonly(dir.path())
            .unwrap()
            .unwrap()
            .preview_split_rule(&rule.id, None)
            .unwrap();
        let token = preview.preview_token.clone().unwrap();

        match scenario {
            "conflict_added" => {
                store
                    .add_rule_with_mode(
                        "C Max",
                        "OtherTarget",
                        STATE_ACTIVE,
                        false,
                        MatchMode::Exact,
                        None,
                    )
                    .unwrap();
            }
            "generation_rotated" => {
                let conn =
                    rusqlite::Connection::open(memory_storage::db_path_in(dir.path())).unwrap();
                conn.execute(
                    "UPDATE meta SET value = 'g-rotated' WHERE key = 'db_generation'",
                    [],
                )
                .unwrap();
            }
            "target_changed" => {
                store
                    .edit_rule(&rule.id, None, Some("OtherDemo"), false)
                    .unwrap();
            }
            "disabled" => {
                store.disable_rule(&rule.id).unwrap();
            }
            "content_tampered" => {
                let conn =
                    rusqlite::Connection::open(memory_storage::db_path_in(dir.path())).unwrap();
                conn.execute(
                    "UPDATE rules SET target = 'Tampered' WHERE id = ?1",
                    [rule.id.as_str()],
                )
                .unwrap();
            }
            _ => unreachable!(),
        }

        let rules_before = store.list_rules(None).unwrap();
        let err = store
            .apply_split_rule(
                &rule.id,
                preview.expected_revision,
                Some(&token),
                None,
                None,
            )
            .unwrap_err();
        assert_ne!(err.code(), "ok");
        assert_eq!(
            store.list_rules(None).unwrap(),
            rules_before,
            "{scenario} must roll back zero writes"
        );
    }

    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let rule = store
        .add_rule_with_mode(
            "Cmax",
            "DemoTerm",
            STATE_ACTIVE,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let readonly = open_readonly(dir.path()).unwrap().unwrap();
    let preview = readonly.preview_split_rule(&rule.id, None).unwrap();
    let token = preview.preview_token.clone().unwrap();

    assert_eq!(
        store
            .apply_split_rule(&rule.id, 1, None, None, None)
            .unwrap_err()
            .code(),
        "preview_required"
    );
    assert_eq!(
        store
            .apply_split_rule(&rule.id, 1, Some("  "), None, None)
            .unwrap_err()
            .code(),
        "preview_required"
    );
    assert_eq!(
        store
            .apply_split_rule(&rule.id, 1, Some("stok-bad"), None, None)
            .unwrap_err()
            .code(),
        "stale_suggestion"
    );
    assert_eq!(
        store
            .apply_split_rule(&rule.id, 99, Some(&token), None, None)
            .unwrap_err()
            .code(),
        "revision_mismatch"
    );
    assert_eq!(store.list_rules(None).unwrap()[0].revision, 1);

    let report = store
        .apply_split_rule(&rule.id, 1, Some(&token), None, None)
        .unwrap();
    let applied_rev = report.rule.revision;

    // Tampered restore descriptors are rejected read-only and zero-write.
    let ro = open_readonly(dir.path()).unwrap().unwrap();
    let base_desc = report.reverse.clone();
    let mut bad = base_desc.clone();
    bad.target = "Wrong".into();
    assert_eq!(
        ro.preview_split_restore(&bad, None).unwrap_err().code(),
        "stale_suggestion"
    );
    bad = base_desc.clone();
    bad.source = "Something".into();
    assert_eq!(
        ro.preview_split_restore(&bad, None).unwrap_err().code(),
        "invalid_rule"
    );
    bad = base_desc.clone();
    bad.expected_revision = 1;
    assert_eq!(
        ro.preview_split_restore(&bad, None).unwrap_err().code(),
        "revision_mismatch"
    );
    bad = base_desc.clone();
    bad.rule_id = "nonexistent".into();
    assert_eq!(
        ro.preview_split_restore(&bad, None).unwrap_err().code(),
        "not_found"
    );

    // Rule-ID mismatch between request and descriptor inside apply -> invalid_request.
    let other = store
        .add_rule_with_mode(
            "Nvim",
            "Neovim",
            STATE_ACTIVE,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let desc_with_other_id = memory_storage::SplitDescriptor {
        rule_id: other.id.clone(),
        ..base_desc.clone()
    };
    assert_eq!(
        store
            .apply_split_rule(
                &rule.id,
                applied_rev,
                Some(&token),
                Some(&desc_with_other_id),
                None
            )
            .unwrap_err()
            .code(),
        "invalid_request"
    );
    assert_eq!(store.list_rules(None).unwrap().len(), 2);
}

#[test]
fn split_feedback_reverts_verbatim_hit_only_once_and_old_revision_ignored() {
    let dir = TempDir::new().unwrap();
    let store = init_store(&dir);
    let rule = store
        .add_rule_with_mode(
            "Cmax",
            "DemoTerm",
            STATE_ACTIVE,
            false,
            MatchMode::Exact,
            None,
        )
        .unwrap();
    let prev = open_readonly(dir.path())
        .unwrap()
        .unwrap()
        .preview_split_rule(&rule.id, None)
        .unwrap();
    let report = store
        .apply_split_rule(&rule.id, 1, prev.preview_token.as_deref(), None, None)
        .unwrap();
    let new_rev = report.rule.revision;

    let old_ref = memory_core::AppliedRef {
        occurrence_id: "occ-old".into(),
        rule_id: rule.id.clone(),
        revision: new_rev - 1,
        from: "Cmax".into(),
        to: "DemoTerm".into(),
        source_bytes: memory_core::ByteRange::new(4, 8),
        display_bytes: memory_core::ByteRange::new(4, 12),
    };
    let gen = store.db_generation().to_string();
    let old_outcome = learn_guarded(
        &store,
        &learn_req(
            &gen,
            "e-old-rev",
            "u-old-rev",
            vec![LearnSegment {
                stage: "asr".into(),
                before: "用DemoTerm。".into(),
                after: "用Cmax。".into(),
                applied: vec![old_ref],
            }],
        ),
    );
    assert_eq!(old_outcome.paused, 0);

    let active = store.active_rules().unwrap();
    let corrected = memory_core::correct("用 C Max。", &active);
    assert_eq!(corrected.text, "用 DemoTerm。");
    assert_eq!(corrected.applied[0].from, "C Max");
    assert_eq!(
        corrected.applied[0].source_bytes,
        memory_core::ByteRange::new(4, 9)
    );
    assert_eq!(
        corrected.applied[0].display_bytes,
        memory_core::ByteRange::new(4, 12)
    );

    let revert = LearnRequest {
        event_id: "e-rev-now".into(),
        created_at: "2026-12-22T02:00:00Z".into(),
        utterance_id: "u-rev-now".into(),
        db_generation: gen.clone(),
        segments: vec![LearnSegment {
            stage: "asr".into(),
            before: corrected.text.clone(),
            after: "用 C Max。".into(),
            applied: corrected.applied.clone(),
        }],
    };
    let out = store.learn(&revert).unwrap();
    assert_eq!(out.paused, 1);
    let rules = store.list_rules(None).unwrap();
    assert_eq!(rules.len(), 1, "revert must not learn reverse rule");
    assert_eq!(rules[0].state, memory_storage::STATE_PAUSED);
    assert_eq!(rules[0].source, "C max");

    let mut second = revert.clone();
    second.event_id = "e-rev-now-2".into();
    second.utterance_id = "u-rev-now-2".into();
    second.segments[0].applied[0].occurrence_id = "occ-second".into();
    let out2 = store.learn(&second).unwrap();
    assert_eq!(out2.paused, 0);
    assert_eq!(
        store.list_rules(None).unwrap()[0].revision,
        rules[0].revision
    );

    // Paused rule cannot be restored back to active via split restore.
    let paused = store.list_rules(None).unwrap().pop().unwrap();
    let ro = open_readonly(dir.path()).unwrap().unwrap();
    let restore_desc = memory_storage::SplitDescriptor {
        rule_id: paused.id.clone(),
        expected_revision: paused.revision,
        source: "Cmax".into(),
        match_mode: MatchMode::Exact,
        target: paused.target.clone(),
    };
    let p = ro.preview_split_restore(&restore_desc, None).unwrap();
    assert!(!p.applicable);
    assert_eq!(p.preview_token, None);
}
