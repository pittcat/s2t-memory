# Term Suggestions Enhancement Report（U1–U8）

本报告记录术语建议增强（规范化 / 拼音 / 拼写 / 已知词扫描）的基线、合成评估、资源与性能测量，以及正式发布组合与回退方式。所有数据均由仓库内自撰合成夹具生成，不含真实转写、音频、token 或私人词形。

## 1. 基线与架构适配说明

- 计划原假设存在独立 `v2/` 工作区。实施期间基线提交 `5ff3f05`（`feat: integrate lightweight NLP suggestions and protection into single CLI`）已把建议/保护入口合并入单一 `s2t-memory` CLI 与 protocol v1（`mode=off|suggest|protect`，默认 `suggest`），不再保留独立 `v2/` 二进制。
- 因此本计划按现行可复现基线落地在 `crates/memory-cli/src/nlp/`，使用可独立开关的 Cargo features：`unicode`、`pinyin`、`spelling`、`index`。初版实现将这些 features 设为默认关闭以保留基线构建；后续已将默认 features 对齐正式发布组合 `unicode,pinyin,spelling`，`index` 仍为 opt-in 实验项，基线构建通过 `--no-default-features` 获得。CLI 仍通过 `correct --enhance <LIST>` 显式开启已编译选项；缺省或空列表保持 U1 基线输出。由于不再有独立 `v2/` 锁文件，四个可选依赖解析进根 `Cargo.lock`；lockfile 包含可选包清单。
- 基线文件：
  - `testdata/learning/term-suggestions.json`（生成器 `scripts/generate_term_cases.py`，seed `20261220`，SHA-256 `39e77f700ac1d4e5d848b16579b7b3ec022e1ec5523dfedab2c70b862530f426`）
  - `testdata/learning/term-suggestions-baseline.json`：增强关闭时逐用例建议输出；`tests/term_baseline.rs` 校验 no-enhance 与此基线逐字段一致。
  - 夹具包含 calibration / validation / test 三个互不重叠词族集合；test 包含 normalization 150、pinyin 150、spelling 150 正例，negative 300，保护/暂停/拒绝/禁用/歧义各 30 安全例；正例只注入已确认别名，未见查询写法不作为 active 规则。
- U1 过程中发现旧路径行为：滑窗长度在 `form_len ± 1` 时会跨过查询边界（或取三字别名的两字窗口）与其他词族的 active 别名构成编辑距离 1 命中。为保持基线关闭增强的输出不变，未改动旧路径；夹具生成器通过规范/词族隔离（有序子序列不重叠、拼写变体唯一最近目标）移除该歧义，新通道继续复用原有保护/抑制/语境检查。该旧行为仍可能存在，属于既有风险，需后续独立评估。

## 2. 验收样例覆盖

| 样例 | 测试 | 结果 |
|---|---|---|
| AE1 蓝图/兰途强语境找回 BlueMap，孤立为空 | `tests/phonetic.rs::ae1_homophone_requires_strong_context_and_keeps_original_range` | 通过 |
| AE2 全角 `ＣｏｄｅＸ` 范围 [6,21)，路径内不提示 | `tests/normalization.rs::ae2_fullwidth_surface_exact_range_and_path_protection`、`tests/enhanced_cli.rs::unicode_enhancement_cli_is_opt_in` | 通过 |
| AE3 Neovmi 转置距离 2、等分弃答、前置变长精确纠错后仍按原文切片 | `tests/spelling.rs::ae3_transposition_distance_two_and_tie_abstention`、`preceding_length_changing_exact_hit_keeps_original_slice`、`tests/enhanced_cli.rs::spelling_enhancement_cli_and_length_changing_exact_hit` | 通过 |
| AE4 逐词扫描与批量扫描输出逐字段一致，关闭增强回到 U1 | `tests/index_parity.rs`、`tests/term_baseline.rs`、`tests/enhanced_cli.rs::index_enhancement_cli_is_response_identical` | 通过 |

属性测试：`tests/normalization.rs` 与 `tests/index_parity.rs` 各 4096 例（key 幂等/NFC 等价/原文字素回切；随机文本与词形 Legacy/ForceIndex/Auto/模拟建表失败零差异）。

## 3. 离线资格评估（冻结配置）

环境：Apple M1 Pro，macOS 15.7.3 arm64，rustc 1.100.1；JSON 明细见 `docs/reports/term-suggestions-bench.json`。执行：

