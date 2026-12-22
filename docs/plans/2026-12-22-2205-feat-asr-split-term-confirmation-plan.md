---
title: "Per-Rule ASR Split Term Confirmation - Plan"
type: feat
date: 2026-12-22
artifact_contract: ce-unified-plan/v1
product_contract_source: ce-plan-bootstrap
execution: code
---
# Per-Rule ASR Split Term Confirmation - Plan

## Goal Capsule

- **Objective** 用户确认一次后，同一术语被听成 `Cmax` 或 `C max` 时都能得到预期写法，其他词的空格保持原样。
- **Means** 识别首字母拆分，预览并更新选中的个人规则（KTD1–KTD3）。
- **Authority** 产品行为以 R1–R7 为准。未变更部分遵循 `docs/protocol-v1.md` 和 `AGENTS.md`。
- **Execution** 当前分支，一次 PR 规模。实现者负责验证、按仓库要求本地安装并报告结果。
- **Stop** 若无法保持未确认规则的行为、完整撤销或失败零写入，停止发布并给出合成复现。

---

## Product Contract

### Summary

s2t-memory 从原始转写和人工修改中发现英文首字母被拆开的情况。用户可以查看具体影响，决定是否让某条规则以后同时识别连写和分写。

### Problem Frame

ASR 偶尔把首字母单独输出。现有连写来源即使使用 `normalized` 也不会匹配内部空格，用户需要反复手改。插件统一去空格又会破坏 `I am` 等正常表达，并改变撤销所需的原文位置。

### Key Decisions

- **逐条确认后生效**。Governs R1, R2, R4. (session-settled: user-directed — chosen over global normalized expansion and suggestions only: preserve existing behavior while allowing approved automatic correction)

### Requirements

**发现与确认**

- R1. 只对用户选中且明确确认的个人规则扩大范围，升级程序、观察、重复学习及预览均不得替用户开启。
- R2. 对已确认且生效的连写规则，发现与目标一致的人工纠正时返回只读关联建议，用户也能按规则 ID 主动预览。
- R3. 首期只推断首个 ASCII 字母与后续至少两个 ASCII 字母之间的一处横向空白，大小写可变化。只有完整词段才参与。
- R4. 确认前展示原规则、新规则、覆盖差异和冲突。取消不写入，确认后允许按版本恢复原来源和模式。

**纠错与反馈**

- R5. 确认后沿用显式分段来源的全部匹配语义，保持原目标、完整标识符边界、保护区和精确优先级。
- R6. 目标有歧义时只提示，禁止自动选择或覆盖其他规则。拒绝、禁用及暂停状态不得被建议绕过。
- R7. 保留实际命中原文及 UTF-8 字节范围。用户逐字改回原文时仅暂停当前版本的命中规则，不学习反向替换。

### Acceptance Examples

以合成规则 `Cmax → DemoTerm` 为例，目标由用户已有规则决定。

| ID | 场景 | 预期 | 覆盖 |
|---|---|---|---|
| AE1 | 确认前输入 `C max`，手改成 `DemoTerm` | 提示关联，原规则内容及版本不变 | R1–R3 |
| AE2 | 确认后输入 `Cmax、C Max、c  max` | 三处均为 `DemoTerm`，各有原文范围 | R5, R7 |
| AE3 | `C-max`、`Ｃ　ｍａｘ` | 预览披露，两者确认后都命中 | R4, R5 |
| AE4 | `C maximum`、`ABC max`、`Cm ax`、`I am` | 全部保留 | R3, R5 |
| AE5 | 另一规则把 `C Max` 指向不同目标 | 提示冲突，不允许此次扩展 | R6 |
| AE6 | 将本次结果改回 `C Max` | 暂停该规则，区别于恢复规则设置 | R7 |

### Scope Boundaries

不改 S2T.nvim、ASR、格式化命令或词典。不推断任意词内切分，避免把普通词组拼成其他词。若后续合成评估能区分多处分词和自然短语，再评估扩大范围。没有连写规则时保留现有学习流程，不猜目标词。

---

## Planning Contract

### Key Technical Decisions

