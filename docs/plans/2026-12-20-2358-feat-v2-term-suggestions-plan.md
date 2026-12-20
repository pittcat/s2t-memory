---
title: "S2T Memory v2 Term Suggestions - Plan"
type: feat
date: 2026-12-20
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# S2T Memory v2 Term Suggestions - Plan

## Goal Capsule

- **目标** 用户遇到熟悉术语的同音误写、字符变体或拼写错误时，能更快找到正确写法。常用词库扩大后，确认窗口仍能及时响应。
- **路径** 在同一套 v2 候选流程中逐项做对照实验，按收益选择正式功能组合（KTD1–KTD6）。
- **决策依据** 仓库隐私、协议和事务约束优先。产品行为按 R1–R8，技术实现按 KTD，实验结论按冻结的验收标准。
- **交付** 一个 PR，先交付回放和评估，再接入通过验证的能力。实现者负责复现与清理，维护者决定发布。本计划不授权改动工作区现有实现或发布。
- **停止条件** 原文定位、保护、确认或 v1 兼容性有一项失败即阻止发布。个别库收益不足时保留对照报告，省去该运行时依赖。

---

## Product Contract

### Summary

让个人词表识别更多未见写法，在已有只读建议中给出目标词和理由。分别衡量四个库带来的正确建议数、误提示和等待时间，达标后允许逐项开启。

### Problem Frame

同一个术语可能被听写成多种汉字，或者混入全角字母和拼写错误。用户已经确认过一个别名，仍可能需要手工重输整个目标词。普通词也可能同音，误提示会增加审核负担。

当前工作树的 v2 已使用字素编辑距离、个人混淆对和语境。默认距离上限为 1，两个字都变了的同音别名可能在评分前就被过滤。逐词精确扫描和逐窗口距离计算是两笔不同的成本，优化前者未必能缩短整个进程的耗时。

### Key Decisions

- **实验验证与正式集成一起规划**。Governs R1, R7, R8. (session-settled: user-directed — chosen over 仅做实验或扩展自动改写: 验证后提供可关闭的建议功能，保留人工决定权)

### Requirements

**候选质量**

- R1. 只有已有正向个人证据的目标能进入建议。每个建议提供可读理由，接受建议仍由用户决定。
- R2. 比较中文候选与已知中文别名或目标的读音，区分同音、近音和无法判定。缺少可靠读音时不据此推荐。
- R3. 识别规范等价字符和受控全半角变体。保留用户原文、大小写、已批准规则及各自身份。
- R4. 用拼写相似度找回技术术语。近似多个目标且没有明显胜者时放弃建议。
- R5. 大词表下加快已知术语定位。切换扫描算法不得改变任何排除范围、建议内容或顺序。

**安全与交付**

- R6. 范围始终是请求原文的 UTF-8 半开字节区间。保护区、已命中规则、已知词、负语境及被抑制映射不得因增强而产生新建议。
- R7. 四项增强仅在 v2 的建议模式显式开启。相同请求及快照下，开关不影响正文、applied、学习、撤销、审批或数据库状态。v1 保持构建及行为兼容。
- R8. 每项可单独测量、关闭和移除。所有推断在本地完成，不保存输入句、上下文、拼音序列或比较索引。

### Acceptance Examples

- AE1. Covers R1, R2. 已确认合成别名“蓝图”对应目标 BlueMap。强目标语境中的“兰途”可以找回 BlueMap。孤立的“兰途”保持空建议。
- AE2. Covers R3, R6. 输入“使用ＣｏｄｅＸ”时，若 CodeX 有可靠语境，建议的 source 为“ＣｏｄｅＸ”，范围为 [6,21)。同样的字串在路径内不给建议。
- AE3. Covers R4, R6. 已确认 Neovim 时测试 Neovmi。与另一目标同分时弃答。若前方已有长度变化的精确纠错，后续建议仍按输入原文切片。
- AE4. Covers R5, R7. 同一快照依次运行逐词和批量扫描，响应逐字段一致。关闭所有增强后与改动前输出一致。

### Success Criteria

以下是建议放行值，尚无实测结论。沿用[轻量中文计划](2026-12-20-2103-feat-lightweight-nlp-correction-plan.md)的低配预算，新增逐库增量要求。冻结后不得看测试集调参。

