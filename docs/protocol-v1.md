# s2t-memory Protocol v1

全局参数：`s2t-memory [--data-dir <PATH>] <command> ...`。`--data-dir` 未给出时读 `S2T_MEMORY_DATA_DIR`，否则使用平台默认目录（macOS `~/Library/Application Support/s2t-memory/`；Linux `$XDG_DATA_HOME/s2t-memory/`，未设时 `~/.local/share/s2t-memory/`）。

## 传输与通用规则

- 调用方以命令数组启动，不拼 shell。正文请求通过 stdin 传单份 UTF-8 JSON；stdout 只输出一个 JSON 对象；stderr 只输出错误码/非敏感诊断，不含正文。
- 退出码 `0`：协议处理成功（含 `correct` 降级返回原文）；非零（当前 `2`）：参数、请求、运行或数据库失败。
- 失败时 stdout 固定形状：
  ```json
  {"v":1,"error":{"code":"conflict"}}
  ```
- 版本握手：所有响应带 `v`；当前 `v = 1`。`memory init` 另返回 `binary_version`、`protocol_version`、`schema_version`（当前为 `6`）、`policy_version`（当前为 `dynamic-v2`）；协议不匹配返回 `version_mismatch`，数据库 schema 高于二进制支持返回 `schema_too_new`（不写库、不覆盖）。兼容 schema 6 的客户端接受 `schema_version <= 6`；旧客户端只接受自身支持的旧 schema，遇到更高 schema 停止写入并降级原文。
- 输入上限（不截断，超限整批放弃）：每个 before/after 侧最多 16 KiB UTF-8、4096 个扩展字素；`learn` 最多 8 个阶段。
- 字节范围统一为 0 起始的 UTF-8 字节半开区间 `[start, end)`，序列化为 `[start, end]` 两元素数组；不得把字素索引直接传给 Neovim。
- 协议枚举固定 `snake_case`。
- 生产 CLI 不包含推断/词典包命令；`experiments/memory-suggest` 的 `suggest`/`packs`/`replay` 是独立实验入口，不读写生产规则。

## analyze

无数据库读写；先解析命令再处理，不要求数据库可写或存在。

请求：

```json
{"v":1,"before":"用牛维姆。","after":"用Neovim。","applied":[]}
```

`applied` 可省略；每项是之前 `correct` 返回的已应用规则引用。响应：

```json
{
  "v": 1,
  "raw_changes": [
    {"before_bytes":[3,12],"after_bytes":[3,9],"from":"牛维姆","to":"Neovim"}
  ],
  "decisions": [
    {"change_ids":[0],"kind":"candidate","from":"牛维姆","to":"Neovim","reason":"term_like"}
  ]
}
```

- `raw_changes` 是无损的原始替换切片，保留空格、换行、标点、大小写；两侧都能重建回对方全文，失败则整批拒绝。
- `decisions` 引用一个或多个 `raw_changes`；可扩大边界、去掉外侧空白或放弃学习。`kind` 取值：`candidate`、`skip`、`reverted`、`uncertain`、`ambiguous`。
- 原始差异按字素做 Myers 对齐；连续删除/插入之间无相等片段时组合为一个替换。已应用引用先判断完整改回：只有对应位置完整改回原别名且上下文无歧义时为 `reverted`（带 `rule_id`/`revision`）；部分改写、整段删除、重复位置歧义均为 `uncertain`，不生成反向候选。
- 候选保护优先于学习且在候选分组前计算：数字/中文数词、否定、参数（包括 Unicode 长参数与键值）、路径、URL、命令、密钥样式、代码/邮箱、长改写、单字、纯新增/删除、英译英默认跳过；中文到拉丁术语替换和大小写/分隔符规范化可送审；紧邻且无法唯一拆分标 `ambiguous`。完整词对扩展后重新检查保护交集。
- 生成的常见 `reason`：
  `term_like`、`case_normalization`、`separator_normalization`、`whitespace_only`、`protected_number`、`protected_negation`、`protected_parameter`、`protected_path`、`protected_url`、`protected_command`、`protected_secret`、`protected_code`、`protected_email`、`long_rewrite`、`pure_insert`、`pure_delete`、`single_grapheme`、`english_to_english`、`non_term_replacement`、`ambiguous_split`、`ambiguous_alignment`、`reverted`、`revert_uncertain`、`applied_deleted`、`stale_applied_ref`。

## correct

请求：

```json
{"v":1,"text":"用牛维姆打开","observe":false}
```

- `observe` 可省略（默认 `false`）。`observe=true` 只读库代次，不应用规则，返回原文及空 `applied`。
- 每次命中返回的应用范围：

```json
{
  "v": 1,
  "text": "用Neovim打开",
  "applied": [
    {
      "occurrence_id": "occ-r-123-3-12",
      "rule_id": "r-123",
      "revision": 2,
      "from": "牛维姆",
      "to": "Neovim",
      "source_bytes": [3, 12],
      "display_bytes": [3, 9]
    }
  ],
  "db_generation": "g-0123456789abcdef0123456789abcdef",
  "not_ready": false
}
```

- `source_bytes` 相对传入的原始文本；`display_bytes` 相对返回的展示文本。调用方必须核对 `v`、字段类型、范围和对应子串；无效响应不得修改确认窗口。
- `correct` 只读 `active` 规则，在一个读事务中读取代次与规则快照。在原文上找全部精确匹配；英文/ASCII 标识符边缘要求完整边界；同起点优先最长，交叉冲突跳过；按原始位置一次构造输出，禁止对输出递归匹配。
- 单字素规则永不自动应用；命中位于路径、URL、命令、参数、密钥、代码/邮箱或保护短语上下文中时跳过；同句其他普通文字仍可处理。
- 数据库未初始化、损坏、schema 更新或只读打开失败：仍退出 0，返回原文、`applied:[]`、`db_generation:null`、`not_ready:true`，stderr 给稳定错误码（如 `not_ready`、`db_corrupt`、`schema_too_new`）。
- `correct` 的只读 `suggestions` 由内置 `nlp` 实现产生（`mode=suggest`，可选 `--enhance`），不调用实验工具，也不依赖 `experiments/memory-suggest`。

## learn

终态成功时最多提交一次。请求示例：

```json
{
  "v": 1,
  "event_id": "e-01",
  "created_at": "2026-12-20T02:00:00Z",
  "utterance_id": "u-01",
  "db_generation": "g-01",
  "segments": [
    {"stage":"asr","before":"用牛维姆。","after":"用Neovim。","applied":[]},
    {"stage":"polish_1","before":"请使用Neovim。","after":"请使用Neovim。","applied":[]}
  ]
}
```

响应：

```json
{
  "v": 1,
  "duplicate": false,
  "stale_generation": false,
  "stale_event": false,
  "candidates": 1,
  "paused": 0,
  "conflicts": 0,
  "feedback": {"kept":0,"reverted":0,"competing":0,"unknown":0},
  "skipped": {}
}
```

