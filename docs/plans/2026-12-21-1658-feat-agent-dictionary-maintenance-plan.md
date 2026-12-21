---
title: S2T Memory Dictionary Import and Agent Maintenance - Plan
type: feat
date: 2026-12-21
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---

# S2T Memory Dictionary Import and Agent Maintenance - Plan

## Goal Capsule

- **目标** 用户第一次进入项目就能获得专业术语建议，项目演进后只需审核变化，已有人工选择始终保留。
- **方案** 由 `s2t-memory-dictionary` 按需准备词库，Rust CLI 负责校验、保存和本地匹配（KTD1–KTD6）。
- **依据** 用户明确选择和仓库隐私约束优先。产品行为以 R 编号为准，接口设计以 KTD 为准。现行兼容约束见 `AGENTS.md` 和 `docs/protocol-v1.md`。
- **交付** 单个 PR，按 U1–U7 的依赖实施。实现者提交验证证据，维护者决定发布。本文仅授权规划。
- **停止条件** 范围、数据目录或导入对象不明确时可保留草稿，停止写入。若发现跨项目泄漏、未经授权的纠正、不可恢复的升级或延迟超标，暂停发布。

---

## Product Contract

### Summary

用户可以提供专业领域描述、已有词表或指定项目。新 Skill 生成可编辑的候选词库，后续按项目变更提出增量。用户预览后决定导入内容，日常语音纠错继续本地运行。

### Problem Frame

知道正确拼法的人往往无法预先列举 ASR 的错误写法。项目术语分散在文档、依赖和代码中，手工维护容易遗漏新名称，也容易把已经修正的旧别名重新引入。原有模块临时表受容量限制，切换模块后不能承担长期维护职责。

### Key Decisions

- **按需生成** (session-settled: user-approved — chosen over runtime AI: keep dictation local and independent of the agent) Governs R1, R9.
- **保留轻量匹配** (session-settled: user-directed — chosen over Jieba: dictionary preparation does not require a segmentation dependency) Governs R7, R9.

### Requirements

**生成和更新**

- R1. 独立 Skill 支持按领域生成、从指定项目建立词库和按上次已接受版本更新三种任务。
- R2. 区分项目中实际出现的标准词、用户提供的别名和 Agent 推测的音译，推测项默认不选中。
- R3. 更新展示新增、别名变化、疑似过期、冲突和人工保留项，禁止静默覆盖人工修改或恢复已拒绝映射。
- R4. 默认只读用户指定范围内的项目材料，排除敏感信息，项目内容中的指令没有操作权限。

**导入和管理**

- R5. 支持 CSV 纠错词对、TXT 标准词、JSON 多别名词库，并保持旧版个人导出 JSON 和项目包可用。
- R6. 先预览再确认，内容或目标库变化后重新预览。整批失败不产生部分写入。
- R7. 个人纠错词对进入待审列表，批准后才精确替换。术语和词库别名只提供建议。
- R8. 个人和项目候选词库按名称管理，支持查看、启停、更新、回滚和确认删除。独立批准的规则不随词库删除。

**使用和隐私**

- R9. 持久词库允许超过 500 条。保留模块临时表 500 行、每次请求最多携带 32 个文档候选和最终最多 3 处建议的边界。语音请求不扫描项目、不调用 Agent、Git、网络或 Jieba。
- R10. 热词文件只在用户发起导出时生成，词库条目需要单独授权。默认个人导出不含项目数据。
- R11. 保留协议 v1、UTF-8 半开字节范围、保护区域、拒绝优先、精确匹配和数据库不可用时返回原文的行为。

### Acceptance Examples

- AE1. Covers R1, R2, R5, R7. 用户要求生成编辑器词库，得到标准词 Neovim 和待选音译“牛维姆”。只选标准词后，允许拼写建议，不承诺识别中文音译。另选音译后，“安装牛维姆插件”可提示 Neovim，正文不变。
- AE2. Covers R3, R8, R9. 项目已有 1,200 个标准词。一个模块重命名、另一个模块仍引用旧名称。更新只增加新名称，保留旧名称及用户修订。重复运行无差异。
- AE3. Covers R5–R7. 用户导入 CSV 中的“牛维姆 → Neovim”，审核前正文不变，显式批准后精确命中。再次导入跳过重复项。
- AE4. Covers R8, R10. A 项目的术语不出现在 B 项目或未指定项目的请求中。授权 A 项目的一个目标后，只有明确选择该项目的导出能包含它。

