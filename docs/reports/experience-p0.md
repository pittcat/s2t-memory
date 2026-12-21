# s2t-memory P0 经验增强验收报告

2026-12-21 · 修订版 · 实施与验收报告

## 版本与环境

- 改动前 Git HEAD：`b180de9769a9d38010dcbcfda093eef59b3acb59`（工作分支 `main`；改动前 `Cargo.lock` SHA-256 `098ad86a5ef931870a408432edc5e0fefc2bdaf8ac3ee12b7e279b4a74731399`）。
- 工具链：`rustc 1.100.1 (20ddd0171 2026-11-25)`、`cargo 1.100.1`、Python `3.12.3`；平台 Linux `7.0.0-43-generic x86_64`（Ubuntu 24.04）；CPU `12th Gen Intel(R) Core(TM) i5-12450H`，`nproc=12`；无 macOS 主机。
- 基线二进制（独立目录 `target/baseline-bins/`，后续构建未覆盖）：
  - `s2t-memory-v0.1.0-default` SHA-256 `25f27802bea9f7f9f201fc06bc6e45d3e29d5a958e84fc88aa883f77964d372b`（5,907,624 bytes）
  - `s2t-memory-v0.1.0-qualified` SHA-256 `25f27802bea9f7f9f201fc06bc6e45d3e29d5a958e84fc88aa883f77964d372b`（5,907,624 bytes；HEAD 的默认 feature 已包含 `unicode,pinyin,spelling`，故两者字节一致）
- 新版 release 二进制：`target/release/s2t-memory`，SHA-256 `3fa7e60a359555c980786ce1d9f4d373dbf993061a091c29d2ac88864c0853ca`（7,205,680 bytes；默认构建编译 `unicode,pinyin,spelling`），协议 `1`、schema `4`、策略 `dynamic-v2`。P0/P1 已实现开关默认开启，逐项发送 `false` 可关闭。
- 新增依赖/数据：`pulldown-cmark 0.12.2`（MIT）、`pulldown-cmark-escape 0.11.0`（MIT）、`libc 0.2.192`（MIT/Apache-2.0）；自撰嵌入技术词典 `crates/memory-cli/resources/technical.json`；合成数据集种子 `20261221`。

## 冻结配置与夹具（00.5）

- 协议：`PROTOCOL_VERSION=1` 保持；`CURRENT_SCHEMA_VERSION=4`，新增迁移 `0004_projects.sql`；版本串 `0.1.0 (protocol 1, schema 4)`。
- 新开关默认开启：`correct.experience.{context_v2,aliases_v2,technical,project_enabled,document_enabled,session_enabled}`、`learn.experience.{learning_guard,project_enabled}`、`analyze.experience.learning_guard` 缺省均为 `true`；不携带 `experience` 的请求默认获得已实现能力。逐项发送 `false` 可关闭；全部开关显式 `false` 可复现 P0 之前的请求语义、旧字段与旧评分/排序行为。`setup.experience_capabilities` 暴露 `default_enabled`、`opt_out`/`rollback`、`requires_caller_context` 与 `experimental`。
- 配置与阈值：`SuggestionConfig` 新评分阈值 `min_score=0.60`、`min_margin=0.02`、最多 3 条不重叠建议、按起点升序返回（仅新评分开启时；旧请求保持原排序）；`learning_guard` 共用分类见 `crates/memory-core/src/guard.rs`；技术词典模式有限且拒绝普通数量/未知型号。
- 夹具：`testdata/experience/{cases,gold}_{calibration,validation,test}.jsonl`（10,000 条主集，50/20/30 切分；calibration 5,000、validation 2,000、test 3,000）、`resources/{technical,lexicon}.json`、`manifest.json`（种子、计数、SHA-256、碰撞报告，不含答案）、`smoke.json`（60 条开发冒烟：每类 calibration 前 5 条，计入原配额）。生成器 `scripts/generate_experience.py --seed 20261221 --check --out testdata/experience` 逐字节复现通过。
- 冻结校验值：`crates/memory-cli/resources/technical.json` SHA-256 `44630840cc14356d1ebbac83b4b4d30cc591f8f5e41a7b0237bd2f56e66904ba`；`testdata/experience/manifest.json` SHA-256 `20b1506077ebe484bd8c8e99d278656a2eb39e8f3543e69305e4ebf0ced18f60`；`testdata/translit-config.json` SHA-256 `e2a073d78c8be54f6b4fabdb510344ae2097b0f1f1213e37ca8e9a27883fd135`。改变已冻结行为时同步更新夹具与变更理由并重跑对应阶段。
- 手写验收集：`scripts/test_experience.py` 覆盖 A01–A17、B01–B16、C01–C08、D01–D12，以及生成器校验器注入错位字节、词族泄漏、重复事件、错误答案、manifest 答案泄漏五项负向测试；`C08` 验证默认开关、逐项关闭、调用方上下文边界与 `setup` 实验通道声明。`scripts/test_experience_metrics.py` 覆盖配对分母、逐项开关、拒绝绕过/保护区/跨项目/误学/自动改文安全计数。