- 单事务内依次：核对当前 `db_generation`（不匹配返回 `stale_generation:true`，不写库）；核对 `created_at` 在收到时刻前 24 小时至 +5 分钟容差内（否则 `stale_event:true`）；按 `event_id`/`utterance_id` 去重（重复返回 `duplicate:true`）；分析全部阶段；登记 commit 标记、候选规则与证据；按需暂停回退/竞争规则；写反馈记录与策略票；执行过期清理；提交。任何分析/输入/事务错误使整事务回滚，之后同 event 重试仍可成功。
- `segments` 按时间顺序排列；仅 `stage = "asr"` 的人类编辑用于 ASR 规则与撤销统计；`polish_1`、`polish_2` 等 polish 阶段差异只在响应 `skipped` 中计为诊断（`polish_stage_diagnostic`/`polish_revert_diagnostic`），不生成规则或暂停。
- 若后续人工阶段推翻前面候选，或最终文本不包含目标，保守跳过（`overturned`）。模型/内置程序改写不进入人工快照比较。
- 首次观察到的映射进入 `pending`；同句多次出现同一映射计 1 条候选规则，证据行 `occurrences` 记次数（唯一 `(rule_id, utterance_id, kind)`，所以同句只计一次独立证据）；跨录音同一映射累计新证据行。
- 已 `rejected`/`disabled`/`paused` 规则继续抑制相应路径；删除规则/清空后未来可重新学习。
- 有效反馈来自 `learn` 中校验通过的 `applied` 引用：按规则 ID、revision、来源、目标、显示区间和出现标识去重；每处只归入 `reverted`（唯一精确改回）、`competing`（明确改成第三词）、`kept`（原样保留）、`unknown`（删除整句、重复对齐不清、后段推翻等）。保留只展示不增加人工票；旧 revision/已删/非 active 引用不计入当前规则。精确撤销立即暂停当前 revision、写 `reverted` 证据，不创建反向映射；自动规则遇明确竞争暂停，人工规则保留并提示冲突，均不产生反向学习。
- 删除/清空后迟到的旧代次事件因事务内代次核对而不会恢复规则；保护、润色推翻、过期代次与事务末尾注入失败无新增正票。
- `candidates` 统计本次处理的去重候选映射数；`paused` 统计本次暂停的规则数（含回退暂停与自动规则遇到新竞争后的暂停）；`conflicts` 统计明确竞争提示数；`feedback` 统计本次写入的保底反馈类别数。
- 数据库学习策略（`memory policy`）默认为 `legacy`。切到 `shadow` 后，`learn` 先按此前 30 天未过期观察模拟固定 1/2/3 次与 `dynamic-v1`/`dynamic-v2` 自动生效预测，再累计本次安全人工编辑观察；同一录音同一词对只计一票并记录出现次数；润色、被推翻和受保护内容不计正证据。达到类别送审票数才创建 `pending`（带实验候选标记）。
- `auto` 只在显式确认当前策略版本（`dynamic-v2`）、该版本存在同版本合格类别且用户明确确认后启用；只晋升本轮实验生成的 `learned` pending 规则，且需在开启后到达新的正证据。同批/窗口竞争目标、同源已有 active、拒绝/禁用/暂停与当前撤销优先。自动 active 规则遇到新竞争暂停并清除关联观察；当前事件不能为自己的预测提供历史证据。
- 自动生效目标要求：英文近形与中文到拉丁术语的目标需含数字、内部大写或标识符分隔符之一，或被其他人工确认 active 规则确认；中文同音只允许送审，永不自动生效。

## memory 管理命令

所有管理响应均带 `"v":1,"ok":true`：

| 命令 | 说明 |
|---|---|
| `memory init` | 创建 `0700` 目录与 `0600` 数据库，执行迁移（迁移前备份为 `memory.sqlite3.bak.v<old>`，失败回滚且不覆盖损坏库）；首次写入随机 `db_generation`，重复 init 保持代次。返回 `binary_version`、`protocol_version`、`schema_version`、`policy_version`（`dynamic-v2`）、`data_dir`、`db_path`、`db_generation`、`created`、`migrated_from`。旧库升级后策略默认为 `legacy`。 |
| `memory list [--state S]` | 列出规则；状态：`pending`/`active`/`paused`/`rejected`/`disabled`。 |
| `memory review [--group-by-term]` | 默认按原顺序列出 `pending` 与 `paused` 规则，保持旧 JSON。显式 `--group-by-term` 返回 `groups`（目标、风险、别名、独立票数/出现次数/天数、feedback、`risk_reasons`）；暂停与冲突在前，其余按独立票、天数、稳定 ID 排序。分组不改变规则 ID、状态独立性或同源唯一性。 |
| `memory approve <id> [--confirm-conflict] [--expected-revision N]` | 批准为 `active`，`revision+1`。无预期版本时沿用旧行为；有预期版本时走单元素批量事务并在过期时返回 `revision_mismatch`。同源已有其他 `active` 时无确认返回 `conflict`；带确认则先将旧 active 置 `disabled`、`revision+1`。对自动 active 显式 approve 会更新 revision、记录人工确认版本并解除自动归属；已人工确认的 active 幂等。 |
| `memory approve-batch [--confirm-conflict]` | stdin 读取 `{"v":1,"confirm_conflict":false,"items":[{"id":"...","expected_revision":N}]}`；返回 `approved` 规则数组。任一项 revision 过期、重复 ID、同批同源不同目标、空批或未确认冲突时整批回滚，不写半份，稳定错误码用于定位。 |
| `memory reject <id>` | 置 `rejected`，保留抑制记录。 |
| `memory disable <id>` | 置 `disabled`，`revision+1`。 |
| `memory delete <id> --yes` | 删除规则、级联删除证据/反馈并清除该词对观察与竞争历史；缺少 `--yes` 返回 `confirmation_required`。 |
| `memory clear --yes` | 事务内删除全部规则/证据/去重记录/观察/统计/竞争/反馈/元数据，重置策略为 `legacy` 并更换 `db_generation`；缺少 `--yes` 返回 `confirmation_required`。不删除外部词典包。 |
| `memory add --source S --target T [--scope personal] [--state pending|active] [--confirm-conflict]` | 手动新增规则；拒绝空串、恒等替换；重复返回 `duplicate`；active 冲突规则同上。 |
| `memory edit <id> [--source S] [--target T] [--confirm-conflict]` | 编辑并 `revision+1`；active 规则改源与已有 active 冲突时需确认。 |
| `memory export --output PATH` | 写出仅含规则与版本的 JSON（文件 `0600`，必要时创建父目录），不含证据、历史正文或 ID；保持原格式。 |
| `memory export-hotwords --output PATH` | 写出已明确确认且 `active` 的目标词文本，一行一个、去重，按独立票/最近使用/词形排序（文件 `0600`）；排除未确认、暂停、含换行目标；不包含错误写法、计数或历史。响应 `path` 与 `terms`。 |
| `memory import --input PATH [--apply]` | 先整体校验（`v`、`kind`、时间、字段、空串/恒等、scope/state/origin/revision）；无效返回 `invalid_export` 且不写半份。预览报告 `duplicates`（含文件内重复、`already_exists`）与 `conflicts`（同源已有规则，带 existing id/target/state）。`--apply` 时新规则统一以 `pending`、`origin=imported` 写入。 |
| `memory cleanup` | 删除超过 30 天的未审/暂停规则及关联证据、过期非 active 证据、过期观察、过期竞争、过期反馈与窗口外汇总；删除先处理反馈/观察再处理 commits；active 规则及有效证据保留。返回移除计数。 |

导出文档形状：