- KTD1. **复用显式词段**。按 R1、R4、R5 将选中来源写成原首字母、一个普通空格及原余段，模式设为 `normalized`。沿用 `crates/memory-core/src/match_mode.rs` 与 `docs/protocol-v1.md` 的连接符规则，预览需列出大小写、宽度、零至四个横向空白和可选短横线的影响。无需新增模式、表或第二条活动规则。(session-settled: user-directed — chosen over widening all normalized rules: limit changes to confirmed rules)
- KTD2. **发现与写入分离**。核心层只提取受保护检查后的完整编辑对。存储层在两条 learn 路径中按去掉该处空白并折叠 ASCII 大小写的来源查找，目标逐字一致才可推荐。只处理 ASR 人工编辑，排除撤销、跨段及混合改写。用现有确认元数据核实当前版本，不能仅凭 active 推断。相同编辑不得同时进入普通候选、正票或自动晋升，其他编辑照常处理。
- KTD3. **专用单条预览与提交**。新增 `memory split-preview` 和 `memory split-apply`。普通编辑的 `preview_required_for` 只强制短词预览，现有令牌关联同源行的范围也不足。新入口使用独立操作标记，绑定代次、ID、版本、前后来源与模式、目标及相关规则状态。在同一立即写事务内重新计算，复用 `edit_rule_with_mode_checked` 的事务内部更新逻辑，避免嵌套事务。
- KTD4. **保守处理冲突**。按现有匹配语法求完整词形交集，包含大小写、宽度和其他分段方式，不能只比较 SQL 来源或少数展示样例。排除自身后，异目标活动交集、受抑制映射、同键重复或无法唯一归因均返回原因并禁用提交。不要传递强制覆盖选项。已有精确规则优先及运行时歧义处理保持不变。
- KTD5. **保留反馈身份**。成功编辑沿用 ID、递增 revision、更新确认信息并清除旧自动归属。返回只含规则字段和变更后版本的反向描述，恢复也经预览、确认和同一事务检查。恢复产生新版本，不回退历史版本号或复活已暂停规则。

### High-Level Technical Design

**数据流**　原始编辑 → core 提取词段及范围 → storage 比对当前规则 → CLI 返回可选 `split_suggestions`。无库的 `analyze` 只给词形线索，关联 ID 只出现在 `learn`。

**接口与状态**

| 操作 | 输入 | 输出或状态 |
|---|---|---|
| 发现 | 开启增强与 learning_guard 的编辑 | 来源、目标、范围、原因，关联时加 segment、ID 与版本 |
| 主动预览 | 规则 ID，可选合成文本 | baseline、proposed、覆盖变化和冲突，无阻碍才发令牌 |
| 取消 | 丢弃预览 | 原版本生效 |
| 提交 | ID、预期版本、预览令牌 | 新版本生效，返回反向描述 |
| 恢复 | 反向描述进入同一预览和提交入口 | 原来源和模式以更高版本生效 |

**决策路径**　来源不合格或已覆盖 → 跳过。目标不唯一或受抑制 → 只读原因。版本变化 → 拒绝并重新预览。全部通过 → 单次提交。

**兼容性**　未开启增强或关闭 learning_guard 时不产生新建议。已确认的纠错在 `mode=off` 仍走正常规则匹配，`observe` 只观察。沿用协议 v1、当前 schema 6 和原有 JSON 导出。旧插件可忽略新增字段，用户通过 CLI 或技能确认，插件内无新增按钮。

### Risks and Dependencies

规则来源改变会影响导出、后续去重和原有精确优先级。预览同时展示旧连写形式的结果，若原有效替换丢失则阻止提交。关闭扩展依赖保存反向描述，丢失时仍可手动编辑。真实使用中的误替换率无法由合成集推断。

---

## Implementation Units

### U1. Detect split edits

- **目标与依赖**　R2、R3、R7。无前置。先固定现有连写和分写匹配差异。
- **文件**　`crates/memory-core/src/guard.rs`、`crates/memory-core/src/lib.rs`、`crates/memory-core/tests/match_mode.rs`、`crates/memory-core/tests/learning.rs`。
- **方法**　参考 `suggest_rules_from_analysis` 的范围恢复。补足目标与来源拼写完全不同的情况，沿用原始 diff 和保护判定。此层测试词段及偏移，数据库归属由 U2 验证。
- **场景**
  1. `用 C max。` 改成 `用 DemoTerm。`，提取完整来源字节 [4,9) 和目标 [4,12)。
  2. 五个空格、换行、下划线、URL、路径、命令和撤销片段均排除。对 `C maximum` 只能提取完整词段，不能截成 `C max`。
  3. `C max → Cmax` 保持既有格式建议，避免重复提示。
- **验收**　词段可从原文无损切回，既有匹配差分矩阵无需放宽。

### U2. Link edits to confirmed rules