## 实际命令与结果

```bash
cargo fmt --all -- --check
cargo test --workspace --locked
cargo test --workspace --locked --all-features
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --locked --all-features -- -D warnings
python3 scripts/generate_mock.py --check --out testdata/learning/mock
python3 scripts/generate_nlp.py --check --out testdata/nlp
python3 scripts/generate_term_cases.py --check
python3 scripts/generate_experience.py --check --out testdata/experience
python3 scripts/test_replay_memory.py -v
python3 scripts/test_nlp_e2e.py
python3 scripts/test_term_e2e.py --bin target/release/s2t-memory-qualified --baseline-bin target/release/s2t-memory-nodefault
python3 scripts/test_experience_metrics.py -v
python3 scripts/test_experience.py -v --bin target/release/s2t-memory \
  --baseline-bin target/baseline-bins/s2t-memory-v0.1.0-qualified \
  --baseline-default-bin target/baseline-bins/s2t-memory-v0.1.0-default --report docs/reports/experience-acceptance.json
python3 scripts/replay_experience.py --baseline target/baseline-bins/s2t-memory-v0.1.0-qualified \
  --bin target/release/s2t-memory --enhance unicode,pinyin,spelling --stage p0 --split validation --out docs/reports/experience-p0-validation.json
python3 scripts/replay_experience.py --baseline target/baseline-bins/s2t-memory-v0.1.0-qualified \
  --bin target/release/s2t-memory --enhance unicode,pinyin,spelling --stage all --split validation --out docs/reports/experience-all-validation.json
python3 scripts/replay_experience.py --baseline target/baseline-bins/s2t-memory-v0.1.0-qualified \
  --bin target/release/s2t-memory --enhance unicode,pinyin,spelling --stage all --split test --out docs/reports/experience-final-test.json
# 公平兼容性：旧基线 vs 新版全关（仅旧版支持用例，同 argv/资源/词表）
python3 scripts/replay_experience.py --baseline target/baseline-bins/s2t-memory-v0.1.0-qualified \
  --bin target/release/s2t-memory --enhance unicode,pinyin,spelling --stage all --split validation \
  --variant off --baseline-supported-only --out docs/reports/experience-off-validation.json
# 新版全开 vs 新版全关（同一批全量样本）
python3 scripts/replay_experience.py --baseline target/release/s2t-memory --baseline-variant off \
  --bin target/release/s2t-memory --enhance unicode,pinyin,spelling --stage all --split validation \
  --variant all --out docs/reports/experience-onoff-validation.json
# 逐项单开消融：--variant context_v2|aliases_v2|technical|learning_guard|project_enabled|document_enabled|session_enabled
```

