use memory_core::model::{reasons, AppliedRef, ByteRange, DecisionKind};
use memory_core::{analyze, PROTOCOL_VERSION};

fn candidates(before: &str, after: &str) -> Vec<(String, String, String)> {
    let analysis = analyze(before, after, &[]).expect("analysis should succeed");
    analysis
        .decisions
        .iter()
        .filter(|d| d.kind == DecisionKind::Candidate)
        .map(|d| {
            (
                d.from.clone().unwrap_or_default(),
                d.to.clone().unwrap_or_default(),
                d.reason.clone(),
            )
        })
        .collect()
}

fn reasons_set(before: &str, after: &str) -> Vec<String> {
    let analysis = analyze(before, after, &[]).expect("analysis should succeed");
    analysis
        .decisions
        .iter()
        .map(|d| d.reason.clone())
        .collect()
}

#[test]
fn protocol_version_is_one() {
    assert_eq!(PROTOCOL_VERSION, 1);
}

#[test]
fn golden_niuweimu_gives_exact_bytes_and_candidate() {
    let analysis = analyze("用牛维姆。", "用Neovim。", &[]).unwrap();
    assert_eq!(analysis.raw_changes.len(), 1);
    let change = &analysis.raw_changes[0];
    assert_eq!(change.before_bytes, ByteRange::new(3, 12));
    assert_eq!(change.after_bytes, ByteRange::new(3, 9));
    assert_eq!(change.from, "牛维姆");
    assert_eq!(change.to, "Neovim");
    assert_eq!(analysis.decisions.len(), 1);
    let decision = &analysis.decisions[0];
    assert_eq!(decision.kind, DecisionKind::Candidate);
    assert_eq!(decision.change_ids, vec![0]);
    assert_eq!(decision.from.as_deref(), Some("牛维姆"));
    assert_eq!(decision.to.as_deref(), Some("Neovim"));
    assert_eq!(decision.reason, "term_like");
}

#[test]
fn two_independent_terms_are_kept() {
    let got = candidates("克劳德扣和牛维姆", "Claude Code和Neovim");
    assert_eq!(
        got,
        vec![
            (
                "克劳德扣".to_string(),
                "Claude Code".to_string(),
                "term_like".to_string()
            ),
            (
                "牛维姆".to_string(),
                "Neovim".to_string(),
                "term_like".to_string()
            ),
        ]
    );
}

#[test]
fn single_character_uses_shared_prefix() {
    let got = candidates("Claude 扣", "Claude Code");
    assert_eq!(
        got,
        vec![(
            "Claude 扣".to_string(),
            "Claude Code".to_string(),
            "term_like".to_string()
        )]
    );
    // With no reliable prefix the single-character mapping is dropped.
    let bare = candidates("扣", "Code");
    assert!(bare.is_empty());
    let report = reasons_set("扣", "Code");
    assert!(report.contains(&reasons::SINGLE_GRAPHEME.to_string()));
}

#[test]
fn latin_case_and_separator_normalization() {
    let got = candidates("neo vim", "Neovim");
    assert_eq!(
        got,
        vec![(
            "neo vim".to_string(),
            "Neovim".to_string(),
            "separator_normalization".to_string()
        )]
    );
    let got = candidates("github", "GitHub");
    assert_eq!(
        got,
        vec![(
            "github".to_string(),
            "GitHub".to_string(),
            "case_normalization".to_string()
        )]
    );
}

#[test]
fn sentence_with_number_change_only_collects_term() {
    let analysis = analyze("用牛维姆跑十次", "用Neovim跑二十次", &[]).unwrap();
    let cands: Vec<_> = analysis
        .decisions
        .iter()
        .filter(|d| d.kind == DecisionKind::Candidate)
        .collect();
    assert_eq!(cands.len(), 1);
    assert_eq!(cands[0].from.as_deref(), Some("牛维姆"));
    assert_eq!(cands[0].to.as_deref(), Some("Neovim"));
    assert!(analysis
        .decisions
        .iter()
        .any(|d| d.reason == reasons::PROTECTED_NUMBER));
}

