use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

use memory_core::model::PROTOCOL_VERSION;
use memory_storage::{
    env_clock, format_time, open_readonly, open_store_without_cleanup, resolve_data_dir,
    DictionaryImportInput, DictionaryIndexEntryInput, DictionaryIssue, DictionaryTermInput,
    ExportDocument, ExportRule, ImportIssue, StorageError, DICTIONARY_FORMAT_VERSION,
    DICTIONARY_INDEX_VERSION, DICTIONARY_KIND,
};

use crate::nlp::config::Enhancements;
use crate::nlp::context::complete_ascii_edges;
use crate::nlp::normalization::comparison_key;
use crate::nlp::personal::{FormKind, KnownForm, OriginKind};
use crate::nlp::phonetic::text_syllables;
use crate::nlp::ranking::grapheme_spans;
use crate::nlp::spelling::{
    is_spelling_word, levenshtein_distance, normalized_similarity, SPELLING_MIN_LEN,
};
use crate::protocol::CliError;

pub const SOURCE_TYPES: [&str; 4] = ["project", "document", "user", "inferred"];

#[derive(Debug, Clone)]
pub struct DictionaryImportArgs {
    pub input: std::path::PathBuf,
    pub format: String,
    pub name: String,
    pub scope: String,
    pub project_id: Option<String>,
    pub source: Option<String>,
    pub license: Option<String>,
    pub source_type: Option<String>,
    pub apply: bool,
    pub preview_token: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DictionaryJsonDocument {
    kind: String,
    format_version: u32,
    source: String,
    license: String,
    terms: Vec<DictionaryJsonTerm>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DictionaryJsonTerm {
    target: String,
    #[serde(default)]
    aliases: Option<Vec<String>>,
    source_type: String,
}

struct ParsedDictionaryFile {
    source: String,
    license: String,
    terms: Vec<DictionaryTermInput>,
    raw_total: usize,
    parse_invalid: Vec<DictionaryIssue>,
    parse_duplicates: Vec<DictionaryIssue>,
}

fn read_utf8_file(path: &Path) -> Result<String, CliError> {
    let bytes = std::fs::read(path).map_err(|_| CliError::Protocol("io_error"))?;
    let text = String::from_utf8(bytes).map_err(|_| CliError::Protocol("invalid_export"))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

fn hash_text(text: &str) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for (index, byte) in text.as_bytes().iter().enumerate() {
        h1 ^= u64::from(*byte);
        h1 = h1.wrapping_mul(0x100000001b3);
        let mixed = byte.wrapping_add((index as u8).wrapping_mul(31));
        h2 ^= u64::from(mixed);
        h2 = h2.wrapping_mul(0x100000001b3);
    }
    format!("{h1:016x}{h2:016x}")
}

fn field_basic_valid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value.trim() == value
        && !value.chars().any(|c| c.is_control())
}

fn parse_dictionary_txt(
    text: &str,
    source: Option<&str>,
    license: Option<&str>,
    source_type: Option<&str>,
) -> Result<ParsedDictionaryFile, CliError> {
    let source = source
        .filter(|value| !value.trim().is_empty())
        .ok_or(CliError::Protocol("bad_arguments"))?
        .trim()
        .to_string();
    let license = license
        .filter(|value| !value.trim().is_empty())
        .ok_or(CliError::Protocol("bad_arguments"))?
        .trim()
        .to_string();
    let source_type = source_type.unwrap_or("user").trim().to_string();
    if !SOURCE_TYPES.contains(&source_type.as_str()) {
        return Err(CliError::Protocol("bad_arguments"));
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    let raw_total = lines.len();
    let mut terms = Vec::new();
    let mut parse_invalid = Vec::new();
    for (index, raw_line) in lines.iter().enumerate() {
        let line_no = index + 1;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            parse_invalid.push(
                DictionaryIssue::reason("empty_term")
                    .at_line(Some(line_no))
                    .with_target(""),
            );
            continue;
        }
        if !field_basic_valid(trimmed) {
            parse_invalid.push(
                DictionaryIssue::reason("invalid_term")
                    .at_line(Some(line_no))
                    .with_target(trimmed.to_string()),
            );
            continue;
        }
        terms.push(DictionaryTermInput {
            target: trimmed.to_string(),
            aliases: Vec::new(),
            source_type: source_type.clone(),
            line: Some(line_no),
        });
    }
    Ok(ParsedDictionaryFile {
        source,
        license,
        terms,
        raw_total,
        parse_invalid,
        parse_duplicates: Vec::new(),
    })
}

fn parse_dictionary_json(
    text: &str,
    source_override: Option<&str>,
    license_override: Option<&str>,
) -> Result<ParsedDictionaryFile, CliError> {
    let document: DictionaryJsonDocument =
        serde_json::from_str(text).map_err(|_| CliError::Protocol("invalid_export"))?;
    if document.format_version != DICTIONARY_FORMAT_VERSION {
        return Err(CliError::Protocol("invalid_export"));
    }
    if document.kind != DICTIONARY_KIND {
        return Err(CliError::Protocol("invalid_export"));
    }
    let source = source_override
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or(document.source);
    let license = license_override
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or(document.license);
    let raw_total = document.terms.len();
    let terms = document
        .terms
        .into_iter()
        .map(|term| DictionaryTermInput {
            target: term.target,
            aliases: term.aliases.unwrap_or_default(),
            source_type: term.source_type,
            line: None,
        })
        .collect();
    Ok(ParsedDictionaryFile {
        source,
        license,
        terms,
        raw_total,
        parse_invalid: Vec::new(),
        parse_duplicates: Vec::new(),
    })
}

struct CsvRecord {
    line: usize,
    fields: Vec<String>,
}

fn parse_csv_records(text: &str) -> Result<Vec<CsvRecord>, CliError> {
    let mut records = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut quoted_field = false;
    let mut record_start_line = 1usize;
    let mut physical_line = 1usize;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                if c == '\n' {
                    physical_line += 1;
                }
                field.push(c);
            }
            continue;
        }
        match c {
            '"' => {
                if field.is_empty() && !quoted_field {
                    in_quotes = true;
                    quoted_field = true;
                } else {
                    return Err(CliError::Protocol("invalid_export"));
                }
            }
            ',' => {
                fields.push(std::mem::take(&mut field));
                quoted_field = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                fields.push(std::mem::take(&mut field));
                records.push(CsvRecord {
                    line: record_start_line,
                    fields: std::mem::take(&mut fields),
                });
                physical_line += 1;
                record_start_line = physical_line;
                quoted_field = false;
            }
            '\n' => {
                fields.push(std::mem::take(&mut field));
                records.push(CsvRecord {
                    line: record_start_line,
                    fields: std::mem::take(&mut fields),
                });
                physical_line += 1;
                record_start_line = physical_line;
                quoted_field = false;
            }
            other => field.push(other),
        }
    }
    if in_quotes {
        return Err(CliError::Protocol("invalid_export"));
    }
    if any && (!field.is_empty() || !fields.is_empty() || quoted_field) {
        fields.push(field);
        records.push(CsvRecord {
            line: record_start_line,
            fields,
        });
    }
    Ok(records)
}