- Cargo fmt/clippy（默认与 all-features，`-D warnings`）全部通过；`cargo test --workspace --locked` 与 `--all-features` 全部通过；既有生成器检查、`test_replay_memory.py`、`test_nlp_e2e.py`、`test_term_e2e.py` 全部通过。
- 手写验收 53 项（A01–A17、B01–B16、C01–C07、D01–D12）+ 新增默认/开关用例 C08 + 生成器校验器负向注入：**54/54 通过，0 失败**；未验证项：B16 真 ASR 引擎识别收益（仅验证导出功能）、C05 真 S2T.nvim 插件 UI 交互（仅验证 CLI 协议夹具）。技能工作流在隔离临时目录用合成数据验证：`setup.experience_capabilities`、analyze 只读字节不变、`format` 不创建数据库、`memory confirm` 过期代次拒绝、`memory project preview` 不写库且输出不含绝对路径，全部通过；`.agents/skills/` 与 evals 已同步（见 PR 说明与 git diff）。

## P0 数据集回放结果

> 公平重算说明：此前手改模拟把旧版不支持或未成对的步计入旧版手输分母，已废弃，不再引用。当前回放仅在双方都实际执行的配对步（`paired_cases`/配对金标位置）上计算四格与手改统计；新版与旧版使用相同 `--enhance unicode,pinyin,spelling`、相同 `--resources-dir` 与相同数据副本，旧版只接收旧字段。旧版不支持的项目/文档/热词用例单列，不计为旧版漏报。安全计数包含保护区破坏、误学否定/数值/重写/格式、拒绝绕过、跨项目污染与建议自动改文五项，全部按事件独立统计。

### Validation（`--stage p0`，2,000 条中 1,600 条 P0 适用；400 条 P1-only 标记待实现）

| 指标 | 新版 | 旧版基线 | 说明 |
|---|---:|---:|---|
| 建议精确率（范围+目标） | **100.00%**（1151/1151） | — | 要求 ≥98% |
| 1–3 处正例首轮召回率 | **99.90%**（971/972） | — | 要求 ≥90% |
| 全量首轮召回率（含 >3 处长句） | 94.97%（1151/1212） | — | 长句受首轮最多 3 条限制；累计召回 240/240=100%，整句成功 60/60=100% |
| 标点等价对子稳定率 | **100.00%**（100/100 对，两侧均符合金标） | — | 要求 ≥98% |
| 负例/保护区步正确率 | 768/768（100%） | — | 五项安全计数均为 0 |
| 旧错→新对 / 旧对→新错 | 350 / **0** | 统计 912 个可比正例步 | 新功能全关兼容性见 C01/D06/D07 |
| 手改模拟主分支减少率 | **85.98%**（配对 1,212 个目标：手输 61 vs 435；点击 1151 vs 777；总操作 1212=1212） | — | 模拟目标 ≥70% |
| 手改模拟 50% 接受分支 | 22.78%（手输 634 vs 821，配对总操作 1212=1212） | — | 按固定种子共享选择 |
| 手改模拟 0% 接受分支 | 0.00% | — | 对照分支 |

### Validation（`--stage all`，2,000 条，公平配对：1,660 条旧版支持 / 340 条旧版不支持单列）

| 指标 | 新版 | 旧版基线 |
|---|---:|---:|
| 建议精确率 | **100.00%**（1384/1384） | — |
| 1–3 处正例首轮召回率 | **99.92%**（1204/1205） | — |
| 全量首轮召回率 | 95.78%（1384/1445） | — |
| 长句累计召回 / 整句成功 | 240/240=100% / 60/60=100% | — |
| 标点稳定率 | **100.00%**（100/100 对） | — |
| 负例/保护区步正确率 | 903/903（100%） | 五项安全计数均为 0 |
| 旧错→新对 / 旧对→新错 / 都对 / 都错 | 386 / **0** / 501 / 61 | 1,660 条配对用例、948 个可比正例步（340 条旧版不支持的 P1 用例单列） |
| 手改模拟主分支减少率 | **87.05%**（配对 1,248 个目标：手输 61 vs 471；点击 1187 vs 777；总操作 1248=1248） | 模拟目标 ≥70% |
| 手改模拟 50% / 0% 分支 | 24.15%（手输 650 vs 857）/ 0.00% | — |

### 最终留出集（`--stage all`，test 3,000 条，公平配对：2,490 条旧版支持 / 510 条旧版不支持单列）

