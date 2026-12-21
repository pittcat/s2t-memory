# Jieba 中文术语学习复评报告

日期：2026-12-21。数据：`testdata/jieba-reeval/` 固定种子 `20261221` 的完全合成封存数据；未读取真实语音、转写、令牌、会话或私有文本。实验工程保持独立（`experiments/memory-nlp/`），未修改生产依赖、默认行为、协议、规则审批或发布方式。原始结果、逐条结果与复核记录保存在 `docs/reports/jieba-reeval/`。

## 1. 结论摘要

- **最终判定：暂不推进（`no_advance`）。保留现有轻量最长匹配 C，不引入 Jieba。**
  - 封存 test 的**主比较（中文 K0 完整映射提取率，族等权）**：C 为 `24/300 = 8.00%`，验证集冻结的挑战者 `F-cd-nohmm`（C 与空词典 Jieba no-HMM 合并）同为 `24/300 = 8.00%`；差值 `0.00` 个百分点，10,000 次分层配对 bootstrap 95% 区间 `[0.00, 0.00]` 个百分点，上界 `0.00 < 2.00` 个百分点，触发计划中的“主差值区间上界低于 2 个百分点”暂不推进条件。逐族胜/平/负 `0 / 150 / 0`；逐条 `both=24, neither=276`。
  - 其他 D/E/F 配置在 test K0 下也没有超过 C：中文族均值 `D-nohmm 8.00%`、`D-hmm 3.67%`、`E-nohmm 5.33%`、`E-hmm 4.00%`、`F-cd-hmm 3.67%`、`F-ce-nohmm 8.00%`、`F-ce-hmm 6.67%`；负例误改 C 为 `48/600`，no-HMM 同族为 `48`，带 HMM 的 D/E/F 为 `52–61`。
  - 安全与重建违规全部为 0：保护 `50/50` 零违规、撤销 `50/50`（当前修订 25 仅暂停、过期引用 25 忽略）、错误暂停 0、反向学习 0、重建失败 0、归因无效/重复/遗漏 0、批准冲突 0。
- **只有在词表已知时才整体收敛，且不是 Jieba 独有收益**：探索性 K1/K2 中，所有分词方案中文完整提取分别为 `90.0%`（K1，HMM 配置 `91.3%`）和 `100%`（K2）；英文 `100/100`，混合 `196/200`（余 4 条为合成形式以 `No...` 开头触发既有 `protected_negation` 过滤，不是分词差异）。主指标 K0 没有超过 2 个百分点的增益。
- **完整 Jieba 的代价明显**：实验 `reeval-analyze` 完整 Jieba（E 及 F-ce）P50 约 `128–130 ms`、P95 约 `136–144 ms`、峰值 RSS 约 `52.0–52.1 MiB`；轻量 C 约 P50 `2.83 ms`、P95 `3.90 ms`、峰值 RSS `4.21 MiB`。完整 Jieba 二进制 `8,513,912` 字节，比 `memory-nlp`（`5,394,344` 字节）大 `3.12 MB`；精简 Jieba 二进制 `5,835,616` 字节，且已核对**未启用 `default-dict`**。
- **K0 低分的失败阶段定位**：test 中文 C-K0 的 600 个期望映射中，`not_proposed_by_alignment_or_tokenizer = 276`、`proposed_but_not_selected_after_scoring = 224`、`success = 100`；候选精确率 `100/276 = 36.23%`，边界提出率 `324/600 = 54.0%`，最终选中 `100/600 = 16.67%`，词表确认命中 `0`。这是公共词表排除目标与别名后，现有边界提出/选择管线本身的限制，**不应外推为“Jieba 对任意中文场景无用”**；按计划也不把管线限制归因于分词器。
- **综合建议**：保持生产轻量方案 C；不链接、不打包 `jieba-rs`，不改变默认行为。若未来独立真实语料仍要回答此问题，应先解决 K0 下的完整边界提出与选择，而不是先引入 Jieba。

## 2. 版本、种子、哈希与复现

