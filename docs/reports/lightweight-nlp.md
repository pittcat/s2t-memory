# 轻量中文术语学习与纠错实验报告

日期：2026-12-21。数据：`testdata/nlp/` 固定种子 `20261220` 的完全合成数据，无真实语音、转录、令牌或私有文本。实验结论用于选择实现；所有计数来自实际运行的 `memory-nlp replay` 与 `scripts/bench_nlp.py`，原始基准 JSON 保存在 `docs/reports/lightweight-nlp-bench.json`。

## 1. 结论摘要

- **学习边界方案选择 C：轻量最长匹配。** test 集唯一完整词对 294/300 = 98.0% [95.7, 99.1]，高于 A 的 236/300 = 78.7%（配对术语族 bootstrap 95% 区间 +9.3 至 +30.7 个百分点）；validation 120/120 = 100% 对 A 102/120 = 85.0%（+6.3 至 +26.2 个百分点）。
- **省去 Jieba。** D/E（精简/完整 Jieba，含/不含 HMM）test 唯一完整词对均为 278/300，低于 C 的 294/300；批准后回放同为 294/300、错误 0。Jieba 没有额外正确提取且显著增加启动时间（完整 Jieba P50 约 139–144 ms、峰值 RSS 约 72.8 MiB）；生产 CLI 选择 C，不链接或打包 `jieba-rs`。
- **建议组合采用“个人词典 + 混淆 + 语境”（默认）**，扩展候选（`extended_final`）仅保留在实验入口：test 未见写法 Top-1 150/150 = 100% [97.5, 100]，相同候选来源的无混淆/无语境基线 `personal_only` 为 87/150 = 58.0% [50.0, 65.6]（配对 bootstrap 差值 +35.3 至 +48.7 个百分点）；负例误建议 0/300（≤3）；validation 60/60 对 25/60（+45.8 至 +69.8 个百分点），负例 0/120。
- **自动规则风险拦截有效**：300 条合成自动短词负例中，基线误改 300 条 → 拦截后 0 条；300 条正例全部保留应用（新增漏改 0）；人工规则 300/300 输出与既有精确基线一致并产生 300 条 `warnings`。
- **保护与歧义硬条件全部通过**：validation/test 保护区提取/纠正/建议/归因违规均 0；混合句精确提取 10/10 与 30/30；无语境歧义 24/24 与 30/30 禁止建议，语境歧义 16/16 与 20/20 正确命中。
- **已接入唯一 CLI**：`crates/memory-cli/src/nlp/` 复用方案 C；词表 `crates/memory-cli/resources/lexicon.json` 嵌入 `s2t-memory` 二进制。`analyze`/`correct`/`learn` 支持可选 `mode=off|suggest|protect`（默认 `suggest`），`memory confirm` 提供带代次/关联 revision/抑制/冲突校验的原子确认，无需额外二进制或资源安装。真实进程 E2E 与技能/回退检查通过。
- **低配实机未验证**：本机为 Apple M1 Pro / macOS arm64（Rust 1.100.1，热文件缓存条件未固定）；2 核 4 GiB Linux 与冷磁盘启动未实测，按计划标记为未验证，不外推为真实用户收益。

## 2. 数据、基线与复现

