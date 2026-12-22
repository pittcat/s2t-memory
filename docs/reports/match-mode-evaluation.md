# Match Mode Evaluation Report

- Split: `holdout`
- Manifest SHA-256: `1de5e58e063b2c9c83ea11a906f15d07d2edb69e7bb8ae69378f2b05ce012e65`
- Generator: `match-mode-generator-v1` / templates `match-mode-templates-v1` seed `20261222`
- Current binary: `s2t-memory 0.1.0 (protocol 1, schema 6)`
- Baseline binary: `s2t-memory 0.1.0 (protocol 1, schema 5)`
- Reproduction: `python3 scripts/replay_match_mode.py --baseline "$BASELINE_BIN" --bin target/release/s2t-memory --data testdata/match-mode --split holdout`

## Group mode counts (manifest)

| Group | exact | case_insensitive | normalized | exclusions |
|---|---:|---:|---:|---|
| A | 248 | 0 | 0 |  |
| B | 248 | 0 | 0 |  |
| C | 48 | 200 | 0 | not_ascii_case_relaxable=20, short_ascii_word=16 |
| D | 53 | 0 | 195 | not_normalized_source=25, short_ascii_word=16 |
| E | 48 | 133 | 67 | no_relax_recommended=6, non_ascii_source=20, short_ascii_word=16 |

## Contract results

| Group | sentences | passed | failed | missing/timeout |
|---|---:|---:|---:|---:|
| A | 2000 | 2000 | 0 | 0 |
| B | 2000 | 2000 | 0 | 0 |
| C | 2000 | 2000 | 0 | 0 |
| D | 2000 | 2000 | 0 | 0 |
| E | 2000 | 2000 | 0 | 0 |

## Explicit-intent metrics (overall and per category)

| Group | Set | Sentences | Precision | Recall | F1 | Sentence acc | Neg false-change | Shielding |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| A | explicit | 1680 | 1.0000 | 0.0226 | 0.0443 | 0.3833 | 0.0000 | N/A |
| A | semantic-risk | 320 | 0.5949 | 0.4947 | 0.5402 | 0.5469 | 0.4923 | N/A |
| A | all | 2000 | 0.6484 | 0.0944 | 0.1648 | 0.4095 | 0.0853 | N/A |
| B | explicit | 1680 | 1.0000 | 0.0226 | 0.0443 | 0.3833 | 0.0000 | N/A |
| B | semantic-risk | 320 | 0.5949 | 0.4947 | 0.5402 | 0.5469 | 0.4923 | N/A |
| B | all | 2000 | 0.6484 | 0.0944 | 0.1648 | 0.4095 | 0.0853 | N/A |
| C | explicit | 1680 | 1.0000 | 0.3528 | 0.5216 | 0.5917 | 0.0000 | 0.0000 |
| C | semantic-risk | 320 | 0.5949 | 0.4947 | 0.5402 | 0.5469 | 0.4923 | 0.3333 |
| C | all | 2000 | 0.8797 | 0.3744 | 0.5253 | 0.5845 | 0.0853 | 0.0497 |
| D | explicit | 1680 | 1.0000 | 1.0000 | 1.0000 | 1.0000 | 0.0000 | 0.0000 |
| D | semantic-risk | 320 | 0.7848 | 0.6526 | 0.7126 | 0.7344 | 0.2615 | 0.1667 |
| D | all | 2000 | 0.9721 | 0.9472 | 0.9595 | 0.9575 | 0.0453 | 0.0217 |
| E | explicit | 1680 | 1.0000 | 1.0000 | 1.0000 | 1.0000 | 0.0000 | 0.0000 |
| E | semantic-risk | 320 | 0.7848 | 0.6526 | 0.7126 | 0.7344 | 0.2615 | 0.1667 |
| E | all | 2000 | 0.9721 | 0.9472 | 0.9595 | 0.9575 | 0.0453 | 0.0217 |

### Per-category metrics