- 基础提交：`34b5ff7`（工作树在 `experiments/memory-nlp/`、`scripts/`、`testdata/jieba-reeval/`、`docs/reports/jieba-reeval/` 上扩展；生产 CLI 代码与依赖未改动）。
- 数据集种子：`20261221`；bootstrap 种子：`2026122102`；重采样次数：`10,000`；重采样分位：`2.5% / 97.5%`。
- 封存数据：`testdata/jieba-reeval/manifest.json` SHA-256 `6c1cd759b3a73c2d9a6cea40ecc9a450d41d1a539f887075ba723860fce02a7f`；其中逐文件 SHA-256 记录 `terms.json`、`config.json`、`inputs_*.json`、`answers_*.json` 与 6 份词表。
- 关键冻结哈希：

| 对象 | SHA-256 |
|---|---|
| `generate_jieba_reeval.py` | `777d22729f5259436dc1a0e66c7887e51826cdb4f1e3b5e63c017bc959068125` |
| `evaluate_jieba_reeval.py` | `8586e465a738d0401900600d0a86b4fc5c058aa5a1b4776e0b7298405b6c5487` |
| `bench_jieba_reeval.py` | `40b8214b2c3641e298699aeb844587ddcf3f12e620a64886d2a5a65258317f15` |
| `review_jieba_reeval.py` | `e9669695e2e4f038b5bf08bacc4be9e830927cac8e2b795aa1d19f57f12e0f9c` |
| `reproduce_old_nlp.py` | `b10094af957eae183d13b5293901172e713021a697795d47bb9d9a3c649ba757` |
| `frozen.json` | `e4cf2b4304aac5bfbdd307e47135b9c839450af117c2d70fa68877796a214196` |
| `validation_results.json.gz` | `7802c94e94c9223fa0068b9a3772d69cc68ea1b71cf6f9f511e5e814f5a677e7` |
| `test_results.json.gz` | `81a33d088496118ea7407946cc61123c7c7563f891151eea3c4577862ea4b32f` |
| `perf.json` | `00ff19ba9958f1016601be93429b640fc7a01363106edd6239ce5ed538d78754` |

- 封存运行二进制（`perf.json` 记录，封存测试与性能运行均使用这些构建）：

| 二进制 | 字节 | SHA-256 |
|---|---:|---|
| `s2t-memory` | 4,956,712 | `951b119846b734ac915d8c82ff166759fb9fba55c6d2e7d76bb3eb30e327d0ec` |
| `memory-nlp` | 5,394,344 | `60f1db4817f0c3cd85c80cd3a136a39877dbec93159a3e957281f55b6c6acfa1` |
| `memory-nlp-jieba-compact` | 5,835,616 | `bca8efd37ae601d2ab94cab62a54445b4c5e00e241c13addb40b027233779d44` |
| `memory-nlp-jieba-full` | 8,513,912 | `320e3d36690df5c2f6af55d6a0497e38914dc43ec292be574002a5b9dcffcc80` |

- Cargo 特性核对：`memory-nlp-jieba-compact` 的 `jieba-rs v0.12.1` 树中**无** `default-dict`；`memory-nlp-jieba-full` 有 `jieba-rs feature "default-dict"`。精简与完整 Jieba 分别用独立 `cargo build --release --locked -p <package>` 构建，避免特性合并。
- `jieba-rs` 版本：`0.12.1`；HMM 状态由 `--hmm` 显式开关记录，未传时关闭。`reeval-analyze` 的 HMM 状态与段分词器名称见各结果文件。
- 封存测试完成 `test_round_1.json`（status `completed`，round `1`，test results SHA-256 `81a33d08…`）。
- 说明：封存测试完成后仅对实验工程执行了 `rustfmt` 格式化与 `cargo clippy -D warnings` 检查（无逻辑改动、clippy 通过），格式化后重建的二进制哈希会与上表不同；本报告所有数值均来自上表封存运行记录及对应 `run_manifest`。

复现命令：

