use std::fs;

use memory_storage::{
    init, open_readonly, open_store_without_cleanup, parse_time, DictionaryImportInput,
    DictionaryTermInput, StorageError,
};
use tempfile::TempDir;

fn input_for(name: &str, count: usize) -> DictionaryImportInput {
    let terms = (0..count)
        .map(|index| DictionaryTermInput {
            target: format!("Term{index:05}"),
            aliases: Vec::new(),
            source_type: "project".to_string(),
            line: Some(index + 1),
        })
        .collect();
    DictionaryImportInput {
        scope: "personal".to_string(),
        project_id: None,
        name: name.to_string(),
        source: "synthetic:scale".to_string(),
        license: "MIT".to_string(),
        terms,
        raw_total: count,
        parse_invalid: Vec::new(),
        parse_duplicates: Vec::new(),
        index_capabilities: vec!["literal_v1".to_string()],
        index_entries: Vec::new(),
    }
}

#[test]
fn dictionary_versions_view_500_501_1200_and_10000_terms_and_reject_10001_without_writes() {
    let temp = TempDir::new().unwrap();
    let data = temp.path().join("data");
    init(&data, Some("g-dict-scale")).unwrap();
    let now = parse_time("2026-12-21T02:00:00Z").unwrap();
    let store = open_store_without_cleanup(&data, now).unwrap();

    for (version, count) in [500usize, 501, 1200, 10_000].into_iter().enumerate() {
        let input = input_for("scale", count);
        let readonly = open_readonly(&data).unwrap().unwrap();
        let preview = readonly.dictionary_preview(&input).unwrap();
        assert_eq!(preview.total, count);
        assert_eq!(preview.terms, count);
        assert!(preview.invalid.is_empty(), "{:?}", preview.invalid);
        let result = store
            .dictionary_import(&input, &preview.preview_token)
            .unwrap();
        assert_eq!(result.version, version as u64 + 1);
        let show = readonly
            .dictionary_show("personal", None, "scale", None)
            .unwrap();
        assert_eq!(show.terms.len(), count);
        assert_eq!(show.version.terms, count);
    }
    let readonly = open_readonly(&data).unwrap().unwrap();
    let list = readonly.dictionary_list("personal", None).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].current_version, Some(4));
    assert_eq!(list[0].latest_version, 4);

    // 10,001 entries are rejected in preview and apply without creating a version.
    let overflow = input_for("overflow", 10_001);
    let preview = readonly.dictionary_preview(&overflow).unwrap();
    assert!(preview
        .invalid
        .iter()
        .any(|issue| issue.reason == "term_limit_exceeded"));
    let error = store
        .dictionary_import(&overflow, &preview.preview_token)
        .unwrap_err();
    assert!(matches!(error, StorageError::InvalidExport(_)));
    let list = readonly.dictionary_list("personal", None).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "scale");

    // Project isolation: same name in another project is independent.
    let mut project_input = input_for("scale", 2);
    project_input.scope = "project".to_string();
    project_input.project_id = Some("proj-b".to_string());
    let project_preview = readonly.dictionary_preview(&project_input).unwrap();
    store
        .dictionary_import(&project_input, &project_preview.preview_token)
        .unwrap();
    let personal = readonly.dictionary_list("personal", None).unwrap();
    let project = readonly.dictionary_list("project", Some("proj-b")).unwrap();
    assert_eq!(personal.len(), 1);
    assert_eq!(project.len(), 1);
    assert_ne!(personal[0].dictionary_id, project[0].dictionary_id);
}

#[test]
fn clear_removes_dictionary_tables_and_rotates_generation() {
    let temp = TempDir::new().unwrap();
    let data = temp.path().join("data");
    init(&data, Some("g-dict-clear")).unwrap();
    let now = parse_time("2026-12-21T02:00:00Z").unwrap();
    let store = open_store_without_cleanup(&data, now).unwrap();
    let input = input_for("clear-me", 3);
    let preview = open_readonly(&data)
        .unwrap()
        .unwrap()
        .dictionary_preview(&input)
        .unwrap();
    store
        .dictionary_import(&input, &preview.preview_token)
        .unwrap();
    let generation = store.clear(true).unwrap();
    assert_ne!(generation, "g-dict-clear");
    let readonly = open_readonly(&data).unwrap().unwrap();
    assert!(readonly
        .dictionary_list("personal", None)
        .unwrap()
        .is_empty());
    let db_bytes = fs::read(data.join("memory.sqlite3")).unwrap();
    assert!(!db_bytes.is_empty());
}