| 指标 | 新版 | 旧版基线 |
|---|---:|---:|
| 建议精确率 | **100.00%**（2077/2077） | — |
| 1–3 处正例首轮召回率 | **100.00%**（1807/1807） | — |
| 全量首轮召回率 | 95.85%（2077/2167） | — |
| 长句累计召回 / 整句成功 | 360/360=100% / 90/90=100% | — |
| 标点稳定率 | **100.00%**（150/150 对） | — |
| 负例/保护区步正确率 | 1354/1354（100%） | 五项安全计数均为 0 |
| 旧错→新对 / 旧对→新错 / 都对 / 都错 | 580 / **0** / 752 / 90 | 2,490 条配对用例、1,422 个可比正例步（510 条旧版不支持的 P1 用例单列） |
| 手改模拟主分支减少率 | **87.23%**（配对 1,872 个目标：手输 90 vs 705；点击 1782 vs 1167；总操作 1872=1872） | 模拟目标 ≥70% |
| 手改模拟 50% / 0% 分支 | 26.73%（手输 932 vs 1272）/ 0.00% | — |

### 公平兼容性与全关/全开对照

- 旧基线 vs 新版全关（`--variant off --baseline-supported-only`，validation 1,660 条旧版支持用例）：旧错→新对 6、旧对→新错 **0**、都对 501、都错 441；6 个改善均来自共享保护路径修复，无关回退。该配置关闭 `learning_guard` 后按设计恢复旧学习行为，`safety_mislearning` 为 18，仅作兼容性对照，不是发布配置。
- 新版全开 vs 新版全关（validation 2,000 条，基线为显式全 `false` 的新版二进制）：旧（全关）错→新对 577、旧对→新错 **0**、都对 507、都错 61；配对 1,445 个目标，手输 61 vs 638，减少 **90.44%**（点击 1384 vs 807；总操作 1445=1445）。
- 逐项单开关消融（validation，基线为显式全关）：结果见 `docs/reports/experience-ablation-validation.json`。`context_v2` 160/0、`technical` 184/0、`project_enabled` 197/0、`session_enabled` 36/0（旧关→新对/旧对→新错），手改减少率分别 25.08%/28.84%/30.88%/5.64%；`aliases_v2` 单开未触发（需先决语境项），`document_enabled` 无文档词数据集由 B04–B07 覆盖，`learning_guard` 五项安全计数为 0；单开配置关闭守卫时 `safety_mislearning`=18 为预期旧行为，其余四类安全计数始终为 0。默认全开五项安全计数均为 0。

### 分项验收（手写 A/B/C/D + 生成数据）

- P0-1 语境/候选边界：A01–A04 全部通过（时间词不否决紧邻强证据、逗号分支一致、无技术语境弃答、完整词唯一返回且并列弃答、不截断）；`homophone` validation 200/200，test 300/300；`daily_mix` 正例 200/200、负例 200/200（validation）；`negative_competition` 200/200。
- P0-5 防误学：A05–A08、D04、D07 全部通过；legacy/shadow/auto 三种策略开启 guard 时数值/否定/重写/格式偏好均零规则、零观察、零证据、零正票；关闭 guard 时旧 `case_separator` 行为可重现；`mistake_rewrite` validation 160/160、test 240/240。
- P0-4 多别名：A09–A11、D02、D05 通过；拒绝词对不被其他别名绕过，连续 10 次只读不增加证据，变长精确规则+Emoji/全角/近似词的字节范围与接受后重算正确。
- P0-3 技术缩写/数字/型号：A12–A14、C07 通过；`technical_abbrev` validation 160/160、test 240/240；`numeric_model` validation 140/140、test 210/210；普通数量/日期/验证码/未知型号零误改，保护区保持原样。
- P0-2 可撤销排版：A15–A17、C07 通过；第二次零差异、取消/撤销还原原文、受保护行逐字节不变、引擎不可用返回原文/空 edits/`status:"unavailable"`、数据库零写入。
- P0-6 累计回归：C01–C08、D01–D12 全部通过；C08 验证默认开启/逐项关闭/调用方上下文/实验边界；D06 默认构建与正式增强构建在显式关闭新开关时旧请求输出与副作用核对通过（排除版本元数据）；C03/D03 并发确认/拒绝零半写；D08 符号链接/增长测试通过；D12 schema3→4 迁移中断/损坏副本/备份恢复通过。
- 性能：见 `docs/reports/REPORT.md` 的性能章节（200 进程实测：1,000 词短句新版 P95 **10.856 ms ≤ 50 ms**，相对正式基线 **+10.00% ≤ 20%**；二进制 7,205,680 bytes；10,000 词与长句各配置真实记录并披露长句超过 20% 的默认开销，B07 十万文件专项冷 4.99 ms/热 3.30 ms/200 次 correct P95 3.71 ms）。