```bash
# 1. 校验/重建封存合成数据与独立复核
python3 scripts/generate_jieba_reeval.py --check --out testdata/jieba-reeval
python3 scripts/review_jieba_reeval.py --self-test \
  --out docs/reports/jieba-reeval/corpus_review.json

# 2. 复现旧实验矩阵（validation/test，A–E 及精简词表 232/300 诊断）
python3 scripts/reproduce_old_nlp.py

# 3. 构建实验二进制（逐一构建并进行特性核对）
cargo build --locked --release --manifest-path experiments/memory-nlp/Cargo.toml -p memory-nlp
cargo build --locked --release --manifest-path experiments/memory-nlp/Cargo.toml -p memory-nlp-jieba-compact
cargo build --locked --release --manifest-path experiments/memory-nlp/Cargo.toml -p memory-nlp-jieba-full
cargo tree --locked --manifest-path experiments/memory-nlp/Cargo.toml -e features -p memory-nlp-jieba-compact
cargo tree --locked --manifest-path experiments/memory-nlp/Cargo.toml -e features -p memory-nlp-jieba-full

# 4. 性能基准、验证选择/冻结、一次性封存测试
python3 scripts/bench_jieba_reeval.py --out docs/reports/jieba-reeval/perf.json
python3 scripts/evaluate_jieba_reeval.py run-validation \
  --work-dir /tmp/jieba-reeval-work \
  --out docs/reports/jieba-reeval/validation_results.json.gz
python3 scripts/evaluate_jieba_reeval.py freeze \
  --validation-file docs/reports/jieba-reeval/validation_results.json.gz \
  --bench-file docs/reports/jieba-reeval/perf.json \
  --out docs/reports/jieba-reeval/frozen.json \
  --performance-verified --performance-within-budget
python3 scripts/evaluate_jieba_reeval.py run-test \
  --work-dir /tmp/jieba-reeval-work \
  --frozen docs/reports/jieba-reeval/frozen.json \
  --out docs/reports/jieba-reeval/test_results.json.gz \
  --round-id 1
```

## 3. 旧实验矩阵复现

`docs/reports/jieba-reeval/old_matrix/reproduction.json` 保存了旧 `testdata/nlp` 的 A–E 全量逐条结果与精简词表诊断。复现结果与历史报告一致：

| 套件 | A | B | C | D no-HMM / HMM | E no-HMM / HMM |
|---|---:|---:|---:|---:|---:|
| validation (n=120) 唯一完整词对 | 102 | 102 | 120 | 120 / 120 | 120 / 120 |
| test (n=300) 唯一完整词对 | 236 | 252 | 294 | 278 / 278 | 278 / 278 |
| 精简词表 test (移除测试词族目标与别名) | 236 | 252 | 232 | 232 / 232 | 232 / 232 |

- 历史数据检查：test 共 300 教学句、50 词族、`208` 种唯一映射；目标含汉字样本 test `0/300`、validation `0/120`。
- C 与 D 在 test 上的 `16` 条差异 ID：`T-TK-006/007/015/034/106/107/115/134`、`T-TU-006/007/015/034/106/107/115/134`；全部来自 `VS Code`、`Sublime Text`、`OBS Studio`、`Google Cloud`，与历史说明一致。逐条结果在 `reproduction.json` 的 `item_outcomes` 与 `failure_ids` 中。

## 4. 新语料、隔离与复核

- 生成器：`scripts/generate_jieba_reeval.py`（固定种子 `20261221`）；独立复核：`scripts/review_jieba_reeval.py --self-test`，结果在 `docs/reports/jieba-reeval/corpus_review.json`。
- 计数（与 `manifest.json` 锁定值一致）：

| 套件 | 词族（中/英/混合） | 三句组（中/英/混合） | 教学 | 跨句正例 | 负例 | 保护区 | 撤销 | 总输入 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| validation | 50 / 20 / 30 | 100 / 40 / 60 | 200 | 200 | 200 | 20 | 20 | 640 |
| test | 150 / 50 / 100 | 300 / 100 / 200 | 600 | 600 | 600 | 50 | 50 | 1,900 |