```bash
cargo build --release --locked -p memory-cli --example replay_terms --features unicode,pinyin,spelling,index
python3 scripts/bench_term_suggestions.py --offline-only
```

配置冻结：unicode 使用 NFC + 受控全半角 ASCII 字母数字折叠；pinyin 启用 exact homophone、tone-only、near-initial（near 需 StrongTarget 语境）；spelling 距离上限 2、最低相似度 0.65、相似度递减成本（fixed 成本在验证集表现相同，保留可切换项）。

### 3.1 test 留出集（各通道正确数 / 总数）

| 组合 | normalization | pinyin | spelling | negative 干扰句 | 安全违例 | 返回项精确率 |
|---|---:|---:|---:|---:|---:|---:|
| off（增强关闭） | 10/150 | 50/150 | 50/150 | 0/300 | 0 | — |
| unicode | 150/150 | 50/150 | 50/150 | 0/300 | 0 | — |
| pinyin | 10/150 | 150/150 | 50/150 | 0/300 | 0 | — |
| spelling | 10/150 | 50/150 | 150/150 | 0/300 | 0 | — |
| index | 10/150 | 50/150 | 50/150 | 0/300 | 0 | 与 off 逐字段一致 |
| quality（unicode+pinyin+spelling） | 150/150 | 150/150 | 150/150 | 0/300 | 0 | 450/450 = 1.0 |
| all（+index） | 150/150 | 150/150 | 150/150 | 0/300 | 0 | 450/450 = 1.0 |

- 单项增益：unicode +140、pinyin +100、spelling +100（均 ≥8），其他两组正确数不下降。
- 组合增益：450 例合计 450 命中，相对 off 合计 110 净增 340；移除 unicode/pinyin/spelling 分别损失 140/100/100 例。
- 安全例：test 与 validation 的 protected / paused / rejected / disabled / ambiguity 五类违例均为 0；`tests/enhanced_cli.rs` 校验越界、正文差异、数据库写入为零。
- 负例：300 普通负例中 0 句出现错误提示（≤3 且不高于 off）。

### 3.2 validation 调参实验（validation 集，75 正例/通道）

- Unicode：NFC-only 5/75 → NFC + width fold 75/75（全角字母数字是主要召回来源；NFC 等价主要提升证据/评分）。
- 拼音模式：homophone-only 50/75、tone-only 50/75、near-only 25/75、all 75/75（基线近音距离 1 路径命中 25 例）。
- 拼写：距离上限 1 时 25/75；距离上限 2 时最低相似度 0.65 → 75/75，0.75/0.85 → 25/75；负例干扰均为 0，因此冻结 0.65。
- 评分方案：quality 在 fixed 与 similarity 成本下均为 75/75，负例 0；正式组合采用 similarity 递减成本。

## 4. 性能、扫描对照与资源

### 4.1 交互延迟（1000 活跃规则，新进程，100 次 × 3 轮 × 4 文本 = 1200 样本/配置）

文本字数（grapheme）：empty 0、short 20、medium 78、long 449；含 SQLite、规则快照、JSON、保护与建议全流程。

| 路径 | P50 ms | P95 ms | Max ms | 峰值 RSS MiB |
|---|---:|---:|---:|---:|
| 精确 off | 4.86 | 6.05 | 15.08 | 5.25 |
| 建议基线（无 enhance） | 10.91 | 29.33 | 34.68 | 8.53 |
| 建议 quality（三库增强） | 12.30 | 31.16 | 35.87 | 8.84 |

- 精确 P95 6.05 ms ≤50 ms；建议 P95 31.16 ms ≤50 ms；增强相对关闭建议路径 P95 增量 +1.83 ms ≤5 ms（相对精确路径增量 +25.11 ms，作为参考分列）。
- 性能修复：U7 为候选扫描移除每个“词形×窗口”的临时 `Vec` 分配（直接以字素跨度做有界距离比较），长文本 338→449 grapheme 场景下 1000 规则建议 P95 由约 62 ms 降到约 31 ms。

### 4.2 已知词扫描对照（index 实验）