- 生成器：`scripts/generate_nlp.py`；固定种子 `20261220`。
- 文件（`testdata/nlp/manifest.json`）：`terms.json` 100 个术语（50 validation 词族、50 独立 test 词族，模板家族隔离）、`lexicon.json`（22,193 字节，SHA-256 `9f9d1a449f2d6e08a8f7f66cfd1727306fce7b62a91561acf9d7cd08d7587d9c`）、`splits.json`、`auto_risk.json`。
- 切片数量：validation 120 教学（60 已知 + 60 未见）+ 120 负例 + 40 歧义（24 中性 + 16 有语境）+ 20 保护 + 10 混合；test 300 教学（150 + 150）+ 300 负例 + 50 歧义（30 + 20）+ 50 保护 + 30 混合。
- 校验：`python3 scripts/generate_nlp.py --check --out testdata/nlp` 返回 `ok:true`；重复 ID、重复句子、词表泄漏、validation/test 词族重叠、期望字节范围检查全部 `pass`。词表不含未见写法，测试词族不参与阈值选择。
- 复算：

  ```bash
  cargo build --release --locked --manifest-path experiments/memory-nlp/Cargo.toml
  EXP=experiments/memory-nlp/target/release
  for suite in validation test; do
    $EXP/memory-nlp replay --dataset testdata/nlp --suite "$suite" --variant c --out "/tmp/nlp-$suite-c.json"
    # A/B/C 用 memory-nlp --variant a|b|c；D/E 用 memory-nlp-jieba-compact/full，分别测 --hmm 与无 HMM
  done
  cargo build --release --locked -p memory-cli --bin s2t-memory
  python3 scripts/bench_nlp.py --out docs/reports/lightweight-nlp-bench.json
  ```

## 3. A–E 对齐与分词对照

分组：A = 现有工作树核心对齐；B = 复用 Diff + 扩展对齐；C = B + 轻量最长匹配（同一合成词表）；D = B + 精简 Jieba（空词典加载同一词表）；E = B + 完整 Jieba（`default-dict`）。D/E 分别运行无 HMM 与开启 HMM。空库独立回放与共享库顺序回放分列，原始替换双向重建与“每个 raw change 恰好归属一个决定”均通过。

| 套件 | 变体 | 唯一完整词对 | 批准后=预期（空库） | 批准后=预期（共享库顺序） | 批准后错改 |
|---|---|---:|---:|---:|---:|
| validation (n=120) | A | 102/120 = 85.0% | 102/120 | 102/120 | 0 |
| validation | B | 102/120 = 85.0% | 102/120 | 102/120 | 0 |
| validation | C | **120/120 = 100%** | 120/120 | 120/120 | 0 |
| validation | D no-HMM / HMM | 120/120 = 100% | 120/120 | 120/120 | 0 |
| validation | E no-HMM / HMM | 120/120 = 100% | 120/120 | 120/120 | 0 |
| test (n=300) | A | 236/300 = 78.7% [73.7, 82.9] | 252/300 | 252/300 | 0 |
| test | B | 252/300 = 84.0% [79.4, 87.7] | 252/300 | 252/300 | 0 |
| test | C | **294/300 = 98.0% [95.7, 99.1]** | 294/300 | 294/300 | 0 |
| test | D no-HMM / HMM | 278/300 = 92.7% | 294/300 | 294/300 | 0 |
| test | E no-HMM / HMM | 278/300 = 92.7% | 294/300 | 294/300 | 0 |

- C 相对 A 的配对术语族 bootstrap 95% 区间：唯一完整词对 test `[+9.33, +30.67]` 个百分点、validation `[+6.25, +26.23]`；批准后回放 test `[+6.00, +24.00]`、validation `[+6.35, +25.86]`。两项均 ≥90% 目标且至少一项相对 A 提高 ≥5 个百分点、另一项不退化。
- **Jieba 增量判定**：与最佳无 Jieba 方案 C 比较，D/E 唯一提取 278/300 低于 C 294/300（无额外提高）；批准后回放相同 294/300 且错误均为 0；不满足“完整提取额外提高 ≥2 个百分点”，因此省去 Jieba。
- test C 失败样例（全部为保护规则正确阻断，未发生错改）：`T-TK-044`、`T-TK-094`、`T-TK-144`、`T-TU-044`、`T-TU-094`、`T-TU-144`，期望目标均为 `.NET`，被 URL/路径样式保护跳过；validation C 无失败 ID。A/B 的失败 ID 保存在各 replay JSON 的 `failure_ids` 中（test A 72 条、B 54 条，C 6 条，D/E 23 条记录）。