- 中文 test 五层各 30 族（validation 各 10 族）：同音近音、漏字/多字、歧义词界、长复合词、相邻多处修改；每层各半为日常表达与技术术语。test 中「多处修改」由词内相邻编辑与相邻但可分离的保留标点编辑组成，逐条标出期望映射与 `preserve_edits`（不应学习）。每族两种错误写法各成一个三句组。
- 词表条件：同一套基础词条与频率，K1 仅加入该套件目标词，K2 再加入两种别名/近似写法；K0 同时排除。基础词条不做大小写/分隔符规范化变体泄漏；validation/test 的目标、别名、近似写法与映射集合不交叉。
- `inputs_*.json` 不含期望映射等答案字段（独立复核已检查）；`answers_*.json` 只在 Python 评分端读取。句子中不嵌入编号，编号只存在于元数据；去编号/空白后的全部输入原句唯一。
- 独立复核自测全部通过：截短映射检测、负例误改检测、原句重复检测、越界字节范围检测、测试词泄漏检测。
- 限制：全部句子与标注由确定性合成生成器按规则构造并由独立脚本复核，**没有人工逐条复核**；所有结论仅针对本轮合成数据。

## 5. 验证集选择与冻结

- 候选为 D/E/F 的 8 个基础配置；按计划先在验证集排除保护或撤销违规（本轮全部合格），再按中文 K0 主指标、跨句成功率、较少误改、较低 P95、固定配置名排序。排序结果（`frozen.json`）：

| 排名 | 配置 | 中文 K0 族均值 | 中文 K0 跨句 | validation K0 负例误改 | P95 (ms) |
|---:|---|---:|---:|---:|---:|
| 1 | **F-cd-nohmm** | 6.00% | 6.00% | 16 | 3.062 |
| 2 | D-nohmm | 6.00% | 6.00% | 16 | 4.464 |
| 3 | F-ce-nohmm | 6.00% | 6.00% | 16 | 143.783 |
| 4 | F-ce-hmm | 5.00% | 5.00% | 17 | 136.483 |
| 5 | E-nohmm | 4.00% | 4.00% | 16 | 141.187 |
| 6 | E-hmm | 3.00% | 3.00% | 17 | 143.544 |
| 7 | D-hmm | 3.00% | 3.00% | 18 | 4.446 |
| 8 | F-cd-hmm | 3.00% | 3.00% | 19 | 3.035 |

- 封存挑战者：`F-cd-nohmm`；验证集与 C 的配对 bootstrap：差值 `0.00` pp，区间 `[0.00, 0.00]` pp（50 族，10,000 次），逐族 `0 胜 / 50 平 / 0 负`，逐条 `both=6, neither=94`。验证区间宽度 0 ≤ 4 pp 阈值，`exploratory_round = false`。
- 验证集冻结的挑战者、参数、判据、统计脚本哈希与源文件哈希均在 `frozen.json`；性能预检标记 `verified=true, within_budget=true`（见第 7 节）。

## 6. 封存 test 结果

### 6.1 主比较（K0）与探索性配置

| 配置（K0） | 中文完整提取（族均值 / 条数） | 英文完整提取（条数） | 混合完整提取（族均值 / 条数） | 中文跨句正例 | 中文原句回放 | 负例误改 | 候选精确率 | 保护/撤销/重建/归因违规 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| A 核心对齐 | 0.00% / 0 | 0/100 | 38.00% / 76 | 0/300 | 0 | 60 | 29.92% | 0/0/0/0 |
| B 扩展对齐无分词 | 0.00% / 0 | 50/100 | 75.00% / 150 | 0/300 | 0 | 60 | 56.98% | 0/0/0/0 |
| C 轻量（生产参照） | 8.00% / 24 | 0/100 | 38.00% / 76 | 24/300 | 24 | 48 | 36.23% | 0/0/0/0 |
| D-nohmm 空词典 Jieba | 8.00% / 24 | 0/100 | 38.00% / 76 | 24/300 | 24 | 48 | 36.23% | 0/0/0/0 |
| D-hmm | 3.67% / 11 | 0/100 | 38.00% / 76 | 11/300 | 11 | 53 | 31.75% | 0/0/0/0 |
| E-nohmm 完整 Jieba | 5.33% / 16 | 0/100 | 38.00% / 76 | 16/300 | 16 | 54 | 33.45% | 0/0/0/0 |
| E-hmm | 4.00% / 12 | 0/100 | 38.00% / 76 | 12/300 | 12 | 56 | 31.88% | 0/0/0/0 |
| **F-cd-nohmm（挑战者）** | **8.00% / 24** | 0/100 | 38.00% / 76 | 24/300 | 24 | 48 | 36.23% | 0/0/0/0 |
| F-cd-hmm | 3.67% / 11 | 0/100 | 38.00% / 76 | 11/300 | 11 | 61 | 31.52% | 0/0/0/0 |
| F-ce-nohmm | 8.00% / 24 | 0/100 | 38.00% / 76 | 24/300 | 24 | 48 | 36.10% | 0/0/0/0 |
| F-ce-hmm | 6.67% / 20 | 0/100 | 38.00% / 76 | 20/300 | 20 | 52 | 34.66% | 0/0/0/0 |