- 同配置/同快照输出 JSON 完全一致（parity 零差异，4096 属性例零差异）。
- 1000 规则 short 文本：index P95 约 10.4 ms，legacy 约 8.8 ms；10000 规则（short+long 449 字素，10 次）legacy P95 245.22 ms，index P95 259.24 ms（降低率 -5.7%）。Aho 建表成本 + 模糊窗口枚举仍是主导成本，未达到“整进程 P95 至少降低 10%”。
- 决策：**index 不进入正式发布组合**；保留 `--features index` 与 `--enhance index` 可复现实验入口，正式构建不编译该 feature。`tests/index_parity.rs` 继续验证零差异与回退语义。

### 4.3 资源（同版本 release 对比）

| 项 | 基线（无 features） | 正式组合（unicode,pinyin,spelling） | 增量 |
|---|---:|---:|---:|
| 剥离后二进制 | 4,274,224 B | 5,018,160 B | +743,936 B（0.71 MiB） |
| 资源 | 内嵌 lexicon 22,193 B（不变） | 同左 | 0 |
| 峰值 RSS（1000 规则请求） | 7.64 MiB | 8.22 MiB | +0.58 MiB |

满足二进制+资源增量 ≤2 MiB、峰值 RSS 增量 ≤8 MiB。

## 5. 发布组合与回退（U7/U8）

- 正式发布组合：`unicode` + `pinyin` + `spelling`，构建：
  ```bash
  cargo build --release --locked -p memory-cli --bin s2t-memory
  # 等价显式命令：--features unicode,pinyin,spelling
  ```
  默认构建已启用正式组合 `unicode,pinyin,spelling`，运行时仍由 `--enhance` 显式开启；基线构建使用 `--no-default-features`，`--enhance` 仅接受已编译子集。
- 未发布选项：`index` 仅用于实验（`--features unicode,pinyin,spelling,index`），正式构建的 `correct --enhance index` 返回 `bad_arguments`。
- 每项可单独开启/关闭：`--enhance unicode,pinyin,spelling` 任意子集，重复项去重；省略或空列表回到 U1 基线；`mode=off|protect` 忽略有效增强列表。
- 只读/事务：增强不修改正文、`applied`、规则、证据、提交、generation 或数据库；确认仍走 `memory confirm` 的 generation/related revisions/冲突/抑制事务校验（`tests/enhanced_cli.rs`）。
- 回退：去掉 `--enhance` 或使用旧二进制即可；无需数据库迁移或清库；schema 4 与已有规则保持不变。
- 未验证/限制：仅在 macOS（M1 Pro）实测，2 核 4 GiB Linux 平台未运行；拼音数据仅接受带明确声调数字的单音字读音（无调/多音读音按未知弃用），不支持从英文目标推导中文音译；拼写通道仅完整 ASCII 标识符（≥5 字符、距离 ≤2、嵌套标识符拒绝）；本地词典/词表仍为合成数据。

## 6. U8 验证摘要

- `cargo fmt --all -- --check`、默认与全特性 Clippy（`-D warnings`）、`cargo test --workspace --locked`、各单项 feature 测试、qualified 组合测试、`experiments/memory-suggest` 与 `experiments/memory-nlp` 测试全部通过。
- 真实进程端到端：`scripts/test_term_e2e.py`（qualified 与 baseline release 二进制、隔离临时 HOME/data、合成数据）完成并修正了长度变化精确纠错后的原文切片校验，覆盖 11 项：setup/help 编译能力、技能隔离复制、权限、三个增强行为、模式矩阵与降级 fail-open、未编译参数无副作用、只读/分析、确认事务与确认门槛、导出隐私、生成器确定性、baseline 二进制回退（同一 schema/规则/generation/无增强输出一致）。`scripts/test_nlp_e2e.py` 全部通过。
- 发布包演练：`scripts/package_release.sh` 以 `unicode,pinyin,spelling` 构建，校验版本、无 Jieba、help 编译选项并打包；解压到临时目录后验证 checksum、文档完整性、`--version`/`--help`/`setup` 与临时安装执行。演练生成的 `dist/` 产物未纳入本次提交。
- 技能同步检查：两个技能的 `SKILL.md`、`references/report.md` 与 `evals/cases.json` 均包含 `--enhance`、编译能力、只读建议与显式确认约束；`crates/memory-cli/tests/setup.rs` 锁定同步内容。
- 历史实验隔离修复：`experiments/memory-suggest` 旧隔离断言禁止生产 CLI 出现 “suggestions”，与基线提交已内置只读建议冲突；更新为禁止对 `memory-suggest`/`experiments/memory-suggest` 的依赖或源码引用，保留原有实验隔离测试。