```json
{
  "v": 1,
  "kind": "s2t-memory-export",
  "exported_at": "2026-12-20T02:01:00Z",
  "rules": [
    {
      "scope": "personal",
      "source": "牛维姆",
      "target": "Neovim",
      "state": "pending",
      "origin": "manual",
      "revision": 1,
      "created_at": "2026-12-20T02:00:00Z",
      "updated_at": "2026-12-20T02:00:00Z"
    }
  ]
}
```

## 诊断与策略命令

以下只读命令不创建数据目录、不初始化数据库、不执行迁移；数据库不存在或旧 schema 返回 `not_ready`/`schema_too_new`。成功响应均为单 JSON 对象，带 `"v":1,"ok":true`，字段如下：

| 命令 | 作用与主要字段 |
|---|---|
| `stats` | `policy`（`mode`/`version`/`auto_confirmed_version`）、`window`（`days=30`、UTC 日期与起始时间）、`recordings`（窗口内有效录音/commit 数）、`skipped`（按原因汇总）、`observations`（`votes`/`occurrences`/`pairs`）、`feedback`（`kept`/`reverted`/`competing`/`unknown`/`attributable`/`samples`/`explicit_negative_rate`）、`qualifications`（按类别资格与 Wilson 区间/阻断原因）、`rules`（各状态数、`auto_active`、`confirmed_active`）。 |
| `observations list [--show-words] [--category C] [--limit N]` | 按词对聚合 `category`/`votes`/`occurrences`/`days`/`state`（`insufficient`/`ready`/`conflict`/规则状态）。默认隐藏 `source`/`target`；仅显式 `--show-words` 返回词形。类别：`case_separator`、`term_like`、`latin_near`、`cjk_homophone`。 |
| `evaluate` | `window`、`active_policy`、`recordings`、`feedback` 与 `strategies` 分列。每个策略含 `strategy`、`active`、`decided`、`consistent`、`conflict`、`unknown`、`coverage`、`coverage_ratio`、`excluded` 及 `excluded_breakdown`（`applied`/`protected`/`overturned`）、`conflict_ratio`、`unknown_ratio`、`consistent_ratio`、各比例双侧 95% Wilson 区间（分母为零为 `null`）、`has_decided_samples`、`qualified_categories`、`has_qualified_category` 及 `categories` 明细（`decided`/`consistent`/`conflict`/`unknown`/`coverage*`/`excluded*`/各比例和区间/`qualified`/`blockers`/`samples`/`observation_votes`）。策略标签为 `fixed-1`、`fixed-2`、`fixed-3`、`dynamic-v1`、`dynamic-v2` 及窗口内历史策略版本。 |
| `explain --source WORD` | 仅对显式点名词查询：`status`（`no_record`/`insufficient`/`conflict`/`ready`/`pending`/`active`/`paused`/`rejected`/`disabled`）、`reasons`、`pairs`（`target`/`category`/`votes`/`occurrences`/`days`/`feature`/反馈统计/审查差额/自动票数与天数差额/类别资格字段与阻断原因/`veto_reasons`/`rule`）、`rules`（`auto`/`confirmed`/版本）、`competing_targets`、`qualifications`。无记录时返回 `no_record`，不从全局跳过计数推断该词历史。 |
| `memory policy [--mode legacy\|shadow\|auto] [--confirm-version V]` | 不带 `--mode` 为只读查询；写入需打开可写库。切换到 `auto` 必须 `--confirm-version dynamic-v2`，且同策略版本窗口内至少存在一个合格类别（同一类别的可判定数 `n >= 20`、一致率 Wilson 下界 `>= 0.80`、未知率 `<= 0.50`）；否则返回 `confirmation_required`、`policy_version_mismatch` 或 `policy_not_evaluated`。响应含 `policy`、`demoted`；启用 `auto` 时另含观察模式提示 `notice`。非法模式返回 `invalid_policy_mode` 且不写库。 |
| `setup` / `help setup` | 不打开数据库、不创建目录。`setup` 输出 `setup.binary`（当前版本、`protocol_version`、`schema_version`、`policy_version`、可执行文件和构建、安装、验证命令）、`setup.skills`（`s2t-memory-analyze`、`s2t-memory-setup`、`s2t-memory-dictionary` 的 `skills/` 源路径、全局 `targets` 与 `project_targets`）、`setup.skill_install_commands`、`setup.skill_install`（全局/项目级安装命令、目标与源目录优先级）、`setup.config`（数据目录优先级、环境变量、S2T.nvim `memory` 配置示例）、`setup.database` 安全步骤与 `setup.safety` 说明，供用户/agent 安装升级。顶层 `--help` 的 `after_help` 同时给出快速步骤。 |
| `install-skills --scope global\|project [--project-dir PATH] [--skills-dir PATH]` | 不打开数据库、不创建数据目录。把 `skills/` 下三个 skill 复制到全局（`$HOME/.agents/skills`、`$HOME/.claude/skills`）或项目级（`<PROJECT>/.agents/skills`、`<PROJECT>/.claude/skills`）目录，只替换 `s2t-memory-analyze`/`s2t-memory-setup`/`s2t-memory-dictionary`，保留其他 skill。源目录优先级：`--skills-dir` > `S2T_MEMORY_SKILLS_DIR` > `./skills` > `<binary dir>/skills`；写入前校验三个 `SKILL.md`。缺少 `--project-dir`、项目根不存在或源无效分别返回 `bad_arguments`、`not_found`、`skills_not_found` 且不写目标。成功响应含 `install_skills.scope/root/source/skills/targets/installed/verify_commands/next_steps/notice`。 |

策略参数（实验起点，改变需换版本）：`case_separator` 送审 1 / 自动 2 票且 1 天；`term_like` 送审 1 / 自动 3 票且 2 天；`latin_near` 送审 2 / 自动 3 票且 2 天；`cjk_homophone` 送审 3 / 禁止自动。固定策略只改变票数门槛（1/2/3）且不看独立天数，共用同类别的目标资格与硬性否决。`dynamic-v2` 额外要求类别资格且每次晋升重新检查本类；类别资格取本事件前窗口。关闭 `auto` 或策略版本升级时，仅把版本/修订仍匹配的自动 active 规则退回 `pending` 并递增 revision，人工确认规则保留。

## 增强模式、建议与原子确认（协议 1 增字段）

`analyze`、`correct`、`learn` 的 stdin 请求可带可选 `mode`: `"off" | "suggest" | "protect"`，缺省 `"suggest"`；未知值/缺失字段外的非法模式返回 `invalid_request`。所有响应仍带 `"v":1`，新增字段/命令均为协议 1 增字段，不改变既有字段含义。

