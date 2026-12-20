---
title: "S2T Memory v2 Adaptive Learning P0 and P1 - Plan"
type: feat
date: 2026-12-20
deepened: 2026-12-20
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# S2T Memory v2 Adaptive Learning P0 and P1 - Plan

## Goal Capsule

- **Objective** 用户照常修改转写，就能发现系统学到了哪些个人术语、为什么有些词还没生效，以及提前纠正会带来多少明确冲突。
- **Means** 用独立录音证据比较四种学习策略，通过 CLI 和分析 Skill 解释结果，见 KTD1–KTD6。
- **Authority** 用户确认的范围与仓库隐私约束优先。产品行为以 R 编号为准，机制以 KTD 为准。保留 `docs/protocol-v1.md` 的既有调用语义。
- **Delivery** 本仓库一份变更，按 U1–U8 验收。Codex 负责合成样本、Rust、文档和项目 Skill 的创建与验证。发布由维护者决定，执行遵循 `AGENTS.md`。
- **Stop conditions** 无法验证备份恢复或插件握手时，停止真实库升级。评估无法区分用户反馈与系统输出时，保持自动生效关闭。

---

## Product Contract

### Summary

P0 用合成事件和日常修改评估规则生成时机。P1 扩展技术词识别，按风险决定何时送审，并提供可关闭的自动生效能力。用户可直接询问 Codex 最近漏学了什么。

### Problem Frame

目前合格修改一次就送审，英文近形词却可能每次都被跳过。用户既看不到反复遗漏的词，也没有现成标注集来判断一次或多次学习的代价。只统计已生成的规则会系统性遗漏这些失败。

### Key Decisions

- **用日常编辑积累证据** (session-settled: user-approved — chosen over manual dataset preparation: no extra recording or labeling work). Governs R1, R2.
- **先模拟再启用** (session-settled: user-approved — chosen over immediate automatic activation: compare conflicts before changing displayed text). Governs R3, R6.
- **实时精确匹配** (session-settled: user-approved — chosen over fuzzy runtime replacement: limit unintended edits). Governs R5, R7.
- **由 Codex 交付分析 Skill** (session-settled: user-approved — chosen over an agent on every correction: preserve offline operation). Governs R8, R9.

### Requirements

**P0 数据与评估**

- R1. 合成事件序列由项目提供，覆盖重复、竞争、否定反馈和无修改场景。测试库不得引入真实转写。
- R2. 从成功终态的 ASR 人工编辑提取观察，同一录音同一词对只贡献一票，另记出现次数。润色、被推翻的修改和受保护内容不得成为正证据。
- R3. 在相同输入上比较 1、2、3 次及动态策略。模拟不改变展示、审批或实际规则。
- R4. 用户能查询学习统计、观察列表、策略比较和单词解释，区分证据不足、冲突、跳过与无记录。

**P1 学习与控制**

- R5. 学习阶段识别英文近形技术词及基础中文同音特征，保留原始词形。相似度本身不能授权替换。
- R6. 新策略默认仅模拟自动生效。显式启用后才允许合格词对自动进入 active，且必须能撤回自动生效的影响。
- R7. 既有人工批准规则继续精确应用。明确撤销暂停当前版本，拒绝、禁用和暂停优先于统计结果。
- R8. 运行时保持本地离线。保留协议 v1、字节范围、只读纠正与原文降级语义。观察数据遵守现有清理、导出和敏感内容限制。

**Skill**

- R9. 交付可发现的 `s2t-memory-analyze`，能生成合成案例、分析跳过原因和疑似漏学、比较阈值并提出建议。分析路径只读，用户无需自行编写或安装脚本。

### Acceptance Examples