#[test]
fn protected_and_unwanted_changes_are_skipped() {
    let cases = [
        ("Python", "Rust", reasons::ENGLISH_TO_ENGLISH),
        ("不需要", "需要", reasons::PROTECTED_NEGATION),
        ("100", "1000", reasons::PROTECTED_NUMBER),
        ("--port", "--host", reasons::PROTECTED_PARAMETER),
        ("--端口=开", "--主机=开", reasons::PROTECTED_PARAMETER),
        ("/tmp/a.txt", "/tmp/b.txt", reasons::PROTECTED_PATH),
        (
            "https://a.example",
            "https://b.example",
            reasons::PROTECTED_URL,
        ),
        ("cat a.txt", "cat b.txt", reasons::PROTECTED_COMMAND),
        ("token=abcdef", "token=ghijkl", reasons::PROTECTED_SECRET),
        ("狗", "Go", reasons::SINGLE_GRAPHEME),
    ];
    for (before, after, expected) in cases {
        let reasons_found = reasons_set(before, after);
        assert!(
            reasons_found.contains(&expected.to_string()),
            "{before:?} -> {after:?} expected {expected}, got {reasons_found:?}"
        );
    }
    let analysis = analyze("", "这是一整段新增的说明文字内容非常长", &[]).unwrap();
    assert!(analysis
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
    let decisions = analyze("新的整句话", "完全不同的另一整句话", &[]).unwrap();
    assert!(decisions
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
}

#[test]
fn whitespace_only_and_empty_changes() {
    assert!(candidates("a b", "a  b").is_empty());
    let analysis = analyze("同一个文本", "同一个文本", &[]).unwrap();
    assert!(analysis.raw_changes.is_empty());
    assert!(analysis.decisions.is_empty());
}

#[test]
fn emoji_combining_crlf_roundtrip_without_candidates() {
    for (before, after) in [
        ("👩🏽‍💻", "👩🏽‍💻!"),
        ("e\u{301}", "é"),
        ("a\r\nb", "a\nb"),
        ("", "x"),
    ] {
        let analysis = analyze(before, after, &[]).unwrap();
        assert!(analysis
            .decisions
            .iter()
            .all(|d| d.kind != DecisionKind::Candidate));
    }
}

#[test]
fn revert_is_detected_only_for_exact_full_revert() {
    let before = "用Neovim打开";
    let after = "用牛维姆打开";
    let applied = AppliedRef {
        occurrence_id: "occ-1".into(),
        rule_id: "rule-1".into(),
        revision: 3,
        from: "牛维姆".into(),
        to: "Neovim".into(),
        source_bytes: ByteRange::new(3, 9),
        display_bytes: ByteRange::new(3, 9),
    };
    let analysis = analyze(before, after, std::slice::from_ref(&applied)).unwrap();
    assert_eq!(analysis.decisions.len(), 1);
    let decision = &analysis.decisions[0];
    assert_eq!(decision.kind, DecisionKind::Reverted);
    assert_eq!(decision.rule_id.as_deref(), Some("rule-1"));
    assert_eq!(decision.revision, Some(3));
    assert!(analysis
        .decisions
        .iter()
        .all(|d| !(d.kind == DecisionKind::Candidate && d.from.as_deref() == Some("牛维姆"))));

    // Partial rewrite is uncertain, never a reverse candidate.
    let partial = analyze("用Neovim打开", "用Neo打开", std::slice::from_ref(&applied)).unwrap();
    assert!(partial
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
    assert!(partial
        .decisions
        .iter()
        .any(|d| d.kind == DecisionKind::Uncertain && d.reason == reasons::REVERT_UNCERTAIN));

    // Whole deletion of the applied output is uncertain.
    let deleted = analyze("用Neovim打开", "用打开", std::slice::from_ref(&applied)).unwrap();
    assert!(deleted
        .decisions
        .iter()
        .any(|d| d.kind == DecisionKind::Uncertain && d.reason == reasons::APPLIED_DELETED));

    // Stale display range that no longer matches the displayed text.
    let stale = analyze("用Neovim打开", "Neovim", std::slice::from_ref(&applied)).unwrap();
    assert!(stale
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
}

#[test]
fn ambiguous_duplicate_revert_is_uncertain() {
    let before = "aaaaaaaaNeovimbbbbbbbb aaaaaaaaNeovimbbbbbbbb";
    let after = "aaaaaaaa牛维姆bbbbbbbb aaaaaaaaNeovimbbbbbbbb";
    let first_start = before.find("Neovim").unwrap();
    let applied = AppliedRef {
        occurrence_id: "occ-1".into(),
        rule_id: "rule-1".into(),
        revision: 1,
        from: "牛维姆".into(),
        to: "Neovim".into(),
        source_bytes: ByteRange::new(first_start, first_start + "Neovim".len()),
        display_bytes: ByteRange::new(first_start, first_start + "Neovim".len()),
    };
    let analysis = analyze(before, after, &[applied]).unwrap();
    let revert = analysis
        .decisions
        .iter()
        .find(|d| d.kind == DecisionKind::Reverted || d.kind == DecisionKind::Uncertain);
    assert!(revert.is_some());
    assert_eq!(revert.unwrap().kind, DecisionKind::Uncertain);
    assert!(analysis
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
}

#[test]
fn repeated_deletion_alignment_is_ambiguous() {
    let analysis = analyze("牛维姆牛维姆", "牛维姆", &[]).unwrap();
    assert!(analysis
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
    assert!(analysis
        .decisions
        .iter()
        .any(|d| d.kind == DecisionKind::Ambiguous && d.reason == reasons::AMBIGUOUS_ALIGNMENT));
}

#[test]
fn adjacent_terms_with_camel_target_are_ambiguous() {
    let analysis = analyze("牛维姆维尤", "NeovimVue", &[]).unwrap();
    assert!(analysis
        .decisions
        .iter()
        .any(|d| d.kind == DecisionKind::Ambiguous && d.reason == reasons::AMBIGUOUS_SPLIT));
}

#[test]
fn full_phrase_example_with_polish_stage_shape() {
    // This mirrors section 5's request; only the ASR edit is a candidate.
    let analysis = analyze("用牛维姆。", "用Neovim。", &[]).unwrap();
    assert_eq!(analysis.decisions.len(), 1);
    assert_eq!(analysis.decisions[0].from.as_deref(), Some("牛维姆"));
    let polish = analyze("请使用Neovim。", "请使用Neovim。", &[]).unwrap();
    assert!(polish.decisions.is_empty());
}

#[test]
fn protection_spans_cover_inline_commands_fences_and_emoji_boundaries() {
    // AE2: prose before the inline command is learnable, the command token and
    // the rest of that line contribute no candidate.
    let got = candidates(
        "含普通“派森”和行内命令 $ 派森 启动。",
        "含普通“Python”和行内命令 $ Python 启动。",
    );
    assert_eq!(
        got,
        vec![(
            "派森".to_string(),
            "Python".to_string(),
            "term_like".to_string()
        )]
    );

    let path = analyze("/tmp/harness.git", "/tmp/Harness.Git", &[]).unwrap();
    assert!(path
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
    assert!(path
        .decisions
        .iter()
        .any(|d| d.reason == reasons::PROTECTED_PATH));

    for (before, after, expected) in [
        (
            "说明\n```\n派森\n```\n结束",
            "说明\n```\nPython\n```\n结束",
            reasons::PROTECTED_CODE,
        ),
        ("```\n派森", "```\nPython", reasons::PROTECTED_CODE),
        (
            "联系 alice@example.com 处理",
            "联系 bob@example.org 处理",
            reasons::PROTECTED_EMAIL,
        ),
        ("👩🏽‍💻 /tmp/派森", "👩🏽‍💻 /tmp/Python", reasons::PROTECTED_PATH),
    ] {
        let analysis = analyze(before, after, &[]).unwrap();
        assert!(
            analysis
                .decisions
                .iter()
                .all(|d| d.kind != DecisionKind::Candidate),
            "{before:?} -> {after:?}"
        );
        assert!(
            analysis.decisions.iter().any(|d| d.reason == expected),
            "{before:?} -> {after:?} expected {expected}, got {:?}",
            analysis
                .decisions
                .iter()
                .map(|d| &d.reason)
                .collect::<Vec<_>>()
        );
        for decision in &analysis.decisions {
            for change_id in &decision.change_ids {
                let raw = &analysis.raw_changes[*change_id];
                assert!(before.is_char_boundary(raw.before_bytes.start));
                assert!(before.is_char_boundary(raw.before_bytes.end));
                assert!(after.is_char_boundary(raw.after_bytes.start));
                assert!(after.is_char_boundary(raw.after_bytes.end));
            }
        }
    }
}

#[test]
fn protection_narrows_mixed_lines_and_cjk_adjacent_paths() {
    // Trailing sentence punctuation must not hide an email token.
    let email = analyze(
        "mail alice@company.xyz. now",
        "mail alice2@company.xyz. now",
        &[],
    )
    .unwrap();
    assert!(email
        .decisions
        .iter()
        .any(|d| d.reason == reasons::PROTECTED_EMAIL));

    // Inline code protects only the code span; prose on the same line remains
    // learnable.
    let inline = candidates("派森和 `派森` 结束", "Python和 `Python` 结束");
    assert_eq!(
        inline,
        vec![(
            "派森".to_string(),
            "Python".to_string(),
            "term_like".to_string()
        )]
    );

    // A path adjacent to CJK prose is protected, while prose before it remains
    // candidate evidence.
    let path_before = analyze("打开/tmp/牛维姆.txt", "打开/tmp/编辑器.txt", &[]).unwrap();
    assert!(path_before
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
    assert!(path_before
        .decisions
        .iter()
        .any(|d| d.reason == reasons::PROTECTED_PATH));
    let mixed_path = candidates("用派森和/tmp/派森", "用Python和/tmp/Python");
    assert_eq!(
        mixed_path,
        vec![(
            "派森".to_string(),
            "Python".to_string(),
            "term_like".to_string()
        )]
    );

    // URL/parameter/secret tokens must not poison unrelated text on the line.
    assert_eq!(
        candidates(
            "看 https://a.example 普通派森",
            "看 https://a.example 普通Python"
        ),
        vec![(
            "派森".to_string(),
            "Python".to_string(),
            "term_like".to_string()
        )]
    );
    assert_eq!(
        candidates("用牛维姆打开 x=1", "用Neovim打开 x=1"),
        vec![(
            "牛维姆".to_string(),
            "Neovim".to_string(),
            "term_like".to_string()
        )]
    );
}

#[test]
fn protection_blocks_both_before_and_after_sides() {
    // Path on the after side only: a harmless-looking before token must not
    // become learnable when the edit turns it into a path.
    let analysis = analyze("打开 harness.git", "打开 /tmp/Harness.Git", &[]).unwrap();
    assert!(analysis
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
    assert!(analysis
        .decisions
        .iter()
        .any(|d| d.reason == reasons::PROTECTED_PATH));
}

#[test]
fn whole_mixed_terms_include_aligned_ascii_affixes_and_keep_unrelated_terms() {
    let analysis = analyze("用麦克OS打开麦克风", "用macOS打开麦克风", &[]).unwrap();
    let cand: Vec<_> = analysis
        .decisions
        .iter()
        .filter(|d| d.kind == DecisionKind::Candidate)
        .collect();
    assert_eq!(cand.len(), 1);
    assert_eq!(cand[0].from.as_deref(), Some("麦克OS"));
    assert_eq!(cand[0].to.as_deref(), Some("macOS"));
    assert_eq!(cand[0].reason, reasons::TERM_LIKE);

    let rules = vec![memory_core::ActiveRule {
        rule_id: "mic".into(),
        revision: 1,
        source: "麦克OS".into(),
        target: "macOS".into(),
        match_mode: Default::default(),
    }];
    assert_eq!(
        memory_core::correct("用麦克OS打开麦克风", &rules).text,
        "用macOS打开麦克风"
    );

    // Mixed CJK+ASCII term next to a longer CJK phrase keeps its complete bound.
    let got = candidates("用欧朋AI和欧朋浏览器", "用Opera和欧朋浏览器");
    assert_eq!(
        got,
        vec![(
            "欧朋AI".to_string(),
            "Opera".to_string(),
            "term_like".to_string()
        )]
    );
    // Shared ASCII prefix is also part of the complete term.
    let prefixed = analyze("OS麦克", "OSmac", &[]).unwrap();
    assert_eq!(prefixed.decisions.len(), 1);
    assert_eq!(prefixed.decisions[0].from.as_deref(), Some("OS麦克"));
    assert_eq!(prefixed.decisions[0].to.as_deref(), Some("OSmac"));
}

#[test]
fn adjacent_english_fragments_merge_only_when_whole_phrase_normalizes() {
    let got = candidates("sublime text and github", "Sublime Text and GitHub");
    assert_eq!(
        got,
        vec![
            (
                "sublime text".to_string(),
                "Sublime Text".to_string(),
                "case_normalization".to_string()
            ),
            (
                "github".to_string(),
                "GitHub".to_string(),
                "case_normalization".to_string()
            )
        ]
    );
    // Punctuation and line breaks stop merging, while independent edits stay
    // separately attributed.
    let punctuation = candidates("foo, bar", "Foo, Bar");
    assert_eq!(punctuation.len(), 2);
    assert!(punctuation.contains(&(
        "foo".to_string(),
        "Foo".to_string(),
        "case_normalization".to_string()
    )));
    assert!(punctuation.contains(&(
        "bar".to_string(),
        "Bar".to_string(),
        "case_normalization".to_string()
    )));
}

#[test]
fn phrase_candidates_use_review_reason_and_skip_reasons_stay_explicit() {
    let got = candidates("用欧朋AI插件", "用Opera浏览器");
    assert_eq!(
        got,
        vec![(
            "欧朋AI插件".to_string(),
            "Opera浏览器".to_string(),
            "term_phrase".to_string()
        )]
    );
    assert!(reasons_set("狗", "Go").contains(&reasons::SINGLE_GRAPHEME.to_string()));
    assert!(reasons_set("牛维姆牛维姆", "牛维姆")
        .iter()
        .any(|r| r == reasons::AMBIGUOUS_ALIGNMENT || r == reasons::PURE_DELETE));
    let long = "abcdefghijklmnopqrstuvwxy";
    let long_after = "BCDEFGHIJKLMNOPQRSTUVWXYZa";
    assert!(reasons_set(long, long_after).contains(&reasons::LONG_REWRITE.to_string()));
}

#[test]
fn exact_revert_split_by_myers_is_still_reverted() {
    let before = "用Cmux打开";
    let after = "用Cmax打开";
    let display = ByteRange::new(3, 3 + "Cmux".len());
    let applied = AppliedRef {
        occurrence_id: "occ-split-revert".into(),
        rule_id: "rule-cmux".into(),
        revision: 4,
        from: "Cmax".into(),
        to: "Cmux".into(),
        source_bytes: display,
        display_bytes: display,
    };
    let analysis = analyze(before, after, &[applied]).unwrap();
    assert!(
        analysis
            .decisions
            .iter()
            .any(|d| d.kind == DecisionKind::Reverted
                && d.rule_id.as_deref() == Some("rule-cmux")
                && d.revision == Some(4)),
        "{:?}",
        analysis.decisions
    );
    assert!(analysis
        .decisions
        .iter()
        .all(|d| d.kind != DecisionKind::Candidate));
}

#[test]
fn split_term_edits_extract_complete_ranges() {
    use memory_core::{analyze_detailed, detect_split_term_edits};

    let detailed = analyze_detailed("用 C max。", "用 DemoTerm。", &[]).unwrap();
    let edits = detect_split_term_edits("用 C max。", "用 DemoTerm。", &detailed);
    assert_eq!(edits.len(), 1, "{edits:?}");
    let edit = &edits[0];
    assert_eq!(edit.source, "C max");
    assert_eq!(edit.target, "DemoTerm");
    assert_eq!(edit.joined_source, "Cmax");
    assert_eq!(edit.proposed_source, "C max");
    assert_eq!(edit.before_bytes, memory_core::ByteRange::new(4, 9));
    assert_eq!(edit.after_bytes, memory_core::ByteRange::new(4, 12));
    assert_eq!(
        &"用 C max。".to_string()[edit.before_bytes.as_range()],
        edit.source
    );
    assert_eq!(
        &"用 DemoTerm。".to_string()[edit.after_bytes.as_range()],
        edit.target
    );

    // Multiple horizontal spaces up to four are still one split location.
    for source in ["C  max", "c  MAX", "C    max", "C\tmax"] {
        let before = format!("输入{source}结束");
        let after = "输入DemoTerm结束";
        let detailed = analyze_detailed(&before, after, &[]).unwrap();
        let edits = detect_split_term_edits(&before, after, &detailed);
        assert_eq!(edits.len(), 1, "{before:?} -> {edits:?}");
        assert!(edits[0].joined_source.eq_ignore_ascii_case("Cmax"));
    }
}

#[test]
fn split_term_edits_reject_negatives_and_format_only() {
    use memory_core::{analyze_detailed, detect_split_term_edits, suggest_rules_from_analysis};

    for (before, after) in [
        ("用 C     max。", "用 DemoTerm。"), // five spaces
        ("用 C\nmax。", "用 DemoTerm。"),    // newline
        ("用 C_max。", "用 DemoTerm。"),     // underscore
        ("用 ABC max。", "用 DemoTerm。"),   // multi-letter prefix before split
        ("用 Cm ax。", "用 DemoTerm。"),     // split not after first letter
        ("用 C a。", "用 DemoTerm。"),       // remainder shorter than 2 letters
        ("https://example.org/C max", "https://example.org/DemoTerm"), // URL protected
        ("路径 /tmp/C max", "路径 /tmp/DemoTerm"), // path protected
        ("命令 --flag=C max", "命令 --flag=DemoTerm"), // parameter protected
    ] {
        let detailed = analyze_detailed(before, after, &[]).unwrap();
        let edits = detect_split_term_edits(before, after, &detailed);
        assert!(
            edits.is_empty(),
            "expected no split edit for {before:?} -> {after:?}, got {edits:?}"
        );
    }

    // Mixed rewrite beyond the two-word source window is not extracted.
    let mixed_before = "用 C max extra。";
    let mixed_after = "用 DemoTerm。";
    let mixed = analyze_detailed(mixed_before, mixed_after, &[]).unwrap();
    assert!(detect_split_term_edits(mixed_before, mixed_after, &mixed)
        .iter()
        .all(|e| e.source != "C max"));

    // C maximum only ever extracts the complete word segment, never a prefix.
    let detailed = analyze_detailed("用 C maximum。", "用 DemoTerm。", &[]).unwrap();
    let edits = detect_split_term_edits("用 C maximum。", "用 DemoTerm。", &detailed);
    for edit in &edits {
        assert_eq!(edit.source, "C maximum");
        assert_ne!(edit.source, "C max");
        assert_eq!(edit.joined_source, "Cmaximum");
    }

    // C max -> Cmax stays in existing format suggestions without duplicate hints.
    let detailed = analyze_detailed("用 C max。", "用 Cmax。", &[]).unwrap();
    assert!(detect_split_term_edits("用 C max。", "用 Cmax。", &detailed).is_empty());
    assert!(!suggest_rules_from_analysis("用 C max。", "用 Cmax。", &detailed).is_empty());

    // Exact revert of an applied rule is excluded from split discovery.
    let rule = memory_core::ActiveRule {
        rule_id: "r-rev".to_string(),
        revision: 1,
        source: "C max".to_string(),
        target: "DemoTerm".to_string(),
        match_mode: memory_core::MatchMode::Normalized,
    };
    let corrected = memory_core::correct("用 C max。", std::slice::from_ref(&rule));
    let applied = corrected.applied.clone();
    assert_eq!(applied.len(), 1);
    let detailed = analyze_detailed(&corrected.text, "用 C max。", &applied).unwrap();
    assert!(detect_split_term_edits(&corrected.text, "用 C max。", &detailed).is_empty());
}