- `mode="off"`：不加载轻量词表；`analyze`/`correct`/`learn` 走原有精确/核心路径，`"enhancement":"off"`。
- `mode="suggest"`：`analyze` 使用字素对齐/轻量最长匹配边界增强（无数据库；`applied` 非空时保持核心 revert-first 语义），`decisions` 额外含 `before_bytes`/`after_bytes`/`protected`/`boundary_confirmed`（核心回退路径字段同旧版）；`correct` 在单次只读 `MemorySnapshot` 上返回 `suggestions`（最多 3 个，字段 `start`/`end`/`source`/`target`/`matched_form`/`matched_kind`/`support`/`reasons`/`score`），**与 `applied` 分离，不修改 `text`/`applied`**；`observe=true` 仍返回原文与空 `applied`，但可返回只读建议；`learn` 在原单事务 learn 之后返回 `enhanced_candidates`（`source`/`target`/`reason`/`occurrences`），不自动创建规则、不参与 auto 晋升，已存在词对/抑制/最终文本不含目标的候选被过滤。
- `mode="protect"`：`correct` 仅对当前 revision 明确自动生效的 active 规则在生成输出和 `applied` 前拦截高风险短词命中并重算剩余 `display_bytes`（`interceptions`）；人工/来源不明规则保持原输出，仅在 `warnings` 报告风险。`observe=true` 不改文。
- `correct` 响应新增字段：`mode`、`enhancement`（`off`/`available`/`unavailable`）、`suggestions`、`warnings`、`interceptions`。数据库不可读/未初始化/损坏/较新 schema 仍 fail-open（原文、`applied:[]`、`db_generation:null`、`not_ready:true`、退出 0，stderr 仅错误码）。显式 `--resources-dir`/`S2T_MEMORY_RESOURCES_DIR` 指向缺失或无效词表时回退精确路径并返回 `enhancement:"unavailable"`（默认使用嵌入二进制内的词表）。
- `learn` 响应新增 `mode`、`enhancement`、`enhanced_candidates`；`analyze` 响应新增 `mode`、`enhancement`。`setup` 响应新增 `enhancement`（`modes`、`default_mode:"suggest"`、`enhance_options` 编译能力、`qualified_options:["unicode","pinyin","spelling"]`、`experimental_options:["index"]`、`enhance_flag`、`qualified_build_command`、`experimental_build_command`、`baseline_build_command`、确认命令与说明）。
- `correct --enhance <LIST>`：可选逗号列表，缺省/空字符串为空集合；重复项去重；仅接受当前二进制编译的 `unicode`/`pinyin`/`spelling`/`index` 子集，未知或未编译项返回 `bad_arguments`（退出码 2，不创建数据目录）。不增加 stdin 字段；`mode=off|protect` 忽略有效列表；`mode=suggest` 只运行点名的增强。正式发布构建默认编译 `unicode,pinyin,spelling`（`cargo build` 默认 features）；`--no-default-features` 为无增强基线构建，`index` 为实验项。响应字段不变，仍为只读 `suggestions`；新理由使用稳定枚举（如 `unicode_nfc_equivalent`、`unicode_width_fold_equivalent`、`pinyin_homophone`、`pinyin_tone_only`、`pinyin_near_initial`、`spelling_levenshtein_1/2`、`context_strong_target`、`context_technical_template`），不输出拼音或上下文正文。增强开关不改变正文、`applied`、学习、撤销、审批或数据库状态。
- 新命令 `memory confirm` 从 stdin 读取 `{"v":1,"db_generation":"g-...","action":"add"|"approve","...","related_rules":[{"id":"r-...","revision":N}]}`（`add` 需 `source`/`target`/可选 `state` 默认 `active`；`approve` 需 `rule_id`/`expected_revision`/`expected_source`/`expected_target`，可选 `confirm_conflict` 默认 `false`）。在单个立即写事务中重读并校验 `db_generation`、`related_rules` 版本、规则版本/词形、`rejected|disabled|paused` 词对及暂停来源抑制、同源 active 冲突；任一失败整笔拒绝且零写入，返回稳定错误码：`stale_generation`、`stale_suggestion`、`suppressed`、`revision_mismatch`、`conflict`、`duplicate`、`invalid_rule`。成功返回 `{"v":1,"ok":true,"rule":{...}}`。既有 `memory add`/`approve`/`approve-batch` 参数与行为不变。
- 回退/关闭：请求 `mode:"off"`、省略/清空 `--enhance`、换回 `--no-default-features` 基线二进制或移除显式 `--resources-dir` 即回退精确/基线路径；数据库 schema 6 与已有规则/代次不变，无需迁移或清空。

## 错误码

| 类别 | 代码 |
|---|---|
| 传输/参数 | `bad_arguments`、`invalid_json`、`invalid_utf8`、`invalid_request`、`version_mismatch`、`invalid_response`（插件侧）、`skills_not_found` |
| 核心分析 | `input_too_large`、`too_many_stages`、`no_stages`、`invalid_range`、`change_text_mismatch`、`reconstruction_mismatch` |
| 存储 | `not_ready`、`schema_too_new`、`db_corrupt`、`migration_failed`、`conflict`、`not_found`、`duplicate`、`revision_mismatch`、`invalid_rule`、`invalid_request`、`confirmation_required`、`invalid_policy_mode`、`policy_not_evaluated`、`policy_version_mismatch`、`invalid_time`、`invalid_export`、`stale_generation`、`stale_suggestion`、`preview_required`、`suppressed`、`io_error`、`db_error` |
| 插件客户端超时/进程 | `timeout`、`cancelled`、`cli_unavailable`、`cli_failed` |

## 兼容性规则

- 仅增字段时保持 `v=1`；改变字段含义或删除字段需升 `v`。调用方必须拒绝未知 `v`。
- 插件版本握手还要求 `protocol_version == 1`；兼容 schema 6 的客户端接受 `schema_version <= 6`。旧客户端遇到更高 schema 时以 `schema_too_new` 拒绝写入并降级原文，不得绕过握手或隐式删库。升级前先备份，再换兼容客户端与新二进制并显式执行 `memory init`。
- `correct` 只读路径对 schema 1/2 旧库返回原文与 `not_ready:true`，不迁移、不覆盖；只有显式 `memory init`（或写路径打开）才在串行立即写事务中升级并生成 `memory.sqlite3.bak.v<old>`（`0600`）。缺失、损坏、未来版本库同样按既有降级语义处理。
- schema 2 新增表：`policy_state`、`rule_meta`、`observations`、`daily_stats`、`skip_daily`、`telemetry_daily`、`competitions`。schema 3 追加 `observations.extra_hits`、`feedback_daily`、`feedback_occurrences` 与 `strategy_coverage` 表。schema 4 追加 `projects`、`project_packs`、`project_terms`、`project_rejections` 与 `project_export_grants` 表。schema 5 追加 `dictionaries`、`dictionary_versions`、`dictionary_terms`、`dictionary_aliases`、`dictionary_index` 与 `dictionary_export_grants` 表。schema 6 给 `rules` 追加 `match_mode`（`exact|case_insensitive|normalized`，NOT NULL DEFAULT `exact`，CHECK 约束）；迁移不改已有行其他字段，导出/导入 JSON 带 `match_mode`，旧导出缺字段按 `exact` 读取。JSON 导出仍只包含规则与版本信息，不含观察、反馈、统计、录音 ID 或证据；热词导出只包含确认目标词正文。

## P0/P1 经验增强协议（协议 1 兼容增字段，schema 6）

所有新增字段均为协议 v1 的可选增字段；`experience` 中每个布尔开关缺省为 `true`，请求不携带 `experience` 时默认启用已实现的 P0/P1 能力。需要旧行为时显式发送对应 `false`；全部开关显式 `false` 可复现 P0 之前的请求语义、输出字段与存储副作用。未知选项、类型错误、缺少必填作用域或超限列表返回 `{"v":1,"error":{"code":"invalid_request"}}`，退出 2，且无写入。回滚方式为逐项 `false` 或使用兼容旧 schema 的旧二进制并恢复迁移前备份。

### correct：`experience` 对象

