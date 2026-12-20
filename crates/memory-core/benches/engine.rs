use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use memory_core::analyze;
use memory_core::diff::diff_raw;
use memory_core::matching::{correct, ActiveRule};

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
        });
    }
    let text = "用术语42和术语999打开项目。".to_string();
    c.bench_function("correct_1000_rules_short_text", |b| {
        b.iter(|| correct(black_box(&text), black_box(&rules)));
    });
}

criterion_group!(benches, bench_diff, bench_analyze, bench_correct);
criterion_main!(benches);