| Group | Category | Sentences | Precision | Recall | Sentence acc | Neg false-change |
|---|---|---:|---:|---:|---:|---:|
| A | case | 300 | N/A | 0.0000 | 0.0000 | N/A |
| A | hyphen | 160 | N/A | 0.0000 | 0.0000 | N/A |
| A | illegal_connector_boundary | 200 | N/A | N/A | 1.0000 | 0.0000 |
| A | mixed_multi | 200 | N/A | 0.0000 | 0.0000 | N/A |
| A | natural_ambiguity | 200 | 0.5000 | 0.3400 | 0.5750 | 0.3400 |
| A | protected | 200 | N/A | N/A | 1.0000 | 0.0000 |
| A | rule_conflict | 120 | 0.6667 | 0.6667 | 0.5000 | 1.0000 |
| A | space_join | 240 | 1.0000 | 0.1000 | 0.1000 | N/A |
| A | standard_form | 140 | N/A | N/A | 1.0000 | 0.0000 |
| A | unicode_extreme | 80 | N/A | N/A | 1.0000 | 0.0000 |
| A | width | 160 | N/A | 0.0000 | 0.0000 | N/A |
| B | case | 300 | N/A | 0.0000 | 0.0000 | N/A |
| B | hyphen | 160 | N/A | 0.0000 | 0.0000 | N/A |
| B | illegal_connector_boundary | 200 | N/A | N/A | 1.0000 | 0.0000 |
| B | mixed_multi | 200 | N/A | 0.0000 | 0.0000 | N/A |
| B | natural_ambiguity | 200 | 0.5000 | 0.3400 | 0.5750 | 0.3400 |
| B | protected | 200 | N/A | N/A | 1.0000 | 0.0000 |
| B | rule_conflict | 120 | 0.6667 | 0.6667 | 0.5000 | 1.0000 |
| B | space_join | 240 | 1.0000 | 0.1000 | 0.1000 | N/A |
| B | standard_form | 140 | N/A | N/A | 1.0000 | 0.0000 |
| B | unicode_extreme | 80 | N/A | N/A | 1.0000 | 0.0000 |
| B | width | 160 | N/A | 0.0000 | 0.0000 | N/A |
| C | case | 300 | 1.0000 | 1.0000 | 1.0000 | N/A |
| C | hyphen | 160 | N/A | 0.0000 | 0.0000 | N/A |
| C | illegal_connector_boundary | 200 | N/A | N/A | 1.0000 | 0.0000 |
| C | mixed_multi | 200 | 1.0000 | 0.2500 | 0.2500 | N/A |
| C | natural_ambiguity | 200 | 0.5000 | 0.3400 | 0.5750 | 0.3400 |
| C | protected | 200 | N/A | N/A | 1.0000 | 0.0000 |
| C | rule_conflict | 120 | 0.6667 | 0.6667 | 0.5000 | 1.0000 |
| C | space_join | 240 | 1.0000 | 0.1000 | 0.1000 | N/A |
| C | standard_form | 140 | N/A | N/A | 1.0000 | 0.0000 |
| C | unicode_extreme | 80 | N/A | N/A | 1.0000 | 0.0000 |
| C | width | 160 | N/A | 0.0000 | 0.0000 | N/A |
| D | case | 300 | 1.0000 | 1.0000 | 1.0000 | N/A |
| D | hyphen | 160 | 1.0000 | 1.0000 | 1.0000 | N/A |
| D | illegal_connector_boundary | 200 | N/A | N/A | 1.0000 | 0.0000 |
| D | mixed_multi | 200 | 1.0000 | 1.0000 | 1.0000 | N/A |
| D | natural_ambiguity | 200 | 0.5000 | 0.3400 | 0.5750 | 0.3400 |
| D | protected | 200 | N/A | N/A | 1.0000 | 0.0000 |
| D | rule_conflict | 120 | 1.0000 | 1.0000 | 1.0000 | 0.0000 |
| D | space_join | 240 | 1.0000 | 1.0000 | 1.0000 | N/A |
| D | standard_form | 140 | N/A | N/A | 1.0000 | 0.0000 |
| D | unicode_extreme | 80 | N/A | N/A | 1.0000 | 0.0000 |
| D | width | 160 | 1.0000 | 1.0000 | 1.0000 | N/A |
| E | case | 300 | 1.0000 | 1.0000 | 1.0000 | N/A |
| E | hyphen | 160 | 1.0000 | 1.0000 | 1.0000 | N/A |
| E | illegal_connector_boundary | 200 | N/A | N/A | 1.0000 | 0.0000 |
| E | mixed_multi | 200 | 1.0000 | 1.0000 | 1.0000 | N/A |
| E | natural_ambiguity | 200 | 0.5000 | 0.3400 | 0.5750 | 0.3400 |
| E | protected | 200 | N/A | N/A | 1.0000 | 0.0000 |
| E | rule_conflict | 120 | 1.0000 | 1.0000 | 1.0000 | 0.0000 |
| E | space_join | 240 | 1.0000 | 1.0000 | 1.0000 | N/A |
| E | standard_form | 140 | N/A | N/A | 1.0000 | 0.0000 |
| E | unicode_extreme | 80 | N/A | N/A | 1.0000 | 0.0000 |
| E | width | 160 | 1.0000 | 1.0000 | 1.0000 | N/A |

