---
title: "S2T Memory P0 and P1 Learning, Inference and Correction - Plan"
type: feat
date: 2026-12-20
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# S2T Memory P0 and P1 Learning, Inference and Correction - Plan

## Goal Capsule

- **Objective** 用户少改几次重复的术语，遇到新说法能看到可信建议，改回原文后同一错误立即停止。
- **Means** 先用完整词对和人工证据控制精确替换，再单独评估未见说法的候选质量，见 KTD1–KTD7。
- **Authority** 用户确认的范围、仓库 AGENTS.md、`docs/protocol-v1.md` 与 `testdata/README.md` 约束实现。研究结果用来选择方法。版本以当前迁移和代码为准，基线为协议 1、schema 2、dynamic-v1。
- **Delivery** 一个 PR，U1–U6 交付 P0，U7–U9 交付 P1。实现者提交可复现报告，维护者决定发布。遵守仓库分支规则。
- **Stop** 如果需要保存原句、改变既有字段语义或让实验绕过精确匹配，停止对应路径。保护违规、数据损坏或回退失效阻断发布。

---

## Product Contract

### Summary

P0 让用户能查到一个词为什么学会、没生效或被暂停。P1 让用户用离线词典和已有别名找出新说法，并导出常用热词。所有验证使用合成数据。

### Problem Frame

把“麦克OS”改为“macOS”时，最小差异只有“麦克 → mac”。这条规则能改对原句，也能把“麦克风”改坏。只检查原句回放会漏掉后一个问题。

前期默认策略的探索性回放中，300 次模拟教学有 206 次只产生完整目标词对，17 次产生了其他组合，77 次没有候选。批准同一临时库中的全部候选后，215 句正确、70 句没变、15 句改错。该实验允许规则相互影响，需在 U1 重建基线。研究报告 11 的已知映射实验预先装入规则，测量的是匹配能力。两组数字不能直接相减。

### Key Decisions

- **推断先做影子评估。** Governs R7, R8. (session-settled: user-approved — chosen over immediate fuzzy replacement: finding a similar word does not show the user intended it.)
- **用 mock 验证流程和策略。** Governs R10. (session-settled: user-approved — chosen over collecting personal recordings: repeatable fixtures cover the workflow without exposing private text.)

### Requirements

**P0 · 记住和纠错**

- R1. 学习、特征提取、影子预测、纠正和推断都跳过受保护区间，同句其他文字仍可处理。
- R2. 从最终有效的 ASR 人工编辑提取完整词对，无法唯一界定时放弃学习，有完整边界但回放有额外命中时只送审。
- R3. 同一录音同一词对只算一票，单独统计出现次数、跨日、保留、明确撤销、竞争修改和无法判断的次数。
- R4. 当前版本唯一精确撤销立即暂停且不生成反向规则。自动规则遇明确竞争暂停，人工规则保留并提示冲突。
- R5. 用户显式启用 auto 后，仅允许通过类别评估和词对检查的规则自动生效。每次拒绝晋升都能查到原因。
- R6. 按正确术语查看别名、证据和状态，按风险和审核价值排序。允许一次批准明确选中的多个别名，各自保留版本和否决权。

**P1 · 推断和复用**

- R7. 对陌生写法提供最多三个带位置、来源和理由的候选，支持英文变体、中文别名近音、跨语言音素及当前上下文消歧。没有足够证据时允许返回空集。
- R8. 用户可离线安装、禁用、启用和移除有来源的词典包。词典和推断只能建议，用户明确确认后才能通过既有管理流程创建精确规则。
- R9. 按需导出已确认的个人目标词供 ASR 使用，去重且不包含错误写法、计数或历史。

**验证与兼容**

- R10. 用固定种子 mock 数据分别验证教学、推断和纠错，公布分子、分母、不确定性、失败样例及策略对照。
- R11. 保持协议 v1、离线、隐私、单事务、可恢复迁移和只读纠正失败返回原文的约定。
- R12. 每个改变 CLI 对外行为的单元都要在同一变更中适配受影响的 skill、示例和行为用例。两套 skill 都要检查，无需改动时在验证记录中说明理由。

