# Match Mode Benchmark Report

- Command: `python3 scripts/bench_match_mode.py --baseline <BASELINE_BIN> --bin target/release/s2t-memory --out /tmp/bench_match_mode_final2.json`
- Frozen baseline binary: `s2t-memory 0.1.0 (protocol 1, schema 5)` (7,716,016 bytes)
- Current binary: `s2t-memory 0.1.0 (protocol 1, schema 6)` (8,393,280 bytes; +677,264 bytes / +0.65 MiB)
- Measurement: fresh subprocess per sample (includes read-only DB open/snapshot, matcher/index build and JSON serialization); warmup 20, formal 200, repeated 3 rounds, 500 ms timeout; percentile = sorted values at ceil(p/100*n)-1.
- Hard gate: **PASS** (no timeouts; 1,000-rule exact/mixed/normalized short zero-hit/single-hit every round P95 <= 50 ms; exact 1,000-rule median P50 regression <= 10%). Hard failures: [].
- Peak child RSS observed across benchmark children: 23.93 MiB.

## 1,000 rules hard gate (ms)

| Composition | Input | P50 rounds | P95 rounds | Timeouts | Candidates |
|---|---|---|---|---:|---:|
| exact (baseline_exact) | short_zero | 3.14, 3.35, 2.93 | 4.88, 5.07, 4.73 | 0 | None |
| exact (baseline_exact) | short_one | 3.30, 3.14, 3.52 | 4.88, 4.92, 4.91 | 0 | None |
| exact (current) | short_zero | 2.94, 3.15, 3.66 | 4.48, 5.15, 5.15 | 0 | 0 |
| exact (current) | short_one | 3.04, 2.94, 2.91 | 4.96, 4.81, 3.06 | 0 | 1 |
| mixed (current) | short_zero | 4.01, 3.73, 4.24 | 5.74, 5.59, 5.87 | 0 | 0 |
| mixed (current) | short_one | 3.86, 3.61, 3.85 | 5.86, 5.76, 5.80 | 0 | 1 |
| normalized (current) | short_zero | 3.67, 3.36, 3.46 | 5.81, 5.25, 5.61 | 0 | 0 |
| normalized (current) | short_one | 3.59, 3.46, 3.69 | 5.68, 4.84, 5.96 | 0 | 1 |

## 100 / 10,000 rules observations (P50 / P95 per round, ms)