## A -> E net gain

- A wrong / E right: 1096
- A right / E wrong: 0
- Net gain: 1096
- Same right: 819, same wrong: 85
- A->E regression IDs: 0

## Semantic risk warnings (natural-language ambiguity)

- Group A ordinary-word false-change families: f131, f132, f133, f134
- Group B ordinary-word false-change families: f131, f132, f133, f134
- Group C ordinary-word false-change families: f131, f132, f133, f134
- Group D ordinary-word false-change families: f131, f132, f133, f134
- Group E ordinary-word false-change families: f131, f132, f133, f134

Any term family listed above must be shown as a separate warning in simulated batch upgrades and must not be selected by default.

## Hard gate

- PASS: no hard-gate failures recorded.

## Notes and unverified items

- All sentences and expected values are deterministic synthetic construction; no real speech or personal data is used.
- Natural-language ambiguity and dedicated conflict scenarios are reported separately as semantic risk disclosure, not as matcher contract failures.
- Missing/timeout/program failures are never counted as preserved text.
- Narrow-width capacity for single-segment sources is verified in group D and the fixed matrix; group E keeps single-segment sources at the recommended mode.
- End-to-end CLI latency and exact-regression benchmark results: `docs/reports/match-mode-bench.md` (actual recorded run).

## Verification summary

- Toolchain: `rustc 1.100.1 (20ddd0171 2025-11-25)`, `cargo 1.100.1 (3acc79c0f 2025-11-04)`; declared MSRV `1.89.0` check passed (`cargo +1.89.0 check --workspace --locked`); Python 3.12.3.
- Data: `python3 scripts/generate_match_mode.py --seed 20261222 --out testdata/match-mode` and `--check` reproducible; manifest SHA-256 listed above.
- Replay: all 5 groups 2,000/2,000 holdout contract checks passed; E explicit-intent Precision 1.0000, Recall 1.0000, negative false-change rate 0.0000, net gain vs A 1096; supported case/connection/width recall 1.0000 each; A->E regression list empty.
- E2E: `python3 scripts/test_match_mode_e2e.py --bin target/release/s2t-memory --baseline <schema5-baseline>` passed fixed matrix, dictionary preview rule suggestions, management/preview/token/import/export/mode manifest/reverse manifest, suggestion closure, schema 5->6 migration/backup/fault/concurrent/restore, existing-backup preservation, 200 feedback sequences and 30 storage scenarios.
- Self-tests: `python3 scripts/test_replay_match_mode.py -v` passed all injections (missed/extra/wrong target/range/attribution/duplicate/truncated/unknown rule/timeout/missing) with non-zero replay exit on each injection.
- Existing regressions: `cargo test --workspace --locked`, all-features and `memory-cli --no-default-features`, `PROPTEST_CASES=4096 cargo test -p memory-core roundtrip`, `python3 scripts/test_nlp_e2e.py`, `python3 scripts/test_term_e2e.py ...`, `python3 scripts/test_dictionary_e2e.py ...`, `python3 scripts/test_dictionary_skill.py ...`, `python3 scripts/test_experience.py` (54/54), `python3 scripts/test_replay_memory.py` passed.
- Unverified in this repository: external S2T.nvim headless regression (adapter lives in a separate repository); real personal speech accuracy is not claimed. 100k-rule stress observation is recorded in `docs/reports/match-mode-bench.md`.
- Local deployment: installed `~/.local/bin/s2t-memory` (`0.1.0 (protocol 1, schema 6)`), synced all three global skills, migrated `~/.local/share/s2t-memory/memory.sqlite3` from schema 5 to 6 via explicit `memory init`; `memory.sqlite3.bak.v5` created with mode 0600, existing `memory.sqlite3.bak.v4` preserved byte-for-byte (0600), `stats`/`setup` verified.