布尔开关均默认 `true`，可逐项发送 `false` 关闭：
- `context_v2`：局部语境与完整词边界；时间和日常话题只作弱证据，强证据要求紧邻动作动词/技术后缀或同分句同目标可靠形式；短窗不得截断完整词或绕过拒绝。理由使用稳定枚举（`context_technical_template:<anchor>`、`context_strong_target`、`context_v2_weak_negative:<marker>` 等）。
- `aliases_v2`：多别名独立支持与 `related_rules` 元数据（`[{"id":"r-...","revision":N}]`），同一规则/规范化别名/事件只计一次；只读查询不增加证据。
- `technical`：有限词典识别拆分字母、逐位中文数字、数字型号、受限版本号（含 `点`）与 `加加` 符号读法；未知缩写/普通数量/任意数字串不产生建议。词典来自嵌入 `resources/technical.json`，`--resources-dir` 中存在 `technical.json` 时覆盖。
- P1：`project_enabled`（`false` 时忽略 `project_id`/`project_revision`，不读取项目表）、`document_enabled`（`false` 时忽略 `document_terms`）、`session_enabled`（`false` 时忽略 `session_terms`）。上下文必须由调用方提供：`project_id`（本机不透明 ID，对应已存项目包）、`project_revision`（可选，不匹配返回 `stale_suggestion`；项目不存在/缺失来源返回 `not_found`）、`document_terms`（最多 32 项 `{"target":..,"alias":..}`，由适配层按需提取）、`session_terms`（最多 64 项 `{"source":..,"target":..,"age_seconds":N}`，由适配层维护会话并传入，`age_seconds >= 1800` 的条目忽略）。CLI 不自行扫描项目文件、不持久化文档/会话词；`correct` 只读建议，不生成 active 规则。

响应保留原字段；`suggestions` 最多 3 条、不重叠、`start`/`end` 为原文 UTF-8 字节半开区间、`source` 必须等于原文切片，不能修改 `text`/`applied`。启用新评分时建议按起点升序返回；原字段语义不变。可选建议元数据 `related_rules`、`origin_kind`（`personal|project|document|session|technical|dictionary`）；项目请求响应带顶层 `project_revision`。精确 active 规则仍先应用且不参与建议；项目/文档/会话/技术来源均为只读建议，不生成 active，不进入学习证据或热词导出。`mode=off` 不加载增强资源；`observe=true` 返回原文与空 `applied`，可携带只读建议。

### analyze / learn：`experience`

- `learning_guard` 缺省 `true`；显式 `false` 复现 P0 之前的旧输出与旧学习策略（不返回 `guard`/`guard_diagnostics`/`format_preferences`）。
- `analyze` 默认响应新增 `guard` 原因计数对象；决策本身不变。显式 `{"learning_guard":false}` 时不输出 `guard`。
- `learn` 默认开启 `learning_guard` 与 `project_enabled`（均可逐项发送 `false`）：开启后按附录 B 共用分类只允许 `Revert`/`ReliableTerm` 产生规则或正票；数值、否定、意图重写、纯格式偏好、保护区等被排除项在 `guard_diagnostics` 与 `skipped` 中以 `guard_*` 原因计数，不创建规则/观察/证据/反馈。人工纯大小写/分隔符修改仅在响应 `format_preferences` 中给出本次 `{"kind":"format_preference","source":..,"target":..}` 提示，不进入 `enhanced_candidates` 或任何票表；无人工修改的自动排版不产生提示。`project_enabled` 为 `true` 且提供 `project_id` 时在事务内追加项目拒绝对抑制（`project_rejected_suppressed`），不绕过全局拒绝；项目不存在返回 `not_found`。`project_enabled:false` 时忽略 `project_id`。关闭 `learning_guard` 时完整保留既有 legacy/shadow/auto 策略。

### format（独立只读命令）

stdin：`{"v":1,"text":"..."}`；无需、也不打开数据库。输出：
```json
{"v":1,"status":"ok","text":"预览稿","edits":[{"start":6,"end":6,"replacement":" "}]}
```
`edits` 按原文起点排序，当前只允许在汉字与完整拉丁术语或含字母的数字型号（如 `3601P`）交界插入一个空格，纯数字不处理；保护区、行尾、缩进、换行、Emoji、组合字符和受保护字节保持不变。`status:"unavailable"`（例如测试钩子 `S2T_MEMORY_FORMAT_ENGINE=off|unavailable`）时返回原文、空 `edits`。预览取消/关闭不写任何学习证据。

### memory reject-suggestion

stdin：
```json
{"v":1,"db_generation":"g-...","source":"未入库来源","target":"目标","scope":"personal|project","project_id":"prj-...","project_revision":2,"related_rules":[{"id":"r-...","revision":1}]}
```
- `scope` 缺省为 `personal`；项目拒绝必须显式提供 `scope="project"` 与 `project_id`、`project_revision`，个人拒绝携带项目字段或缺少必填作用域返回 `invalid_request`。
- 个人：单事务校验代次（`stale_generation`）、`related_rules` 存在且 revision 一致、词对合法且尚未入库（`stale_suggestion`），插入一条 `origin=manual,state=rejected,revision=1` 记录；不产生正证据/观察，拒绝只绑定该词对。失败零写入；后续确认遇到该拒绝返回 `suppressed`。解除用 `memory delete <id> --yes`。
- 项目：单事务校验代次/项目 revision，写独立 `project_rejections`，不修改词典，递增项目 revision；返回 `{"v":1,"ok":true,"scope":"project","project_id":..,"revision":N,"source":..,"target":..}`。局部拒绝只影响本项目，全局拒绝优先且在所有项目生效；项目拒绝不停止全局 active 精确规则。

### memory project

全部命令读取 stdin JSON（含 `v:1`，持久变更另需 `db_generation`、`project_id`、`project_revision`）。持久变更成功响应带 `{"v":1,"ok":true,...,"revision":N}`：

| 子命令 | 输入与语义 |
|---|---|
| `preview` / `refresh` | 只读 Markdown 按需提取；`refresh` 等同强制重读（`force_refresh=true`），不写数据库。 |
| `pin` / `forget` | 校验固定配置/清除临时状态；缓存与持久配置由适配层管理，不写数据库。 |
| `import` | 完整校验包（`format_version:1`, `pack_id`, `version>=1`, `license` 非 NOASSERTION/unknown, `source`, 非空 `terms` `[{source,target}]`, 可选 `files` 相对路径且禁止越界/反斜杠/隐藏穿越与总大小上限）后在单事务写入并切换为当前版本；新项目使用 `project_revision:0`，已有项目必须等于当前 revision。同版本同 digest 幂等，不同 digest 报 `conflict`。 |
| `enable` / `disable` | 按 `pack_id`（可选，缺省作用于当前包）启停；不删除数据；递增项目 revision。 |
| `rollback` | 按 `pack_id` 回滚到 `to_version` 或上一个版本；递增项目 revision，不复用旧 revision。 |
| `save` | 保存人工项目候选词（`source`,`target`，可选 `state` 仅允许 `candidate`，`active` 返回 `invalid_rule`）；只作候选，不得 active；递增项目 revision。 |
| `unreject` | 显式移除项目拒绝对；不存在返回 `not_found`；递增项目 revision。 |
| `allow-export` | 显式授权项目目标词及来源版本导出（`target`,`source`，可选 `pack_id`,`pack_version`）；被拒返回 `suppressed`，当前版本不含该来源返回 `stale_suggestion`；递增项目 revision。失效、停用、被拒或换版本后旧授权不沿用。 |

