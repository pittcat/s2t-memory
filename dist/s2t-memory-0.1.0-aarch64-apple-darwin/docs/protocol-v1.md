# s2t-memory Protocol v1

全局参数：`s2t-memory [--data-dir <PATH>] <command> ...`。`--data-dir` 未给出时读 `S2T_MEMORY_DATA_DIR`，否则使用平台默认目录（macOS `~/Library/Application Support/s2t-memory/`；Linux `$XDG_DATA_HOME/s2t-memory/`，未设时 `~/.local/share/s2t-memory/`）。

## 传输与通用规则

- 调用方以命令数组启动，不拼 shell。正文请求通过 stdin 传单份 UTF-8 JSON；stdout 只输出一个 JSON 对象；stderr 只输出错误码/非敏感诊断，不含正文。
- 退出码 `0`：协议处理成功（含 `correct` 降级返回原文）；非零（当前 `2`）：参数、请求、运行或数据库失败。
- 失败时 stdout 固定形状：
  ```json
  {"v":1,"error":{"code":"conflict"}}
  ```
- 版本握手：所有响应带 `v`；当前 `v = 1`。`memory init` 另返回 `binary_version`、`protocol_version`、`schema_version`；协议不匹配返回 `version_mismatch`，数据库 schema 高于二进制支持返回 `schema_too_new`（不写库、不覆盖）。
- 输入上限（不截断，超限整批放弃）：每个 before/after 侧最多 16 KiB UTF-8、4096 个扩展字素；`learn` 最多 8 个阶段。
- 字节范围统一为 0 起始的 UTF-8 字节半开区间 `[start, end)`，序列化为 `[start, end]` 两元素数组；不得把字素索引直接传给 Neovim。
- 协议枚举固定 `snake_case`。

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
- 候选保护优先于学习：数字/中文数词、否定、参数、路径、URL、命令、密钥样式、长改写、单字、纯新增/删除、英译英默认跳过；中文到拉丁术语替换和大小写/分隔符规范化可送审；紧邻且无法唯一拆分标 `ambiguous`。
- 生成的常见 `reason`：
  `term_like`、`case_normalization`、`separator_normalization`、`whitespace_only`、`protected_number`、`protected_negation`、`protected_parameter`、`protected_path`、`protected_url`、`protected_command`、`protected_secret`、`long_rewrite`、`pure_insert`、`pure_delete`、`single_grapheme`、`english_to_english`、`non_term_replacement`、`ambiguous_split`、`ambiguous_alignment`、`reverted`、`revert_uncertain`、`applied_deleted`、`stale_applied_ref`。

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
- 单字素规则（含「狗」等）永不自动应用；出现在路径、URL、命令、参数或密钥样式上下文中的命中跳过。
- 数据库未初始化、损坏、schema 更新或只读打开失败：仍退出 0，返回原文、`applied:[]`、`db_generation:null`、`not_ready:true`，stderr 给稳定错误码（如 `not_ready`、`db_corrupt`、`schema_too_new`）。

## learn