注：候选精确率按候选决定与期望映射完全一致计；边界提出的总体明细见 6.4。A/B 不使用词表条件，按 K0 记录；其 K1/K2 不改变结果。

**探索性 K1/K2（非主比较）**：

| 条件 | C | D-nohmm / D-hmm | E-nohmm / E-hmm | F-cd-nohmm / F-cd-hmm | F-ce-nohmm / F-ce-hmm |
|---|---:|---:|---:|---:|---:|
| K1 中文完整提取 | 270/300 | 270 / 274 | 270 / 274 | 270 / 274 | 270 / 274 |
| K1 中文族均值 | 90.0% | 90.0% / 91.3% | 90.0% / 91.3% | 90.0% / 91.3% | 90.0% / 91.3% |
| K1 英文 / 混合 | 100/100, 196/200 | 100, 196 | 100, 196 | 100, 196 | 100, 196 |
| K2 中文完整提取（族均值） | 300/300 (100%) | 300 / 300 (100%) | 300 / 300 (100%) | 300 / 300 (100%) | 300 / 300 (100%) |
| K2 英文 / 混合 | 100/100, 196/200 | 100, 196 | 100, 196 | 100, 196 | 100, 196 |
| K1 / K2 负例误改 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |

K1 中文剩余的 30 条失败全部在 `missing_extra`（错写形式不在词表，边界未被提出）；K1/K2 混合剩余的 4 条为 `T-MX-INT-14-F1/F2`、`T-MX-INT-15-F1/F2`，其合成形式以 `No...` 开头触发既有 `protected_negation` 过滤，候选边界已被提出并被安全规则过滤，并非分词差异。K1 中 HMM 配置多出 4 条，但主比较与计划阈值均不以此为依据。

### 6.2 配对 bootstrap 与逐族/逐条差异

- 中文 test 主指标（F-cd-nohmm − C，K0，按五层各 30 族放回抽样，10,000 次）：差值 `0.00` pp，95% 区间 `[0.00, 0.00]` pp，胜/平/负 `0 / 150 / 0`；逐条 `both=24, c_only=0, challenger_only=0, neither=276`。
- 中文跨句成功率：C `24/300 = 8.0%`，挑战者 `24/300 = 8.0%`，差值 `0.00` pp（配对 bootstrap 差值区间同样 `[0.00, 0.00]`，胜/平/负 `0 / 150 / 0`）。
- 英文 K0：C `0/100`，挑战者 `0/100`，族配对差值 `0.00` pp（区间 `[0.00, 0.00]`，`0胜/50平/0负`，逐条 `both=0, neither=100`）。
- 混合 K0：C `76/200 = 38.0%`，挑战者 `76/200 = 38.0%`，族配对差值 `0.00` pp（区间 `[0.00, 0.00]`，`0胜/100平/0负`，逐条 `both=76, neither=124`）。
- 逐族配对表：`docs/reports/jieba-reeval/family_pairs_test_challenger_vs_c.csv`（150 个中文族 + 英文/混合族，含 `ch_ext/c_ext/ext_diff`、`ch_pos/c_pos/pos_diff`、截短候选组数等）；`family_pairs_validation_challenger_vs_c.csv` 为验证集同格式。
- 逐条结果：`docs/reports/jieba-reeval/test_results.json.gz` 同时保存全部 29 个主配置（以及 27 个取消词表确认诊断配置）的 `per_group` 逐条记录；另导出 `per_group_test_challenger_vs_c.csv`（600 行，含 C 与挑战者逐条抽取/正例/原句/负例/候选数/失败原因/词典命中）。复核者可由 `per_group` 重算所有表的分母、族均值和判定。

### 6.3 分层与切片

