use std::collections::BTreeSet;

use memory_core::ByteRange;

use crate::nlp::context::complete_ascii_edges;
use crate::nlp::personal::PersonalLexicon;

/// Cutover measured on the synthetic benchmark: below this size the
/// word-by-word `match_indices` scan is cheaper than building an automaton.
pub const INDEX_MIN_PATTERNS: usize = 64;
pub const INDEX_MIN_TOTAL_BYTES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScannerMode {
    Legacy,
    Auto,
    ForceIndex,
    SimulateBuildFailure,
}

pub fn collect_patterns(lexicon: &PersonalLexicon) -> Vec<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    for form in lexicon.all_known_forms() {
        // 只有个人确认词形进入精确命中排除区；项目/文档/会话来源必须
        // 能作为候选被建议，但仍受个人与作用域拒绝过滤。
        if form.origin == crate::nlp::personal::OriginKind::Personal && !form.form.is_empty() {
            set.insert(form.form.clone());
        }
    }
    set.into_iter().collect()
}

fn legacy_zones_for_patterns(text: &str, patterns: &[String]) -> Vec<ByteRange> {
    let mut zones = Vec::new();
    for pattern in patterns {
        if pattern.is_empty() {
            continue;
        }
        for (start, _) in text.match_indices(pattern.as_str()) {
            let end = start + pattern.len();
            if complete_ascii_edges(text, start, end, pattern) {
                zones.push(ByteRange::new(start, end));
            }
        }
    }
    zones.sort();
    zones.dedup();
    zones
}

#[cfg(feature = "index")]
struct KnownFormIndex {
    matcher: aho_corasick::AhoCorasick,
    patterns: Vec<String>,
}

#[cfg(feature = "index")]
impl KnownFormIndex {
    fn try_build(patterns: &[String]) -> Result<Self, ()> {
        let matcher = aho_corasick::AhoCorasick::builder()
            .match_kind(aho_corasick::MatchKind::Standard)
            .build(patterns)
            .map_err(|_| ())?;
        Ok(Self {
            matcher,
            patterns: patterns.to_vec(),
        })
    }

    fn find_zones(&self, text: &str) -> Vec<ByteRange> {
        // Same-pattern matches follow `match_indices` non-overlap semantics:
        // after a selected match, another match of that pattern starting before
        // its end is skipped even if the selected match later fails the ASCII
        // boundary check. Different patterns advance independently, preserving
        // cross-pattern overlaps.
        let mut next_allowed = vec![0usize; self.patterns.len()];
        let mut zones = Vec::new();
        for mat in self.matcher.find_overlapping_iter(text) {
            let pattern_id = mat.pattern().as_usize();
            let start = mat.start();
            let end = mat.end();
            if start < next_allowed[pattern_id] {
                continue;
            }
            next_allowed[pattern_id] = end;
            let pattern = &self.patterns[pattern_id];
            if complete_ascii_edges(text, start, end, pattern) {
                zones.push(ByteRange::new(start, end));
            }
        }
        zones.sort();
        zones.dedup();
        zones
    }
}

fn should_use_index(patterns: &[String]) -> bool {
    let total_bytes: usize = patterns.iter().map(String::len).sum();
    patterns.len() >= INDEX_MIN_PATTERNS && total_bytes >= INDEX_MIN_TOTAL_BYTES
}

/// Scan known forms with the requested scanner. Production uses `Auto`; tests
/// compare `Legacy`, `ForceIndex` and `SimulateBuildFailure` for exact parity.
pub fn scan_zones(text: &str, patterns: &[String], mode: ScannerMode) -> Vec<ByteRange> {
    #[cfg(not(feature = "index"))]
    {
        let _ = mode;
        legacy_zones_for_patterns(text, patterns)
    }
    #[cfg(feature = "index")]
    {
        match mode {
            ScannerMode::Legacy | ScannerMode::SimulateBuildFailure => {
                legacy_zones_for_patterns(text, patterns)
            }
            ScannerMode::Auto if !should_use_index(patterns) => {
                legacy_zones_for_patterns(text, patterns)
            }
            ScannerMode::Auto | ScannerMode::ForceIndex => {
                match KnownFormIndex::try_build(patterns) {
                    Ok(index) => index.find_zones(text),
                    Err(()) => legacy_zones_for_patterns(text, patterns),
                }
            }
        }
    }
}

pub fn known_form_zones(
    text: &str,
    lexicon: &PersonalLexicon,
    mode: ScannerMode,
) -> Vec<ByteRange> {
    let patterns = collect_patterns(lexicon);
    scan_zones(text, &patterns, mode)
}
