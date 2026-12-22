use memory_core::matching::{correct, correct_detailed, ActiveRule};
use memory_core::{
    parse_normalized_source, suggest_rules_from_analysis, validate_match_mode_source, ByteRange,
    MatchMode,
};
use proptest::prelude::*;

fn rule(id: &str, source: &str, target: &str, mode: MatchMode) -> ActiveRule {
    ActiveRule {
        rule_id: id.to_string(),
        revision: 1,
        source: source.to_string(),
        target: target.to_string(),
        match_mode: mode,
    }
}

fn mode_rule(mode: MatchMode) -> ActiveRule {
    rule("oc1", "Open Code", "Opencode", mode)
}

fn assert_replace(input: &str, expected: &str, mode: MatchMode) {
    let result = correct(input, &[mode_rule(mode)]);
    assert_eq!(result.text, expected, "input={input:?} mode={mode:?}");
    if input != expected {
        assert_eq!(result.applied.len(), 1, "input={input:?} mode={mode:?}");
        assert_eq!(result.applied[0].to, "Opencode");
        assert_eq!(
            result.applied[0].from,
            input[result.applied[0].source_bytes.as_range()].to_string()
        );
    } else {
        assert!(result.applied.is_empty(), "input={input:?} mode={mode:?}");
    }
}

#[test]
fn regression_matrix_matches_contract() {
    let modes = [
        MatchMode::Exact,
        MatchMode::CaseInsensitive,
        MatchMode::Normalized,
    ];
    // (input, [exact, case_insensitive, normalized])
    let cases: [(&str, [bool; 3]); 10] = [
        ("Open Code", [true, true, true]),
        ("open Code", [false, true, true]),
        ("OPEN CODE", [false, true, true]),
        ("open code", [false, true, true]),
        ("OpenCode", [false, false, true]),
        ("opencode", [false, false, true]),
        ("open-code", [false, false, true]),
        ("OPEN-CODE", [false, false, true]),
        ("open  code", [false, false, true]),
        ("open    code", [false, false, true]),
    ];
    for (input, expected) in cases {
        for (mode, should) in modes.into_iter().zip(expected) {
            let out = if should { "Opencode" } else { input };
            assert_replace(input, out, mode);
        }
    }
    // Fullwidth and connectors.
    for input in ["Ｏｐｅｎ　Ｃｏｄｅ", "Open－Code", "open - code"] {
        assert_replace(input, "Opencode", MatchMode::Normalized);
        assert_replace(input, input, MatchMode::CaseInsensitive);
    }
    // Canonical target: normalized matches but must not emit applied.
    for mode in modes {
        assert_replace("Opencode", "Opencode", mode);
    }
    // Illegal connectors/boundaries.
    for input in [
        "o pen co de",
        "open.code",
        "open_code",
        "open--code",
        "open\ncode",
        "open     code",
        "MyOpenCode",
        "OpenCodeServer",
        "ＡOpenCode",
    ] {
        for mode in modes {
            assert_replace(input, input, mode);
        }
    }
    assert_replace(
        "我用OpenCode写代码",
        "我用Opencode写代码",
        MatchMode::Normalized,
    );
    for input in [
        "https://example.org/open-code",
        "/bin/open-code",
        "`open-code`",
    ] {
        for mode in modes {
            assert_replace(input, input, mode);
        }
    }
    // Single-segment normalized only changes case/width.
    let single = rule("r", "OpenCode", "Opencode", MatchMode::Normalized);
    assert_eq!(
        correct("ＯｐｅｎＣｏｄｅ", std::slice::from_ref(&single)).text,
        "Opencode"
    );
    assert_eq!(
        correct("Open Code", std::slice::from_ref(&single)).text,
        "Open Code"
    );
    assert_eq!(correct("OpenCode", &[single]).text, "Opencode");
}