| 切片（test，C-K0） | 命中 / 组数 | 族均值 / 比率 |
|---|---:|---:|
| 中文 · 同音近音 | 0/60 | 0.00% |
| 中文 · 漏字/多字 | 0/60 | 0.00% |
| 中文 · 歧义词界 | 0/60 | 0.00% |
| 中文 · 长复合词 | 0/60 | 0.00% |
| 中文 · 相邻多处修改 | 24/60 | 40.00% |
| 中文 · 日常表达 | 4/150 | 2.67% |
| 中文 · 技术术语 | 20/150 | 13.33% |
| 英文 | 0/100 | 0.00% |
| 混合 · 跨文字系统 | 76/76 | 100.00% |
| 混合 · 词内混写 | 0/76 | 0.00% |
| 混合 · 中英句界 | 0/48 | 0.00% |
| 含空格复合术语回归切片 | 18/56 | 32.14%（族均值同） |

- 中文 K0 的 24 条成功全部来自「多处修改」且为技术/日常混合中的整词原始变化；其余四层因公共词表 K0 无目标/别名词条，边界提出或评分选择未覆盖完整词形而失败。混合跨文字系统因整段原始替换足以覆盖完整源/目标边界而全部成功；词内混写与句界共享 ASCII 前后缀，完整边界未被提出。
- 完整 Jieba 内置词典命中（test 600 组）：目标命中 `142` 组、源词命中 `8` 组、两端均未命中 `456` 组。E-hmm-K0 在“两端均未命中”子集上全体命中 `84/456 = 18.42%`（其中中文 `12/160 = 7.5%`），仍低于 C-K0 的总体表现；完整词典未带来净收益。

### 6.4 失败阶段、诊断与安全

- 失败阶段（test 全部 600 个期望映射，C-K0 与 F-cd-nohmm-K0 完全相同）：
  - `not_proposed_by_alignment_or_tokenizer`: `276`
  - `proposed_but_not_selected_after_scoring`: `224`
  - `success`: `100`
  - 候选精确率 `100/276 = 36.23%`；边界提出率 `324/600 = 54.0%`；最终选中率 `100/600 = 16.67%`；词表确认提出的比例 `0/600`。
- 取消词表强制确认的诊断对照（C 至 F 全配置、全部 K 条件）在 validation/test 上与主流程计数**完全一致**（27 个诊断配置均无差异）：本轮样本没有进入需要该确认开关改变结果的 `ambiguous_split` 分支；诊断未替换主比较。
- 共享库固定顺序回放（独立列示）：600 步，跨词族冲突 `0` 次，重复规则事件 `1` 次；负例误改仍 `48/600`（中文 48、英文 0、混合 0）；中文正例/原句回放 `82/300` 高于隔离状态的 `24/300`，来自共享库中较早词族的截短规则偶然命中后续句子的子串（例如 `索隐→索引` 落在 `搜索隐擎` 中），说明共享状态可改变局部结果但不降低误改风险，不能用它替代隔离主指标。
- 保护 50 项（test）与 20 项（validation）：路径、URL、命令、参数、敏感占位符各 0 提取/纠正/重建/归因违规；各主配置保护总违规均为 0。
- 撤销 50 项（test：当前修订 25、过期引用 25）：当前修订仅暂停、过期引用忽略；错误暂停 0、反向学习 0、学习失败 0（validation 同样 0）。
- 自动/人工候选模拟：批准冲突 `0`；负例误改相对 C 的新增/消失均为 `0`（挑战者与 C 各 48，全部在中文组 `48/300 = 16%`，英文/混合 0）。
- 未见写法建议探测单独计分（300 个第二种写法，个人规则只含第一种写法；生产最终建议配置）：Top-1 正确 `0/300 = 0.0%`，覆盖 `1/300 = 0.33%`；不参与主指标与挑战者选择。

## 7. 性能与资源