预览/缓存请求字段：`root`、可选 `current_file`、`module`、`pinned`（最多 2 个项目内 `.md` 相对路径）、`force_refresh`、`saved_path`、`cache.docs`、`state`、`options.{initial_limit,batch_limit,max_table}`。响应含 `status`（`ok|baseline`）、`module`、`terms`（每项 `key/display/count/docs/pinned/glossary/change`）、`removed`、`reasons`（仅原因码与相对路径/计数，不含正文与绝对路径）、`stats`（`candidate_paths/files_read/bytes_read/cache_hits/content_reads/module_keys` 等）、`next_state`、`next_cache`。

- 选源顺序：固定文档（≤2）→ 当前 Markdown（≤1，已保存版本）→ 最近模块 `README.md`（当前目录起最多向上 3 级，遇首份可用即停）→ 根 `README.md`（≤1）；按序去重，空位不搜索补齐。最多 7 个候选路径探测、读取 5 份、单份 128 KiB、总计 384 KiB；读取前按元数据检查预算，读取中增长/变化整份丢弃。
- 从可信根目录句柄逐层 `openat` 并拒绝符号链接，`fstat` 核对常规文件、dev/ino/大小/mtime；隐藏目录、第三方/生成目录、`.gitignore` 忽略文件（状态不确定时跳过）及任一层符号链接均不读；固定文档同样受限。
- 只使用真实文件解析结构（`pulldown-cmark`），跳过代码块/HTML/图片地址/链接 URL/命令/路径/哈希/纯数字/函数调用等，提取术语表首列、标题、独立行内短术语和正文技术词；全半角规范化合并，超长术语跳过；模块唯一规范化键超过 8192 时撤掉本轮模块结果、状态回 `baseline`。初始最多 100 项、每批补入/替换最多 10 项、临时表上限 500 项；频次归零立即移除，满表仅严格更高频可替换末位；未入选不排队，个人确认规则不受淘汰影响。
- 会话词每次 `correct` 最多 32 个 `document_terms`；`correct` 永不访问项目文件；适配层缓存失效、模块切换撤旧结果、请求序号丢弃过期任务。

### memory export-hotwords 增项

新增 `--sort legacy|relevance`（缺省 `legacy` 保持旧输出）、`--limit N`、`--project-id <ID>`。`relevance` 先按作用域/拒绝/暂停过滤，再按当前项目相关性、近期确认/使用时间、使用频次、纠错次数、稳定目标键排序；只输出人工确认 active 目标与已显式 `allow-export` 且来源版本仍有效的项目目标，去重、原子替换、权限 `0600`。未确认项目词、文档候选、会话临时词与未确认推断不导出。

### setup 能力协商与 schema 6

`setup` 响应新增 `experience_capabilities`（协议/schema 版本、各命令支持的 `experience` 字段、`default_enabled` 缺省开关与 `opt_out`/`rollback`、`requires_caller_context` 调用方上下文说明、`experimental` 实验边界、`format_preview`、文档/会话/项目限制、能力命令清单）。新客户端应先读取能力，再仅发送已声明能力字段；缺少作用域或确认能力时禁止退化为个人批准。跨语言音译实验、`--enhance index` 与自动学习策略仍属实验/显式启用通道，不随默认开关启用。schema 4 在 schema 3 基础上新增 `projects`、`project_packs`、`project_terms`、`project_rejections`、`project_export_grants`（外键关联项目，个人规则表保持 `scope='personal'` 不变）；schema 5 追加 `dictionaries`、`dictionary_versions`、`dictionary_terms`、`dictionary_aliases`、`dictionary_index`、`dictionary_export_grants`。显式 `memory init` 在锁内备份 `memory.sqlite3.bak.v<old>`（0600，schema 4→5 为 `bak.v4`，schema 5→6 为 `bak.v5`）、目录 0700，保留个人 generation/revision/证据/策略；`clear --yes` 同事务清除项目表、词库表并轮换 generation，不删除库外文档/包文件或外部 Skill 草稿。个人导出不含项目表/词库表。错误码新增 `fault_injected`（仅测试故障注入钩子触发）；测试钩子 `S2T_MEMORY_FAULT` 支持 `migration_abort`、`project_import_abort`、`project_rollback_abort`、`reject_abort`、`dictionary_import_abort`、`dictionary_rollback_abort`、`dictionary_delete_abort`，与 `S2T_MEMORY_NOW`/`S2T_MEMORY_GENERATION` 同类，仅用于隔离故障夹具，不绕过代次、时间窗或作用域校验。

### S2T.nvim 适配层接入说明

- 本地生成不透明 `project_id` 并持久映射可信项目根；不同根不复用同名 ID。`correct`/`learn` 不发送绝对路径；预览请求的路径必须是项目相对安全路径，固定/缓存以项目、模块、配置版本和文档相对路径为键。
- 适配层在内存维护模块文档缓存（按大小/mtime/保存事件失效，手动刷新强制重读）与学生会话表（随机会话 ID、默认 1800 秒闲置过期、最多 64 项 LRU，切换项目清空；“仅本次接受”不传长期学习证据）。CLI 每次独立进程，不持久化会话或文档状态。
- 适配层保留原文、精确纠正展示稿、`applied` 与原文↔展示范围映射；仅最终成功投递才提交一次 `learn`（人工编辑快照排除已接受建议/工具排版；精确 `applied` 引用随展示位移更新）；取消/失败不写库。确认/拒绝/项目保存须在确认窗口后显式执行。
- 进度/预览 UI 必须能展示 `format` 预览并支持取消/撤销；不能展示时保持排版关闭。所有新能力通过 `setup.experience_capabilities` 协商，未知选项错误按 `invalid_request` 处理。


## 字典导入、版本与授权热词协议（协议 1 兼容增字段，schema 6）

### memory import（旧 JSON 与 CSV）

- 默认（省略 `--format` 或 `--format json`）保持旧导出 JSON 解析、字段与响应不变。显式 `--format csv` 解析固定表头 `source,target`（可选第三列 `match_mode`，缺省 `exact`）的 CSV（UTF-8，允许 BOM/CRLF、标准引号与 `""` 转义、逗号字段；拒绝控制字符/空词/恒等词对/超 256 字节）。
- CSV 预览只读、不迁移、不清库/清理，返回 `v/ok/applied:false/total/valid/to_import/imported/duplicates/conflicts/invalid/preview_token`；`duplicates`/`invalid` 项带稳定行号 `line` 与原因码（未知模式 `invalid_match_mode`、不支持来源 `unsupported_source`）。任何无效行或同源冲突使 `--apply` 整批返回 `invalid_export`/`conflict`，零部分写入；`--apply` 必须同时提供 `--preview-token`，缺失返回 `invalid_request`，输入或库状态变化返回 `stale_suggestion`。成功写入 `state=pending,origin=imported` 的个人规则，批准前不改变正文；未指定 token 的旧 JSON `--apply` 行为保持不变。

### memory dictionary

