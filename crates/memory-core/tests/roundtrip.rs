use memory_core::diff::{diff_raw, verify_reconstruction};
use proptest::prelude::*;

fn text_strategy() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![
            Just("a".to_string()),
            Just("B".to_string()),
            Just("0".to_string()),
            Just(" ".to_string()),
            Just("\r\n".to_string()),
            Just("，".to_string()),
            Just("。".to_string()),
            Just("牛".to_string()),
            Just("维".to_string()),
            Just("姆".to_string()),
            Just("e\u{301}".to_string()),
            Just("👩🏽‍💻".to_string()),
            Just("ng".to_string()),
            Just("go".to_string()),
        ],
        0..40,
    )
    .prop_map(|parts| parts.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn diff_roundtrip_is_lossless(before in text_strategy(), after in text_strategy()) {
        let changes = diff_raw(&before, &after).expect("diff should succeed");
        verify_reconstruction(&before, &after, &changes).expect("roundtrip should hold");
        let rebuilt_after = memory_core::diff::reconstruct_after(&before, &changes).unwrap();
        prop_assert_eq!(rebuilt_after, after.as_str());
        let rebuilt_before = memory_core::diff::reconstruct_before(&after, &changes).unwrap();
        prop_assert_eq!(rebuilt_before, before.as_str());
    }

    #[test]
    fn analyze_never_panics_and_preserves_graphemes(before in text_strategy(), after in text_strategy()) {
        let analysis = memory_core::analyze(&before, &after, &[]).expect("analysis should succeed");
        let rebuilt = memory_core::diff::reconstruct_after(&before, &analysis.raw_changes).unwrap();
        prop_assert_eq!(rebuilt, after);
        for decision in &analysis.decisions {
            if let Some(from) = &decision.from {
                prop_assert!(before.contains(from.as_str()) || from.is_empty());
            }
        }
    }
}
