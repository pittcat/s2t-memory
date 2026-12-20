use memory_core::features::{
    extract_candidates, extract_pair_features, is_technical_target, pinyin_for, Category,
};
use memory_core::{analyze_detailed, ByteRange};

#[test]
fn english_near_words_are_extracted_but_need_target_eligibility() {
    let cmax = extract_pair_features("Cmax", "Cmux").unwrap();
    assert_eq!(cmax.category, Category::LatinNear);
    assert_eq!(cmax.edit_distance, Some(1));
    assert!(!cmax.target_technical);
    assert!(
        cmax.auto_allowed,
        "near-word category may auto once target is eligible"
    );
    // Cmux is not technical by itself, so another confirmed target is required.
    assert!(!is_technical_target("Cmux"));
    assert!(is_technical_target("C++"));
    assert!(is_technical_target("Neo4j"));
    assert!(is_technical_target("Node.js"));
    assert!(is_technical_target("NodeJS"));

    let tmax = extract_pair_features("Tmax", "Tmux").unwrap();
    assert_eq!(tmax.category, Category::LatinNear);
    assert_eq!(tmax.edit_distance, Some(1));

    let ordinary = extract_pair_features("form", "farm").unwrap();
    assert_eq!(ordinary.category, Category::LatinNear);
    assert!(!ordinary.target_technical);

    let expanded = analyze_detailed("用Cmax打开", "用Cmux打开", &[]).unwrap();
    let candidates = extract_candidates("用Cmax打开", "用Cmux打开", &expanded).unwrap();
    assert_eq!(candidates.candidates.len(), 1);
    let candidate = &candidates.candidates[0];
    assert_eq!(candidate.from, "Cmax");
    assert_eq!(candidate.to, "Cmux");
    assert_eq!(candidate.before_range, ByteRange::new(3, 7));
    assert_eq!(candidate.after_range, ByteRange::new(3, 7));
}

#[test]
fn chinese_homophones_are_bounded_and_polyphones_are_unknown() {
    assert_eq!(pinyin_for('牛').unwrap(), "niu");
    assert_eq!(pinyin_for('维').unwrap(), "wei");
    assert_eq!(pinyin_for('威').unwrap(), "wei");
    assert_eq!(pinyin_for('姆').unwrap(), "mu");

    let details = extract_pair_features("牛维姆", "牛威姆").unwrap();
    assert_eq!(details.category, Category::CjkHomophone);
    assert_eq!(
        details.source_syllables,
        Some(vec!["niu".into(), "wei".into(), "mu".into()])
    );
    assert_eq!(details.target_syllables, details.source_syllables);
    assert!(!details.auto_allowed);

    // A polyphone character is unknown, never guessed.
    assert!(extract_pair_features("行长", "银行").is_err());
    assert!(pinyin_for('长').is_err());
    assert!(pinyin_for('行').is_err());

    // Single-character diff expands only to a bounded local Han fragment.
    let detailed = analyze_detailed("用牛维姆打开", "用牛威姆打开", &[]).unwrap();
    let extracted = extract_candidates("用牛维姆打开", "用牛威姆打开", &detailed).unwrap();
    assert_eq!(extracted.candidates.len(), 1);
    assert_eq!(extracted.candidates[0].from, "牛维姆");
    assert_eq!(extracted.candidates[0].to, "牛威姆");
    assert_eq!(
        extracted.candidates[0].details.category,
        Category::CjkHomophone
    );
}

#[test]
fn protected_and_polish_like_changes_never_become_features() {
    for (before, after) in [
        ("/tmp/Cmax", "/tmp/Cmux"),
        ("/tmp/harness.git", "/tmp/Harness.Git"),
        ("token=Cmax", "token=Cmux"),
        ("Cmax1", "Cmux2"),
        ("不需要", "需要"),
        ("Cmax", "Damaged"),
    ] {
        let detailed = analyze_detailed(before, after, &[]).unwrap();
        let extracted = extract_candidates(before, after, &detailed).unwrap();
        assert!(
            extracted.candidates.is_empty(),
            "{before:?} -> {after:?} must not create a feature candidate"
        );
    }
}

#[test]
fn extra_hits_and_safe_phrase_review_candidates_are_reported() {
    // One edited occurrence out of three bounded occurrences: review-only.
    let before = "用Cmax打开，Cmax和Cmax";
    let after_one = "用Cmux打开，Cmax和Cmax";
    let detailed = analyze_detailed(before, after_one, &[]).unwrap();
    let extracted = extract_candidates(before, after_one, &detailed).unwrap();
    assert_eq!(extracted.candidates.len(), 1);
    assert_eq!(extracted.candidates[0].from, "Cmax");
    assert_eq!(extracted.candidates[0].to, "Cmux");
    assert!(extracted.candidates[0].extra_hits);

    // All three occurrences are claimed by human edits: no extra hit remains.
    let after_all = "用Cmux打开，Cmux和Cmux";
    let detailed = analyze_detailed(before, after_all, &[]).unwrap();
    let extracted = extract_candidates(before, after_all, &detailed).unwrap();
    assert_eq!(extracted.candidates.len(), 3);
    assert!(extracted.candidates.iter().all(|c| !c.extra_hits));

    // A safe mixed phrase goes to review without entering the four-category
    // observation table.
    let before = "用欧朋AI插件";
    let after = "用Opera浏览器";
    let detailed = analyze_detailed(before, after, &[]).unwrap();
    let extracted = extract_candidates(before, after, &detailed).unwrap();
    assert!(extracted.candidates.is_empty());
    assert_eq!(extracted.review_candidates.len(), 1);
    assert_eq!(extracted.review_candidates[0].reason, "term_phrase");
    assert!(!extracted.review_candidates[0].extra_hits);
}