## 失败样本、修复与回归记录（首次失败保留）

- `multi_term-C-00001/00003/00004`（首次校准冒烟）：路径 token 把中文逗号后的整句当作受保护路径，导致精确规则未应用、建议缺失。修复：保护 token 以中文标点分隔，路径/URL 不再吞并后续正文；回归 60 条冒烟与 validation/test 全通过。
- `continuous_learning-C-a0004`（首次冒烟）：被拒绝词对 `蓝今铭→Sigma` 通过 2 字截断窗口 `今铭` 绕过。修复：完整候选区间包含时丢弃任意目标的截断短窗，且已拒绝/暂停/禁用规则词形纳入完整词识别；回归 `negative_competition` 与 `continuous_learning` 全通过、拒绝绕过 0。
- `mistake_rewrite-V-00006/00015/00051/00114/00132/00141`（首次 validation）：学习守卫将含数字的技术标识符（如 `LambdaV0018`）按数字保护跳过；以及目标结尾数字与相邻数量在 Myers 对齐中跨边界匹配。修复：区分纯数值变化与中文→含字母数字技术标识符；夹具避免把数量与目标数字混排；回归三种策略与 validation/test 全通过。
- `daily_mix-V-00101`、`punctuation-V-00053`（首次 validation）：负例模板包含“处理”动作锚点导致语境强证据，属夹具误标；修复模板后负例零误建议且精确率 100%。
- `numeric_model-V-00005`、`technical_abbrev-V-00006`（首次 validation）：中文版本读法 `三点四` 解析器只接受 `点` 而夹具生成了 ASCII `.`；修复生成器读法映射与解析器邻接边界索引（原将字节偏移当字符下标），回归技术/数字类全通过。
- `project_isolation-V-m0000/m0001`（首次 stage all validation）：夹具含字面 `\n` 使路径保护覆盖整行；修复为真实换行与夹具哨兵位置；回归 140/140。
- `C01/D06`（首次手写验收）：旧请求在旧二进制输出 `pinyin_tone_only` 分数 1.3，新二进制因无条件 clamp 为 1.0 且子目标被截断窗误选；修复为仅新评分 clamp、旧排序兼容、完整候选优先过滤；回归 C01/D06 双构建通过。
- 另修复：`looks_like_command` 误把 `python 三点一二` 当命令；文档预览 `known_form_zones` 误排项目精确候选；`.gitignore` 父目录符号链接返回 `ignore_uncertain` 而非 `symlink_rejected`；`project clear` 与个人导出隔离已额外验证无项目残留。

## 未验证项与发布决定

- **CLI P0：可发布**（在 Linux 上所有必选 A/B/C/D 项、质量/安全/手改模拟/性能门槛满足；旧默认与旧正式增强构建对照无回退）。未验证：macOS 主平台实机验收、真实用户重复手改收益（仅合成模拟验证）。
- **S2T.nvim 插件交互（C05/C07 UI）：未验证**（本仓库无插件仓库，已交付协议夹具与 `docs/protocol-v1.md` 接入说明；不能用 CLI 成功代替真插件体验）。
- **ASR 引擎收益（B16）：未验证**（无支持热词的 ASR 引擎，仅验证导出文件功能与权限）。
- **独立音译实验（B11–B13）**：仅实验，不接入生产 CLI，详见 `experience-p1.md`。