- `memory dictionary import` 预览响应新增可选只读 `rule_suggestions`（来自标准词小写变体或显式别名；字段 `source`/`target`/`recommended_match_mode`/`reason`/`source_origin`/`risk`/`coverage_examples`/`not_covered_examples`/`confirmation_required`；来源等于目标时只保留词典项不生成空操作建议；词典 apply 不会写入或激活个人规则）。
- 子命令：`import --input FILE --format txt|json --name NAME --scope personal|project [--project-id ID] [--source TEXT --license LICENSE --source-type project|document|user|inferred] [--apply --preview-token TOKEN]`、`list --scope ...`、`show --name ... --scope ... [--version N]`、`enable|disable --name ... --scope ... --expected-revision R`、`rollback ... [--to-version N]`、`delete ... --expected-revision R --yes`、`allow-export|revoke-export ... --target TARGET [--version N]`。
- JSON 字典格式：`{"kind":"s2t-memory-dictionary","format_version":1,"source":"...","license":"...","terms":[{"target":"...","aliases":["..."]|null,"source_type":"project|document|user|inferred"}]}`；TXT 每行一个标准词，来源/许可由参数补齐。外部空白先去除后校验；大小写与内部空格保留；单词 ≤256 UTF-8 字节；标准词+别名合计 ≤10,000（超出报告 `term_limit_exceeded`，不截断）；别名指向多目标列入 `conflicts`；未知许可/缺来源/无效 schema 为 `invalid_export`。
- 预览响应（`mode:"preview",applied:false`）：`scope/project_id/name/dictionary_id/expected_revision/current_version/target_version/total/terms/aliases/valid/invalid/duplicates/conflicts/pending_add/pending_remove/unchanged/preview_token/index_version/index_capabilities`；差异项含 `target/aliases/source_type/action/line`。`preview_token` 绑定规范化内容、作用域/项目/名称、库 ID、DB 代次、预期 revision、目标版本、冲突/无效/重复状态与索引能力；同名首次创建要求目标不存在，旧项目包同项目同名返回 `conflict`；同内容不升版/不增 revision。
- 提交 `--apply` 在单个立即事务内重验 token 与全部约束，成功响应含 `dictionary_id/scope/project_id/name/version/revision/enabled/changed/terms/aliases/index_version/index_capabilities`；失败只返回稳定错误码，不回显正文。版本不可变；回滚切换当前指针并保留历史，后续版本号为历史最大版本 +1；停用状态跨更新/回滚保留；更新/回滚/删除清除该库全部导出授权。管理响应含 `revision`/`enabled`/`current_version`/`version`/`target`/`removed` 等字段。
- 词典检索：`correct` 在同一只读事务中纳入已启用个人库与显式 `project_id` 的已启用项目库当前版本；索引按能力版本（`literal_v1`、`unicode_fold_v1`、`pinyin_v1`、`spelling_v1`）检索候选字面片段/窗口/读音/拼写，仅加载匹配行；不把完整词库放入请求 JSON或响应。词库命中只作为只读建议（`origin_kind:"dictionary"`、理由如 `dictionary_term`），绝不修改 `text`/`applied`，不进入个人确认/混淆学习/自动晋升；`off`/`protect`/`observe` 与损坏库既有语义不变。响应可选 `dictionary_report`（`dictionaries`、`requested_channels`、`available_channels`、`compiled_enhancements`、`skipped_channels`、`matched_forms`）；能力缺失跳过并在 `skipped_channels` 报告 `reason:"capability_unavailable"` 或 `index_version_mismatch`。可选请求 `experience.dictionary_diagnostics:true` 返回只读 `dictionary_diagnostics`（`dictionary_candidates`/`suggested_targets`/`candidate_count`）。

### memory export-hotwords 字典授权

- `--dictionary NAME --scope personal|project [--project-id ID]` 仅导出该库**当前启用版本**中由 `allow-export` 显式授权且仍存在于当前版本标准词表的目标；别名、来源、库 ID、其他项目与其他词不输出；默认无 `--dictionary` 的个人导出保持原行为且不含项目/词库数据。停用、无授权、撤销、更新/回滚清除旧授权后均导出 0 条；文件去重、每行一个目标、原子替换且权限 `0600`。

## 规则匹配模式协议（协议 1 兼容增字段，schema 6）

- `rules` 新增 `match_mode`，枚举固定 `snake_case`：`exact`（默认）、`case_insensitive`、`normalized`。JSON 字段缺省为 `exact`，未知值报 `invalid_request`/`invalid_export`。`normalized` 来源仅接受 ASCII 英数词段及约定分隔符（1–4 个横向空白或一个短横线两侧各 0–1 空白），无分隔符来源只允许大小写/宽度变化；拒绝首尾分隔符、空词段与不支持字符（`invalid_rule`/`unsupported_source`）。
- 管理命令新增/扩展：`memory add --match-mode M`、`memory edit --match-mode M [--expected-revision N]`（可仅改模式，递增 revision、使实验/自动归属失效；同值重复提交不增加版本；携带预期版本不匹配返回 `revision_mismatch` 且零写入）、`memory approve [--match-mode M] [--preview-token T]`、`approve-batch` 项支持可选 `match_mode`/`preview_token`、`memory confirm` 的 `action=add|approve` 支持可选 `match_mode`/`preview_token`（add 缺省 `exact`；approve/edit 缺省继承当前模式）。`list`/`review --group-by-term` 规则项含 `match_mode`，分组别名另含 `recommended_match_mode`、`recommendation_reason`、`recommendation_risk`、`coverage_examples`、`not_covered_examples`。
- `memory preview --source S --target T --match-mode M [--text TEXT] [--rule-id ID]` 只读：返回 `baseline`/`proposed`（`text`/`applied`/`diagnostics`）、`recommended_match_mode`、`coverage_examples`、`not_covered_examples`、`simulated`、`sample_text`、`conflicts`、`short_word_risk`、`preview_required` 与可选 `preview_token`。`diagnostics` 每项含 `rule_id`/`revision`/`match_mode`/`rule_source`/`rule_target`/`source_bytes`/`from`/`to`/`reason`/`applied`/`winner_rule_id`；理由含 `matched`、`protected`、`boundary`、`already_canonical`、`ambiguous`、`overlap`、`shadowed_by_exact`、`merged_same_target`、`invalid_source`。预览不写库、不清理、不更新统计；未传 `--text` 时生成示例并标 `simulated:true`。
- 两字符及以下纯英文来源放宽模式必须先预览：写事务内复核绑定 `db_generation`、规则内容、目标模式与相关规则版本/状态的 `preview_token`；缺失返回 `preview_required`，过期返回 `stale_suggestion`。`add`/`edit`/`approve`/`approve-batch`/`confirm`/`mode-apply` 均不得绕过。
- `memory mode-preview --ids ID,... [--to-mode M] [--samples FILE.jsonl] [--details] [--output FILE]` 只读：输出 `manifest`（`kind:"s2t-memory-mode-manifest"`，含 `db_generation`、`entries`：规则 ID、预期版本、来源/目标、原/新模式、推荐模式/理由/风险、冲突、`preview_token`、`selected`；`skipped` 记录短词/冲突/已是目标模式等排除原因；可选 `samples` 回放汇总：句数、变化句数、命中数、冲突/保护/边界候选数、有标注时整句正确率与由对变错行号，`--details` 才含明细文本）。`memory mode-apply --manifest FILE` 仅处理 `selected:true` 条目，在单个立即写事务中校验代次、版本、旧模式、规则来源/目标、最新冲突与令牌；任一失败整笔回滚零写入。输出 `applied` 与 `reverse_manifest`（反向模式、变更后 revision，可再次 mode-apply 回滚）。
- `correct` 请求可选 `"diagnostics":true` 时在响应附加只读 `diagnostics`（同 preview 字段）；缺省不返回，普通纠错响应结构不变。`analyze`/`learn` 在启用增强且 `learning_guard` 开启时返回可选 `rule_suggestions`（`source`/`target`/`recommended_match_mode`/`matched_match_mode`/`reason`/`risk`/`before_bytes`/`after_bytes`；`learn` 另含 `segment`），仅作提示，不写 pending/正票/active。