| 维度 | 统计口径 | 正式集成条件 |
|---|---|---|
| 单项收益 | 规范化、拼音、拼写各 150 个独立正例，正确范围和目标同时命中，弃答算漏报 | 各自相对关闭该项多命中至少 8 例，其他两组正确数均不下降 |
| 组合收益 | 三组合计 450 例，每句一个预期范围，逐范围取首选 | 含质量库时相对原版有净增益，仅索引时要求完全一致，移除任一入选质量库后其专项仍能证明上述增量 |
| 提示干扰 | 300 句普通负例，按出现任一错误提示的句数统计 | ≤3 句且不高于原版，另报全部返回项的精确率与分母 |
| 安全 | 保护、暂停、拒绝、禁用、无语境歧义各至少 30 例 | 禁止提示为零，越界、误写、正文差异为零 |
| 精确扫描 | 同配置、同快照对比全部范围和最终 JSON | 零差异，在拟启用的大词表档位整进程 P95 至少降低 10% |
| 交互延迟 | 1000 条活跃规则，实测新进程，分列精确与建议 | 两条路径 P95 均 ≤50 ms，增强相对关闭增加 ≤5 ms |
| 资源 | 最终组合对同版本未链接增强的 release | 峰值 RSS 增量 ≤8 MiB，剥离后二进制与资源合计增量 ≤2 MiB |

### Scope Boundaries

不扩展 v1，不引入自动模糊改写、通用分词、语义模型、数据库迁移、后台服务或网络下载。拼音只比较已有中文写法，不能凭英文目标推导中文音译。没有跨进程复用证据前不建持久索引，避免引入私人词表副本和失效问题。

独立 S2T.nvim 界面改动留给插件仓库。这里交付可供调用的 CLI、原文定位约定和合成验收样例。沿用[术语推断计划](2026-12-20-2037-feat-memory-inference-correction-plan.md)的词典实验作为对照，不扩展包管理。

---

## Planning Contract

### Risks and Dependencies

规划时 `v2/` 尚未纳入 Git，`crates/memory-storage/src/repository.rs` 等也有本地改动。U1 先核对同一版本里的 MemorySnapshot、个人证据筛选、建议入口与确认事务。缺失时仍可准备合成样本，但正式集成须等待可复现的 v2 基线。不得把他人未提交代码当作本计划新增内容。

`docs/dependencies.md` 仍把发音和索引库列为候选。逐库记录实际锁定版本、功能开关、传递依赖、许可证、词音数据来源和再分发条件。构建时验证 Rust 1.89 和仓库固定工具链。任一授权或兼容性未核清的库不进发布包。

### Key Technical Decisions

