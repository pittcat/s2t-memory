use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use memory_core::analyze;
use memory_core::diff::diff_raw;
use memory_core::matching::{correct, ActiveRule};
use memory_core::MatchMode;

fn bench_diff(c: &mut Criterion) {
    let before = "用牛维姆打开项目，然后运行十次测试。";
    let after = "用Neovim打开项目，然后运行十次测试。";
    c.bench_function("diff_raw_sentence", |b| {
        b.iter(|| diff_raw(black_box(before), black_box(after)).unwrap());
    });
}

fn bench_analyze(c: &mut Criterion) {
    let before = "用克劳德扣和牛维姆打开项目，跑十次测试。";
    let after = "用Claude Code和Neovim打开项目，跑二十次测试。";
    c.bench_function("analyze_sentence", |b| {
        b.iter(|| analyze(black_box(before), black_box(after), &[]).unwrap());
    });
}

fn bench_correct(c: &mut Criterion) {
    let mut rules = Vec::with_capacity(1000);
    for index in 0..1000 {
        rules.push(ActiveRule {
            rule_id: format!("r-{index:04}"),
            revision: 1,
            source: format!("术语{index}"),
            target: format!("Term{index}"),
            match_mode: Default::default(),
        });
    }
    let text = "用术语42和术语999打开项目。".to_string();
    c.bench_function("correct_1000_rules_short_text", |b| {
        b.iter(|| correct(black_box(&text), black_box(&rules)));
    });
}

fn bench_match_modes(c: &mut Criterion) {
    let text = "用OPEN-CODE和OpenCode以及open code打开项目。".to_string();
    let mut exact = Vec::with_capacity(1000);
    let mut case_insensitive = Vec::with_capacity(1000);
    let mut normalized = Vec::with_capacity(1000);
    let mut mixed = Vec::with_capacity(1000);
    for index in 0..1000 {
        let base = ActiveRule {
            rule_id: format!("r-{index:04}"),
            revision: 1,
            source: if index == 42 {
                "Open Code".to_string()
            } else {
                format!("Term {index}")
            },
            target: format!("T{index}"),
            match_mode: MatchMode::Exact,
        };
        exact.push(base.clone());
        let mut ci = base.clone();
        ci.match_mode = MatchMode::CaseInsensitive;
        case_insensitive.push(ci);
        let mut norm = base.clone();
        norm.match_mode = MatchMode::Normalized;
        normalized.push(norm);
        let mut mix = base.clone();
        mix.match_mode = match index % 4 {
            0 | 1 => MatchMode::Exact,
            2 => MatchMode::CaseInsensitive,
            _ => MatchMode::Normalized,
        };
        mixed.push(mix);
    }
    c.bench_function("correct_1000_exact_short_text", |b| {
        b.iter(|| correct(black_box(&text), black_box(&exact)));
    });
    c.bench_function("correct_1000_case_insensitive_short_text", |b| {
        b.iter(|| correct(black_box(&text), black_box(&case_insensitive)));
    });
    c.bench_function("correct_1000_normalized_short_text", |b| {
        b.iter(|| correct(black_box(&text), black_box(&normalized)));
    });
    c.bench_function("correct_1000_mixed_short_text", |b| {
        b.iter(|| correct(black_box(&text), black_box(&mixed)));
    });

    // Build + compile cost with a fresh 1000-rule set per iteration.
    let sources: Vec<String> = (0..1000)
        .map(|index| {
            if index == 42 {
                "Open Code".to_string()
            } else {
                format!("Term {index}")
            }
        })
        .collect();
    c.bench_function("compile_1000_normalized_first_match", |b| {
        b.iter(|| {
            let rules: Vec<ActiveRule> = sources
                .iter()
                .enumerate()
                .map(|(index, source)| ActiveRule {
                    rule_id: format!("r-{index:04}"),
                    revision: 1,
                    source: source.clone(),
                    target: format!("T{index}"),
                    match_mode: MatchMode::Normalized,
                })
                .collect();
            correct(black_box(&text), &rules)
        });
    });
}

criterion_group!(
    benches,
    bench_diff,
    bench_analyze,
    bench_correct,
    bench_match_modes
);
criterion_main!(benches);