#[test]
fn combined_occurrences_ranges_and_reverse_restore() {
    let input = "我用OPEN-CODE🚀和open  code";
    let result = correct(input, &[mode_rule(MatchMode::Normalized)]);
    assert_eq!(result.text, "我用Opencode🚀和Opencode");
    assert_eq!(result.applied.len(), 2);
    assert_eq!(result.applied[0].source_bytes, ByteRange::new(6, 15));
    assert_eq!(result.applied[0].display_bytes, ByteRange::new(6, 14));
    assert_eq!(result.applied[0].from, "OPEN-CODE");
    // Reverse using display_bytes/from restores the original byte-for-byte.
    let mut restored = result.text.clone();
    for applied in result.applied.iter().rev() {
        let range = applied.display_bytes.as_range();
        restored.replace_range(range, &applied.from);
    }
    assert_eq!(restored, input);
}

#[test]
fn conflict_priority_ambiguity_and_determinism() {
    // Same interval ambiguity across normalized rules keeps original.
    let rules = vec![
        rule("a", "Open Code", "Opencode", MatchMode::Normalized),
        rule("b", "Open-Code", "OpenCode", MatchMode::Normalized),
    ];
    let detailed = correct_detailed("open code", &rules);
    assert_eq!(detailed.text, "open code");
    assert!(detailed.applied.is_empty());
    assert!(detailed.diagnostics.iter().any(|d| d.reason == "ambiguous"));
    // Rule ordering does not change output.
    let rev: Vec<ActiveRule> = rules.iter().rev().cloned().collect();
    assert_eq!(correct_detailed("open code", &rev).text, "open code");

    // Exact takes priority over relaxed at the same interval.
    let rules = vec![
        rule("n", "Open Code", "Opencode", MatchMode::Normalized),
        rule("e", "open code", "ToolA", MatchMode::Exact),
    ];
    let detailed = correct_detailed("open code", &rules);
    assert_eq!(detailed.text, "ToolA");
    assert_eq!(detailed.applied.len(), 1);
    assert_eq!(detailed.applied[0].rule_id, "e");

    // Shorter exact suppresses longer normalized overlapping interval.
    let rules = vec![
        rule("e", "Code", "代码", MatchMode::Exact),
        rule("n", "Open Code", "Opencode", MatchMode::Normalized),
    ];
    let detailed = correct_detailed("open Code", &rules);
    assert_eq!(detailed.text, "open 代码");
    assert!(detailed
        .diagnostics
        .iter()
        .any(|d| d.reason == "shadowed_by_exact" && d.rule_id == "n"));
    assert!(detailed
        .diagnostics
        .iter()
        .any(|d| d.reason == "shadowed_by_exact" && d.winner_rule_id.as_deref() == Some("e")));

    // Non-recursive output.
    let rules = vec![
        rule("a", "Alpha", "Beta", MatchMode::Exact),
        rule("b", "Beta", "Gamma", MatchMode::Exact),
    ];
    assert_eq!(correct("Alpha", &rules).text, "Beta");
}

#[test]
fn source_validation_rejects_invalid_normalized_sources() {
    for bad in [
        " Open Code",
        "Open Code ",
        "Open--Code",
        "Open_Code",
        "Open.Code",
        "Open     Code",
        "Open  - Code",
        "中文",
        "Open!",
    ] {
        assert!(
            validate_match_mode_source(bad, "X", MatchMode::Normalized).is_err(),
            "{bad:?}"
        );
    }
    assert!(parse_normalized_source("Open Code").is_ok());
    assert!(parse_normalized_source("OpenCode").is_ok());
    assert!(validate_match_mode_source("Open Code", "Opencode", MatchMode::Exact).is_ok());
}