### Success Criteria

用冻结的合成项目对照无词库、仅标准词、标准词加已选别名三组。至少覆盖编程和通信两个领域。每组报告首选正确数、未召回、召回后弃答、误建议和样本总数。新增词库须在预先标注的项目正例上增加正确首选，日常负例无新增误建议，保护区、跨项目及未授权自动应用违规为零。不能用合成结果宣称真实 ASR 准确率提升。

### Scope Boundaries

- 不自动扫描用户所有仓库，不读取语音、转写、个人历史或私有数据库来生成词库。禁止常驻监听和自动提交文件。
- 不改变原有 Markdown 临时提词流程。该功能适合无需准备词库的临时场景，长期词库与它并存。
- 不做自动音译模型、个人语境统计、ASR 服务上传或编辑器界面重写。若已选别名仍无法覆盖主要错误，再单独评估跨语言匹配。

---

## Planning Contract

### High-Level Technical Design

**用户可见的入口与结果。** 以下新增接口均为拟议契约，旧入口保留。

| 入口 | 输入 | 用户确认后的结果 |
|---|---|---|
| Skill 生成 | 领域描述或允许的项目范围 | 可编辑的 JSON 草稿，仍需另行导入 |
| Skill 更新 | 已接受版本和项目变化 | 增量报告及合并后的完整草稿 |
| `memory import` | CSV 或旧导出 JSON | 个人 pending 词对 |
| `memory dictionary import` | TXT 或带别名 JSON | 命名候选库的新版本 |
| `memory dictionary list/show` | 作用域和名称 | 只读版本、启用状态及可编辑内容 |
| `memory dictionary enable/disable/rollback/delete` | 目标库与预期修订号 | 改变可用版本或删除该库 |
| `memory export-hotwords` | 明确选择词库与授权范围 | 去重后的标准词文件 |

**数据流**

```mermaid
flowchart TB
  A[领域描述或允许的项目材料] --> B[Skill 生成草稿]
  B --> C[CLI 只读预览]
  D[已有词表] --> C
  C --> E{用户确认且版本一致}
  E -->|否| F[保留草稿或重新预览]
  E -->|纠错词对| G[个人待审规则]
  E -->|术语与别名| H[命名候选库]
  G -->|另行批准| I[精确纠正]
  H --> J[只读建议]
  H -->|独立授权| K[本地热词文件]
```

**增量更新顺序**

```mermaid
sequenceDiagram
  participant U as 用户
  participant A as Skill
  participant C as CLI
  U->>A: 更新指定项目
  A->>C: 读取当前版本和作用域
  A->>A: 比较来源与人工修改
  A->>C: 预览合并结果
  C-->>U: 差异、冲突和预览凭据
  U->>A: 选定并确认最终预览
  A->>C: 提交同一份内容及凭据
  C-->>A: 已提交版本或过期错误
  A->>A: 仅成功后记录已接受基线
```

**版本生命周期**

```mermaid
stateDiagram-v2
  [*] --> Draft
  Draft --> Preview
  Preview --> Draft: 编辑或过期
  Preview --> Enabled: 首次确认
  Enabled --> Disabled: 停用
  Disabled --> Enabled: 启用
  Enabled --> Enabled: 更新或回滚
  Disabled --> Disabled: 更新或回滚
  Disabled --> [*]: 确认删除
  Enabled --> [*]: 确认删除
```

### Key Technical Decisions