### 个人规则首字母拆分扩展（逐条确认，协议 v1 增字段）

- 发现：`analyze`/`learn` 在增强开启（`mode != "off"`）且 `learning_guard` 开启时额外返回只读 `split_suggestions`（关闭时不输出该字段）。
  - `analyze`（无库、只读）元素字段：`source`/`target`/`joined_source`（去掉该处横向空白的拼接来源）/`proposed_source`/`reason`（`"split_first_letter"`）/`before_bytes`/`after_bytes`（完整词段在原文/修改后文本中的 UTF-8 半开字节范围）/`decision_index`；不含规则 ID，不关联数据库。
  - `learn` 元素字段：`rule_id`（`Option`，歧义或缺省省略该键）、`expected_revision`、`candidate_rule_ids`、`source`（观察到的分写来源）、`proposed_source`（新规则来源：原首字母 + 一个普通空格 + 原余段）、`rule_source`（当前规则来源）、`target`、`old_match_mode`、`proposed_match_mode`（固定 `normalized`）、`reason`（可执行时为 `confirmed_rule_split_match`，否则为阻碍原因码如 `conflict`/`suppressed`/`duplicate_rule`）、`applicable`、`before_bytes`/`after_bytes`、`segment`。
  - `learn` 只对 ASR 人工编辑、非撤销、未跨段被推翻、拼接后按 ASCII 大小写折叠与某条**当前版本已明确确认且非自动晋升**（`rule_meta.confirmed_revision == revision` 且非当前版本 `auto_revision`）的 personal active 连写规则来源相等、且目标逐字一致的编辑给出关联；已覆盖的来源跳过。被关联的相同编辑不再进入普通候选、正票观察或自动晋升，同请求其他独立编辑照常学习；事件仍正常去重并提交 commit。目标冲突、受抑制（rejected/disabled/paused）、同键重复、丢失旧连写有效替换或歧义时返回 `applicable:false` 与只读原因，绝不自动选择或强制覆盖。
  - 词形推断只接受：单个 ASCII 字母 + 1–4 个横向空白（空格/制表/全角空格，不含换行）+ 至少两个 ASCII 字母，且前后为完整非标识符边界；`C maximum` 只按完整词段处理（拼接为 `Cmaximum` 不会误关联 `Cmax`），`ABC max`、`Cm ax`（首段非单字母）不产生关联。确认后规则来源形如 `"C max"`（`match_mode:"normalized"`），沿用既有 `normalized` 完整语法：0–4 个横向空白、一个短横线两侧各 0–1 空白、ASCII 大小写与白名单全角英数/空格/连字符转换，保持原目标、完整标识符边界、保护区、精确优先级与非递归匹配。
- `memory split-preview --id ID [--text TEXT]`（只读，`open_readonly` 不迁移不清理）或 `memory split-preview --restore JSON [--text TEXT]`（`--restore` 为反向描述 `SplitDescriptor` JSON 字符串，与 `--id` 互斥）：
  - 成功响应 `{"v":1,"ok":true,"preview":{...}}`；`preview` 字段：`rule_id`、`operation`（`"expand"|"restore"`）、`db_generation`、`expected_revision`、`baseline_rule`/`proposed_rule`（`source`/`target`/`match_mode`）、`coverage_examples`/`not_covered_examples`（披露大小写、全角宽度、0–4 个横向空白、短横线及负例影响）、`simulated`、`sample_text`、`baseline`/`proposed`（同 `memory preview` 的 `PreviewSide`）、`old_form_preserved`、`conflicts`、`blockers`（`code`/`rule_id`/`existing_target`）、`applicable`、`preview_required:true`、可选 `preview_token`。
  - 仅当 `applicable:true`（`blockers` 为空）时返回 `preview_token`（`stok-...`）。令牌绑定独立操作标记（`expand`/`restore`）、`db_generation`、规则 ID、当前预期版本、前后 `source`/`match_mode`、目标 `target` 以及全部个人规则的状态/来源/目标/模式/版本/确认与自动归属指纹；预览本身零写入。
  - 恢复预览校验描述符 `rule_id`（不存在报 `not_found`）、`expected_revision`（不符报 `revision_mismatch`）、`target`（不符报 `stale_suggestion`）、来源拆分关系（当前规则 `source` 必须等于 `proposed_split_source(descriptor.source)`，否则 `invalid_rule`）。
- `memory split-apply --id ID --expected-revision N --preview-token T [--db-generation G]` 或 `memory split-apply --restore JSON --preview-token T`（恢复时 `--id`/`--expected-revision` 可省略，从描述符读取；若显式传入也会参与校验）：
  - 在单个 `BEGIN IMMEDIATE` 写事务中完成全部校验与更新，无嵌套事务、永不传递强制覆盖冲突；复用事务内编辑逻辑，沿用规则 ID、`state` 保持 `active`、`revision+1`、更新 `updated_at`、清除实验/自动归属并写入新 `confirmed_revision`。
  - 校验顺序与错误码：缺/空 `--preview-token` 报 `preview_required`（退出 2）；代次与 `--db-generation` 不符报 `stale_generation`；规则不存在 `not_found`；`expected_revision` 与当前版本不符报 `revision_mismatch`；令牌与当前代次/前后规则/相关规则状态重算值不一致报 `stale_suggestion`；新鲜冲突报 `conflict`、受抑制报 `suppressed`、同键重复报 `duplicate`、规则非 active（含 paused）报 `invalid_rule`（`rule_not_active`）。所有失败整笔回滚零写入，stderr 仅输出稳定错误码，不含正文。
  - 成功响应 `{"v":1,"ok":true,"rule":<RuleRecord>,"previous_source","previous_match_mode","previous_revision","db_generation","reverse":{"rule_id","expected_revision","source","match_mode","target"}}`。`reverse` 仅含规则字段与变更后版本，可保存后交给上述 `--restore` 预览/提交入口恢复原来源和模式；恢复产生更高 `revision`，不回退历史版本号，也不会复活已暂停规则。
  - 反馈语义不变：`correct`/`applied` 保留实际命中 `from` 和 UTF-8 字节范围；用户逐字改回该 `applied.from` 触发既有精确撤销，仅暂停当前版本命中的规则并拒绝反向学习，与恢复设置互不混淆。未确认扩展前，上述发现/预览/提交以外的任何升级、`observe`、`mode` 或学习流程都不会替用户开启扩展。
- 撤销与反馈：应用引用 `from` 为原文实际命中变体，`to` 为规则原始 target；撤销/反馈校验调用整段模式匹配（必须消费完整 `from`），非法来源/额外前后缀/错误目标/断开的 UTF-8 范围不暂停规则；反馈聚合仍按原规则与 revision，不自动创建大小写别名。