### Acceptance Examples

| ID | 输入或动作 | 可观察结果 | 关联 |
|---|---|---|---|
| AE1 | 教“麦克OS → macOS”后批准 | 再次命中完整词，“麦克风”不变 | R2 |
| AE2 | 同一句含普通“派森”和行内命令 `$ 派森` | 只允许改前者，后者也不贡献票数 | R1 |
| AE3 | 一次录音改三处，再重发同一请求 | 一票、三次出现，重发返回 duplicate | R3 |
| AE4 | 自动应用后连续保留十次，再精确改回一次 | 人工票数不变，下一次纠正不再应用 | R3, R4 |
| AE5 | 只观察到一例冲突 | 该类别无法开通，解释显示样本与冲突数 | R5 |
| AE6 | 已确认“牛维姆”，首次遇到“纽维姆” | 实验可提示 Neovim，正式输出不变 | R7 |
| AE7 | 候选 Cloud → Claude 遇到 Google Cloud | 推断放弃该候选 | R7 |
| AE8 | 移除含 Neovim 的包 | 用户已确认的独立别名仍可用 | R6, R8 |

### Success Criteria

下表为建议的工程目标。先固定口径再测量。安全和兼容是硬条件，质量目标未达时列出差距，保持相应能力在实验范围内。不能通过删除失败样本或降低保护要求达标。

| 指标 | 统计口径 | 目标 |
|---|---|---|
| 完整提取 | 只生成标注完整词对的教学句 / 300 | ≥90% |
| 批准后回放 | 全量批准后完全等于预期的句子 / 300 | ≥90% |
| 错改 | 回放中既非原文又非预期 / 300 | ≤1% |
| 保护 | 受保护样本被改、学习或产生建议的条数 / 50 | 0，另测混合句 |
| 负例误纠 | 自动输出改动的负例 / 300，按策略分列 | ≤1%，已通过的精确反例零新增误改 |
| 新说法召回 | 未见错误形式中目标和范围同时进入前三 / 150，弃答计漏召 | ≥70%，只评价建议 |
| 歧义 | 无上下文正确弃答 / 30，有上下文首选正确 / 20 | 前者 30/30，后者报告与无上下文策略的差值 |
| 进程延迟 | 1000 条 active，release 版 correct 端到端 P95 | ≤50 ms |

### Scope Boundaries

不涉及 S2T.nvim、联网、常驻服务、AI 分类、分词、向量检索、真实录音或 ASR 模型接入。拼音和音素留在独立研究工具，v1 不引入新的发音依赖。默认不自动启用任何新策略。

不建立大词典常驻索引。若独立工具冷启动实测妨碍使用，再评估索引方案。更换词典不回写个人记忆。

#### Deferred to Follow-Up Work