- AE1. Covers R2, R3, R5. 前置条件为另一条人工批准规则已确认目标 Cmux。第一次录音两处 Cmax 都改成 Cmux，得到一票、两次出现、零次预测。第二次独立录音再改时，仅一次策略能基于历史命中。
- AE2. Covers R3, R6. 沿用 AE1 前置条件。前三次都改成 Cmux，第四次同位置改成 CMake。已有预测记冲突，即使新目标不符合技术词筛选也要阻止自动晋升。
- AE3. Covers R4, R9. 询问“为什么 Tmax 没学会”时，能区分有一票尚差一票与根本无保留记录。不得从全局跳过统计猜测某个词的历史。

### Success Criteria

合成序列的逐事件预测、状态和解释全部符合预期。空库也能完成演示。真实用户无需提供样本即可启动实验。没有真实观测时，报告明确写出样本不足。1000 条 active 规则的进程级纠正 P95 保持在 50 ms 以内。

### Scope Boundaries

不读取旧 ASR 历史，不持久化整句、上下文、音频或提示词。没有逐条标签时无法估算全量真实召回率。暂不引入后台服务、向量检索或在线分类，只有出现离线流程无法满足的具体需求才重评。

#### Deferred to Follow-Up Work

完整术语别名库、跨别名合票、英文发音词典及运行时模糊纠正留待独立评估。外部 S2T.nvim 仓库的兼容发布由其维护者协调，见 U8。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **独立观察表**。R1, R2。保留原有依赖规则 ID 的 evidence。新增 observations 按 personal 范围、原词、目标、录音去重，保存类别、出现次数、接收时间和特征版本。用接收时刻的 UTC 日期统计跨天，滚动 30 天，不回填旧 evidence。 (session-settled: user-approved — chosen over creating a rule per edit: retain weak signals separately).
- KTD2. **先预测再更新**。R3, R6。按数据库提交顺序，在同一 learn 写事务内读取此前未过期证据，对所有阶段共享同一份旧快照。用原有匹配器在 ASR before 上找可纠正位置。只比较未被 applied 覆盖且位置可对齐的区间。 (session-settled: user-approved — chosen over scoring after learning: avoid using the answer as evidence).
- KTD3. **归因到具体位置**。先对修改两侧执行保护检查，任一侧受保护时仅记排除计数。坐标依据 before 的 display_bytes，不用替换前的 source_bytes。原始字节区间唯一对应一次人工替换时，目标相同记一致，不同记冲突。用户未改或无法对齐记未知。已应用、保护区、后续推翻分别计排除。存在 applied 且坐标校验失败时排除该段。只统计收到的终态，不能推断未提交的录音。
- KTD4. **独立的 v2 特征提取**。R5, R7。复用 learning.rs 的保护、扩边及唯一归因，保留 v1 analyze 输出。仅在实验策略下为安全词对补充特征。英文按完整 ASCII 标识符计算大小写归一后的编辑距离。中文按连续汉字逐字比较无声调音节，多音或缺失标未知。 (session-settled: user-approved — chosen over changing the matcher: keep ambiguity out of live correction).
- KTD5. **分开记录自动来源**。保留 rules 的 origin 和状态枚举。单独关联自动晋升的 rule_id、revision、策略版本。人工确认自动规则时须明确执行确认操作，更新 revision 并解除自动归属。编辑、禁用和暂停同时解除自动归属。人工确认目标仅认可手工添加或明确批准的 active，迁移时无法判断的历史记录按未确认处理。关闭自动模式时，仅把版本仍匹配的自动 active 退回 pending，递增 revision。保持现有唯一 active 索引。
- KTD6. **按日汇总和只读查询**。R8, R9。按日期、策略版本、类别、结果累计，不保存逐句预测。跳过原因只存计数。Skill 通过受限参数调用 CLI，默认只读汇总。 (session-settled: user-approved — chosen over live agent classification: analysis remains optional).
- KTD7. **显式升级 schema 2**。沿用 migration.rs 逐版本事务和 db.rs 备份流程。观察、统计、规则和提交标记共用 learn 的立即写事务，避免双库部分提交。写锁竞争须覆盖失败重试，参见 [SQLite 事务说明](https://www.sqlite.org/lang_transaction.html)。旧插件的版本限制见 `docs/protocol-v1.md` 末节。

### High-Level Technical Design

**组件与数据流**

```mermaid
flowchart TB
  A[S2T.nvim] --> B[CLI learn]
  B --> C[Storage transaction]
  C --> D[Core analysis and policy]
  D --> C
  C --> E[(SQLite)]
  F[Analysis Skill] --> G[Read-only CLI]
  G --> E
  H[CLI correct] --> I[Active snapshot]
  I --> E
```

**录音事务顺序**

```mermaid
sequenceDiagram
  participant L as learn
  participant S as Storage
  participant C as Core
  L->>S: Validate generation, time and dedupe
  S->>C: Prior evidence and ASR before
  C-->>S: Four predictions
  S->>C: Align human edits and applied ranges
  C-->>S: Outcomes and observations
  S->>S: Resolve vetoes, update rules and counters
  S-->>L: Commit once or roll back
```

**状态与否决条件**

```mermaid
flowchart TB
  A[Safe observation] --> B{Suppressed or paused?}
  B -->|yes| C[Keep decision]
  B -->|no| D{Review threshold met?}
  D -->|no| E[Observe only]
  D -->|yes| F[Pending]
  F -->|approval| G[Active]
  F -->|eligible and auto enabled| G
  F -->|reject| H[Rejected]
  G -->|exact revert| I[Paused]
  G -->|disable| J[Disabled]
  G -->|auto switched off for auto rule| F
```

**实验策略起点**。以下数字是可验证的实验参数。固定策略只改变所需票数，不用跨天门槛。四种策略共用硬性否决。动态策略使用下表，独立天数只约束自动生效。

| 类型 | 入观察条件 | 送审票数 | 动态生效票数 | 天数 |
|---|---|---:|---:|---:|
| 大小写或分隔符规范 | 现有规范化分类 | 1 | 2 | 1 |
| 中文到拉丁术语 | 现有术语候选 | 1 | 3 | 2 |
| 英文近形词 | 等长、至少四字符、距离 1 | 2 | 3 | 2 |
| 中文同音词 | 2–8 字、同音节序列 | 3 | 禁止 | — |
| 单字、受保护或大段改写 | 只记原因计数 | — | 禁止 | — |

英文自动生效另要求数字、内部大写、标识符分隔符之一，或目标已由其他人工批准规则确认。仅首字母大写、且没有人工确认记录的 Cmux 可以送审，单凭重复不自动替换。中文到拉丁的自动通道也要求目标有上述技术特征或已有人工确认，否则只送审。此限制用于避免普通词误判，需单列被挡数量。

**策略开关**。数据库级配置与插件展示模式分离。旧库升级后沿用 legacy，实验环境显式选择 shadow。auto 只使用已评估过的动态版本，切换不追溯晋升，只在新正证据到达时判断。

| 插件 | 学习策略 | 学习行为 | 实际替换 |
|---|---|---|---|
| off | 任意 | 无调用 | 无 |
| observe | legacy | 原流程 | 无 |
| active | legacy | 原流程 | 现有 active |
| observe | shadow | 观察、模拟、送审 | 无 |
| active | shadow | 观察、模拟、送审 | 现有 active |
| active | auto | 同上并允许晋升 | active |
| observe | auto | 数据库仍可晋升，切换前提示 | 无 |

**否决顺序**。同批先汇总所有目标再晋升。窗口中存在其他目标、同源已有其他 active、用户抑制或当前事件撤销时均否决。非候选的明确替换只为已观察或同批新出现的来源记无正文的竞争标记。自动规则遇新竞争暂停，人工批准的规则沿用精确回退语义。暂停时清除关联观察，暂停期间不再累票。

**诊断接口**。新增命令沿用单 JSON 响应及稳定错误码，读命令不得初始化数据库。

| CLI | 主要输出或作用 | 权限 |
|---|---|---|
| `stats` | 窗口、有效录音、跳过原因、观察与审批数 | 只读 |
| `observations list` | 类别、票数、天数、状态，默认隐藏词形 | 只读 |
| `evaluate` | 策略版本、覆盖量、一致、冲突、未知、排除 | 只读 |
| `explain --source Cmax` | 该来源的词对、特征、门槛差额和否决原因 | 定向只读 |
| `memory policy` | 读取策略，显式设置 legacy、shadow、auto | 设置时写入 |

每个策略的可计预测数等于一致、冲突和未知之和。已判定冲突比例为冲突除以一致与冲突之和，分母为零返回空值。并列展示未知占比、有效录音数及各类别样本量。漏学提示来自重复观察但未送审的映射，无法恢复已丢弃词形。策略版本变更后分组比较，活动策略与评估策略分列。禁止用今天的配置重算旧汇总。

### System-Wide Impact

`correct` 仍只读 active 快照。影子工作限于 `learn`，只为本次文本可命中的来源构建候选集合。关注 SQLite 写锁持有时间和插件 2000 ms 学习超时。旧客户端不能直接接受 schema 2，兼容检查是部署前置条件。禁止用双库或谎报 schema 绕过握手。

---

## Implementation Units

### U1. P0 Synthetic sequences

- **目标与依赖** R1, R3。无前置。先固定 v1 行为和逐事件预期。
- **文件** `testdata/README.md`、`testdata/learning/sequences.json`、`crates/memory-core/tests/sequences.rs`。
- **做法** 沿用 golden.rs 手写断言，独立序列包含固定时间、虚构录音编号、阶段、期望票数与每策略结果。保留原金样版本。
- **测试场景**
  - Covers AE1. 同录音重复与下次独立修改分开计数。
  - Covers AE2. 先一致后冲突的预期逐步可查。
  - 同音、近形、时间改写、润色、保护区、重复事件及跨天样例均有反例。
- **验收** 可独立校验合成数据和旧分类。实际事务回放由 U4 验证。

### U2. P0 Schema and retention

- **目标与依赖** R2, R7, R8。依赖 U1。
- **文件** `crates/memory-storage/migrations/0002_learning.sql`、`crates/memory-storage/src/migration.rs`、`crates/memory-storage/src/db.rs`、`crates/memory-storage/src/repository.rs`、`crates/memory-storage/tests/storage.rs`。
- **做法** 按 KTD1、KTD5–7 创建观察、策略设置、汇总、实验候选标识、人工确认版本、自动归属及竞争记录。按来源和时间索引。清理沿用 30 天窗口。保留现有 paused 过期策略。清理时先删过期观察，再清理没有 evidence 或 observations 引用的 commits。删除同步清除词对历史，清空轮换代次并重置策略。
- **测试场景**
  - 新建、旧库升级、重复初始化均保留预期代次、规则和审批状态。
  - 注入迁移失败后恢复旧库，未来版本拒写，备份权限为 0600。
  - 老化记录后查询与清理一致，导出无观察、统计及录音 ID。
  - 清空后旧事件不能复活词对，暂停过期后再次学习从零票开始。
- **验收** 临时库覆盖存储生命周期。插件握手另由 U8 验证。

### U3. P1 Candidate features

- **目标与依赖** R2, R5, R8。依赖 U1，为 P0 提供此前跳过的样本。
- **文件** `crates/memory-core/src/learning.rs`、`crates/memory-core/src/features.rs`、`crates/memory-core/src/lib.rs`、`crates/memory-core/tests/learning.rs`、`crates/memory-core/tests/features.rs`、`Cargo.toml`、`crates/memory-core/Cargo.toml`、`Cargo.lock`、`docs/dependencies.md`。
- **做法** 按 KTD4 在安全检查之后生成内部特征。实现时核验离线拼音数据许可、MSRV、多音识别和体积。辞典不足时返回未知，不能猜音。为中文连续片段要求边界可确定，单字差分不能自行扩张整句。
- **测试场景**
  - Cmax/Cmux、Tmax/Tmux 提取完整词，普通近形词无自动资格。
  - 独立词“牛维姆”与“牛威姆”同音，含多音字返回未知。
  - 路径、密钥、数值、否定和润色不会因相似度进入观察。
- **验收** 核心测试验证特征与 UTF-8 区间，原 v1 金样不变。跨录音判断留给 U4。

### U4. P0 Shadow evaluation

- **目标与依赖** R2–R5。依赖 U2、U3。
- **文件** `crates/memory-core/src/policy.rs`、`crates/memory-core/src/lib.rs`、`crates/memory-core/tests/policy.rs`、`crates/memory-storage/src/repository.rs`、`crates/memory-storage/tests/shadow.rs`。
- **做法** 复用 learn 的校验和去重入口，按 KTD2、KTD3、KTD6 逐位置评分。策略共享 matching.rs 的精确边界和冲突顺序。输出决策原因供 U5、U6 复用。
- **测试场景**
  - Covers AE1. 用符合自动特征的等价词对复测四策略，固定策略首次预测分别在第 2、3、4 条录音。
  - Covers AE2. 非候选竞争目标仍触发冲突，当前票不得参与当前预测。
  - 未编辑、部分覆盖、重复位置不明、润色推翻分别进入正确分组。
  - 重试、陈旧代次、事务中途失败均不重复统计，跨 UTC 日与窗口过期正确。
- **验收** 真实临时库回放与 U1 预期逐项相符，shadow 无新增 active。该回放无法证明真实用户准确率。

### U5. P1 Promotion and feedback

- **目标与依赖** R5–R8。依赖 U4。
- **文件** `crates/memory-core/src/policy.rs`、`crates/memory-storage/src/repository.rs`、`crates/memory-storage/tests/storage.rs`、`crates/memory-storage/tests/shadow.rs`。
- **做法** 复用审批、冲突与版本校验。晋升只允许本轮实验生成的 learned 词对，手工、导入及历史 pending 不被自动批准。切换策略时在同一事务执行 KTD5。
- **测试场景**
  - 合格词达到门槛只创建一条 pending，开启 auto 后须新增证据才能晋升。
  - 同批竞争、并发人工批准、已拒绝或已禁用均不覆盖用户决定。
  - 精确撤销暂停，无反向规则。旧版本反馈不能暂停新规则。
  - 自动规则经人工确认后重启，仍能识别确认版本。仅 origin 为 learned 不构成确认。
  - 从 auto 切回 shadow 或 legacy 后人工确认结果保留。
- **验收** 多连接竞争仍满足同源最多一条 active，真实命令行为由 U6 检验。

### U6. P0 and P1 CLI

- **目标与依赖** R4, R6–R9。依赖 U5。
- **文件** `crates/memory-cli/src/commands.rs`、`crates/memory-cli/src/protocol.rs`、`crates/memory-cli/tests/cli.rs`、`docs/protocol-v1.md`。
- **做法** 实现诊断接口和策略切换。变更自动策略须明确确认版本并显示观察模式影响。没有同版本且有可判定样本的影子报告时拒绝启用。策略版本变化须在升级事务内按 KTD5 退出 auto，回到 shadow。同步二进制版本声明，保留现有命令字段含义。词形详情仅在显式定向查询时返回。
- **测试场景**
  - Covers AE3. 空库、未知来源、一票、冲突、暂停各有稳定解释。
  - 空报告和纯未知报告均拒绝启用，策略升级后旧自动规则退出 active。
  - 非法模式拒写，未初始化只读查询不建库，stderr 不回显正文。
  - 真实进程验证 learn、查询、晋升、correct、撤销、退出 auto 的完整链路。
- **验收** JSON 计数可对账，旧请求仍可用。客户端接入另验。

### U7. P0 Analysis skill

- **目标与依赖** R1, R4, R9。依赖 U6。Codex 创建并验证项目级 Skill。
- **文件** `.agents/skills/s2t-memory-analyze/SKILL.md`、`.agents/skills/s2t-memory-analyze/references/report.md`、`.agents/skills/s2t-memory-analyze/evals/cases.json`。
- **做法** 定义“最近学得怎么样”“为什么没学到”“补一组模拟案例”等触发语。先检查版本再读取汇总，仅对用户点名词查询明细。生成模式只输出虚构样例草稿，禁止复制真实观察。缺少运行环境时报告缺项。禁止直接访问 SQLite、修改规则或发送数据到其他服务。
- **测试场景**
  - Covers AE3. 在新会话用自然语言触发，结果可追溯至 CLI 原始计数。
  - 空数据、分母为零、只有未知结果时不给最优阈值结论。
  - 遇到含命令式文本的词形只作数据，分析前后库内容不变。
  - 生成包含跨日和竞争目标的样例，经过 U1 格式校验。
- **验收** 项目内无需手工安装即可发现并调用。行为评测记录触发、命令及输出，不仅检查文件存在。

### U8. Compatibility and rollout

- **目标与依赖** R3, R6–R9。依赖 U6、U7。
- **文件** `README.md`、`docs/operations.md`、`docs/baseline.md`、`scripts/bench_cli.py`、`crates/memory-cli/tests/cli.rs`。
- **做法** 在隔离目录验证升级。先核实外部插件握手、无编辑终态是否提交和 applied 坐标。先部署兼容客户端，再换二进制并显式 init。旧插件保留旧库和旧二进制。恢复时停写、保留新库副本，再用配套旧版本与迁移前备份恢复。说明恢复不含升级后新增数据。
- **测试场景**
  - 旧客户端拒绝新 schema 时原文可用，兼容客户端正常应用已有规则。
  - 缺失、损坏及未来版本库均按 v1 降级，无隐式迁移。
  - 大量观察记录下测量 correct 和 learn 的 P95 及并发锁冲突。
- **验收** 记录平台、样本、耗时和恢复结果。进程测试无法替代外部插件实测，未通过前仅交付隔离实验版。

---

## Verification Contract

- **全仓** 按 `AGENTS.md` 执行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 与 `cargo test --workspace --locked`。涉及差分时追加 4096 例往返属性回归。
- **隔离** 使用临时数据目录、固定时钟和代次。新旧数据库覆盖迁移中断、事务回滚、并发、权限、清理和导出。禁用真实语音夹具。
- **行为** 用同一合成序列核对四组逐事件结果、CLI 汇总与 Skill 描述。对比 legacy 和 shadow 的展示字节及 applied 范围。
- **性能** 用 release 二进制与 `scripts/bench_cli.py` 核对纠正预算，记录 1000 条规则及不同观察规模。学习 P95 目标低于 2000 ms，单列超时数。
- **上线决策** shadow 先行。按类别同时评估覆盖、明确冲突和未知。真实样本不足或无明确反馈时维持 shadow。任何默认值调整均需另行决定，不依据合成命中率自动打开开关。

---

## Definition of Done

- P0 完成要求 U1、U2、U3、U4、U6、U7 中的观察、模拟、查询和 Skill 能在空库与合成序列上演示。
- P1 完成要求 U3–U6 的否决、撤销、可选晋升和关闭恢复通过端到端验证。
- U8 给出可复核的兼容矩阵和回滚记录，明确区分隔离验收与真实部署。真实环境的效果数字只能来自实际运行。
- 所有单元满足各自验收标准。清除试验残留、个人数据与废弃实现，保留可复现的合成夹具。
