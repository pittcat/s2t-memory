use memory_core::matching::{correct, ActiveRule};

fn rule(id: &str, source: &str, target: &str) -> ActiveRule {
    ActiveRule {
        rule_id: id.to_string(),
        revision: 1,
        source: source.to_string(),
        target: target.to_string(),
        match_mode: Default::default(),
    }
}

#[test]
fn exact_term_replacement_records_ranges() {
    let rules = vec![rule("r1", "牛维姆", "Neovim")];
    let result = correct("用牛维姆。", &rules);
    assert_eq!(result.text, "用Neovim。");
    assert_eq!(result.applied.len(), 1);
    let applied = &result.applied[0];
    assert_eq!(applied.from, "牛维姆");
    assert_eq!(applied.to, "Neovim");
    assert_eq!(applied.source_bytes, memory_core::ByteRange::new(3, 12));
    assert_eq!(applied.display_bytes, memory_core::ByteRange::new(3, 9));
    assert_eq!(applied.rule_id, "r1");
    assert_eq!(applied.revision, 1);
    assert!(!applied.occurrence_id.is_empty());
}

#[test]
fn english_identifier_boundaries_prevent_substring_matches() {
    let rules = vec![rule("go", "Go", "Golang")];
    assert_eq!(correct("Google", &rules).text, "Google");
    assert_eq!(correct("Django", &rules).text, "Django");
    assert_eq!(correct("Go", &rules).text, "Golang");
    assert_eq!(correct("用Go语言", &rules).text, "用Golang语言");
    assert_eq!(correct("Go-lang", &rules).text, "Go-lang");
}

#[test]
fn no_recursive_replacement() {
    let rules = vec![rule("a", "AA", "BB"), rule("b", "BB", "CC")];
    assert_eq!(correct("AA", &rules).text, "BB");
    assert_eq!(correct("BB", &rules).text, "CC");
    assert_eq!(correct("AA BB", &rules).text, "BB CC");
}

#[test]
fn same_start_longest_wins_and_crossing_is_skipped() {
    let rules = vec![rule("short", "牛", "OX"), rule("long", "牛维姆", "Neovim")];
    let result = correct("牛维姆", &rules);
    assert_eq!(result.text, "Neovim");
    assert_eq!(result.applied.len(), 1);
    assert_eq!(result.applied[0].rule_id, "long");

    let rules = vec![rule("ab", "a b", "X"), rule("bc", "b c", "Y")];
    let result = correct("a b c", &rules);
    assert_eq!(result.text, "X c");
    assert_eq!(result.applied.len(), 1);
}

#[test]
fn single_grapheme_rules_are_never_applied() {
    let rules = vec![rule("dog", "狗", "Go"), rule("a", "A", "Alpha")];
    assert_eq!(correct("用狗打开A", &rules).text, "用狗打开A");
    assert!(correct("用狗打开A", &rules).applied.is_empty());
}

#[test]
fn protected_paths_urls_commands_parameters_and_secrets_are_not_replaced() {
    let rules = vec![rule("term", "牛维姆", "Neovim")];
    let cases = [
        "/tmp/牛维姆",
        "./牛维姆/config",
        "https://example.test/牛维姆",
        "cat 牛维姆.txt",
        "git 牛维姆",
        "--name 牛维姆",
        "--牛维姆=on",
        "--name=牛维姆",
        "token=牛维姆",
        "用牛维姆打开", // ordinary prose still applies
    ];
    for text in cases {
        let corrected = correct(text, &rules);
        if text == "用牛维姆打开" {
            assert_eq!(corrected.text, "用Neovim打开", "{text}");
        } else {
            assert_eq!(
                corrected.text, text,
                "protected context must not change: {text}"
            );
            assert!(corrected.applied.is_empty(), "{text}");
        }
    }
}

#[test]
fn multiple_occurrences_and_display_offsets() {
    let rules = vec![rule("r", "牛维姆", "Neovim")];
    let result = correct("牛维姆和牛维姆", &rules);
    assert_eq!(result.text, "Neovim和Neovim");
    assert_eq!(result.applied.len(), 2);
    assert_eq!(
        result.applied[0].source_bytes,
        memory_core::ByteRange::new(0, 9)
    );
    assert_eq!(
        result.applied[1].source_bytes,
        memory_core::ByteRange::new(12, 21)
    );
    assert_eq!(
        result.applied[1].display_bytes,
        memory_core::ByteRange::new(9, 15)
    );
    assert_ne!(
        result.applied[0].occurrence_id,
        result.applied[1].occurrence_id
    );
}

#[test]
fn matcher_protects_mixed_lines_while_allowing_adjacent_prose() {
    let rules = vec![
        rule("term", "牛维姆", "Neovim"),
        rule("python", "派森", "Python"),
        rule("file", "file", "File"),
        rule("alice", "alice", "Alice"),
    ];
    assert_eq!(
        correct("用派森和/tmp/派森", &rules).text,
        "用Python和/tmp/派森"
    );
    assert_eq!(
        correct("打开/tmp/牛维姆.txt", &rules).text,
        "打开/tmp/牛维姆.txt"
    );
    assert_eq!(
        correct("用file和path/file.txt", &rules).text,
        "用File和path/file.txt"
    );
    assert_eq!(
        correct("派森和 `派森` 结束", &rules).text,
        "Python和 `派森` 结束"
    );
    assert_eq!(
        correct("看 https://a.example 普通派森", &rules).text,
        "看 https://a.example 普通Python"
    );
    assert_eq!(correct("用牛维姆打开 x=1", &rules).text, "用Neovim打开 x=1");
    assert_eq!(
        correct("mail alice@company.xyz. now", &rules).text,
        "mail alice@company.xyz. now"
    );
}

#[test]
fn matcher_protects_inline_commands_fences_paths_inside_commands_and_email() {
    let rules = vec![
        rule("term", "派森", "Python"),
        rule("vim", "牛维姆", "Neovim"),
        rule("mail", "a@b.com", "x@y.org"),
    ];
    assert_eq!(
        correct("普通派森和行内命令 $ 派森 启动。", &rules).text,
        "普通Python和行内命令 $ 派森 启动。"
    );
    assert_eq!(correct("```\n派森\n```", &rules).text, "```\n派森\n```");
    assert_eq!(
        correct("用牛维姆编辑 /tmp/牛维姆.txt", &rules).text,
        "用Neovim编辑 /tmp/牛维姆.txt"
    );
    let email = correct("联系 a@b.com 或 x@y.org", &rules);
    assert_eq!(email.text, "联系 a@b.com 或 x@y.org");
    assert!(email.applied.is_empty());
}