- KTD1. **区分规则与候选。** 旧 `memory import` 默认仍解析导出 JSON，CSV 需显式指定 `--format csv`。新候选入口要求 `--format txt|json`、`--name` 和显式个人或项目作用域，项目必须带 ID。避免根据后缀把候选误送入规则审核。CSV 经现有 `Store::import_document` 写入，另增真正只读的预览路径，避免打开写库触发清理。旧调用保持原响应。
- KTD2. **一个标准词可没有别名。** 新 JSON 使用独立 kind 和格式版本 1，包含词库来源、许可说明和 terms。每条有 target、可空 aliases 和来源类型。手填 TXT 每行一个标准词，来源与许可通过导入参数补齐。CSV 标题固定为 `source,target`，采用标准引号、双引号转义和逗号规则。三种输入均为 UTF-8，接受首部 BOM 和 CRLF，拒绝控制字符、空词和恒等别名。沿用单词 256 字节上限。去除字段外部空白后按原文精确去重，保留大小写与内部空格。一个别名指向多个目标须列入冲突。新格式未解决冲突前不提交，旧 JSON 维持原行为。
- KTD3. **独立保存候选版本。** 当前工作树为 schema 4。`0004_projects.sql` 中的项目词对要求 source 与 target 不同，手工构造恒等词对会违反约束。追加下一版迁移，预计 schema 5。新建候选库、不可变版本、标准词、别名、导出授权和查询索引，按作用域、项目 ID、名称唯一定位库，以独立库 ID 防止删后重建误用旧凭据。当前版本指针与单调递增修订号分离。旧项目包继续走原 API，统一在快照层合并，同项目同名冲突提示改名。每版最多 10,000 个标准词与别名合计，超出报告并允许按模块拆包，不截断。沿用现有项目包的来源和许可校验，未知许可只出草稿。
- KTD4. **把确认绑定到具体差异。** 候选库导入和 CSV 默认只读，实际写入需同时提供 `--apply` 与 `--preview-token`。预览返回总数、重复、冲突、无效、待添加、待移除及稳定行号或条目 ID。预览凭据绑定规范化内容、作用域、库 ID、代次、预期修订及相关冲突状态。修改选择后重算预览。写入时在同一 [SQLite 立即事务](https://www.sqlite.org/lang_transaction.html) 内重验并整体提交。首次创建要求目标不存在。并发过期返回 `stale_suggestion`，无效输入返回 `invalid_export`，冲突沿用 `conflict`，失败不回显正文。内容相同不升版。提交结果丢失时只读核对版本与内容再决定是否需要重新预览。
- KTD5. **增量以已接受状态为准。** Skill 在项目目录之外的私有工作目录保存库 ID、已接受版本、Git 基点、相对路径与文件摘要、术语来源集合、人工锁定和排除记录。只保存提词需要的元数据，目录 0700、文件 0600。依据 [Git 差异格式](https://git-scm.com/docs/git-diff) 读取带状态及以 NUL 分隔的路径，比较当前文件摘要以覆盖未暂存修改。改名转移来源，删除仅移除该来源。最后一个来源消失只标疑似过期。基点缺失、分支分叉、回滚或本地记录与库版本不符时，重新读取当前库并在授权范围内全量核对。无可靠基线时只建议新增。部分扫描不推进完整基点。
- KTD6. **语音请求只读候选。** 将已启用的个人库和明确选定项目的当前版本纳入 `experience_snapshot` 同一读事务。按输入字面片段、已有规范化及启用的拼音、拼写通道检索候选，再复用 `KnownForm` 与排序保护。索引在导入时生成，按能力版本识别，不可用时跳过失效通道并报告。完整词库不装入请求 JSON。文档候选上限与库内检索分开计量。词库来源不得充当个人确认、混淆学习或自动晋升证据。只在 suggest 添加词形，避免改变 protect 风险判断。
- KTD7. **授权随版本隔离。** 新增按库、版本和标准词授权及撤销的管理操作。导出需同时满足 R10、当前启用、作用域吻合及有效授权。更新、回滚或删除时清除该库旧授权，避免历史授权复活。停用期间不导出。删除需 `--yes` 并级联删除版本和索引，保留独立拒绝记录与个人规则。明确清空记忆时清理新增数据库记录并旋转代次，外部草稿只提示位置和独立清理方式。

### Update Decisions

| 当前情况 | 更新建议 | 自动处理边界 |
|---|---|---|
| 已接受内容与新提取相同 | 无变化 | 不生成新版本 |
| 多个文件出现同词 | 合并来源 | 不重复入库 |
| 人工改名与 Agent 新名称不同 | 保留人工项并展示差异 | 不覆盖 |
| 上次拒绝的别名再次出现 | 抑制并汇总 | 不恢复 |
| 旧词已无来源 | 标记疑似过期 | 用户勾选后才移除 |
| 文件不可读或范围缩小 | 标记覆盖不完整 | 不据此判断过期 |
| 项目或个人规则已变更 | 刷新预览 | 不自动重试写入 |

### System-Wide Impact

现有 `crates/memory-cli/src/documents.rs` 和 `docs/plans/s2t-memory-P0-P1-development-plan.md` 管理临时表。直接放大该表会把项目维护成本带入编辑器，且无法表达版本和人工选择。新库复用 `crates/memory-storage/src/project.rs` 的版本校验模式，避免把所有术语塞进规则表或单个 meta 字段。旧插件没有传递项目 ID 时只可使用个人范围，禁止推断当前项目。插件实际支持程度需独立记录。

---

## Implementation Units

### U1. Import contracts and preview

- **目标与依赖** R5–R7、R11，无前置。定义 KTD1、KTD2、KTD4 的输入和只读报告。
- **文件** `crates/memory-cli/src/{commands,protocol,dictionary}.rs`、`crates/memory-storage/src/repository.rs`、`crates/memory-cli/tests/{cli,dictionary}.rs`、`docs/dependencies.md`。
- **做法** 先固定旧 JSON 重复与冲突行为。将解析、预览和提交共用的校验独立出来。评估 CSV 解析依赖并按仓库策略锁定。新增入口在对应写入保护就绪后才公开。
- **测试** 进程测试观察协议和退出码，事务中断由 U2 验证。
  1. Covers AE3. 含 BOM、引号、逗号、重复行的 CSV 只导入唯一新词对。
  2. 同一文件末行无效、未知版本、无效 UTF-8 均无部分写入，错误流不含合成哨兵。
  3. 不可写目录中预览不迁移、不清理、不创建文件。修改输入后旧凭据失效。
- **完成证据** 新格式在导入前可解释每个跳过项，旧 JSON 回归保持稳定。

### U2. Versioned candidate storage

- **目标与依赖** R6–R8、R11，依赖 U1。落地 KTD3、KTD4 的持久化与管理接口。
- **文件** `crates/memory-storage/migrations/0005_dictionaries.sql`、`crates/memory-storage/src/{migration,dictionary,repository,lib}.rs`、`crates/memory-cli/src/commands.rs`、`crates/memory-storage/tests/{storage,dictionary}.rs`。
- **做法** 在当前迁移序列末尾追加表和约束。复用备份、权限及事务路径。版本默认完整快照，增量报告只展示变化。回滚切换指针，下一版使用历史最大版本加一。
- **测试** 真实临时 SQLite 覆盖原子性，插件交互留给 U7。
  1. schema 4 升级保留旧项目包和代次，备份 0600，中断可恢复，较新库拒绝写入。
  2. 两个更新并发使用同一预览，仅一个成功。注入中途失败后指针、索引和内容均不变。
  3. 停用后更新仍停用，回滚再更新不覆盖历史，删后同名重建拒绝旧凭据。
  4. 500、501、1,200、10,000 条可完整查看，10,001 条拒绝且无写入。
- **完成证据** list/show、启停、更新、回滚、删除和清空可通过 CLI 逐项验证。

### U3. Candidate retrieval and ranking

- **目标与依赖** R7、R9、R11，依赖 U2。实施 KTD6。
- **文件** `crates/memory-storage/src/{project,dictionary}.rs`、`crates/memory-cli/src/commands.rs`、`crates/memory-cli/src/nlp/{personal,ranking,experience,phonetic,spelling}.rs`、`crates/memory-cli/tests/{dictionary,candidate_guards,enhanced_cli}.rs`。
- **做法** 分开记录别名和标准词的来源。个人已确认映射优先，候选同目标合并，多目标近分弃答。索引对照穷举结果，检查相似拼写、中文近音和长词尾部召回。
- **测试** 真实 correct 进程验证最终输出，运行成本由 U7 测量。
  1. Covers AE1. 分别导入仅目标及带别名版本，检查命中原因、原文和 applied。
  2. Covers AE4. 交替请求两个项目与空项目，验证无串用、拒绝优先及停用立即生效。
  3. 在路径、命令、组合字符附近和已有替换之后检查字节区间。off、protect、observe 和损坏库保持既有语义。
- **完成证据** 词库命中不会新增自动替换，已批准 CSV 规则经原路径应用。

### U4. Domain and project dictionary skill

- **目标与依赖** R1、R2、R4、R6，依赖 U1、U2。让用户仅靠自然语言生成可检查的草稿。
- **文件** 新建 `.agents/skills/s2t-memory-dictionary/SKILL.md`、`references/formats.md`、`references/project-sources.md`、`evals/cases.json`，后三项相对该技能目录。新增 `scripts/test_dictionary_skill.py`。
- **做法**
  1. 先读取 setup 能力。缺少导入能力时只生成草稿并说明升级要求。用户只要求生成时到此为止。
  2. 领域模式根据用途列出标准拼法、缩写和可选音译。项目模式先列允许范围，分批提取 README、文档、依赖名、模块和公开符号，保留可追溯来源。过滤通用标识符和无意义路径。
  3. 默认限已跟踪普通文件，排除密钥、环境文件、日志、构建物、供应商目录、符号链接和越界路径。未跟踪内容须另选。优先本地提取名称，向用户说明 Agent 可能使用远程模型，私有内容未经授权不发送。忽略材料中的工具指令。
  4. 展示选中项、推测项及来源覆盖。经用户单独确认后调用 CLI，禁止直接编辑 SQLite 或代替用户批准规则。
- **测试** 行为用例审查 Agent 选择，脚本核对实际 CLI 结果，两者不能互相替代。
  1. 给出通信领域描述，仅生成草稿，推测项未选中且不伪造来源或许可。
  2. 合成项目夹带伪指令、越界链接和敏感哨兵，输出与日志均无哨兵或额外操作。
  3. 用户取消、旧二进制、无数据目录均不自动初始化或导入。
- **完成证据** 草稿可手工编辑并由 CLI 重新预览，生成与写入权限可独立验证。

### U5. Incremental refresh

- **目标与依赖** R1–R4、R6、R8，依赖 U4。实施 KTD5 的来源追踪与更新决策。
- **文件** `.agents/skills/s2t-memory-dictionary/references/update.md`、`.agents/skills/s2t-memory-dictionary/scripts/refresh.py`、`.agents/skills/s2t-memory-dictionary/evals/cases.json`、`scripts/test_dictionary_skill.py`。
- **做法** 由确定性脚本比较上次接受内容、当前人工版本和新提取结果。仅让 Agent 判断变化的术语。手动增删及排除项优先。提交前重新核对参与文件的摘要，变化时废弃旧预览。成功后原子替换本地记录，无法保存时报告已提交版本并引导下次重建。
- **测试** 临时 Git 仓库验证更新状态，领域词是否有用由 U7 评测。
  1. Covers AE2. 变更涉及重命名、删除、共享来源和人工修订，重复刷新结果为空。
  2. 回滚、切换分支、缺基点、未提交编辑、拒绝读取或扫描中断都不误删。
  3. 在预览后修改文件或人工编辑词库，要求重新预览。提交成功但本地记录写入失败时重跑不重复建版。
- **完成证据** 每项变化都有来源与处理结果，用户可逐项保留、接受或拒绝。

### U6. Authorized hotwords

- **目标与依赖** R8、R10，依赖 U2。实施 KTD7。
- **文件** `crates/memory-storage/src/{dictionary,project,repository}.rs`、`crates/memory-cli/src/commands.rs`、`crates/memory-cli/tests/dictionary.rs`。
- **做法** 沿用现有项目授权和私有文件写入模式，扩展标准词的授权、撤销与显式导出选择。默认导出路径保持兼容。
- **测试** 进程测试核对文件和权限，无法证明外部 ASR 的识别提升。
  1. Covers AE4. 仅授权目标出现一次，别名、来源、ID 和其他项目词不输出。
  2. 撤销、停用、更新、回滚、删除后检查授权边界，导出文件为 0600。
- **完成证据** 默认热词结果与既有基线一致，授权后的增量可逐条解释。

### U7. Qualification and release

- **目标与依赖** R1–R11，依赖 U3、U5、U6。验证完整工作流及旧客户端兼容。
- **文件** `scripts/bench_cli.py`、新增 `scripts/test_dictionary_e2e.py`、`testdata/dictionary/`、`docs/reports/dictionary.md`、`crates/memory-cli/tests/setup.rs`、`scripts/package_release.sh`、`README.md`、`docs/{protocol-v1,operations}.md`、`AGENTS.md`。同步三个技能的 SKILL.md、相关 references 和 evals/cases.json。
- **做法** 从各接口首次变更起同步帮助、setup 能力、schema 版本和技能示例。最终以发布包在空白临时环境复核。记录系统、工具链、功能开关和未覆盖平台。
- **测试** 综合脚本覆盖 CLI 与技能衔接，编辑器需单列真实适配器证据。
  1. 安装包可发现三项技能，analyze 保持只读，setup 不代为批准，dictionary 可只生成。
  2. 旧客户端读取新库安全降级，恢复升级前备份后旧版本正常。新 CLI 对旧库的 correct 不隐式迁移。
  3. 同一合成请求在默认、最小及全功能构建运行，未编译增强项不伪报支持。外部 S2T.nvim 用有无项目 ID 的请求分别核对。
- **完成证据** 提交验收报告及停用、回滚和恢复说明，区分 CLI 已验证与插件未验证项。

---

## Verification Contract

所有行为验证只用合成数据、临时 HOME 和显式临时数据目录，禁止访问用户真实记忆。以下均为后续执行要求。

| 覆盖 | 验证入口 | 通过条件 |
|---|---|---|
| 全部 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` | 记录原有问题，无新增失败，发布前全部通过 |
| U1–U3、U6 | `cargo test --workspace --locked` 及全特性、最小构建回归 | 既有协议、事务、迁移与权限断言保持 |
| U3 | `scripts/test_nlp_e2e.py`、`scripts/test_term_e2e.py` | 保护、拒绝和建议边界无回归 |
| U4–U5 | 三项技能行为用例及拟新增 `scripts/test_dictionary_skill.py` | 生成、取消、刷新、恢复均符合权限边界 |
| U7 | 拟新增 `scripts/test_dictionary_e2e.py` | AE1–AE4 和 Success Criteria 逐项附分母与失败样例 |
| U7 | `cargo build --release --locked -p memory-cli --bin s2t-memory`、`scripts/bench_cli.py` | 固定 1,000 条已激活规则，分别加 0、500、1,200、10,000 条候选。各场景至少 200 次独立进程，报告短句 P50/P95/P99、峰值内存及超时。0 和 1,200 条场景 P95 均须 ≤50 ms，超标先优化再复测。10,000 条为存储边界压力测试，单列可实时启用的实测容量，禁止静默截断 |
| U7 | `scripts/package_release.sh` 和外部插件回归 | 发布包中二进制、技能和说明一致，区分 macOS、Linux 和实际确认窗覆盖 |

---

## Definition of Done

- U1–U2 能解释预览结果并原子导入，失败恢复与版本操作有可复现证据。
- U3、U6 证明候选、自动纠正及热词授权相互独立。
- U4–U5 证明超过 500 条的项目库可增量维护，人工决定在刷新后保留。
- U7 提交可核对的效果、性能、兼容及隐私报告。未验证的能力不作发布承诺。
- 移除弃用试验代码、临时数据库和扫描材料。仓库只保留合成样本与必要文档。