fn csv_issue(reason: &str, line: Option<usize>, source: &str, target: &str) -> ImportIssue {
    ImportIssue {
        source: source.to_string(),
        target: target.to_string(),
        reason: reason.to_string(),
        existing_id: None,
        existing_target: None,
        existing_state: None,
        line,
    }
}

struct ParsedCsv {
    document: ExportDocument,
    raw_total: usize,
    invalid: Vec<ImportIssue>,
    duplicates: Vec<ImportIssue>,
    content_fingerprint: String,
}

fn parse_dictionary_csv(text: &str) -> Result<ParsedCsv, CliError> {
    let records = parse_csv_records(text)?;
    let Some(header) = records.first() else {
        return Err(CliError::Protocol("invalid_export"));
    };
    let has_match_mode = match header.fields.as_slice() {
        [a, b] if a == "source" && b == "target" => false,
        [a, b, c] if a == "source" && b == "target" && c == "match_mode" => true,
        _ => return Err(CliError::Protocol("invalid_export")),
    };
    let column_count = if has_match_mode { 3 } else { 2 };
    let now = env_clock()?;
    let now_str = format_time(now);
    let mut raw_total = 0usize;
    let mut invalid = Vec::new();
    let mut duplicates = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut rules = Vec::new();
    for record in records.iter().skip(1) {
        raw_total += 1;
        if record.fields.len() != column_count {
            let joined = record.fields.join(",");
            invalid.push(csv_issue("invalid_columns", Some(record.line), &joined, ""));
            continue;
        }
        let source = record.fields[0].trim().to_string();
        let target = record.fields[1].trim().to_string();
        let match_mode_value = if has_match_mode {
            record.fields[2].trim()
        } else {
            "exact"
        };
        let Some(match_mode) = memory_core::MatchMode::parse(match_mode_value) else {
            invalid.push(csv_issue(
                "invalid_match_mode",
                Some(record.line),
                &source,
                &target,
            ));
            continue;
        };
        if !field_basic_valid(&source) {
            invalid.push(csv_issue(
                "invalid_source",
                Some(record.line),
                &source,
                &target,
            ));
            continue;
        }
        if !field_basic_valid(&target) {
            invalid.push(csv_issue(
                "invalid_target",
                Some(record.line),
                &source,
                &target,
            ));
            continue;
        }
        if source == target {
            invalid.push(csv_issue(
                "identity_pair",
                Some(record.line),
                &source,
                &target,
            ));
            continue;
        }
        if memory_core::validate_match_mode_source(&source, &target, match_mode).is_err() {
            invalid.push(csv_issue(
                "unsupported_source",
                Some(record.line),
                &source,
                &target,
            ));
            continue;
        }
        if !seen.insert((source.clone(), target.clone())) {
            duplicates.push(csv_issue(
                "duplicate_in_file",
                Some(record.line),
                &source,
                &target,
            ));
            continue;
        }
        rules.push(ExportRule {
            scope: "personal".to_string(),
            source,
            target,
            state: "pending".to_string(),
            origin: "imported".to_string(),
            revision: 1,
            created_at: now_str.clone(),
            updated_at: now_str.clone(),
            match_mode,
        });
    }
    let document = ExportDocument {
        v: PROTOCOL_VERSION,
        kind: memory_storage::EXPORT_KIND.to_string(),
        exported_at: now_str,
        rules,
    };
    let content_fingerprint = hash_text(text);
    Ok(ParsedCsv {
        document,
        raw_total,
        invalid,
        duplicates,
        content_fingerprint,
    })
}