将推断结果直接用于自动替换需要单独的后续版本决策。模拟数据能检验逻辑，无法估算个人真实误改风险。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **先保护再提取。** 核心库对编辑前后分别生成 UTF-8 半开区间，跨行识别围栏，行内识别代码、命令、URL、邮箱、路径、参数和疑似密钥。扩展后重新检查两侧交集，插入和删除检查邻接语境。保留数字、否定词、长度和单字限制。已应用引用的撤销校验独立执行，保护只阻止新增证据。依据为研究 05 的 Latin 分组绕过与 13 的 F047、F052。
- KTD2. **完整边界优先于最短差异。** 保留 Myers 原始差异和双向重建。仅合并连续标识符、对齐的共享 ASCII 前后缀或能整体归一化的相邻英文片段。遇标点、跨行、其他编辑或多个可行边界就停止。使用同一匹配器在原文模拟单条候选，按原始字节位置逐个对照被认领的编辑，允许其他独立编辑存在。新增短语和无法归入原类别的安全候选先走人工送审，不扩展旧观察表枚举。参考研究 05 的 Yap 短语案例和过度学习反例。
- KTD3. **有效反馈来自 learn。** correct 保持只读，只能统计带有效 applied 的已提交使用。按规则 ID、revision、来源、目标、显示区间和出现标识去重校验。每处只归入撤销、明确改成第三词、原样保留、未知中的一类。删除整句、重复对齐不清、后段推翻归未知，过期引用排除。精确撤销优先。保留只展示，永不增加人工票。竞争归因于原 source，禁止把自动输出当成新的人工来源。
- KTD4. **以事件前的证据预测。** 沿用 `repository.rs` 的 learn_experiment 顺序，先用事务内旧快照预测并评分，再写本次观察和暂停，最后按更新后的词对证据检查晋升。类别资格取本事件前的窗口，当前明确冲突仍有否决权。以往 `experiment.rs` 的 has_decided_samples 把冲突也算可判定，不能单独代表可靠性。
- KTD5. **版本隔离。** 追加 schema 3，按规则版本和 UTC 日保存反馈计数，按策略版本、日、类别保存独立录音结果。复用既有 observations、competitions 和 daily_stats，不从出现次数推算独立样本。新特征版本隔离旧票，旧策略历史单列。旧自动规则沿用策略变更时按版本退回 pending 的路径，人工批准不降级。已存在的可疑短规则只能提示复核，缺少原句时不自动补全。
- KTD6. **隔离推断。** 参考研究 09、11、12 新建独立 Cargo 工程 `experiments/memory-suggest/`，自带工作区声明和锁文件，新增本地建议和回放入口，生产工作区不依赖它。只读适配器复用 storage 一致快照和 core 保护逻辑，不另写 SQLite 查询。禁止词对和暂停来源先过滤，已命中 active 的范围由精确引擎独占。其余按已确认别名、个人目标、启用词典分层，同层按规范化匹配、受限编辑距离、音近和上下文证据排序。合并同目标，最高两项过近或多义无依据就弃答。阈值只在验证集选定。Governs R7, R8. (session-settled: user-approved — chosen over immediate fuzzy replacement: ambiguous matches can damage valid text.)
- KTD7. **分别验证记忆和迁移能力。** 按研究 11、13 的切片规格在 `testdata/learning/mock/` 新建词表、分组清单和校验清单。历史研究数据和原型目前未随仓库提供。教学回放与未见测试使用不同临时库，后者只预载 splits 允许的映射。调参仅使用 validation 的 300 条，锁定后一次性评估 700 条，记录已公开测试集被反复查看的局限。Governs R10. (session-settled: user-approved — chosen over personal data collection: mock events make every transition repeatable.)

### Statistical Policy

**建议实验策略 dynamic-v2。** 这里的门槛是可验证的初值，尚未校准。策略改变必须换版本。保留固定 1、2、3 票及 dynamic-v1 作为离线对照。