| Rules | Composition | Input | P50 rounds | P95 rounds | Timeouts | Candidates |
|---:|---|---|---|---|---:|---:|
| 100 | exact (baseline_exact) | short_zero | 2.23, 2.50, 3.23 | 3.25, 3.91, 3.98 | 0 | None |
| 100 | exact (baseline_exact) | short_one | 2.82, 3.39, 3.26 | 3.88, 4.03, 3.92 | 0 | None |
| 100 | exact (baseline_exact) | long_paragraph | 2.75, 3.11, 2.41 | 4.15, 4.17, 3.87 | 0 | None |
| 100 | exact (baseline_exact) | high_hit | 2.89, 3.07, 2.79 | 3.94, 4.03, 4.00 | 0 | None |
| 100 | exact (baseline_exact) | dense_prefix | 2.99, 2.14, 2.73 | 4.07, 3.39, 3.80 | 0 | None |
| 100 | exact (baseline_exact) | fullwidth | 2.28, 3.00, 2.45 | 3.65, 4.00, 3.89 | 0 | None |
| 100 | exact (current) | short_zero | 3.07, 2.49, 2.86 | 4.08, 3.97, 4.18 | 0 | 0 |
| 100 | exact (current) | short_one | 2.48, 3.49, 2.86 | 4.10, 4.18, 4.04 | 0 | 1 |
| 100 | exact (current) | long_paragraph | 3.02, 2.27, 2.30 | 4.33, 2.45, 2.48 | 0 | 6 |
| 100 | exact (current) | high_hit | 2.27, 2.93, 3.19 | 3.90, 4.22, 4.37 | 0 | 10 |
| 100 | exact (current) | dense_prefix | 2.46, 3.11, 2.99 | 3.89, 4.15, 4.06 | 0 | 0 |
| 100 | exact (current) | fullwidth | 2.58, 3.05, 2.98 | 4.06, 4.06, 4.05 | 0 | 1 |
| 100 | mixed (current) | short_zero | 2.59, 2.68, 2.84 | 4.19, 4.09, 4.22 | 0 | 0 |
| 100 | mixed (current) | short_one | 3.07, 3.49, 3.21 | 4.35, 4.38, 4.28 | 0 | 1 |
| 100 | mixed (current) | long_paragraph | 3.12, 2.96, 3.42 | 4.59, 4.59, 4.60 | 0 | 6 |
| 100 | mixed (current) | high_hit | 3.37, 2.79, 3.20 | 4.47, 4.31, 4.41 | 0 | 10 |
| 100 | mixed (current) | dense_prefix | 2.55, 3.11, 3.50 | 4.04, 4.66, 4.56 | 0 | 0 |
| 100 | mixed (current) | fullwidth | 2.91, 2.64, 2.75 | 4.28, 4.15, 4.28 | 0 | 1 |
| 100 | normalized (current) | short_zero | 3.21, 3.23, 3.35 | 4.23, 4.37, 4.31 | 0 | 0 |
| 100 | normalized (current) | short_one | 3.15, 2.61, 2.85 | 4.18, 4.16, 4.04 | 0 | 1 |
| 100 | normalized (current) | long_paragraph | 2.60, 2.46, 2.46 | 4.27, 4.09, 2.64 | 0 | 6 |
| 100 | normalized (current) | high_hit | 2.54, 3.30, 3.06 | 4.16, 4.68, 4.44 | 0 | 10 |
| 100 | normalized (current) | dense_prefix | 3.33, 3.25, 2.96 | 5.08, 4.85, 4.58 | 0 | 0 |
| 100 | normalized (current) | fullwidth | 2.92, 3.55, 3.38 | 4.38, 4.39, 4.35 | 0 | 2 |
| 10000 | exact (baseline_exact) | short_zero | 8.75, 8.51, 8.61 | 10.14, 10.49, 10.75 | 0 | None |
| 10000 | exact (baseline_exact) | short_one | 8.57, 8.78, 8.77 | 10.35, 10.57, 10.64 | 0 | None |
| 10000 | exact (baseline_exact) | long_paragraph | 9.61, 9.59, 9.65 | 11.58, 11.30, 11.86 | 0 | None |
| 10000 | exact (baseline_exact) | high_hit | 8.82, 8.93, 8.82 | 10.98, 10.46, 10.87 | 0 | None |
| 10000 | exact (baseline_exact) | dense_prefix | 9.27, 9.61, 9.43 | 11.24, 11.47, 11.69 | 0 | None |
| 10000 | exact (baseline_exact) | fullwidth | 8.72, 9.01, 8.78 | 10.51, 11.81, 10.31 | 0 | None |
| 10000 | exact (current) | short_zero | 9.38, 9.35, 9.23 | 11.60, 11.28, 11.12 | 0 | 0 |
| 10000 | exact (current) | short_one | 9.36, 9.36, 9.19 | 11.07, 11.05, 11.07 | 0 | 1 |
| 10000 | exact (current) | long_paragraph | 10.39, 10.69, 10.67 | 12.24, 12.48, 12.41 | 0 | 6 |
| 10000 | exact (current) | high_hit | 9.20, 9.25, 9.73 | 11.25, 11.20, 11.74 | 0 | 10 |
| 10000 | exact (current) | dense_prefix | 9.80, 9.66, 9.81 | 11.84, 11.80, 11.71 | 0 | 0 |
| 10000 | exact (current) | fullwidth | 9.39, 9.26, 9.62 | 11.34, 11.19, 12.29 | 0 | 1 |
| 10000 | mixed (current) | short_zero | 11.86, 11.93, 11.90 | 13.06, 12.93, 12.14 | 0 | 0 |
| 10000 | mixed (current) | short_one | 11.92, 11.92, 11.94 | 12.16, 12.29, 12.21 | 0 | 1 |
| 10000 | mixed (current) | long_paragraph | 12.81, 12.86, 12.73 | 17.00, 17.34, 16.03 | 0 | 6 |
| 10000 | mixed (current) | high_hit | 13.20, 13.60, 13.11 | 16.81, 17.78, 16.54 | 0 | 10 |
| 10000 | mixed (current) | dense_prefix | 18.23, 18.25, 18.16 | 23.28, 22.42, 21.88 | 0 | 0 |
| 10000 | mixed (current) | fullwidth | 11.78, 11.95, 12.70 | 12.57, 12.14, 15.61 | 0 | 1 |
| 10000 | normalized (current) | short_zero | 11.34, 10.92, 11.65 | 12.72, 12.10, 12.38 | 0 | 0 |
| 10000 | normalized (current) | short_one | 11.97, 11.97, 11.95 | 12.30, 12.21, 12.26 | 0 | 1 |
| 10000 | normalized (current) | long_paragraph | 17.12, 17.24, 17.41 | 21.37, 23.32, 21.97 | 0 | 6 |
| 10000 | normalized (current) | high_hit | 22.37, 22.56, 22.75 | 26.66, 27.88, 27.02 | 0 | 10 |
| 10000 | normalized (current) | dense_prefix | 39.13, 39.59, 38.91 | 54.34, 43.09, 43.10 | 0 | 0 |
| 10000 | normalized (current) | fullwidth | 12.04, 12.82, 12.05 | 13.33, 17.10, 12.69 | 0 | 2 |

## 100,000-rule stress observation (mixed composition, short inputs)

Recorded with the same warmup/formal/round/timeout method on a release build from the same workspace (binary 8,327,104 bytes at observation time). Stress results are observation only and not a forced gate.

| Rules | Input | P50 rounds | P95 rounds | Timeouts | Candidates |
|---:|---|---|---|---:|---:|
| 100000 | short_one | 97.08, 96.86, 103.20 | 114.22, 117.05, 207.35 | 0 | 1 |
| 100000 | short_zero | 91.86, 91.44, 92.24 | 101.96, 99.86, 110.09 | 0 | 0 |

100k stress peak child RSS observed: 51.13 MiB.

## Notes

- Inputs cover fixed 128-byte ASCII short zero-hit/single-hit sentences, 1024-byte long paragraph, high-hit, dense same-prefix, and fullwidth text.
- Observation goals (100 rules mixed P95 <= 30 ms, 10,000 rules mixed P95 <= 150 ms) are met in the recorded rounds; 100k-rule stress observation is listed separately above.
- Percentile calculations follow `ceil(p/100 * n) - 1` over sorted samples; 500 ms timeouts would be retained and fail forced groups.
- Only exact/case_insensitive/normalized rule modes change; candidate validation uses per-segment finite connector checks (no regex dependency). Exact-only CLI calls use a dedicated allocation-light exact path.