fn pinyin_exact_key(syllables: &[(&'static str, char)]) -> String {
    let mut out = String::from("e:");
    for (index, (base, tone)) in syllables.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(base);
        out.push(*tone);
    }
    out
}

fn pinyin_base_key(syllables: &[(&'static str, char)]) -> String {
    let mut out = String::from("b:");
    for (index, (base, _)) in syllables.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(base);
    }
    out
}

fn near_initial_partner(base: &str) -> Option<&'static str> {
    match base {
        "z" => Some("zh"),
        "zh" => Some("z"),
        "c" => Some("ch"),
        "ch" => Some("c"),
        "s" => Some("sh"),
        "sh" => Some("s"),
        _ => None,
    }
}

#[derive(Debug, Clone)]
struct IndexBuilder {
    capabilities: Vec<String>,
    entries: BTreeSet<(String, String, String, String, String, String)>,
}

impl IndexBuilder {
    fn new() -> Self {
        let mut capabilities = vec!["literal_v1".to_string()];
        if cfg!(feature = "unicode") {
            capabilities.push("unicode_fold_v1".to_string());
        }
        if cfg!(feature = "pinyin") {
            capabilities.push("pinyin_v1".to_string());
        }
        if cfg!(feature = "spelling") {
            capabilities.push("spelling_v1".to_string());
        }
        capabilities.sort();
        Self {
            capabilities,
            entries: BTreeSet::new(),
        }
    }

    fn add(
        &mut self,
        capability: &str,
        key: &str,
        form: &str,
        target: &str,
        kind: &str,
        source_type: &str,
    ) {
        self.entries.insert((
            capability.to_string(),
            key.to_string(),
            form.to_string(),
            target.to_string(),
            kind.to_string(),
            source_type.to_string(),
        ));
    }

    fn add_form(&mut self, form: &str, target: &str, kind: &str, source_type: &str) {
        if form.is_empty() {
            return;
        }
        self.add("literal_v1", form, form, target, kind, source_type);
        if cfg!(feature = "unicode") {
            let key = comparison_key(form, true);
            if !key.is_empty() {
                self.add("unicode_fold_v1", &key, form, target, kind, source_type);
            }
        }
        if cfg!(feature = "pinyin") {
            if let Some(syllables) = text_syllables(form) {
                if syllables.len() >= 2 {
                    self.add(
                        "pinyin_v1",
                        &pinyin_exact_key(&syllables),
                        form,
                        target,
                        kind,
                        source_type,
                    );
                    self.add(
                        "pinyin_v1",
                        &pinyin_base_key(&syllables),
                        form,
                        target,
                        kind,
                        source_type,
                    );
                }
            }
        }
        if cfg!(feature = "spelling") && is_spelling_word(form) {
            let key = form.chars().count().to_string();
            self.add("spelling_v1", &key, form, target, kind, source_type);
        }
    }

    fn finish(self) -> (Vec<String>, Vec<DictionaryIndexEntryInput>) {
        let entries = self
            .entries
            .into_iter()
            .map(
                |(capability, key, form, target, kind, source_type)| DictionaryIndexEntryInput {
                    capability,
                    key,
                    form,
                    target,
                    kind,
                    source_type,
                },
            )
            .collect();
        (self.capabilities, entries)
    }
}

fn build_dictionary_input(
    parsed: ParsedDictionaryFile,
    args: &DictionaryImportArgs,
) -> DictionaryImportInput {
    let mut builder = IndexBuilder::new();
    for term in &parsed.terms {
        if !field_basic_valid(term.target.trim()) {
            continue;
        }
        let target = term.target.trim();
        let source_type = term.source_type.trim();
        if !SOURCE_TYPES.contains(&source_type) {
            continue;
        }
        builder.add_form(target, target, "target", source_type);
        for alias in &term.aliases {
            if field_basic_valid(alias.trim()) && alias.trim() != target {
                builder.add_form(alias.trim(), target, "alias", source_type);
            }
        }
    }
    let (index_capabilities, index_entries) = builder.finish();
    DictionaryImportInput {
        scope: args.scope.clone(),
        project_id: args.project_id.clone(),
        name: args.name.clone(),
        source: parsed.source,
        license: parsed.license,
        terms: parsed.terms,
        raw_total: parsed.raw_total,
        parse_invalid: parsed.parse_invalid,
        parse_duplicates: parsed.parse_duplicates,
        index_capabilities,
        index_entries,
    }
}

fn parse_dictionary_file(args: &DictionaryImportArgs) -> Result<DictionaryImportInput, CliError> {
    let text = read_utf8_file(&args.input)?;
    let parsed = match args.format.as_str() {
        "txt" => parse_dictionary_txt(
            &text,
            args.source.as_deref(),
            args.license.as_deref(),
            args.source_type.as_deref(),
        )?,
        "json" => parse_dictionary_json(&text, args.source.as_deref(), args.license.as_deref())?,
        _ => return Err(CliError::Protocol("bad_arguments")),
    };
    Ok(build_dictionary_input(parsed, args))
}

pub fn dictionary_import_command(
    data_dir: Option<std::path::PathBuf>,
    args: &DictionaryImportArgs,
) -> Result<Value, CliError> {
    let input = parse_dictionary_file(args)?;
    let data_dir = resolve_data_dir(data_dir)?;
    if args.apply {
        let token = args
            .preview_token
            .as_deref()
            .filter(|value| !value.is_empty())
            .ok_or(CliError::Protocol("invalid_request"))?;
        let store = open_store_without_cleanup(&data_dir, env_clock()?)?;
        let result = store.dictionary_import(&input, token)?;
        let mut value =
            serde_json::to_value(&result).map_err(|_| CliError::Protocol("internal_error"))?;
        if let Value::Object(map) = &mut value {
            map.insert("v".to_string(), json!(PROTOCOL_VERSION));
            map.insert("ok".to_string(), json!(true));
            map.insert("applied".to_string(), json!(true));
            map.insert("mode".to_string(), json!("apply"));
            map.insert("index_version".to_string(), json!(DICTIONARY_INDEX_VERSION));
        }
        Ok(value)
    } else {
        let store = match open_readonly(&data_dir)? {
            Some(store) => store,
            None => return Err(CliError::Storage(StorageError::NotInitialized)),
        };
        let preview = store.dictionary_preview(&input)?;
        let mut value =
            serde_json::to_value(&preview).map_err(|_| CliError::Protocol("internal_error"))?;
        if let Value::Object(map) = &mut value {
            map.insert("v".to_string(), json!(PROTOCOL_VERSION));
            map.insert("ok".to_string(), json!(true));
            map.insert("applied".to_string(), json!(false));
            map.insert("mode".to_string(), json!("preview"));
            map.insert(
                "rule_suggestions".to_string(),
                json!(dictionary_rule_suggestions(&input)),
            );
        }
        Ok(value)
    }
}

fn dictionary_rule_suggestions(input: &memory_storage::DictionaryImportInput) -> Vec<Value> {
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut suggestions = Vec::new();
    for term in &input.terms {
        let target = term.target.trim();
        if target.is_empty() {
            continue;
        }
        let lower = target.to_ascii_lowercase();
        let mut candidates: Vec<(String, &str)> = Vec::new();
        if lower != target {
            candidates.push((lower, "lowercase_standard_term"));
        }
        for alias in &term.aliases {
            let alias = alias.trim();
            if !alias.is_empty() && alias != target {
                candidates.push((alias.to_string(), "explicit_dictionary_alias"));
            }
        }
        for (source, origin) in candidates {
            if source == target || !seen.insert((source.clone(), target.to_string())) {
                continue;
            }
            let recommendation = memory_core::recommend_match_mode(&source, target);
            suggestions.push(json!({
                "source": source,
                "target": target,
                "recommended_match_mode": recommendation.mode,
                "reason": recommendation.reason,
                "source_origin": origin,
                "risk": recommendation.risk,
                "coverage_examples": recommendation.coverage_examples,
                "not_covered_examples": recommendation.not_covered_examples,
                "confirmation_required": true,
                "note": "Read-only suggestion. Preview with `memory preview` and require explicit user confirmation; dictionary apply never creates or activates personal rules."
            }));
        }
    }
    suggestions
}

pub fn dictionary_list_command(
    data_dir: Option<std::path::PathBuf>,
    scope: &str,
    project_id: Option<&str>,
) -> Result<Value, CliError> {
    let data_dir = resolve_data_dir(data_dir)?;
    let store = match open_readonly(&data_dir)? {
        Some(store) => store,
        None => return Err(CliError::Storage(StorageError::NotInitialized)),
    };
    let dictionaries = store.dictionary_list(scope, project_id)?;
    Ok(json!({
        "v": PROTOCOL_VERSION,
        "ok": true,
        "scope": scope,
        "project_id": project_id,
        "dictionaries": dictionaries,
    }))
}

pub fn dictionary_show_command(
    data_dir: Option<std::path::PathBuf>,
    scope: &str,
    project_id: Option<&str>,
    name: &str,
    version: Option<u64>,
) -> Result<Value, CliError> {
    let data_dir = resolve_data_dir(data_dir)?;
    let store = match open_readonly(&data_dir)? {
        Some(store) => store,
        None => return Err(CliError::Storage(StorageError::NotInitialized)),
    };
    let detail = store.dictionary_show(scope, project_id, name, version)?;
    let mut value =
        serde_json::to_value(&detail).map_err(|_| CliError::Protocol("internal_error"))?;
    if let Value::Object(map) = &mut value {
        map.insert("v".to_string(), json!(PROTOCOL_VERSION));
        map.insert("ok".to_string(), json!(true));
    }
    Ok(value)
}

fn mutation_response<T: serde::Serialize>(result: T) -> Result<Value, CliError> {
    let mut value =
        serde_json::to_value(result).map_err(|_| CliError::Protocol("internal_error"))?;
    if let Value::Object(map) = &mut value {
        map.insert("v".to_string(), json!(PROTOCOL_VERSION));
        map.insert("ok".to_string(), json!(true));
    }
    Ok(value)
}

#[allow(clippy::too_many_arguments)]
pub fn dictionary_mutation_command(
    data_dir: Option<std::path::PathBuf>,
    action: &str,
    scope: &str,
    project_id: Option<&str>,
    name: &str,
    expected_revision: u64,
    to_version: Option<u64>,
    target: Option<&str>,
    version: Option<u64>,
    yes: bool,
) -> Result<Value, CliError> {
    let data_dir = resolve_data_dir(data_dir)?;
    let store = open_store_without_cleanup(&data_dir, env_clock()?)?;
    let result = match action {
        "enable" | "disable" => store.dictionary_set_enabled(
            scope,
            project_id,
            name,
            action == "enable",
            expected_revision,
        )?,
        "rollback" => {
            store.dictionary_rollback(scope, project_id, name, to_version, expected_revision)?
        }
        "delete" => store.dictionary_delete(scope, project_id, name, expected_revision, yes)?,
        "allow-export" => store.dictionary_allow_export(
            scope,
            project_id,
            name,
            target.ok_or(CliError::Protocol("bad_arguments"))?,
            version,
            expected_revision,
        )?,
        "revoke-export" => store.dictionary_revoke_export(
            scope,
            project_id,
            name,
            target.ok_or(CliError::Protocol("bad_arguments"))?,
            version,
            expected_revision,
        )?,
        _ => return Err(CliError::Protocol("bad_arguments")),
    };
    mutation_response(result)
}

pub fn export_hotwords_dictionary_command(
    data_dir: Option<std::path::PathBuf>,
    output: &Path,
    scope: &str,
    project_id: Option<&str>,
    dictionary: &str,
    sort: &str,
    limit: Option<usize>,
) -> Result<Value, CliError> {
    let data_dir = resolve_data_dir(data_dir)?;
    let store = match open_readonly(&data_dir)? {
        Some(store) => store,
        None => return Err(CliError::Storage(StorageError::NotInitialized)),
    };
    let export = store.export_hotwords_dictionary(scope, project_id, dictionary)?;
    let mut targets = export.targets.clone();
    if let Some(limit) = limit {
        targets.truncate(limit);
    }
    let mut bytes = Vec::new();
    for target in &targets {
        bytes.extend_from_slice(target.as_bytes());
        bytes.push(b'\n');
    }
    memory_storage::write_private_file(output, &bytes)?;
    Ok(json!({
        "v": PROTOCOL_VERSION,
        "ok": true,
        "path": output.to_string_lossy(),
        "terms": targets.len(),
        "sort": sort,
        "project_id": project_id,
        "dictionary": dictionary,
        "scope": scope,
        "dictionary_id": export.dictionary_id,
        "version": export.version,
        "enabled": export.enabled,
    }))
}

pub fn csv_import_command(
    data_dir: Option<std::path::PathBuf>,
    input: &Path,
    apply: bool,
    preview_token: Option<&str>,
) -> Result<Value, CliError> {
    let text = read_utf8_file(input)?;
    let parsed = parse_dictionary_csv(&text)?;
    let data_dir = resolve_data_dir(data_dir)?;
    let preview = if apply {
        let token = preview_token
            .filter(|value| !value.is_empty())
            .ok_or(CliError::Protocol("invalid_request"))?;
        let store = open_store_without_cleanup(&data_dir, env_clock()?)?;
        store.import_apply_csv(
            &parsed.document,
            parsed.raw_total,
            &parsed.content_fingerprint,
            &parsed.invalid,
            &parsed.duplicates,
            token,
        )?
    } else {
        let store = match open_readonly(&data_dir)? {
            Some(store) => store,
            None => return Err(CliError::Storage(StorageError::NotInitialized)),
        };
        store.import_preview_csv(
            &parsed.document,
            parsed.raw_total,
            &parsed.content_fingerprint,
            &parsed.invalid,
            &parsed.duplicates,
        )?
    };
    let mut value =
        serde_json::to_value(&preview).map_err(|_| CliError::Protocol("internal_error"))?;
    if let Value::Object(map) = &mut value {
        map.insert("v".to_string(), json!(PROTOCOL_VERSION));
        map.insert("ok".to_string(), json!(true));
    }
    Ok(value)
}

pub fn requested_index_channels(enhancements: Enhancements) -> Vec<String> {
    let mut channels = Vec::new();
    if enhancements.unicode && cfg!(feature = "unicode") {
        channels.push("unicode_fold_v1".to_string());
    }
    if enhancements.pinyin && cfg!(feature = "pinyin") {
        channels.push("pinyin_v1".to_string());
    }
    if enhancements.spelling && cfg!(feature = "spelling") {
        channels.push("spelling_v1".to_string());
    }
    channels
}

fn index_row_form(row: &memory_storage::DictionaryIndexRow) -> KnownForm {
    let kind = if row.kind == "alias" {
        FormKind::Alias
    } else {
        FormKind::Target
    };
    KnownForm {
        form: row.form.clone(),
        target: row.target.clone(),
        kind,
        source_alias: if kind == FormKind::Alias {
            Some(row.form.clone())
        } else {
            None
        },
        origin: OriginKind::Dictionary,
        rule_id: None,
        revision: None,
    }
}

/// Filter dictionary index rows down to forms that can actually match windows
/// of the current request text. Only matched forms enter the ranking lexicon,
/// so large dictionaries are never fully loaded into scoring structures.
pub fn retrieve_dictionary_forms(
    text: &str,
    dictionaries: &[memory_storage::DictionarySnapshot],
    channels: &[String],
    cfg: &crate::nlp::config::SuggestionConfig,
) -> (Vec<KnownForm>, Value) {
    let spans = grapheme_spans(text);
    let mut forms: BTreeMap<(String, String, String), KnownForm> = BTreeMap::new();
    let mut requested_channels: BTreeSet<String> = channels.iter().cloned().collect();
    let mut available_channels: BTreeSet<String> = BTreeSet::new();
    let mut skipped: Vec<Value> = Vec::new();
    for dictionary in dictionaries {
        for cap in &dictionary.index_capabilities {
            available_channels.insert(cap.clone());
        }
        for skip in &dictionary.skipped_channels {
            skipped.push(json!({
                "dictionary_id": dictionary.dictionary_id,
                "name": dictionary.name,
                "version": dictionary.version,
                "channel": skip.channel,
                "reason": skip.reason,
            }));
        }
        for row in &dictionary.rows {
            if row.capability == "literal_v1" {
                let key = (row.form.clone(), row.target.clone(), row.kind.clone());
                forms.entry(key).or_insert_with(|| index_row_form(row));
            }
        }
        if channels.contains(&"unicode_fold_v1".to_string()) {
            let mut by_key: BTreeMap<String, Vec<&memory_storage::DictionaryIndexRow>> =
                BTreeMap::new();
            let mut lengths: BTreeSet<usize> = BTreeSet::new();
            for row in dictionary
                .rows
                .iter()
                .filter(|row| row.capability == "unicode_fold_v1")
            {
                by_key.entry(row.key.clone()).or_default().push(row);
                lengths.insert(row.form.graphemes(true).count());
            }
            for length in lengths {
                if length == 0 || length > spans.len() {
                    continue;
                }
                for start in 0..=spans.len() - length {
                    let surface =
                        &text[spans[start].byte_start..spans[start + length - 1].byte_end];
                    let key = comparison_key(surface, true);
                    if let Some(rows) = by_key.get(&key) {
                        for row in rows {
                            if row.form != surface {
                                let key = (row.form.clone(), row.target.clone(), row.kind.clone());
                                forms.entry(key).or_insert_with(|| index_row_form(row));
                            }
                        }
                    }
                }
            }
        }
        if channels.contains(&"pinyin_v1".to_string()) {
            let mut by_key: BTreeMap<String, Vec<&memory_storage::DictionaryIndexRow>> =
                BTreeMap::new();
            let mut lengths: BTreeSet<usize> = BTreeSet::new();
            for row in dictionary
                .rows
                .iter()
                .filter(|row| row.capability == "pinyin_v1")
            {
                by_key.entry(row.key.clone()).or_default().push(row);
                lengths.insert(row.form.chars().count());
            }
            for length in lengths {
                if length < 2 || length > spans.len() {
                    continue;
                }
                for start in 0..=spans.len() - length {
                    let surface =
                        &text[spans[start].byte_start..spans[start + length - 1].byte_end];
                    let Some(syllables) = text_syllables(surface) else {
                        continue;
                    };
                    let mut keys: Vec<String> = Vec::new();
                    keys.push(pinyin_exact_key(&syllables));
                    keys.push(pinyin_base_key(&syllables));
                    for (index, (base, tone)) in syllables.iter().enumerate() {
                        if let Some(partner) = near_initial_partner(base) {
                            let mut variant: Vec<(&'static str, char)> = syllables.clone();
                            variant[index] = (partner, *tone);
                            keys.push(pinyin_exact_key(&variant));
                        }
                    }
                    keys.sort();
                    keys.dedup();
                    for key in keys {
                        if let Some(rows) = by_key.get(&key) {
                            for row in rows {
                                if row.form != surface {
                                    let key =
                                        (row.form.clone(), row.target.clone(), row.kind.clone());
                                    forms.entry(key).or_insert_with(|| index_row_form(row));
                                }
                            }
                        }
                    }
                }
            }
        }
        if channels.contains(&"spelling_v1".to_string()) {
            let mut by_len: BTreeMap<usize, Vec<&memory_storage::DictionaryIndexRow>> =
                BTreeMap::new();
            for row in dictionary
                .rows
                .iter()
                .filter(|row| row.capability == "spelling_v1")
            {
                if let Ok(len) = row.key.parse::<usize>() {
                    by_len.entry(len).or_default().push(row);
                }
            }
            if !by_len.is_empty() {
                let max_distance = cfg.spelling_max_distance.min(2);
                let total = spans.len();
                for window_len in SPELLING_MIN_LEN..=total.min(256) {
                    let mut candidate_forms: Vec<&memory_storage::DictionaryIndexRow> = Vec::new();
                    for form_len in
                        window_len.saturating_sub(max_distance)..=(window_len + max_distance)
                    {
                        if let Some(rows) = by_len.get(&form_len) {
                            candidate_forms.extend(rows.iter().copied());
                        }
                    }
                    if candidate_forms.is_empty() {
                        continue;
                    }
                    for start in 0..=total - window_len {
                        let byte_start = spans[start].byte_start;
                        let byte_end = spans[start + window_len - 1].byte_end;
                        let surface = &text[byte_start..byte_end];
                        if !is_spelling_word(surface)
                            || !complete_ascii_edges(text, byte_start, byte_end, surface)
                        {
                            continue;
                        }
                        for row in &candidate_forms {
                            if surface == row.form || surface.contains(&row.form) {
                                continue;
                            }
                            let form_len = row.form.chars().count();
                            if form_len.abs_diff(window_len) > max_distance {
                                continue;
                            }
                            let distance = levenshtein_distance(&row.form, surface);
                            if distance == 0 || distance > max_distance {
                                continue;
                            }
                            let similarity = normalized_similarity(distance, form_len, window_len);
                            if similarity < cfg.spelling_min_similarity {
                                continue;
                            }
                            let key = (row.form.clone(), row.target.clone(), row.kind.clone());
                            forms.entry(key).or_insert_with(|| index_row_form(row));
                        }
                    }
                }
            }
        }
    }
    for channel in channels {
        requested_channels.insert(channel.clone());
    }
    let report = json!({
        "dictionaries": dictionaries.iter().map(|item| json!({
            "dictionary_id": item.dictionary_id,
            "name": item.name,
            "scope": item.scope,
            "project_id": item.project_id,
            "version": item.version,
            "revision": item.revision,
            "index_version": item.index_version,
            "index_capabilities": item.index_capabilities,
        })).collect::<Vec<_>>(),
        "requested_channels": requested_channels.into_iter().collect::<Vec<_>>(),
        "available_channels": available_channels.into_iter().collect::<Vec<_>>(),
        "compiled_enhancements": Enhancements::compiled_names(),
        "skipped_channels": skipped,
        "matched_forms": forms.len(),
    });
    (forms.into_values().collect(), report)
}