## 4. 建议召回、混淆与语境消融

所有 A–E 变体共享同一只读个人快照与建议配置；建议路径不修改正文或 `applied`，输出最多 3 个带 UTF-8 半开字节范围、target、matched_form、support、reasons、score 的建议。

| 套件/配置 | Top-1 正确 / 样本 | 覆盖率 | 负例误建议 | 说明 |
|---|---:|---:|---:|---|
| validation `personal_only` | 25/60 = 41.7% [30.1, 54.3] | 25/60 | 9/120 | 个人词典，无混淆/语境 |
| validation `personal_context` | 25/60 = 41.7% | 25/60 | 0/120 | 语境消除误建议但未提升召回 |
| validation `personal_confusion` | 60/60 = 100% [94.0, 100] | 60/60 | 9/120 | 个人混淆提升召回 |
| validation `personal_confusion_context`（最终） | **60/60 = 100%** | 60/60 | **0/120** | 最终配置 |
| validation `extended_final` | 60/60 = 100% | 60/60 | 0/120 | 扩展候选不必要 |
| test `personal_only` | 87/150 = 58.0% [50.0, 65.6] | 90/150 | 24/300 | 基线 |
| test `personal_context` | 87/150 = 58.0% | 87/150 | 0/300 | 语境消除 24 条误建议 |
| test `personal_confusion` | 150/150 = 100% [97.5, 100] | 150/150 | 24/300 | 混淆提升召回 |
| test `personal_confusion_context`（最终） | **150/150 = 100%** | 150/150 | **0/300** | 最终配置 |
| test `extended_final` | 150/150 = 100% | 150/150 | 0/300 | 扩展候选不必要，且延迟高（见 §7） |

- 最终配置相对 `personal_only` 的 Top-1 配对术语族 bootstrap 差值 95% 区间：validation `[+45.76, +69.84]` 个百分点（+35/60），test `[+35.33, +48.67]` 个百分点（+63/150），超过 ≥5 个百分点要求；负例误建议 0/120 与 0/300 ≤3/300。
- 未见写法按目标隐藏诊断：隐藏目标词形后 validation 弃答 25/60（41.7%）、test 87/150（58.0%），其余返回项计入建议；完整词表时 Top-1 全命中。
- `extended_final`（加权扩展候选）不提升正确率、增加高规则数延迟，因此最终 CLI 仅启用 `personal_confusion_context`；扩展候选保留实验 `--config extended`。

## 5. 自动规则风险拦截（自动短词样本）

独立合成 `auto_risk.json`：300 条含短源词嵌套在更长普通词内的负例（如「麦克」在「麦克风」中）+ 300 条安全正例。对当前 revision 明确自动生效的 active 规则与人工规则分别模拟。

| 指标 | 基线（精确规则） | 自动规则 `protect` | 人工规则 `protect` |
|---|---:|---:|---:|
| 负例误改 | 300/300 | **0/300** | 0/300（输出与既有精确基线相同） |
| 负例拦截数 | — | 300 | 0 |
| 负例风险提示 `warnings` | — | 0 | 300 |
| 正例按预期应用 | 300/300 | **300/300** | — |
| 正例新增漏改 | — | **0** | — |
| 人工输出保持基线 | — | — | 300/300 |

- 基线确有误改（300 条），故按计划保留该功能；负例误改从 300 降到 0（≤3 且至少减半），正例零新增漏改；人工/来源不明规则只提示风险并保持原输出。
- AE5 真实进程测试覆盖自动规则被拦截、人工规则仅 `warnings`、`observe=true` 不改文；AE7 覆盖撤销只暂停、清空换代次且无反向规则。

## 6. 保护、歧义与混合句