- KTD1. **共用 v2 实现**。在 `v2/Cargo.toml` 中按库设置独立、默认关闭的可选依赖，使用 `v2/Cargo.lock`。先由离线回放入口调用，再接入 `correct`。根工作区和 `experiments/memory-suggest` 不反向依赖 v2。后者的 `src/phones.rs` 和 `src/pipeline.rs` 只作历史对照，其分值及阈值不能直接搬到 v2。
- KTD2. **先确定原文窗口，再生成比较键**。沿用 `v2/src/ranking.rs` 的字素跨度。对完整窗口和词形做 [NFC](https://docs.rs/unicode-normalization/latest/unicode_normalization/trait.UnicodeNormalization.html)，仅对全角 ASCII 字母数字允许额外宽度折叠。拒绝全句 NFKC，避免连字、圈号与标点改变含义。比较键不能用于回写、规则唯一性或持久去重。规范化后也检查边界、抑制和保护，将新增风险区映回完整原文字素，映射不唯一则跳过。
- KTD3. **音节逐位比较**。使用 [pinyin 的 ToPinyinMulti](https://docs.rs/pinyin/latest/pinyin/trait.ToPinyinMulti.html) 枚举单字读音，去重后多解或未知即弃用该读音证据。按等长、至少两个汉字的音节序列比较，保留声调和 ü 区别。带调一致、仅声调不同、仅一处预定义声母近似分开评估。近音初始仅测 z/zh、c/ch、s/sh，不能叠加声调差。新音近候选要求强目标语境。以音节数分桶，复用单次请求内的读音结果。
- KTD4. **拼写单独召回**。仅比较完整 ASCII 技术标识符与已知拉丁词形，初始最短 5 字符、长度差 ≤2。用 [rapidfuzz 的 Levenshtein](https://docs.rs/rapidfuzz/latest/rapidfuzz/distance/levenshtein/index.html) 整词距离上限 2，归一化相似度用于排序。交换相邻字符按两次编辑评估。保留已有加权对齐与混淆证据，避免用字节距离替代混合文本的字素距离。
- KTD5. **只加速已知词排除区**。针对 `build_exclusion_zones` 的逐词扫描，采用 [Standard 重叠匹配](https://docs.rs/aho-corasick/latest/aho_corasick/enum.MatchKind.html)。原始非空词形去重，跨模式保留重叠，同一模式按起点模拟 `match_indices` 的非重叠选择，再检查 ASCII 边界。建表失败或规模未达实测拐点时用旧扫描。此处不替换 `memory_core::correct`，也不能消除模糊窗口枚举。
- KTD6. **共享过滤和决选**。新通道从排除区外独立产生候选，绕开旧距离 1 的召回限制。复用 `PersonalLexicon::is_suppressed`、`assess_context` 及 `select_suggestions`。新增通道按验证集拟合到现有评分尺度，比较固定成本加现有语境奖励与按相似度递减成本两种方案。相同范围和目标取最佳证据，不重复加分。保持现有分差、稳定排序、非重叠和最多三处限制。理由使用稳定枚举，不输出发音或上下文。

### High-Level Technical Design

**组件关系**

```mermaid
flowchart TB
  C[v2 correct] --> S[只读 memory_snapshot]
  S --> P[PersonalLexicon]
  P --> E[原有精确纠错]
  P --> R[ranking]
  E --> T[text / applied]
  R --> O[suggestions]
```

**建议数据流**

```mermaid
flowchart TB
  A[原文与保护区] --> B[已知词排除区]
  B --> C[原文字素窗口]
  C --> D[原有距离与混淆]
  C --> F[规范化 / 拼音 / 拼写]
  D --> G[边界与抑制及语境]
  F --> G
  G --> H[按范围和目标去重]
  H --> I[分差与交叠裁决]
```

**调用约定** 在 v2 可执行文件上增加可选的 `correct --enhance` 逗号列表，仅接受编译进正式版的 `unicode`、`pinyin`、`spelling`、`index` 子集。缺省空集合，重复项去重。未知或未编译项按现有参数错误约定拒绝，不增加 stdin 字段。模式优先于有效开关。

| 请求条件 | 正文行为 | 建议行为 |
|---|---|---|
| off | 现有精确路径 | 无，不建索引 |
| protect | 现有风险拦截路径 | 无 |
| suggest 无开关 | 原有精确结果 | 基线建议 |
| suggest 有开关 | 同上 | 只运行点名的增强 |
| suggest 且 observe | 原文及空 applied | 可读建议 |
| 资源缺失 | 现有精确回退 | 无 |
| 数据库不可读 | 原文及现有降级标识 | 无 |

**确认流程** 请求原文 → 读取返回的原文范围及 source → 调用方核对原文版本并重映射显示位置 → 用户明确批准 → 沿用现有 `memory confirm` 所需 generation 和关联 revision。无法取得可靠版本信息时只展示。旧请求、抑制或冲突走现有拒绝路径，不自动重试写入。

**放行判断** 单库验证 → 选择组合并冻结 → 独立测试 → 资源与兼容性检查 → 选择性构建。任一门槛失败则撤下相应能力，未验证的替代组合须使用新留出集。

---

## Implementation Units

### U1. Freeze the baseline

**目标与依赖** R1、R6–R8，无前置。先固定现有响应和对照数据。

**文件** `v2/src/config.rs`、`v2/examples/replay_terms.rs`、`v2/tests/term_baseline.rs`、`testdata/learning/term-suggestions.json`、`scripts/generate_term_cases.py`。回放验证候选，进程参数留到 U7。

**做法** 复用 `scripts/generate_nlp.py` 与 `testdata/nlp/` 的合成词族及切分模式，参照 `experiments/memory-nlp/src/replay.rs` 的临时快照方法。先检查已有样本覆盖，仅补缺失变体。按 `scripts/generate_mock.py` 的方式 固定种子、清单和生成器版本。按目标词族隔离校准、验证、测试，测试集按 Success Criteria 独立生成。每例提供合成快照、允许的目标和原文范围或禁提原因。测试词族仅注入已知别名，未见变体不能进入快照。记录原版每条建议与弃答，分开计算现有能力和新增贡献。

**测试与验收**

1. 空快照、仅负证据和已有精确命中不产生额外候选。
2. 置换规则顺序并重复生成，输出和清单一致。刻意跨集合重复词族时拒绝评估。
3. 用含一个错误范围、一次弃答和一条正确建议的小样核对分母，仅最后一条命中。

### U2. Share candidate checks

**目标与依赖** R1、R6、R7，依赖 U1。建立 KTD6 的公共入口。

**文件** `v2/src/ranking.rs`、`v2/src/personal.rs`、`v2/src/context.rs`、`v2/src/lib.rs`、`v2/tests/candidate_guards.rs`。库测试覆盖决选，无法证明数据库只读。

**做法** 先用特征测试锁住原入口。抽取同一请求的字素表、禁区和语境缓存。候选保留命中别名以检查暂停及负证据，保护区不得提供语境加分。检测到旧行为缺陷时单独报告，关闭增强须通过基线比较。

**测试与验收**

1. 同范围同目标从两个入口到达时只保留一个。不同目标等分时无建议。
2. 候选跨越 URL、路径、命令、参数或合成敏感片段时被过滤。唯一语境在保护区时新通道弃答。
3. 仅命中别名被暂停、原词对被拒绝、目标关联被禁用分别验证。无增强时逐字段复现 U1。

### U3. Unicode comparison

**目标与依赖** R3、R6、R8，依赖 U2。用原文字素定位等价写法。

**文件** `v2/src/normalization.rs`、`v2/src/ranking.rs`、`v2/tests/normalization.rs`。U3–U6 各自在 `v2/src/lib.rs`、`v2/src/config.rs`、`v2/Cargo.toml`、`v2/Cargo.lock` 登记本项。此层检验原文切片，显示坐标另测。

**做法** 按 KTD2 对比 NFC 单用与追加宽度折叠。保留比较键到多个词形的映射，键冲突不能按插入顺序取首项。优先验证等价候选，完全相同的原文继续排除。

**测试与验收**

1. Covers AE2. 全角字母前有汉字，切片必须恰好等于 source。
2. 分解形式的 é 与预组合形式键相同，前置 emoji 和组合音标都不得截断。
3. 圈号 ① 与 1 不合并。全角形式不能绕过已拒绝映射。键碰撞且无分差时弃答。

### U4. Mandarin evidence

**目标与依赖** R1、R2、R6，依赖 U2。验证 KTD3 的额外召回。

**文件** `v2/src/phonetic.rs`、`v2/src/ranking.rs`、`v2/tests/phonetic.rs` 及 U3 所列公共文件。读音测试区分字典覆盖与最终建议质量。

**做法** 分别开启严格同音、忽略声调和有限近音。记录未知率、多音弃答率、带来正确新候选的比例。对照 `experiments/memory-suggest/src/phones.rs` 的自有音节表，不能把其低覆盖率直接当作 v2 收益。

**测试与验收**

1. Covers AE1. 用强语境与无语境成对回放，只有前者可新增候选。
2. “行”“重”有多个候选读音时不猜首音。混合拉丁、未知字符、单汉字不走该通道。
3. “权力”和“权利”等普通同音词不能只凭发音获推荐。两处近音差异不匹配。

### U5. Spelling similarity

**目标与依赖** R4、R6、R8，依赖 U2。衡量 KTD4 相对已有距离算法的增益。

**文件** `v2/src/spelling.rs`、`v2/src/ranking.rs`、`v2/tests/spelling.rs` 及 U3 所列公共文件。距离测试外另用 U1 判断最终首选。

**做法** 按长度分桶，先测相同距离上限，再测试放宽到 2 的版本。验证集比较 0.65、0.75、0.85 三档最低相似度，按负例上限内正确数最多选择，同分优先更严格值。与原算法放宽到相同距离的对照分开报告，避免把放宽阈值记为库收益。

**测试与验收**

1. Covers AE3. 交换两字母在距离 2 下进入比较，等分弃答。
2. 一次插入或删除能与原算法对照。Go、Rust、嵌套在更长标识符里的词不能触发新通道。
3. 相似度临界值两侧行为稳定。中文、组合字素、大小写不同的已批准规则不被重写。

### U6. Exact scan parity

**目标与依赖** R5、R6、R8，依赖 U2。实现 KTD5 的可替换扫描器。

**文件** `v2/src/known_index.rs`、`v2/src/ranking.rs`、`v2/tests/index_parity.rs` 及 U3 所列公共文件。差分测试检查内部禁区，U7 验证整进程收益。

**做法** 逐词实现保留为参照。分别记录建表、扫描、边界检查和后续排序成本，依据词形数与总字节量选切换点。若全程耗时无稳定改善，正式版维持逐词实现。

**测试与验收**

1. Covers AE4. 空表、重复词形、前缀词及中文交叉词逐一比较。
2. 用 aa 在 aaa 内、不同模式共享终点、首次命中边界失败的样例核对同模式跳过语义。
3. 模拟建表失败后返回相同禁区。随机字素和规则顺序下两实现零差异。

### U7. Qualify and integrate

**目标与依赖** R1–R8，依赖 U3–U6 的实验结果。只将符合标准的组合接到正式入口。

**文件** `v2/src/commands.rs`、`v2/src/main.rs`、`v2/tests/enhanced_cli.rs`、`scripts/bench_term_suggestions.py`、`docs/reports/term-suggestions.md`。真实进程核对模式、只读和错误契约，不推断插件 UI 行为。

**做法**

1. 验证集比较无增强、四个单项、组合与逐一移除结果。拼写另与同距离自实现比较，若效果相同且无性能优势则省去依赖。对拟发布的每个非空开关子集分别验收，最多 15 组。若子集失败，收缩发布集合并重新验证，不公开未达标组合。冻结参数、输入清单、开关组合和环境。
2. 按调用约定接入候选发布构建。基于同一输入跑留出集和进程基准。报告各库新增正确、丢失正确、错误、弃答、资源增量及去留理由。
3. 只公开通过检查的选项。未通过项保留可复现实验入口，与正式构建隔离。若全部失败，保留原 CLI 与评估证据。

**测试与验收**

1. 逐行验证模式矩阵，包括资源不存在、数据库缺失、损坏和更新 schema。退化响应不泄露原文到 stderr。
2. Covers AE3. 对含前置变长替换的响应，按原文验证建议，直接套用到输出文本会错位的用例须被调用方示例识别。
3. 比较调用前后规则、证据、提交和 generation。另用隔离库测试人工确认成功、过期 revision、过期 generation 和冲突回滚。
4. 每种已发布组合都能关闭回到 U1。未编译选项返回参数错误，运行时不创建默认目录。

### U8. Release and rollback

**目标与依赖** R7、R8，依赖 U7。确保用户和自动化调用方可以识别、启用和撤回能力。

**文件** `README.md`、`docs/dependencies.md`、`docs/operations.md`、`docs/protocol-v2.md`、`v2/src/commands.rs`、`v2/tests/setup.rs`。同步检查 `.agents/skills/s2t-memory-setup/` 与 `.agents/skills/s2t-memory-analyze/` 下的 `SKILL.md`、`references/` 和 `evals/cases.json`。安装测试核对可发现性，人工确认约束另用技能场景验证。

**做法** 对齐 help、setup、实际编译能力、原因码和原文范围示例。发布说明列出已通过的平台、开关、预算和未入选库。撤回时先去掉单项开关，再验证全关，必要时恢复旧二进制，无需迁移或清库。

**测试与验收**

1. 默认构建和选配构建的帮助、setup 与实际接受选项一致。v1 安装示例不启用 v2。
2. 临时目录中的两套技能只用合成数据。分析全程只读，安装不越过已有确认要求。
3. 同一库切回旧版后规则、版本和原有精确结果保持一致。

---

## Verification Contract

| 范围 | 实施时的验证入口 | 判据 |
|---|---|---|
| 根工作区 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` | 全通过，根 lock 不新增四库依赖 |
| v2 | `cargo test --locked --manifest-path v2/Cargo.toml`，另测各单项、正式组合与全特性 | 独立 fmt、Clippy 同标准，功能关闭与 U1 一致 |
| 历史实验 | `cargo test --locked --manifest-path experiments/memory-suggest/Cargo.toml` | 原实验未被新依赖污染 |
| 原文定位 | U3、U6 的字素属性测试各 4096 例 | source 可完整回切，扫描器一致 |
| 性能 | `scripts/bench_cli.py` 作 v1 参照，新脚本测 v2 release | 通过 Success Criteria，记录超时与异常，不能删样 |
| 发布 | 默认、单项、正式组合的安装与回退演练 | U8 通过，未验证的平台明确列出 |

基准在 2 核 4 GiB Linux 实机和 macOS 分开记录。以 0、100、1000、10000 条活跃规则和短、中、长输入交错比较。固定 20、100、500 字素，覆盖无命中、重复命中、保护密集三类。每档三轮，每轮 100 个新进程，计入 SQLite、资源、索引和 JSON。逐轮报告首次耗时、P50、P95、峰值 RSS、二进制及资源体积。1000 条按最差一轮判断，10000 条用于定位扩展瓶颈。记录 CPU、系统、编译器、缓存条件、快照规模和实际词形数，不以微基准代替端到端结果。

---

## Definition of Done

- U1–U2 有可复现基线与共享保护测试。U3–U6 每库均有单项对照、失败样本分类和去留结论。
- U7 满足全部适用放行值，未过门槛的组合不发布。没有组合通过时明确记录“实验完成，正式增强未放行”。
- U8 交付文档、技能检查结果和回退证据。发布包清除废弃实现、临时日志、无用依赖和未授权资源。