- 按现有 30 天窗口、类别、策略汇总。每条录音每类最多一次判定，有冲突优先，其次一致，其余未知。已应用、受保护、被推翻的预测单列排除。无预测的录音只计覆盖率分母。
- 设一致为 C、冲突为 D、未知为 U。可判定数 n=C+D。一致率 C/n，未知率 U/(n+U)，覆盖率为有预测录音数除以有效录音数。明确负反馈率为撤销与竞争次数之和除以可归因的保留、撤销和竞争总次数。零分母返回 null，展示样本数。
- 同时报告比例的双侧 95% Wilson 区间，按 [NIST 比例区间说明](https://www.itl.nist.gov/div898/handbook/prc/section2/prc241.htm) 取 z=1.96。类别放行初值为 n≥20、一致率下界≥80%、未知率≤50%。20/20 下界约 83.9%，19/20 约 76.4%。这些是可判定编辑的一致性，存在选择偏差，同一人跨次录音也可能相关。
- 至少一类合格才允许用户确认新版本 auto。每次晋升重新检查本类。资格过期只停止新晋升，现有规则仍受 R4 约束。新建规则本批不晋升。大小写与分隔符至少 2 票、1 天，中英术语与英文近形至少 3 票、2 天且目标有技术特征或经人工确认。中文同音、短语待审、普通歧义词始终人工处理。
- 示例：某类别已有 20 次一致、5 次未知，未知率 20%。用户当天说三遍同一词只得一票。后两天各教一次才满足三票条件。若第三天出现另一个目标，竞争否决优先。样本稀少时仍可人工批准。
### High-Level Technical Design

**组件边界和请求时序**

```mermaid
flowchart TB
  CLI[生产 CLI] --> Store[storage]
  Store --> Core[core]
  Store --> DB[(本地 SQLite)]
  Lab[独立实验工具] -->|只读快照| Store
  Lab --> Core
  Lab --> Pack[本地词典包]
```

```mermaid
sequenceDiagram
  participant C as 调用方
  participant M as Memory
  participant D as SQLite
  C->>M: correct 原文
  M->>D: 同一快照读取规则和代次
  M-->>C: 展示文本和 applied
  C->>M: learn 最终编辑和引用
  M->>D: 写事务内去重、评估、更新
  D-->>M: 提交或完整回滚
  M-->>C: 计数或稳定错误码
```

**规则生命周期和晋升判断**

```mermaid
stateDiagram-v2
  [*] --> pending: 人工编辑
  pending --> active: 批准或合格晋升
  pending --> rejected: 拒绝
  active --> paused: 撤销或自动规则竞争
  active --> disabled: 禁用
  active --> pending: 退出对应自动策略
  paused --> active: 人工重新批准
```

```mermaid
flowchart TB
  A{保护或边界不明} -->|是| B[跳过]
  A -->|否| C{回放和类别合格}
  C -->|否| D[仅审核]
  C -->|是| E{版本和票数符合}
  E -->|否| D
  E -->|是| F{存在竞争或人为否决}
  F -->|是| G[维持否决或暂停]
  F -->|否| H[允许晋升]
```

**提取数据流和命令边界**

```mermaid
flowchart LR
  A[原始差异] --> B[认领编辑]
  B --> C[扩展边界]
  C --> D[检查保护]
  D --> E[单规则回放]
  E --> F[证据分类]
```

| 入口或模式 | 输入 | 输出 | 写入 |
|---|---|---|---|
| analyze | 修改前后和引用 | 决策与范围 | 无 |
| correct / observe | 原文 | 精确替换 / 原文 | 无 |
| learn / legacy | 终态事件 | 候选、暂停计数 | 规则和反馈，无策略票 |
| learn / shadow | 同上 | 计数，影子统计由 evaluate 查询 | 观察、待审和反馈 |
| learn / auto | 同上 | 同上及合格晋升 | 同事务内变更 |
| 实验 suggest | 原文、可选本地包 | UTF-8 范围、候选、理由、弃答原因 | 无 |
| 实验 replay | 合成清单 | 按策略和切片汇总 | 仅临时目录和合成报告 |

### Alternatives and Risks

- 直接把每条别名迁到新术语主表会改变同源唯一和删除逻辑。按 target 精确分组即可实现 R6。
- 直接用自动保留次数训练会放大旧错误，按 KTD3 隔离。只用原句回放无法排除短词误伤，U3 必须配对反例。
- 研究 12 的加权音素 BK-tree 检查有 800/3780 次与穷举不一致。小词表先穷举作基准，任何剪枝都要证明与基准一致。
- 样本偏少可能长期无法自动晋升。审核优先展示缺少哪类证据，禁止后台偷偷放宽阈值。

---

## Implementation Units

### CLI and skill compatibility

R12 随各单元验收，U9 汇总结果。以仓库内 `.agents/skills/` 为维护源。以下文件属于对应单元的变更范围。

- **安装与升级** 更新 `.agents/skills/s2t-memory-setup/SKILL.md`、`.agents/skills/s2t-memory-setup/evals/cases.json` 和 `crates/memory-cli/src/commands.rs` 中的帮助、setup JSON 与验证示例。
- **只读分析** 更新 `.agents/skills/s2t-memory-analyze/SKILL.md`、`.agents/skills/s2t-memory-analyze/references/report.md`、`.agents/skills/s2t-memory-analyze/references/sample-draft.json` 和 `.agents/skills/s2t-memory-analyze/evals/cases.json` 中受影响的内容。
- **验证** 在 `crates/memory-cli/tests/cli.rs` 覆盖真实命令、JSON 字段和退出码，再逐条核对行为用例的触发语、所选命令和解释。进程测试无法单独证明 skill 会选对命令。

| 单元 | 同步检查 | Mock 验收 |
|---|---|---|
| U2–U3 | 分析报告中的保护、跳过及只送审原因 | 路径改大小写没有产生票数，不能从全局统计推断单词历史 |
| U4 | 两套 skill 的版本检查、升级备份、回滚和反馈字段 | 新旧二进制与库版本不匹配时给出准确提示，分析不触发迁移 |
| U5 | 安装示例的策略版本、分析报告的分母和类别资格 | 纯冲突、未知和空样本均不建议直接启用 auto，旧版缺失字段显示不可用 |
| U6 | 分组审核与批量批准的权限边界 | 默认隐藏词形，分析只解释审核原因，不执行批准 |
| U7–U8 | 热词导出与独立实验工具的可用范围 | 生产 CLI 没有实验命令时不调用它，分析不写文件或安装词典 |
| U9 | 发布说明和两套 skill 行为用例 | 报告列明适配文件、验证结果及未受影响的依据 |

### U1. Mock replay baseline

- **Goal** 固定可重放的教学基线。**Requirements** R10, R11。**Dependencies** 无。
- **Files** 新增 `scripts/generate_mock.py`、`testdata/learning/mock/{terms,splits,manifest}.json`、`scripts/replay_memory.py`、`testdata/learning/feedback.json`、`crates/memory-cli/tests/replay.rs`。
- **Approach** 按 KTD7 用种子 20261220、100 个手工核对的技术词和独立语境模板构造 150 已知、150 未见、300 负例、50 歧义和 50 保护样本。另生成 120 正、120 负、40 歧义和 20 保护作验证集。生成时检查重复和交叉泄漏。先在改动前的 CLI 上复现探索性实验的流程，再为每例建空库做独立回放。沿用 CLI 测试的临时目录、固定时钟、代次和合成事件。记录种子、提交、策略、失败 ID、预期与实际分类。进程测试能验证协议与存储，不能证明真实语音分布。
- **Test scenarios**
  1. 缺少数据或校验失败时停止评分，明确指出缺失文件。
  2. 固定种子两次运行得到相同计数，随机规则 ID 不参与比较。
  3. 同一词对重复或出现同源冲突时记录冲突，禁止静默覆盖。
- **Verification** 分别列出提取、批准、改对、没改、改错数量，以同一新清单的改动前结果为基线，旧数据只作历史参考。

### U2. Protected spans

- **Goal** 消除分组绕过和整行误伤。**Requirements** R1, R11。**Dependencies** U1。
- **Files** 新增 `crates/memory-core/src/protection.rs`，修改 `crates/memory-core/src/{lib,boundary,learning,matching,features}.rs`、`crates/memory-core/tests/{learning,matching,features}.rs`、`testdata/golden/cases.json`。
- **Approach** 依 KTD1 在所有候选分支之前计算区间，影子预测复用相同判定。核心测试检查字节和分类，存储零票由 U4 验证。
- **Test scenarios**
  1. Covers AE2. 行内命令旁的自然语言仍可替换。
  2. 路径内 harness.git 改大小写只返回保护原因，前后任一侧有路径都阻止学习。
  3. 多行围栏、未闭合围栏、邮箱及模拟参数内部均不改。
  4. emoji 和组合字符相邻时保护范围仍可按 UTF-8 切片。
- **Verification** 保护切片达标，原始差异归属和重建不变。

### U3. Whole-term extraction

- **Goal** 学到能独立使用的词对。**Requirements** R1, R2。**Dependencies** U2。
- **Files** `crates/memory-core/src/{learning,matching,model,features}.rs`、`crates/memory-core/tests/{learning,golden,roundtrip,sequences}.rs`、`testdata/golden/cases.json`。
- **Approach** 按 KTD2 记录扩展范围、对应 change_ids 和只送审原因。复用 exact 的边界及非递归替换。核心测试证明候选正确性，跨录音效果交由 U1。
- **Test scenarios**
  1. Covers AE1. 同时验证“欧朋AI”和“欧朋浏览器”。
  2. Sublime Text 大小写合并为一对，同句另一处无关修改独立归属。
  3. 重复来源只有一处被编辑时，回放的额外命中阻止自动晋升。
  4. 无唯一边界、单字、纯删除及长改写保留跳过原因。
- **Verification** 人工审核 golden 差异，U1 报告标出每个新增完整词对和丢失的正确样本。

### U4. Transactional feedback

- **Goal** 支持可撤销、可清理的使用统计。**Requirements** R3, R4, R11。**Dependencies** U3。
- **Files** 新增 `crates/memory-storage/migrations/0003_feedback.sql`，修改 `crates/memory-storage/src/{migration,repository,experiment,db}.rs`、`crates/memory-cli/src/commands.rs`、`crates/memory-storage/tests/{storage,shadow}.rs`、`crates/memory-cli/tests/cli.rs`。
- **Approach** KTD3、KTD5。两条 learn 路径共享反馈归因，先校验和去重再写入。规则变更前记录旧 revision。删除级联清除规则反馈，clear 清空新表并轮换代次。沿用 30 天统计清理。数据库测试覆盖故障回滚，CLI 测试覆盖版本与隐私。
- **Test scenarios**
  1. Covers AE3. 同批多段、重复 event 或 utterance 不增加额外票。
  2. Covers AE4. 撤销只暂停一次，旧 revision 重放不暂停新版本。
  3. 同一目标被改成第三词，自动规则暂停，人工规则提示竞争，均无反向学习。
  4. 保护、润色推翻、过期代次与事务末尾注入失败均无新增正票。
  5. 空库、schema 1 和 2 升级成功，失败恢复旧版本，备份 0600。新版或损坏库仍原样返回。
  6. 清理到期数据与 clear 后统计不残留，导出和错误输出无正文。
- **Verification** 数据、统计和规则状态一起提交或回滚。版本显示和迁移版本相符。

### U5. Category evaluation

- **Goal** 让用户看到哪些类别有足够证据。**Requirements** R3–R5, R10。**Dependencies** U4。
- **Files** `crates/memory-core/src/{features,policy}.rs`、`crates/memory-storage/src/{experiment,repository}.rs`、`crates/memory-cli/src/commands.rs`、`crates/memory-core/tests/policy.rs`、`crates/memory-storage/tests/shadow.rs`、`crates/memory-cli/tests/cli.rs`。
- **Approach** 由核心库统一计算 Statistical Policy，存储层按 KTD4 传入统计。evaluate、stats、explain 增量返回资格、分母、区间、阻断原因。用独立字段保留旧计数口径。数学测试验证边界，事务测试验证触发顺序。
- **Test scenarios**
  1. Covers AE5. 空集、纯未知、纯冲突均不可开通。
  2. 校验 19/20、20/20 和未知率刚好超过门槛的差异，分母为零无 NaN。
  3. 类别 A 合格不放开 B，当前事件不能为自己的预测提供历史。
  4. 跨日达标遇同批竞争、拒绝或暂停时均不晋升。
  5. 版本升级、退出 auto 和资格过期分别检查降级范围，人工规则不变。
- **Verification** 用手算小序列对照每次决策，旧固定策略仍可比较。

### U6. Term review

- **Goal** 让用户按术语审核别名。**Requirements** R4–R6, R11。**Dependencies** U5。
- **Files** `crates/memory-storage/src/{experiment,repository,lib}.rs`、`crates/memory-cli/src/{commands,protocol}.rs`、`crates/memory-storage/tests/storage.rs`、`crates/memory-cli/tests/cli.rs`。
- **Approach** 在 review 增加显式分组选项，默认输出和顺序不变。暂停与冲突在前，其余按独立票、天数降序及稳定 ID 排序。批量操作提交所选 ID 和预期 revision，复用现有冲突确认规则。存储测试覆盖并发，进程测试覆盖旧 JSON。
- **Test scenarios**
  1. 同目标三个别名只批准两个，第三个不变。
  2. 任一版本过期、同批同源不同目标或未确认冲突时整批回滚。
  3. 默认统计隐藏词形，显式审核可看到原词、目标和理由。
- **Verification** 分组不改变规则主键、状态独立性及同源唯一性。

### U7. Hotwords and dictionary packs

- **Goal** 支持个人热词导出和独立词典生命周期。**Requirements** R6, R8, R9, R11。**Dependencies** U6。
- **Files** `crates/memory-cli/src/commands.rs`、`crates/memory-storage/src/repository.rs`、`crates/memory-cli/tests/cli.rs`。新建 `experiments/memory-suggest/{Cargo.toml,Cargo.lock,src/main.rs,src/packs.rs,tests/packs.rs}`。
- **Approach** 生产端新增显式热词文件导出，使用已人工确认且 active 的目标，按独立票、最近使用、词形排序。实验工具从本地 JSON 包读取名称、版本、来源、许可、术语、别名和保护短语，在独立目录全量验证后原子切换。包目录权限 0700，文件 0600，拒绝越界路径和符号链接，安装失败不输出条目正文。借鉴研究 06、07、10 的格式和来源约束。文件测试不评价 ASR 解码效果。
- **Test scenarios**
  1. Covers AE8. 禁用和卸载不影响个人库，clear 不删除外部包。
  2. 同目标多别名导出一行，排除暂停、未确认、含换行的目标，文件权限 0600。
  3. 非法包名、缺失许可、损坏条目或覆盖失败保留上一版。
- **Verification** 使用自制词典完成安装到移除全过程，常规 memory export 保持原格式。

### U8. Suggest-only inference

- **Goal** 给新写法提供可解释的候选。**Requirements** R1, R7, R8, R11。**Dependencies** U2, U7。
- **Files** `crates/memory-storage/src/{repository,lib}.rs`、`crates/memory-storage/tests/storage.rs`。在 `experiments/memory-suggest/` 下更新清单、锁文件和 `src/main.rs`，新增 `src/{pipeline,lexicon,phones}.rs`、`tests/poc.rs`。
- **Approach** KTD6。按研究 03、09 的发音表示，用自制音节表和技术词发音表验证跨语言距离，未覆盖词标记缺失。新增依赖先按 `docs/dependencies.md` 审核。提取独立只读快照，拒绝和禁用按词对过滤，暂停按来源过滤。并列评估格式变体、相邻换位与单字符增删改、已知中文别名音节、英文发音回退。先排除保护短语，再按完整上下文线索排序。只用输入内存，建议无 applied。确认走原有 memory add 或 approve，重新检查冲突。实验进程测试不能替代生产纠正回归。
- **Test scenarios**
  1. Covers AE6. 分别关闭别名与音素，标明候选来源变化。
  2. Covers AE7. Google/Go、rust/Rust、人物/任务无可靠上下文时弃答。
  3. Neovmi、neo vim 找到 Neovim，多个相同得分目标不强选。
  4. 无词典或发音缺失仍可用其余通道，个人快照不可读时拒绝建议以免跳过否决。
  5. 同一请求前后数据库内容一致，生产 correct 无实验结果和依赖。
- **Verification** 用穷举参考检查候选范围、稳定排序和去重。报告各通道对召回与误推荐的影响。

### U9. Evaluation and release evidence

- **Goal** 交付可复算的 P0/P1 对照报告。**Requirements** R1–R12。**Dependencies** U1–U8。
- **Files** `scripts/replay_memory.py`、新增 `scripts/test_replay_memory.py`、`docs/reports/memory-mock-evaluation.md`，更新 `README.md`、`docs/{protocol-v1,operations,dependencies}.md`、`REPORT.md`。
- **Approach** KTD7。按事件时间推进独立临时库。新策略在独立校准序列中先积累类别证据，校准数据不含未见测试映射。另保留空库冷启动对照，明确列出未开启 auto 的策略。在相同模拟用户意图下，为每种策略重新生成展示文本和 applied。比较不纠正、预载精确映射、legacy、固定阈值、动态策略和逐通道推断。离线影子预测与实际执行分列。脚本测试验证分母，端到端结果验证真实 CLI。
- **Test scenarios**
  1. 在未见词典中故意插入测试映射，泄漏检查必须失败。
  2. 构造总是弃答的策略，误改为零但召回为零，精确率无分母。
  3. 正例改错、负例误推荐、用户撤销分别计数。相同数据重跑得到一致报告。
- **Verification** 报告附配置、数据校验值、按类别结果和可复现失败 ID，文档清楚区分生产与实验入口。

---

## Verification Contract

- R12 按上述矩阵比对新二进制的 `--version`、`--help`、`setup` 及受影响命令的实际输出。使用临时 HOME、独立数据目录和模拟安装目标，禁止直接执行用例中的全局安装或删除命令。验证分析前后数据库未变，启用 auto 仍需用户明确确认策略版本。
- 每轮执行仓库规范的 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`。核心修改追加 `PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip` 和 golden 人工复核。独立研究工程按自身清单另跑锁定测试。
- 按 `scripts/bench_cli.py` 的 release 流程记录平台、工具链、进程 P50/P95 和超时。实验建议的冷启动和查询分开计时，禁止混入生产延迟。
- U1、U9 只使用合成数据和真实临时 SQLite。验证集调参后冻结版本、词典和阈值。对照组共享事件顺序和随机种子。按词对排除未见泄漏，标明同目标跨组共享。报告每项比例的计数与区间，另按目标词汇总，避免同一词大量重复主导结论。
- 分开公布首选精确率、Top-3 召回、弃答率、负例出现建议的比例、负例实际改写率、首次生效前的人工修改次数和撤销后的再次误改数。推断未改动正文不能拿来声称建议零风险。

---

## Definition of Done

- 每项 CLI 变更均有 R12 验证记录。两套 skill 的相关用例通过，未适配的命令、字段或版本示例阻断该单元验收。
- 每个 U 的验证结果可追溯到测试和报告，硬条件全部通过。未达到的质量目标明确列出差值、原因和受限能力，不能标成达标。
- 在新库和升级库均能完成教学、审核、自动应用、撤销、重启和清空。过期引用无效，恢复备份的步骤经过临时库演练。
- 独立工具可用自制包演示推断，默认路径不读取包。移除实验工具后生产 CLI 仍可工作。
- 删除弃用实现和临时数据库。报告不含真实文本、录音、令牌或私有标识。

---

## Appendix

### Sources and Research

研究文件均位于 `docs/research/asr-correction/`。对第三方项目的判断以仓库调研记录为限。

| 依据 | 用途 |
|---|---|
| 01、02 架构与项目对照 | 区分生产精确规则和候选召回 |
| 03、04、05 的 asr-hotword、Veery、Yap、dsh-voice-personal 案例 | U2、U3、U8 的保护与歧义反例 |
| 06、07、10 外部词典、ASR 热词和数据来源 | U7 限定本地文件与自制测试包 |
| 09、12 Rust 检索与延迟 | U8 先验证正确性，再评估索引 |
| 11、13 合成实验与失败样例 | U1、U9 分离已知映射、未见、负例和保护集 |
| `crates/memory-storage/tests/shadow.rs` 与 `testdata/learning/sequences.json` | U4、U5 保留旧状态机回归 |