| 检查 | validation | test | 结果 |
|---|---:|---:|---|
| 保护区样本 | 20 | 50 | 提取/纠正/特征/建议/归因违规均 **0** |
| 混合句（相邻编辑/emoji+组合音标/保护混合） | 10/10 精确 | 30/30 精确 | 归因有效且保护候选/建议违规 **0** |
| 无语境歧义弃答 | 24/24 | 30/30 | 禁止建议 **0** |
| 有语境歧义 Top-1 正确 | 16/16 | 20/20 | 错误/弃答 **0** |
| AE1–AE7 验收 | 7/7 | 7/7 | 全部通过 |

## 7. 低配延迟与资源（release，整进程）

环境：Apple M1 Pro，macOS 15.7.3 arm64，Rust 1.100.1，Python 3.14.7；每配置 3 轮 × 100 新进程（共 7500 次），超时 0.5 s；输入 60 字节合成句，分析输入 39→37 字节；热文件缓存条件未固定，未宣称磁盘冷启动。0/100/1000 活跃规则交错运行；配置均在每轮内反转顺序以分散缓存/调度影响。

| 配置 | 规则数 | 首次 ms | P50 ms | P95 ms | 峰值 RSS MiB | 超时/错误 |
|---|---:|---:|---:|---:|---:|---|
| `correct` off | 0 | 14.83 | 9.12 | 36.08 | 4.80 | 0/0 |
| `correct` suggest | 0 | 8.65 | 8.59 | 33.51 | 5.05 | 0/0 |
| `correct` protect | 0 | 7.30 | 7.91 | 29.89 | 4.88 | 0/0 |
| `correct` off | 100 | 5.93 | 7.61 | 28.65 | 4.69 | 0/0 |
| `correct` suggest | 100 | 8.63 | 8.27 | 32.01 | 5.36 | 0/0 |
| `correct` protect | 100 | 9.41 | 8.00 | 33.58 | 5.48 | 0/0 |
| `correct` off | 1000 | 30.26 | 8.65 | 37.34 | 5.31 | 0/0 |
| `correct` suggest | 1000 | 16.71 | 14.55 | **47.77** | 8.56 | 0/0 |
| `correct` protect | 1000 | 9.19 | 10.74 | **39.62** | 7.89 | 0/0 |
| `experiment suggest` off | 1000 | 10.36 | 10.56 | 34.07 | 7.31 | 0/0 |
| `experiment suggest` final | 1000 | 13.98 | 15.30 | 43.96 | 7.56 | 0/0 |
| `experiment suggest` extended | 1000 | 186.16 | 191.90 | 222.72 | 8.38 | 1/1（超时） |
| `analyze` A / B / C | — | 4.94 / 6.29 / 4.85 | 8.29 / 7.36 / 7.26 | 35.36 / 28.18 / 29.32 | 2.67 / 2.75 / 2.86 | 0/0 |
| `analyze` D noHMM / HMM | — | 6.78 / 24.61 | 7.37 / 7.53 | 26.75 / 29.17 | 3.47 / 3.50 | 0/0 |
| `analyze` E noHMM / HMM | — | 148.72 / 134.97 | 139.19 / 143.88 | 174.41 / 182.69 | 72.77 / 72.72 | 0/0 / 1/1（超时） |

- 1000 规则：`protect` P95 39.62 ms ≤50，比 `off` 37.34 高 2.28 ms ≤5；`suggest` P95 47.77 ms ≤50（建议路径单列）。0/100 规则所有路径 P95 ≤36.08 ms，无超时/错误。所有超时保留在计数中（`extended` 与完整 Jieba HMM 各 1 次超时，未删除样本）。
- 资源：单一 CLI 二进制 4,257,728 字节（增强前已安装基线 3,892,576 字节，增量 **365,152 字节**；即使另计词表源文件 22,193 字节仍约 0.37 MiB，≤2 MiB）。1000 规则峰值 RSS：`correct off` 5.31 MiB、`suggest` 8.56 MiB（增量 3.25 MiB ≤8）、`protect` 7.89 MiB（增量 2.58 MiB ≤8）。完整 Jieba 实验二进制约 7.2 MB、峰值 RSS 约 72.8 MiB，进一步支持不引入 Jieba。
- **未验证**：2 核 / 4 GiB 无 GPU Linux 实机、冷磁盘启动、真实 S2T.nvim 集成延迟；本机 macOS 结果不能替代低配实机验收。