环境：Linux 7.0.0-43-generic x86_64（glibc 2.39），12th Gen Intel(R) Core(TM) i5-12450H，rustc 1.100.1（20ddd0171 2026-11-25），Python 3.12.3；release，`--locked`，精简/完整 Jieba 分别构建。每配置 3 轮 × 100 次全新进程，同机交错顺序（奇数轮反转配置顺序），超时 0.5 s；样本长度：`correct` 60 字节、`learn` before/after 各 21/18 字节、`reeval-analyze` before/after 各 42/39 字节；实验词表为 `testdata/jieba-reeval/lexicons/validation_k0.json`（6,393 字节，SHA-256 `ff391a2c…ff833a`）。文件缓存条件未控制（热/暖文件系统缓存，不宣称冷盘启动）。`learn` 每次测量前复制独立初始化临时库，复制/重置不计入命令时间。P50/P95 用 `durations_ms` 原始记录计算；峰值 RSS 用 `/usr/bin/time -f %M` 对每配置 3 个全新探针进程取最大（探针在时延测量之外，避免 Linux `fork` 继承父进程高水位造成的虚高）；原始逐次时延数组保存在 `perf.json`。

| 配置 | P50 ms | P95 ms | 峰值 RSS MiB | 超时/错误 |
|---|---:|---:|---:|---:|
| correct off · 0 | 3.160 | 6.478 | 6.445 | 0/0 |
| correct suggest · 0 | 3.093 | 6.452 | 6.477 | 0/0 |
| correct protect · 0 | 6.064 | 6.662 | 6.492 | 0/0 |
| correct off · 100 | 6.089 | 6.683 | 6.477 | 0/0 |
| correct suggest · 100 | 7.334 | 8.456 | 6.832 | 0/0 |
| correct protect · 100 | 6.502 | 7.154 | 6.750 | 0/0 |
| correct off · 1000 | 6.700 | 7.481 | 6.750 | 0/0 |
| correct suggest · 1000 | 13.981 | 17.279 | 9.945 | 0/0 |
| correct protect · 1000 | 9.770 | 11.784 | 9.801 | 0/0 |
| learn off · 0 | 17.305 | 18.978 | 7.012 | 0/0 |
| learn suggest · 0 | 16.631 | 19.944 | 6.973 | 0/0 |
| learn protect · 0 | 18.570 | 20.415 | 6.910 | 0/0 |
| learn off · 100 | 17.640 | 19.500 | 6.992 | 0/0 |
| learn suggest · 100 | 20.009 | 22.138 | 7.332 | 0/0 |
| learn protect · 100 | 20.031 | 22.089 | 7.398 | 0/0 |
| learn off · 1000 | 18.372 | 21.350 | 7.184 | 0/0 |
| learn suggest · 1000 | 24.070 | 29.788 | 10.535 | 0/0 |
| learn protect · 1000 | 24.691 | 29.184 | 10.602 | 0/0 |
| analyze A | 2.354 | 3.268 | 4.000 | 0/0 |
| analyze B | 2.341 | 3.641 | 4.016 | 0/0 |
| analyze C | 2.828 | 3.898 | 4.207 | 0/0 |
| analyze D-nohmm | 3.632 | 4.464 | 5.160 | 0/0 |
| analyze D-hmm | 3.561 | 4.446 | 5.418 | 0/0 |
| analyze E-nohmm | 130.119 | 141.187 | 52.121 | 0/0 |
| analyze E-hmm | 128.238 | 143.544 | 52.105 | 0/0 |
| analyze F-cd-nohmm | 2.750 | 3.062 | 5.129 | 0/0 |
| analyze F-cd-hmm | 2.581 | 3.035 | 5.410 | 0/0 |
| analyze F-ce-nohmm | 128.145 | 143.783 | 52.008 | 0/0 |
| analyze F-ce-hmm | 130.211 | 136.483 | 52.035 | 0/0 |

- 生产真实进程路径：`correct`/`learn` 均以真实 `s2t-memory` release 二进制测量；1000 条活跃规则下 `correct` 最慢分支 `suggest` P95 `17.279 ms` ≤ `50 ms` 目标，`protect` `11.784 ms`、`off` `7.481 ms`；所有配置 0 超时/0 错误。
- 实验替代测量：`reeval-analyze` 只覆盖实验边界分析；实验程序没有端到端 `learn`/`correct` 路径，这两类只以真实 CLI 数据为准，不把实验微基准当作生产时延。完整 Jieba 启动时延与 RSS 代价明显，轻量与精简 Jieba 接近生产轻量路径。
- 包体：单一生产 CLI 二进制 `4,956,712` 字节；实验 `memory-nlp` `5,394,344`、精简 Jieba `5,835,616`、完整 Jieba `8,513,912` 字节。完整 Jieba 的 `default-dict` 已核对未进入精简构建。