- **目标与依赖**　R1–R3、R6。依赖 U1。
- **文件**　`crates/memory-storage/src/repository.rs`、`crates/memory-storage/src/lib.rs`、`crates/memory-storage/tests/match_mode.rs`、`crates/memory-storage/tests/storage.rs`。
- **方法**　按 KTD2、KTD4 在普通和策略学习分支共享关联判定。每次请求复用规则索引。存储测试检查写入差异，协议序列化留给 U4。
- **场景**
  1. Covers AE1. 重复不同事件仍无额外 pending、正票或晋升，同事件保持去重。
  2. 多段混合编辑只关联正确段，非 ASR、未确认自动规则和已覆盖规则不推荐。
  3. Covers AE5. 异目标或被拒映射不能产生可执行建议，单独的无关编辑仍按原策略学习。
  4. Covers AE4. 仅有 `Cmax` 规则时，`C maximum` 和 `I am` 均不能关联该规则。
- **验收**　两条路径建议一致，保留正常事件提交和独立决策。

### U3. Preview and commit one rule

- **目标与依赖**　R1、R4–R7。依赖 U2 的资格与冲突判断。
- **文件**　`crates/memory-storage/src/match_preview.rs`、`crates/memory-storage/src/repository.rs`、`crates/memory-storage/tests/match_mode.rs`。
- **方法**　按 KTD1、KTD3–KTD5 复用详细匹配与版本检查。用临时库验证事务行为，进程并发留给 U4。
- **场景**
  1. Covers AE2, AE3. 三种旧模式分别预览、取消、提交、重开、导出导入及恢复，确认目标和身份符合各自契约。
  2. Covers AE5. 预览后新增等价异目标、轮换代次、改目标或禁用规则，提交均零写入。
  3. 缺令牌报 `preview_required`，失效报 `stale_suggestion`，版本不符报 `revision_mismatch`。恢复预览检查 ID、代次、当前版本、目标和来源拆分关系，恢复令牌绑定完整反向描述，预览后修改内容或重放均不得写入。
  4. Covers AE6. 旧 revision 的反馈不暂停新规则，当前版本逐字撤销只暂停一次。
- **验收**　重复应用不会二次修改，未选择的规则及历史证据保持原样。

### U4. Expose and verify the workflow

- **目标与依赖**　R1–R7。依赖 U1–U3。
- **文件**　`crates/memory-cli/src/commands.rs`、`crates/memory-cli/src/protocol.rs`、`crates/memory-cli/tests/cli.rs`、`crates/memory-cli/tests/setup.rs`、`scripts/test_match_mode_e2e.py`、`scripts/bench_match_mode.py`、`README.md`、`docs/protocol-v1.md`、`docs/operations.md`。
- **方法**　实现接口表并同步帮助、setup 和恢复示例。检查 `skills/s2t-memory-setup/`、`skills/s2t-memory-analyze/`、`skills/s2t-memory-dictionary/` 下的说明、引用、刷新脚本和评测。分析保持只读，写入必须另获用户确认。进程测试覆盖真实 JSON 和退出码，外部插件交互不在此层。
- **场景**
  1. Covers AE1–AE6. 在隔离临时库走完发现、主动预览、确认、纠错、反馈及独立恢复路径。
  2. 两进程使用同一预览并发提交，只有一个成功，失败退出 2 且 stderr 不含正文。
  3. 无库 analyze 不建库，损坏库 correct 原文返回。检查 off、suggest、protect、observe 和关闭学习保护的输出。
  4. 用合成规则验证技能能解释扩大范围，取消后无写入，词典建议不能直接开启个人规则。
- **验收**　旧请求仍可用，新增入口完整可发现，无需修改插件配置。

---

## Verification Contract

- 依 `AGENTS.md` 运行 rustfmt、全工作区 Clippy 严格检查、锁定依赖的工作区测试及 release 构建。若触及 diff 或重建，补跑 4096 次属性回归。
- 运行 `scripts/test_match_mode_e2e.py`、`scripts/test_nlp_e2e.py` 和 `scripts/replay_match_mode.py`。保留原负例，单列确认前后对照组。报告应命中数、实际正确命中数、误替换数和分母，AE 正例全中、负例零新增误替换。
- 用 `scripts/bench_match_mode.py` 和 `scripts/bench_cli.py` 对比相同环境的启用前后结果。记录工具链、规则构成和 P95，1000 条活动规则下 correct 目标不超过 50 ms。
- 测试只用合成数据及临时目录。开发验证通过后按 `AGENTS.md` 安装二进制、同步变更技能，核验版本和 setup。仅对已有本地库显式执行 memory init 和 stats，保留既有 0600 备份。报告安装、验证及备份路径或无库情况。

---

## Definition of Done

U1 的原文范围、U2 的只读关联、U3 的单条事务及 U4 的真实 CLI 流程均通过各自验收。交付合成评测结果、兼容性说明、恢复示例和本地验证记录。说明未变更技能的理由及未验证平台，移除试验残留。