## 8. 选型、正式接入与真实进程 E2E

- 选型：学习边界选 **C 轻量最长匹配**；风格建议启用个人混淆 + 语境，扩展候选关闭；自动拦截只针对当前 revision 自动 active 规则；Jieba 及完整词典资源不进入生产。
- 正式接入（唯一 `s2t-memory` 二进制，无独立版本目录）：
  - `crates/memory-cli/src/nlp/{alignment,segment,personal,confusion,context,ranking,interception,config,model}.rs`；
  - 词表资源 `crates/memory-cli/resources/lexicon.json` 通过 `include_str!` 嵌入，可用 `--resources-dir`/`S2T_MEMORY_RESOURCES_DIR` 覆盖（缺失时回退精确路径并报告 `enhancement:"unavailable"`）；
  - `analyze`/`correct`/`learn` 的 `mode` 可选 `off|suggest|protect`（缺省 `suggest`）；`correct` 响应新增 `suggestions`/`warnings`/`interceptions` 与 `applied` 分离；`learn` 返回只读 `enhanced_candidates`，不自动写库；
  - `memory confirm` 在单个立即写事务内重读并校验 `db_generation`、关联规则 revision、规则词形、抑制与 active 冲突；过期/抑制/冲突整笔拒绝零写入（新错误码 `stale_generation`、`stale_suggestion`、`suppressed`）；
  - 数据库损坏/较新 schema/未初始化时 `correct` 仍 fail-open（原文、空 applied、`not_ready:true`、退出 0），stderr 不输出正文诊断。
- 真实进程与技能验证：
  - `crates/memory-cli/tests/nlp.rs` 18 项真实子进程测试覆盖 AE1–AE7、版本/模式契约、`off` 不读词表、资源缺失回退、数据库损坏/较新 schema fail-open、`memory confirm` 过期/抑制/关联 revision/并发确认零写入、`observe` 建议只读、`setup` 一致性；
  - `python3 scripts/test_nlp_e2e.py` 在隔离临时 HOME/数据目录通过 10 项检查：setup/help、技能复制可发现、权限 `0700/0600`、suggest 前后数据库字节不变、stats/explain 只读、敏感操作 `confirmation_required`、导出隐私与热词 `0600`、`mode=off` 与状态保持、未知协议拒绝、显式缺失资源回退；
  - 独立实验工程 `experiments/memory-nlp/tests/experiment.rs` 5 项测试覆盖字素 token 覆盖/最长匹配、AE1/AE2/AE6 边界提取与保护、混淆局部性、建议消融/拒绝抑制、自动规则拦截；实验工程 `fmt`/`clippy -D warnings`/`test` 通过。

## 9. 失败样例、限制与残余风险

- test C 6 个失败 ID 全部命中了保护规则（目标 `.NET` 被 URL/路径样式保护）；没有错改；该保护行为保留而非删除样本，已在 §3 列出。
- 建议只在合成数据上评估；`validation` 与 `test` 在调参期间曾查看，不能宣称完全盲测；不代表真实语音/个人文本或真实 ASR 分布。
- 自动拦截只针对两字素短规则的相邻词字符模式（合成风险样本）；真实规则风险需更多数据验证；人工规则按设计不自动拦截。
- 资源缺失/显式外部词表覆盖才会触发 `enhancement:"unavailable"`；默认词表已嵌入二进制。保持单一版本/单一 CLI，不提供独立版本目录或额外资源安装。
- 低配 Linux 实机、冷缓存、真实插件调用与长期 auto 效果未验证（见 §7 与 `REPORT.md` 的既有未验证项）。