#[test]
fn rule_suggestions_recover_terms_only_for_allowed_edits() {
    let check = |before: &str, after: &str| {
        let detailed = memory_core::analyze_detailed(before, after, &[]).unwrap();
        suggest_rules_from_analysis(before, after, &detailed)
    };
    let suggestions = check("我用 Open Code 写代码", "我用 Opencode 写代码");
    assert_eq!(suggestions.len(), 1, "{suggestions:?}");
    assert_eq!(suggestions[0].source, "Open Code");
    assert_eq!(suggestions[0].target, "Opencode");
    assert_eq!(suggestions[0].recommended_match_mode, MatchMode::Normalized);
    assert_eq!(suggestions[0].matched_match_mode, MatchMode::Normalized);

    let suggestions = check("用 git hub 同步", "用 GitHub 同步");
    assert_eq!(suggestions.len(), 1, "{suggestions:?}");
    assert_eq!(suggestions[0].source, "git hub");
    assert_eq!(suggestions[0].target, "GitHub");
    assert_eq!(suggestions[0].recommended_match_mode, MatchMode::Normalized);

    let suggestions = check("打开 chatgpt", "打开 ChatGPT");
    assert_eq!(suggestions.len(), 1, "{suggestions:?}");
    assert_eq!(
        suggestions[0].recommended_match_mode,
        MatchMode::CaseInsensitive
    );

    let suggestions = check("使用 go 写服务", "使用 Go 写服务");
    assert_eq!(suggestions.len(), 1, "{suggestions:?}");
    assert_eq!(suggestions[0].recommended_match_mode, MatchMode::Exact);
    assert!(suggestions[0].risk.is_some());

    // Independent rewrite and protected edits are not suggested.
    assert!(check("我用 Open Code 写代码", "我用 Vim 写代码").is_empty());
    assert!(check("查看 /tmp/open-code 日志", "查看 /tmp/OpenCode 日志").is_empty());
    assert!(check(
        "https://example.org/open-code",
        "https://example.org/OpenCode"
    )
    .is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn random_rules_text_keep_valid_ranges_and_lossless_non_hits(
        pieces in prop::collection::vec(prop_oneof![
            Just("Open".to_string()), Just("Code".to_string()), Just("open".to_string()),
            Just("code".to_string()), Just(" ".to_string()), Just("-".to_string()),
            Just("🚀".to_string()), Just("中".to_string()), Just("Ｏ".to_string()),
            Just("_".to_string()), Just("\t".to_string()),
        ], 0..24),
        modes in prop::collection::vec(prop_oneof![
            Just(MatchMode::Exact), Just(MatchMode::CaseInsensitive), Just(MatchMode::Normalized)
        ], 1..4),
        sources in prop::collection::vec(prop_oneof![
            Just("Open Code".to_string()), Just("OpenCode".to_string()),
            Just("Code".to_string()), Just("open-code".to_string()),
        ], 1..4),
    ) {
        let text: String = pieces.concat();
        let rules: Vec<ActiveRule> = sources
            .into_iter()
            .zip(modes)
            .zip(0..)
            .filter(|((source, mode), _)| validate_match_mode_source(source, "Opencode", *mode).is_ok())
            .map(|((source, mode), idx)| ActiveRule {
                rule_id: format!("r{idx}"),
                revision: 1,
                source,
                target: "Opencode".to_string(),
                match_mode: mode,
            })
            .collect();
        let result = correct(&text, &rules);
        let mut cursor = 0usize;
        let mut previous_display: Option<ByteRange> = None;
        for applied in &result.applied {
            let source = applied.source_bytes;
            prop_assert!(source.start >= cursor, "source ranges sorted/non-overlapping");
            prop_assert!(source.end <= text.len());
            prop_assert!(text.is_char_boundary(source.start));
            prop_assert!(text.is_char_boundary(source.end));
            prop_assert_eq!(&text[source.as_range()], applied.from.as_str());
            cursor = source.end;
            let display = applied.display_bytes;
            prop_assert_eq!(&result.text[display.as_range()], applied.to.as_str());
            if let Some(prev) = previous_display {
                prop_assert!(display.start >= prev.end);
            }
            previous_display = Some(display);
        }
        // Every byte outside applied source ranges is preserved in order.
        let mut expected = String::new();
        let mut idx = 0usize;
        for applied in &result.applied {
            expected.push_str(&text[idx..applied.source_bytes.start]);
            expected.push_str(&applied.to);
            idx = applied.source_bytes.end;
        }
        expected.push_str(&text[idx..]);
        prop_assert_eq!(result.text, expected);
        // No recursive replacement: no target text can be matched again when
        // sources never equal targets in these generations.
        prop_assert!(result.applied.iter().all(|a| a.from != a.to));
    }
}

// ---------------------------------------------------------------------------
// Independent naive reference implementation + 10,000-round differential.
// ---------------------------------------------------------------------------

fn ref_is_fullwidth(c: char) -> bool {
    ('\u{FF10}'..='\u{FF19}').contains(&c)
        || ('\u{FF21}'..='\u{FF3A}').contains(&c)
        || ('\u{FF41}'..='\u{FF5A}').contains(&c)
}

fn ref_ident(c: char, mode: MatchMode) -> bool {
    memory_core::boundary::is_identifier_char(c)
        || (mode != MatchMode::Exact && ref_is_fullwidth(c))
}

fn ref_boundary(text: &str, start: usize, end: usize, rule: &ActiveRule) -> bool {
    let parsed = if rule.match_mode == MatchMode::Normalized {
        parse_normalized_source(&rule.source).ok()
    } else {
        None
    };
    let (first, last) = if let Some(parsed) = &parsed {
        (
            parsed.segments.first().and_then(|s| s.chars().next()),
            parsed.segments.last().and_then(|s| s.chars().next_back()),
        )
    } else {
        (rule.source.chars().next(), rule.source.chars().next_back())
    };
    if first
        .map(|c| ref_ident(c, rule.match_mode))
        .unwrap_or(false)
    {
        if let Some(prev) = text[..start].chars().next_back() {
            if ref_ident(prev, rule.match_mode) {
                return false;
            }
        }
    }
    if last.map(|c| ref_ident(c, rule.match_mode)).unwrap_or(false) {
        if let Some(next) = text[end..].chars().next() {
            if ref_ident(next, rule.match_mode) {
                return false;
            }
        }
    }
    true
}

fn ref_width_char(c: char) -> char {
    if c == '\u{3000}' {
        return ' ';
    }
    if ('\u{FF01}'..='\u{FF5E}').contains(&c) {
        let a = char::from_u32(c as u32 - 0xFEE0).unwrap_or(c);
        if a.is_ascii_alphanumeric() || a == '-' {
            return a;
        }
    }
    c
}

fn ref_consume_connector(chars: &[(usize, usize, char)], pos: usize) -> Option<usize> {
    // Try hyphen form then whitespace form.
    let mut j = pos;
    let mut lead = 0usize;
    while j < chars.len() && matches!(chars[j].2, ' ' | '\t') && lead <= 1 {
        lead += 1;
        j += 1;
    }
    if lead <= 1 && j < chars.len() && chars[j].2 == '-' {
        j += 1;
        let mut trail = 0usize;
        while j < chars.len() && matches!(chars[j].2, ' ' | '\t') && trail <= 1 {
            trail += 1;
            j += 1;
        }
        if trail <= 1 {
            return Some(j);
        }
    }
    let mut j = pos;
    let mut run = 0usize;
    while j < chars.len() && matches!(chars[j].2, ' ' | '\t') {
        run += 1;
        j += 1;
    }
    if run <= 4 {
        Some(j)
    } else {
        None
    }
}

fn ref_match_at_views(text: &str, start: usize, rule: &ActiveRule) -> Option<usize> {
    match rule.match_mode {
        MatchMode::Exact => text[start..]
            .starts_with(&rule.source)
            .then_some(start + rule.source.len()),
        MatchMode::CaseInsensitive => {
            let end = start + rule.source.len();
            if end <= text.len()
                && text.is_char_boundary(end)
                && text[start..end].eq_ignore_ascii_case(&rule.source)
            {
                Some(end)
            } else {
                None
            }
        }
        MatchMode::Normalized => {
            let parsed = parse_normalized_source(&rule.source).ok()?;
            // Build per-char width view from `start`.
            let mut view: Vec<(usize, usize, char)> = Vec::new();
            for (o, c) in text[start..].char_indices() {
                view.push((start + o, start + o + c.len_utf8(), ref_width_char(c)));
            }
            let mut pos = 0usize;
            for (seg_idx, segment) in parsed.segments.iter().enumerate() {
                if seg_idx > 0 {
                    pos = ref_consume_connector(&view, pos)?;
                }
                let seg_chars: Vec<char> = segment.chars().collect();
                if pos + seg_chars.len() > view.len() {
                    return None;
                }
                for (k, sc) in seg_chars.iter().enumerate() {
                    let vc = view[pos + k].2;
                    if vc.is_ascii() && sc.is_ascii() {
                        if !vc.eq_ignore_ascii_case(sc) {
                            return None;
                        }
                    } else if vc != *sc {
                        return None;
                    }
                }
                pos += seg_chars.len();
            }
            if pos == 0 {
                return None;
            }
            Some(view[pos - 1].1)
        }
    }
}

fn naive_correct(text: &str, rules: &[ActiveRule]) -> memory_core::Corrected {
    let spans = memory_core::find_protected_spans(text);
    let mut raw: Vec<(usize, usize, usize)> = Vec::new(); // start, end, rule idx
    for (rule_idx, rule) in rules.iter().enumerate() {
        if rule.source.is_empty() || rule.source == rule.target {
            continue;
        }
        if memory_core::boundary::grapheme_count(&rule.source) <= 1 {
            continue;
        }
        if rule.match_mode == MatchMode::Normalized
            && parse_normalized_source(&rule.source).is_err()
        {
            continue;
        }
        for start in text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
        {
            if start == text.len() {
                continue;
            }
            let Some(end) = ref_match_at_views(text, start, rule) else {
                continue;
            };
            if end <= start {
                continue;
            }
            if memory_core::occurrence_protected(text, ByteRange::new(start, end), &spans) {
                continue;
            }
            if !ref_boundary(text, start, end, rule) {
                continue;
            }
            raw.push((start, end, rule_idx));
        }
    }
    // Resolve intervals: highest priority layer wins at same interval; then
    // exact layer iterates before relaxed layers.
    use std::collections::BTreeMap;
    let mut by_interval: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (s, e, idx) in &raw {
        by_interval.entry((*s, *e)).or_default().push(*idx);
    }
    struct Occ {
        start: usize,
        end: usize,
        layer: u8,
        rule_idx: Option<usize>,
        replace: bool,
    }
    let mut occupants = Vec::new();
    for ((start, end), mut idxs) in by_interval {
        idxs.sort();
        idxs.dedup();
        let best = idxs
            .iter()
            .map(|i| rules[*i].match_mode.layer())
            .min()
            .unwrap();
        let winners: Vec<usize> = idxs
            .iter()
            .copied()
            .filter(|i| rules[*i].match_mode.layer() == best)
            .collect();
        let mut targets: Vec<&str> = winners.iter().map(|i| rules[*i].target.as_str()).collect();
        targets.sort();
        targets.dedup();
        if targets.len() > 1 {
            occupants.push(Occ {
                start,
                end,
                layer: best,
                rule_idx: None,
                replace: false,
            });
            continue;
        }
        let mut owner = winners[0];
        for &i in &winners {
            if (rules[i].rule_id.as_str(), rules[i].revision)
                < (rules[owner].rule_id.as_str(), rules[owner].revision)
            {
                owner = i;
            }
        }
        let canonical = text[start..end] == rules[owner].target;
        occupants.push(Occ {
            start,
            end,
            layer: best,
            rule_idx: Some(owner),
            replace: !canonical,
        });
    }
    occupants.sort_by_key(|o| {
        (
            o.layer,
            o.start,
            std::cmp::Reverse(o.end),
            o.rule_idx
                .map(|i| rules[i].rule_id.clone())
                .unwrap_or_default(),
        )
    });
    let mut accepted: Vec<(usize, usize)> = Vec::new();
    let mut selected: Vec<(usize, usize, usize)> = Vec::new();
    for occ in occupants {
        if accepted
            .iter()
            .any(|(s, e)| !(occ.end <= *s || *e <= occ.start))
        {
            continue;
        }
        accepted.push((occ.start, occ.end));
        if occ.replace {
            selected.push((occ.start, occ.end, occ.rule_idx.unwrap()));
        }
    }
    selected.sort_by_key(|(s, _, _)| *s);
    let mut out = String::new();
    let mut applied = Vec::new();
    let mut cursor = 0usize;
    for (start, end, rule_idx) in selected {
        let rule = &rules[rule_idx];
        out.push_str(&text[cursor..start]);
        let ds = out.len();
        out.push_str(&rule.target);
        let de = out.len();
        applied.push(memory_core::AppliedRef {
            occurrence_id: format!("occ-{}-{}-{}", rule.rule_id, start, end),
            rule_id: rule.rule_id.clone(),
            revision: rule.revision,
            from: text[start..end].to_string(),
            to: rule.target.clone(),
            source_bytes: ByteRange::new(start, end),
            display_bytes: ByteRange::new(ds, de),
        });
        cursor = end;
    }
    out.push_str(&text[cursor..]);
    memory_core::Corrected { text: out, applied }
}

#[test]
fn ten_thousand_random_differential_rounds() {
    let alphabet = [
        "a", "A", "b", "B", "c", "C", " ", "-", "\t", "\u{3000}", "Ｏ", "ｐ", "Ｃ", "1", "🚀",
        "中", "_", ".", "\n",
    ];
    let sources = [
        "ab",
        "a b",
        "a-b",
        "AB",
        "a bc",
        "Ｏｐ",
        "open code",
        "Open Code",
    ];
    let targets = ["T1", "T2", "Opencode"];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let modes = [
        MatchMode::Exact,
        MatchMode::CaseInsensitive,
        MatchMode::Normalized,
    ];
    for round in 0..10_000 {
        let text_len = (next() as usize) % 18;
        let mut text = String::new();
        for _ in 0..text_len {
            text.push_str(alphabet[(next() as usize) % alphabet.len()]);
        }
        let rule_count = 1 + (next() as usize) % 4;
        let mut rules = Vec::new();
        for idx in 0..rule_count {
            let source = sources[(next() as usize) % sources.len()];
            let target = targets[(next() as usize) % targets.len()];
            let mode = modes[(next() as usize) % modes.len()];
            if source == target {
                continue;
            }
            rules.push(ActiveRule {
                rule_id: format!("r{idx}"),
                revision: 1 + (next() % 3),
                source: source.to_string(),
                target: target.to_string(),
                match_mode: mode,
            });
        }
        let optimized = correct(&text, &rules);
        let reference = naive_correct(&text, &rules);
        assert_eq!(
            optimized.text, reference.text,
            "round {round} text={text:?} rules={rules:?}"
        );
        assert_eq!(
            optimized.applied.len(),
            reference.applied.len(),
            "round {round} text={text:?} rules={rules:?}"
        );
        for (a, b) in optimized.applied.iter().zip(reference.applied.iter()) {
            assert_eq!(a.rule_id, b.rule_id, "round {round}");
            assert_eq!(a.from, b.from, "round {round}");
            assert_eq!(a.to, b.to, "round {round}");
            assert_eq!(a.source_bytes, b.source_bytes, "round {round}");
            assert_eq!(a.display_bytes, b.display_bytes, "round {round}");
        }
    }
}

#[test]
fn expanded_split_rule_covers_variants_and_preserves_negatives() {
    let expanded = ActiveRule {
        rule_id: "cm".to_string(),
        revision: 2,
        source: "C max".to_string(),
        target: "DemoTerm".to_string(),
        match_mode: MatchMode::Normalized,
    };
    let original = ActiveRule {
        rule_id: "cm".to_string(),
        revision: 1,
        source: "Cmax".to_string(),
        target: "DemoTerm".to_string(),
        match_mode: MatchMode::Exact,
    };

    // Old exact rule does not match split forms before confirmation.
    assert_eq!(
        correct("C max", std::slice::from_ref(&original)).text,
        "C max"
    );

    for input in [
        "Cmax",
        "C Max",
        "c  max",
        "c\tmax",
        "C-max",
        "C - max",
        "Ｃ　ｍａｘ",
    ] {
        let result = correct(input, std::slice::from_ref(&expanded));
        assert_eq!(result.text, "DemoTerm", "input={input:?}");
        assert_eq!(result.applied.len(), 1, "input={input:?}");
        assert_eq!(result.applied[0].from, input);
        assert_eq!(&input[result.applied[0].source_bytes.as_range()], input);
    }

    for input in [
        "C maximum",
        "ABC max",
        "Cm ax",
        "I am",
        "C     max",
        "C\nmax",
        "C_max",
        "/tmp/C max",
        "https://example.org/C-max",
        "`C max`",
    ] {
        assert_eq!(
            correct(input, std::slice::from_ref(&expanded)).text,
            input,
            "negative must stay untouched: {input:?}"
        );
    }
}