终态成功时最多提交一次。请求示例（开发计划夹具）：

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
  "skipped": {}
}
```

- 单事务内依次：核对当前 `db_generation`（不匹配返回 `stale_generation:true`，不写库）；核对 `created_at` 在收到时刻前 24 小时至 +5 分钟容差内（否则 `stale_event:true`）；按 `event_id`/`utterance_id` 去重（重复返回 `duplicate:true`）；分析全部阶段；登记 commit 标记、候选规则与证据；按需暂停回退规则；执行过期清理；提交。任何分析/输入错误使整事务回滚，之后同 event 重试仍可成功。
- `segments` 按时间顺序排列；仅 `stage = "asr"` 的人类编辑用于 ASR 规则与撤销统计；`polish_1`、`polish_2` 等 polish 阶段差异只在响应 `skipped` 中计为诊断（`polish_stage_diagnostic`/`polish_revert_diagnostic`），不生成规则或暂停。
- 若后续人工阶段推翻前面候选，或最终文本不包含目标，保守跳过（`overturned`）。模型/内置程序改写不进入人工快照比较。
- 首次观察到的映射进入 `pending`；同句多次出现同一映射计 1 条候选规则，证据行 `occurrences` 记次数（唯一 `(rule_id, utterance_id, kind)`，所以同句只计一次独立证据）。跨录音同一映射累计新证据行。
- 已 `rejected` 规则继续抑制（`rejected_suppressed`），已 `disabled` 规则继续抑制（`disabled_suppressed`）；删除规则/清空后未来可重新学习。
- 完整精确改回当前 `active` 规则的 `applied` 引用时，暂停该 `rule_id` 并匹配 `revision`；旧 revision、已删或非 active 规则不影响新规则（`stale_revision`/`stale_rule`/`not_active`），不创建反向映射。
- 删除/清空后迟到的旧代次事件因事务内代次核对而不会恢复规则。
- 其他跳过原因还包括候选保护原因、`invalid_revert_ref`、`invalid_rule`、`stale_generation`、`stale_event`。
- `candidates` 统计本次处理的去重候选映射数；`paused` 统计本次暂停的规则数。

## memory 管理命令

所有管理响应均带 `"v":1,"ok":true`：

| 命令 | 说明 |
|---|---|
| `memory init` | 创建 `0700` 目录与 `0600` 数据库，执行迁移（迁移前备份为 `memory.sqlite3.bak.v<old>`，失败回滚且不覆盖损坏库）；首次写入随机 `db_generation`，重复 init 保持代次。返回 `binary_version`、`protocol_version`、`schema_version`、`data_dir`、`db_path`、`db_generation`、`created`、`migrated_from`。 |
| `memory list [--state S]` | 列出规则；状态：`pending`/`active`/`paused`/`rejected`/`disabled`。 |
| `memory review` | 列出 `pending` 与 `paused` 规则供审核。 |
| `memory approve <id> [--confirm-conflict]` | 批准为 `active`，`revision+1`。同源已有其他 `active` 时无确认返回 `conflict`；带确认则先将旧 active 置 `disabled` 并 `revision+1`，保证同源同时最多一条 active。 |
| `memory reject <id>` | 置 `rejected`，保留抑制记录。 |
| `memory disable <id>` | 置 `disabled`，`revision+1`。 |
| `memory delete <id> --yes` | 删除规则并级联删除证据；缺少 `--yes` 返回 `confirmation_required`。 |
| `memory clear --yes` | 事务内删除全部规则/证据/去重记录并更换 `db_generation`；缺少 `--yes` 返回 `confirmation_required`。 |
| `memory add --source S --target T [--scope personal] [--state pending|active] [--confirm-conflict]` | 手动新增规则；拒绝空串、恒等替换；重复返回 `duplicate`；active 冲突规则同上。 |
| `memory edit <id> [--source S] [--target T] [--confirm-conflict]` | 编辑并 `revision+1`；active 规则改源与已有 active 冲突时需确认。 |
| `memory export --output PATH` | 写出仅含规则与版本的 JSON（文件 `0600`，必要时创建父目录），不含证据、历史正文或 ID。 |
| `memory import --input PATH [--apply]` | 先整体校验（`v`、`kind`、时间、字段、空串/恒等、scope/state/origin/revision）；无效返回 `invalid_export` 且不写半份。预览报告 `duplicates`（含文件内重复、`already_exists`）与 `conflicts`（同源已有规则，带 existing id/target/state）。`--apply` 时新规则统一以 `pending`、`origin=imported` 写入。 |
| `memory cleanup` | 删除超过 30 天的未审/暂停规则及关联证据、过期非 active 证据与无证据的旧去重记录；active 规则及有效证据保留。 |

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

## 错误码

| 类别 | 代码 |
|---|---|
| 传输/参数 | `bad_arguments`、`invalid_json`、`invalid_utf8`、`invalid_request`、`version_mismatch`、`invalid_response`（插件侧） |
| 核心分析 | `input_too_large`、`too_many_stages`、`no_stages`、`invalid_range`、`change_text_mismatch`、`reconstruction_mismatch` |
| 存储 | `not_ready`、`schema_too_new`、`db_corrupt`、`migration_failed`、`conflict`、`not_found`、`duplicate`、`invalid_rule`、`confirmation_required`、`invalid_time`、`invalid_export`、`io_error`、`db_error` |
| 插件客户端超时/进程 | `timeout`、`cancelled`、`cli_unavailable`、`cli_failed` |

## 兼容性规则

- 仅增字段时保持 `v=1`；改变字段含义或删除字段需升 `v`。调用方必须拒绝未知 `v`。
- 插件版本握手还要求 `protocol_version == 1` 且 `schema_version <= 1`；更高 schema 时停止使用并降级原文，升级前先备份再换新二进制。