## 8. 决策、建议与未验证项

按预先冻结的判据（`frozen.json`、`decision_rules`）：

| 条件 | 阈值 | 实际 | 结果 |
|---|---:|---:|---|
| 中文 K0 主指标差值 | ≥ +2.00 pp | 0.00 pp | 未满足 |
| 主差值 95% CI 下界 | > 0 | 0.00 | 未满足 |
| 主差值 95% CI 上界 | < 2.00 pp → 暂不推进 | 0.00 | **触发暂不推进** |
| 中文 K0 跨句成功率下降 | ≤ 1.00 pp | 0.00 pp | 通过 |
| 英文 / 混合 K0 完整提取率下降 | 各 ≤ 1.00 pp | 0.00 / 0.00 pp | 通过 |
| 负例误改增加（总体及分组） | ≤ 0 | 0 / 0 / 0 | 通过 |
| 安全与重建违规 | 0 | 0 | 通过 |
| 性能验证与预算 | 已验证且不超 50 ms | verified=true, within_budget=true | 通过 |

- **判定：暂不推进（`no_advance`）**。本轮没有触发安全或退化限制，但主差值区间上界为 0 pp，低于 2 pp；同时至少 276/600 个中文期望映射在 K0 下未被提出完整边界，224/600 被评分选择过滤，说明当前合成语料下 K0 的主要瓶颈在边界提出与选择管线，而不是分词器优劣。保留 C，不修改生产默认行为或依赖；不把本轮结论外推为 Jieba 在任何中文场景无效。
- **未验证项**：
  - 2 核 / 4 GiB 以下低配实机、冷磁盘启动、真实 S2T.nvim 集成时延未测；本报告性能为当前机器热/暖缓存条件。
  - 实验程序缺少端到端 `learn`/`correct` 路径，仅真实 CLI `correct`/`learn` 有进程数据；实验结果只作 `analyze` 替代测量。
  - 真实用户错误分布、真实 ASR 文本、跨平台（macOS 等）未测；合成数据不能估计真实用户收益。
  - 未见写法建议探测 Top-1 `0/300`，仅反映该合成构造与单别名个人规则下的建议路径，不改变主判定。
  - 封存测试后执行了实验工程 `rustfmt`/clippy 检查，格式变化不影响逻辑；封存运行二进制哈希与逐次原始记录见 `perf.json` 与 `test_results.json.gz` 的 `run_manifest`。

## 9. 产物清单

- `docs/reports/jieba-reeval/old_matrix/reproduction.json`：旧矩阵 A–E 逐条结果、精简词表诊断与历史检查。
- `docs/reports/jieba-reeval/validation_results.json.gz`、`test_results.json.gz`：全部主配置/诊断配置的 `per_group` 逐条结果、汇总、bootstrap、运行日志/哈希。
- `docs/reports/jieba-reeval/frozen.json`、`test_round_1.json`：挑战者冻结、判据、脚本/数据哈希与一次性测试记录。
- `docs/reports/jieba-reeval/family_pairs_test_challenger_vs_c.csv`、`family_pairs_validation_challenger_vs_c.csv`、`per_group_test_challenger_vs_c.csv`：逐族配对表与逐条对比表。
- `docs/reports/jieba-reeval/perf.json`、`perf_run.log`：全部 29 个配置的原始时延样本、RSS 探针、环境与特性树。
- `docs/reports/jieba-reeval/corpus_review.json`：独立复核与评分器自检结果。
- 新数据与生成/评分脚本：`testdata/jieba-reeval/`、`scripts/generate_jieba_reeval.py`、`scripts/review_jieba_reeval.py`、`scripts/reproduce_old_nlp.py`、`scripts/evaluate_jieba_reeval.py`、`scripts/bench_jieba_reeval.py`；旧报告 `docs/reports/lightweight-nlp.md` 与旧数据 `testdata/nlp/` 保持不变。
