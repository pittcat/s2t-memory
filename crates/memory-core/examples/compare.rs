use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use memory_core::diff::verify_reconstruction;
use memory_core::learning::analyze_with_algorithm;
use memory_core::model::DecisionKind;
use serde::Deserialize;
use similar::Algorithm;

struct CountingAllocator;

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);
static TOTAL_ALLOCATED: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let live = LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            TOTAL_ALLOCATED.fetch_add(layout.size(), Ordering::Relaxed);
            PEAK_BYTES.fetch_max(live, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if !ptr.is_null() {
            LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[derive(Debug, Deserialize)]
struct GoldenFile {
    cases: Vec<GoldenCase>,
}

#[derive(Debug, Deserialize)]
struct GoldenCase {
    name: String,
    before: String,
    after: String,
    #[serde(default)]
    candidates: Vec<ExpectedCandidate>,
}

#[derive(Debug, Deserialize)]
struct ExpectedCandidate {
    from: String,
    to: String,
    reason: String,
}

#[derive(Default)]
struct Totals {
    cases: usize,
    reconstruction_failures: usize,
    candidate_mismatches: usize,
    false_candidates: usize,
    ambiguous_skips: usize,
    total_raw_changes: usize,
    allocated_bytes: usize,
    peak_extra_bytes: usize,
    elapsed_micros: u128,
}

fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn measure_algorithm(cases: &[GoldenCase], algorithm: Algorithm, iterations: usize) -> Totals {
    let mut totals = Totals::default();
    let started = Instant::now();
    let mut mismatched_cases: Vec<String> = Vec::new();
    for _ in 0..iterations {
        for case in cases {
            let live_before = LIVE_BYTES.load(Ordering::Relaxed);
            PEAK_BYTES.store(live_before, Ordering::Relaxed);
            let alloc_before = TOTAL_ALLOCATED.load(Ordering::Relaxed);

            let result = analyze_with_algorithm(&case.before, &case.after, &[], algorithm);

            let alloc_after = TOTAL_ALLOCATED.load(Ordering::Relaxed);
            let peak_after = PEAK_BYTES.load(Ordering::Relaxed);
            totals.allocated_bytes += alloc_after.saturating_sub(alloc_before);
            totals.peak_extra_bytes = totals
                .peak_extra_bytes
                .max(peak_after.saturating_sub(live_before));
            totals.cases += 1;

            let Ok(analysis) = result else {
                totals.reconstruction_failures += 1;
                continue;
            };
            if verify_reconstruction(&case.before, &case.after, &analysis.raw_changes).is_err() {
                totals.reconstruction_failures += 1;
            }
            totals.total_raw_changes += analysis.raw_changes.len();

            let mut actual: Vec<(String, String, String)> = analysis
                .decisions
                .iter()
                .filter(|decision| decision.kind == DecisionKind::Candidate)
                .map(|decision| {
                    (
                        decision.from.clone().unwrap_or_default(),
                        decision.to.clone().unwrap_or_default(),
                        decision.reason.clone(),
                    )
                })
                .collect();
            actual.sort();
            let mut expected: Vec<(String, String, String)> = case
                .candidates
                .iter()
                .map(|candidate| {
                    (
                        candidate.from.clone(),
                        candidate.to.clone(),
                        candidate.reason.clone(),
                    )
                })
                .collect();
            expected.sort();
            if actual != expected {
                totals.candidate_mismatches += 1;
                if !mismatched_cases.contains(&case.name) {
                    mismatched_cases.push(case.name.clone());
                }
            }
            if expected.is_empty() && !actual.is_empty() {
                totals.false_candidates += actual.len();
            }
            totals.ambiguous_skips += analysis
                .decisions
                .iter()
                .filter(|decision| {
                    decision.kind == DecisionKind::Ambiguous
                        || decision.reason == "ambiguous_alignment"
                        || decision.reason == "ambiguous_split"
                })
                .count();
        }
    }
    totals.elapsed_micros = started.elapsed().as_micros();
    if iterations > 1 && !mismatched_cases.is_empty() {
        eprintln!(
            "{} mismatched cases: {}",
            format!("{:?}", algorithm).to_lowercase(),
            mismatched_cases.join(", ")
        );
    }
    totals
}

fn main() {
    let file: GoldenFile =
        serde_json::from_str(include_str!("../../../testdata/golden/cases.json"))
            .expect("parse golden cases");
    let iterations = 500usize;
    let mut summary: BTreeMap<String, Totals> = BTreeMap::new();
    let mut per_algorithm_text: Vec<(String, String)> = Vec::new();

    for algorithm in [Algorithm::Myers, Algorithm::Patience] {
        let name = format!("{:?}", algorithm).to_lowercase();
        let totals = measure_algorithm(&file.cases, algorithm, iterations);
        per_algorithm_text.push((
            name.clone(),
            format!(
                "cases_per_run={} iterations={} reconstruction_failures={} candidate_mismatches={} false_candidates={} ambiguous_skips={} raw_changes={} avg_alloc_bytes={} max_extra_alloc_bytes={} avg_elapsed_us={:.2}",
                file.cases.len(),
                iterations,
                totals.reconstruction_failures,
                totals.candidate_mismatches,
                totals.false_candidates,
                totals.ambiguous_skips,
                totals.total_raw_changes,
                totals.allocated_bytes / totals.cases.max(1),
                totals.peak_extra_bytes,
                totals.elapsed_micros as f64 / iterations as f64,
            ),
        ));
        summary.insert(name, totals);
    }

    println!("{{");
    println!("  \"iterations\": {iterations},");
    println!("  \"cases\": {},", file.cases.len());
    let mut first = true;
    for (name, _) in &per_algorithm_text {
        if !first {
            println!(",");
        }
        first = false;
        let totals = &summary[name];
        println!(
            "  \"{}\": {{\"reconstruction_failures\": {}, \"candidate_mismatches\": {}, \"false_candidates\": {}, \"ambiguous_skips\": {}, \"raw_changes\": {}, \"avg_alloc_bytes\": {}, \"max_extra_alloc_bytes\": {}, \"avg_elapsed_us\": {:.2}}}",
            json_escape(name),
            totals.reconstruction_failures,
            totals.candidate_mismatches,
            totals.false_candidates,
            totals.ambiguous_skips,
            totals.total_raw_changes,
            totals.allocated_bytes / totals.cases.max(1),
            totals.peak_extra_bytes,
            totals.elapsed_micros as f64 / iterations as f64,
        );
    }
    println!();
    println!("}}");
}
