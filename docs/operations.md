# 安装、迁移、清空与回滚

## 1. 安装

### 1.1 构建 CLI

```bash
# macOS / Linux，需要 C 编译器（bundled SQLite 编译）
# 默认/正式增强构建（默认 features 已包含 unicode,pinyin,spelling；仍由 --enhance 显式开启）
cargo build --release --locked -p memory-cli --bin s2t-memory
# 等价显式命令
# cargo build --release --locked -p memory-cli --bin s2t-memory --features unicode,pinyin,spelling
# 基线构建（不编译增强；如需回退或最小依赖）
# cargo build --release --locked -p memory-cli --bin s2t-memory --no-default-features
# 实验构建（含 index 已知词扫描实验项，不进入正式发布组合）
# cargo build --release --locked -p memory-cli --bin s2t-memory --features unicode,pinyin,spelling,index
install -d "$HOME/.local/bin"
install -m 0755 target/release/s2t-memory "$HOME/.local/bin/s2t-memory"
s2t-memory --version   # 0.1.0 (protocol 1, schema 6)
s2t-memory setup       # 查看 enhance_options 与 qualified/experimental 构建命令
```

增强选项通过 `correct --enhance <LIST>` 显式开启（正式组合 `unicode,pinyin,spelling`）；未知或未编译项返回 `bad_arguments`。索引实验失败原因、性能与资源数据见 `docs/reports/term-suggestions.md`。

`scripts/package_release.sh` 生成 `dist/s2t-memory-<version>-<host-triple>.tar.gz` 与 `.sha256`（内含二进制、README、LICENSE、协议与运维文档）；脚本校验版本串 `protocol 1, schema 6` 并确认生产锁文件不含 Jieba。`scripts/bench_cli.py`、`scripts/bench_nlp.py` 与测试脚本默认在工作区里找 release 二进制；插件配置 `memory.bin` 可填绝对路径或 PATH 中的名字。

主 CLI `s2t-memory` 已内置轻量 NLP 增强（词表嵌入二进制，`crates/memory-cli/resources/lexicon.json`），无需额外资源安装。`analyze`/`correct`/`learn` 请求的 `mode` 可选为 `"off"|"suggest"|"protect"`（缺省 `suggest`）：`off` 不加载词表；`suggest` 返回与 `applied` 分离的只读 `suggestions`（`correct`）或 `enhanced_candidates`（`learn`），不改正文或不自动写库；`protect` 只拦截当前 revision 自动 active 规则的高风险短词命中。确需外部词表时可用 `--resources-dir <DIR>` 或 `S2T_MEMORY_RESOURCES_DIR` 覆盖，缺失时回退精确路径并报告 `enhancement:"unavailable"`。建议确认流程：先 `suggest` 查看只读建议 → 用户明确批准后用 `memory confirm` 携带 `db_generation` 与关联规则 revision（同一立即写事务内校验代次、抑制与冲突，过期/失败整笔拒绝零写入）或既有 `memory add`/`approve` → 需要时再显式请求 `protect`。

Agent 安装/升级入口：

```bash
s2t-memory --help          # 包含 Setup 快速步骤、skill 安装与配置说明
s2t-memory help setup      # 详细 setup 子命令帮助
s2t-memory setup           # 输出机器可读安装/升级/技能复制/配置/数据库安全步骤

# 全局安装三个项目 skill：~/.agents/skills 与 ~/.claude/skills
s2t-memory install-skills --scope global
# 项目级安装：<PROJECT>/.agents/skills 与 <PROJECT>/.claude/skills
s2t-memory install-skills --scope project --project-dir <PROJECT>
# 源目录解析顺序：--skills-dir > S2T_MEMORY_SKILLS_DIR > ./skills > <二进制目录>/skills
# 新会话可能需要重新加载才能自动发现 skill
```

手动复制（等价、从仓库根目录执行）：

```bash
install -d ~/.agents/skills ~/.claude/skills
for skill in s2t-memory-analyze s2t-memory-setup s2t-memory-dictionary; do
  rm -rf "$HOME/.agents/skills/$skill" "$HOME/.claude/skills/$skill"
  cp -R "skills/$skill" "$HOME/.agents/skills/"
  cp -R "skills/$skill" "$HOME/.claude/skills/"
done
```

### 1.2 配置 S2T.nvim

在 S2T 配置文件（默认 `stdpath("data")/s2t/config.json`；本机 macOS Neovim 实测为 `~/.local/share/nvim/s2t/config.json`，Linux 按 XDG 通常为 `~/.local/share/nvim/s2t/config.json`）加入：

```json
{
  "memory": {
    "mode": "off",
    "cli_mode": "suggest",
    "bin": "s2t-memory",
    "data_dir": "~/Library/Application Support/s2t-memory",
    "enhance": "",
    "resources_dir": "",
    "timeout_ms": 100,
    "learn_timeout_ms": 2000,
    "manage_timeout_ms": 5000,
    "highlight": true
  }
}
```

默认 `mode=off`，不启动任何记忆进程，原行为完全不变。上线顺序固定：`off → observe → active`。首次显式启用时，需向用户说明：已批准的纠错文字可能随既有润色或投递流程发送到原目标。

- `mode` 是插件展示/学习模式；`cli_mode=off|suggest|protect`（默认 `suggest`）是随 `correct`/`learn` stdin 发送的 CLI 请求模式；`enhance` 仅通过 `correct --enhance` 传给正式构建已编译选项（建议 `unicode,pinyin,spelling`）；`resources_dir` 非空时作为 `--resources-dir` 覆盖内嵌词表。所有新响应字段由插件校验并在后台处理，不新增弹窗/确认步骤，不自动确认建议。

- `observe`：在确认窗前异步调用 `correct`（`observe=true`）只读库代次，永不修改展示文本，终态成功仍收集待审项。若库未初始化/超时/响应无效，本次不学习，保持原流程。
- `active`：调用 `correct` 应用已批准规则，可选高亮命中范围并在行尾显示 `← 原别名`；同时收集新的待审项。
- 启用后初始化：S2T.nvim 在 `bootstrap/setup` 异步调用一次 `memory init`；失败只写非敏感错误码日志，不阻塞转写。也可手动 `:S2TMemory init`。
- **默认不会创建数据库**：只有显式把 `memory.mode` 设为 `observe`/`active` 后重启 Neovim、或手动执行 `:S2TMemory init` / `s2t-memory memory init`，才会创建数据目录和数据库。实现自身的测试全部使用 `tempfile` 临时目录，不会污染默认目录。
- 管理入口：`:S2TMemory init|list|review|approve|reject|disable|delete|clear|add|edit|export|import|cleanup`。`delete`/`clear` 交互确认范围后才加 `--yes` 调 CLI；无 UI 场景直接以 CLI `--yes` 为准。

### 1.3 数据目录、权限与文件清单

| 平台 | 默认记忆目录 |
|---|---|
| macOS | `~/Library/Application Support/s2t-memory/` |
| Linux | `${XDG_DATA_HOME:-~/.local/share}/s2t-memory/` |

目录权限 `0700`；`memory.sqlite3`、导出文件与迁移备份权限 `0600`。该目录独立于 S2T.nvim 的 `s2t/history.json` 与音频目录，不清空也不复用插件历史。

| 文件 | 说明 |
|---|---|
| `memory.sqlite3` | 唯一本地记忆库：`rules`、`commits`、`evidence`、`meta`、schema 2 的 `policy_state`、`rule_meta`、`observations`（含 schema 3 `extra_hits`）、`daily_stats`、`skip_daily`、`telemetry_daily`、`competitions`、schema 3 的 `feedback_daily`、`feedback_occurrences`、schema 4 的 `projects`、`project_packs`、`project_terms`、`project_rejections`、`project_export_grants`、schema 5 的 `dictionaries`、`dictionary_versions`、`dictionary_terms`、`dictionary_aliases`、`dictionary_index`、`dictionary_export_grants` 与 `PRAGMA user_version`（schema 6 另含 `rules.match_mode`） |
| `memory.sqlite3.bak.v<旧版本>` | schema 升级前自动备份（如 `.bak.v1`、`.bak.v2`）；失败回滚时用于恢复 |
| 用户指定导出文件 | `memory export --output PATH` 写出仅含规则与版本的 JSON（`0600`），不含证据、历史正文或 ID；`memory export-hotwords --output PATH` 写出已确认 active 去重目标词文本（`0600`），不含错误写法、计数或历史 |
| `<S2T data>/s2t/config.json` | S2T 配置，`memory.mode/bin/data_dir/timeout_ms/...` 在这里修改；与记忆目录分离 |
| `<S2T data>/s2t/logs/s2t.log` | S2T 日志；记忆相关只记录状态、长度、错误码，不记录正文 |
| `<S2T data>/s2t/history.json` | 插件原有 ASR 历史；与记忆库独立，清空记忆不会删除它 |

路径覆盖规则：

- 插件调用 CLI 时使用配置里的 `memory.data_dir`，通过全局参数 `--data-dir <DIR>` 传入；手动排查、导出、初始化请使用同一个目录（含空格的 macOS 路径务必加引号）。
- CLI 的优先级为 `--data-dir` > 环境变量 `S2T_MEMORY_DATA_DIR` > 平台默认目录。
- CLI 默认安装位置（见 §1.1）为 `~/.local/bin/s2t-memory`；插件默认 `memory.bin = "s2t-memory"`，因此该目录需在 PATH 中。

### 1.4 第一次启用与查看效果

推荐顺序：

1. 确认 `s2t-memory --version` 输出 `s2t-memory 0.1.0 (protocol 1, schema 6)` 且 `command -v s2t-memory` 能找到二进制。
2. 配置先写 `"mode": "observe"`，重启 Neovim，或执行 `:S2TMemory init`；`observe` 只读库代次、不改展示文本，但终态成功会收集待审项。
3. 用真实流程说一句包含目标术语的话并在确认窗人工修改后确认；打开 `:S2TMemory review` 查看是否出现待审候选，并用 §5 的命令核对 SQLite。
4. 在 `review` 中批准一条规则后改 `"mode": "active"`，再运行一次相同输入，确认显示被替换；`highlight = true` 时确认窗高亮替换范围并在行尾显示 `← 原别名`。
5. 如只想验证不落地，使用单独的临时 `--data-dir` 与 `analyze`/`correct` 非敏感测试句，不要使用真实个人样本目录。
6. 自适应实验：`s2t-memory --data-dir "$MEM" memory policy --mode shadow` 后照常使用，随后用 `stats`、`evaluate`、`observations list`、`explain --source <词>` 只读查看。只在同一 `dynamic-v2` 报告至少有一个合格类别（`has_qualified_category: true`；同类别可判定数 `n>=20`、一致率 Wilson 下界 `>=0.80`、未知率 `<=0.50`）且人工确认版本后，才执行 `memory policy --mode auto --confirm-version dynamic-v2`；关闭自动使用 `memory policy --mode shadow` 或 `legacy`，匹配版本的自动 active 会退回 pending，人工确认规则保留。

数据表与排查用途：

| 表 | 关键列 | 排查时看什么 |
|---|---|---|
| `rules` | `id, scope, source, target, state, origin, revision, created_at, updated_at` | 候选/正式规则状态、来源（`learned/manual/imported`）、版本号；状态为 `pending/active/paused/rejected/disabled` |
| `commits` | `event_id, utterance_id, committed_at` | 一次录音只应有一条；重复回调返回 `duplicate`；查看最近提交时间 |
| `evidence` | `rule_id, utterance_id, kind, occurrences, stage, created_at` | 同句出现多次时 `occurrences` 记录次数但每个录音只有一行独立证据；`kind` 区分 `correction`/`reverted`；`stage` 区分 `asr` 与 `polish_*` |
| `meta` | `key, value` | `db_generation`：清空后会变化；旧代次事件会被拒绝 |
| `policy_state` | `mode, policy_version, auto_confirmed_version, updated_at` | 数据库级学习策略：`legacy`/`shadow`/`auto`，当前版本 `dynamic-v2`；旧库升级保持 `legacy`；策略版本变化会把 auto 退回 shadow |
| `rule_meta` | `rule_id, experiment_policy_version, confirmed_revision, auto_policy_version, auto_revision` | 实验候选来源、人工确认版本与自动晋升归属；迁移的旧规则无确认版本 |
| `observations` | `scope, source, target, utterance_id, category, occurrences, extra_hits, feature_version, received_at, received_date` | 同一录音同一词对一票、另记出现次数；`extra_hits` 标记额外命中并阻止自动晋升；30 天清理，导出不含 |
| `daily_stats` / `skip_daily` / `telemetry_daily` | 按 UTC 日、策略、类别、结果/原因的累计计数 | 只存汇总，不存逐句预测；窗口 30 天 |
| `strategy_coverage` | 按 UTC 日与策略累计有预测的录音数 | 策略覆盖率的分母只计有效录音，不按类别重复计数 |
| `competitions` | `scope, source, target, utterance_id, created_at, created_date` | 已观察来源的明确竞争替换标记（无正文） |
| `feedback_daily` / `feedback_occurrences` | 按规则 revision/UTC 日/结果汇总，以及带 utterance_id、occurrence_id、显示区间的保底反馈记录 | 区分 `kept`/`reverted`/`competing`/`unknown`；按录音、出现标识与范围去重，保护、润色推翻与过期引用不写正反馈；30 天清理并随规则/清空级联删除 |
| `PRAGMA user_version` | schema 版本 | 当前为 `6`；高于二进制支持值时返回 `schema_too_new` |

## 2. 迁移与版本握手

- 迁移与备份在同一个 SQLite 立即写事务中串行执行：先锁住数据库并重新读取 `user_version`，数据库非空且版本较低时原子写出 `memory.sqlite3.bak.v<old>`（`0600`，schema 2 升级为 `.bak.v2`），再应用待执行迁移；失败整体回滚，数据库保持旧版本。损坏文件按 `db_corrupt` 报错且不被覆盖，数据库/备份路径为符号链接时拒绝写入。
- `memory init` 成功响应与插件客户端校验 `protocol_version == 1`、`schema_version <= 6`（兼容客户端应接受自己支持的旧 schema）；更高 schema 返回 `schema_too_new`，旧二进制停止写入，`correct` 降级原文。schema 3 追加 `feedback_daily`、`feedback_occurrences`、`strategy_coverage` 与 `observations.extra_hits`。schema 4 追加项目作用域的 `projects`、`project_packs`、`project_terms`、`project_rejections` 与 `project_export_grants`；schema 5 追加版本化候选词库 `dictionaries`、`dictionary_versions`、`dictionary_terms`、`dictionary_aliases`、`dictionary_index`、`dictionary_export_grants`；schema 6 给 `rules` 追加 `match_mode`（默认 `exact`，CHECK 枚举）。
- 升级顺序：切 `off` → 备份数据目录（至少 `memory.sqlite3`）→ 替换二进制 → 运行 `s2t-memory --data-dir <DIR> memory init` 完成迁移 → 校验 `--version`/`memory review` → 切 `observe` 观察 → 切 `active`。
- 迁移失败恢复：保留失败现场日志/错误码，停止新写入，将二进制与数据库回退到备份版本（先移走当前失败库，再复制 `memory.sqlite3.bak.v<old>` 为 `memory.sqlite3`，保持 `0600`），确认无误后再重试升级。

## 3. 数据生命周期与隐私

- 默认不持久化整句、左右上下文、音频、目标参数或模型提示词；`rules` 保存必要候选片段，`evidence` 保存规则/录音标识/次数/阶段/时间，`commits` 保存录音级去重标识；schema 2 的 `observations` 保存词对、类别、次数、额外命中标记、接收时间和录音 ID，`daily_stats`/`skip_daily`/`telemetry_daily` 只存按日汇总计数，`competitions` 保存无正文的竞争词对标记；schema 3 的反馈表按规则/revision/日期和出现标识保存 `kept/reverted/competing/unknown` 分类结果，不保存句子正文，不将反馈视为新人工票。
- `learn` 在接收时核对录音 `created_at`：接受窗口 24 小时；插件提交成功后不重试（尽力提交，突然退出允许漏记一次，不为补偿持久化正文）。
- 未审/暂停规则及相关证据、过期非 active 证据、过期观察、过期竞争与窗口外汇总、无证据或观察引用的旧去重记录在 30 天后清理；清理先删观察再删 commits；active 规则保留至用户显式删除；去重记录保留 30 天，长于 24 小时接收窗口。删除规则同步清除该词对观察历史；暂停会清除关联观察；`memory clear --yes` 同时重置策略为 `legacy`。
- 拒绝（`rejected`）保留抑制记录，重复观察不复活；删除清除关联证据，之后允许重新学习。禁用（`disabled`）同样抑制新观察。
- 清空（`memory clear --yes`）在事务内删除全部规则/证据/去重记录/观察/统计/竞争/反馈并更换 `db_generation`，同时重置策略为 `legacy`；正在处理的旧事件带旧代次，写入时核对失败返回 `stale_generation`，不会恢复已删/停用规则；外部词典包目录不受影响。
- 导出仅含规则与版本/时间，不含证据、ID、历史正文；导入先整体校验、预览重复与冲突，默认进入 `pending`。
- 清空记忆不会删除 S2T.nvim 原有 ASR 历史。

## 4. 回滚

1. 将 S2T.nvim 配置的 `memory.mode` 设为 `off`，重载/重启 Neovim，确认不再启动 `s2t-memory` 子进程。
2. 停止待处理的转写/学习；关闭未解决的确认窗口（插件会丢弃内存快照）。
3. 如需回退二进制，先保存当前数据目录副本；只有在确认需要恢复旧数据时，才从匹配版本的备份恢复 `memory.sqlite3`。不要把高 schema 库交给旧二进制写入（旧二进制会以 `schema_too_new` 拒绝）。
4. schema 6/5/4 回滚：停止写入后保留当前 `memory.sqlite3` 副本；若要回到旧二进制，先将数据库恢复为匹配升级前备份 `memory.sqlite3.bak.v<old>`（例如从 schema 2 升级时用 `memory.sqlite3.bak.v2`，复制为 `memory.sqlite3`，保持 `0600`），再换回旧二进制与旧客户端；升级后新增的规则/观察/反馈/统计不在该备份中。不要用旧二进制写入 schema 6 库；schema 4→5 自动备份为 `memory.sqlite3.bak.v4`（0600）；schema 5→6 自动备份为 `memory.sqlite3.bak.v5`（0600）。回滚演练应在独立临时目录完成，确认 `PRAGMA user_version` 与备份一致后再恢复现场。
5. 保持 S2T.nvim 原历史与接收端数据不动。验证 `nvim --headless -u tests/minimal_init.lua -l tests/run.lua` 或手动确认流程正常。
6. 关闭/回退增强：省略或清空 `correct --enhance`（回到基线建议）、把请求 `mode` 设为 `off`（不加载词表、回退精确/核心路径）、换回 `--no-default-features` 基线/旧二进制，或移除 `--resources-dir`/外部资源覆盖；数据库 schema 6、`db_generation`、已批准规则、反馈与统计均保持不变，不降级、不清空。不要对 schema 6 库使用只会写旧 schema 的旧客户端。

## 5. 查看数据、效果与故障排查

### 5.1 Neovim 内查看

```vim
:S2TMemory review              " 列出 pending/paused 规则
:S2TMemory list --state active " 查看当前会自动替换的规则
:S2TMemory list --state paused " 查看因精确改回而暂停的规则
:S2TMemory list                " 全部规则
```

`active` 模式下确认窗会对命中范围高亮（`memory.highlight=false` 可关），并在行尾显示 `← 原别名` 作为原文对照。配置 `off` 时这些行为均不生效。

### 5.2 CLI 管理命令查看（不直接改库）

以下命令与插件使用同一个 `--data-dir`；macOS 路径含空格，变量和参数都要加引号：

```bash
MEM="$HOME/Library/Application Support/s2t-memory"
s2t-memory --data-dir "$MEM" memory review
s2t-memory --data-dir "$MEM" memory review --group-by-term   # 显式审核：显示词形与风险理由
s2t-memory --data-dir "$MEM" memory list --state active
s2t-memory --data-dir "$MEM" memory list --state pending
s2t-memory --data-dir "$MEM" memory list --state paused
s2t-memory --data-dir "$MEM" memory list --state disabled
s2t-memory --data-dir "$MEM" memory list --state rejected

# 导出规则与版本，便于人工查看或备份（导出文件 0600）
s2t-memory --data-dir "$MEM" memory export --output "$HOME/Desktop/s2t-memory-rules.json"
# 导出已人工确认 active 的去重目标词（一行一个，0600）
s2t-memory --data-dir "$MEM" memory export-hotwords --output "$HOME/Desktop/s2t-hotwords.txt"
```

### 5.3 直接只读查询 SQLite

`memory.sqlite3` 是标准 SQLite；优先用只读查询排查，不要在插件运行中并发写入或手改表：

```bash
DB="$HOME/Library/Application Support/s2t-memory/memory.sqlite3"

sqlite3 -readonly "$DB" "PRAGMA user_version;"
sqlite3 -readonly "$DB" "SELECT * FROM meta;"
sqlite3 -readonly "$DB" "SELECT id,state,origin,revision,source,target,created_at,updated_at FROM rules ORDER BY created_at DESC;"
sqlite3 -readonly "$DB" "SELECT r.source,r.target,e.utterance_id,e.kind,e.occurrences,e.stage,e.created_at FROM evidence e JOIN rules r ON r.id=e.rule_id ORDER BY e.created_at DESC LIMIT 50;"
sqlite3 -readonly "$DB" "SELECT event_id,utterance_id,committed_at FROM commits ORDER BY committed_at DESC LIMIT 20;"
```

若 `sqlite3` 报无权打开：检查目录是否 `0700`、库是否 `0600`，并确认当前用户拥有该目录。若库损坏，按 §2 使用备份恢复，不要删除后默默重建。

### 5.4 手动调用 CLI 验证行为

查看某句话在 `active` 下会被如何替换（不写库；库未初始化时返回原文与 `not_ready:true`）：

```bash
MEM="$HOME/Library/Application Support/s2t-memory"
printf '%s\n' '{"v":1,"text":"用牛维姆打开"}' |
  s2t-memory --data-dir "$MEM" correct

# observe 只读库代次，不改文本
printf '%s\n' '{"v":1,"text":"用牛维姆打开","observe":true}' |
  s2t-memory --data-dir "$MEM" correct
```

查看任意 before/after 会提取什么候选、为什么跳过（完全不需要数据库，可用不可写目录）：

```bash
printf '%s\n' '{"v":1,"before":"用牛维姆。","after":"用Neovim。","applied":[]}' |
  s2t-memory analyze
```

`correct` 的 stdout 包含 `text`、`applied`（每项带 `occurrence_id/rule_id/revision/from/to/source_bytes/display_bytes`）、`db_generation`、`not_ready`；`analyze` 包含 `raw_changes` 与 `decisions`（`candidate/skip/reverted/uncertain/ambiguous` 及原因码）。

自适应学习只读查询（不创建数据目录、不迁移）：

```bash
MEM="$HOME/Library/Application Support/s2t-memory"
s2t-memory --data-dir "$MEM" stats
s2t-memory --data-dir "$MEM" evaluate
s2t-memory --data-dir "$MEM" observations list
s2t-memory --data-dir "$MEM" observations list --show-words --category latin_near
s2t-memory --data-dir "$MEM" explain --source Tmax
s2t-memory --data-dir "$MEM" memory policy
# 显式写入模式（auto 需确认 dynamic-v2 且同版本至少一个类别合格）
s2t-memory --data-dir "$MEM" memory policy --mode shadow
s2t-memory --data-dir "$MEM" memory policy --mode auto --confirm-version dynamic-v2
```

- `stats`：窗口、有效录音、跳过原因、观察计数、反馈合计（`kept/reverted/competing/unknown/attributable/samples/explicit_negative_rate`）、类别资格、规则计数与当前策略。
- `evaluate`：`fixed-1`/`fixed-2`/`fixed-3`/`dynamic-v1`/`dynamic-v2`（及历史版本）的一致、冲突、未知、覆盖率、排除、比例、双侧 95% Wilson 区间、`has_decided_samples`、`qualified_categories`、`has_qualified_category` 与每类别阻断原因；分母为零返回 `null`。
- `observations list`：默认隐藏词形；`explain --source <词>` 仅对显式点名词返回词对、特征、反馈统计、门槛差额、类别资格字段与阻断原因、否决原因；无记录返回 `no_record`，不从全局跳过数猜测。
- `memory review --group-by-term` 为显式审核入口，会返回目标、别名、独立票、天数、feedback 与风险理由；分组不改变规则 ID/状态独立性，批准仍需单独确认。`memory approve-batch` 要求的 ID 与预期版本任一项过期或冲突时整批回滚。`s2t-memory-analyze` 的规则形成流程先展示候选（pending 规则与 state=ready 的 observations），用户后续明确点选后才会调用 `approve-batch`/`approve`/`add` 写入选中的项；paused/冲突项必须单独确认，且不会修改策略或开启 `auto`。
- 自动策略默认关闭；`dynamic-v2` 要求类别资格（`n>=20`、一致率 Wilson 下界 `>=0.80`、未知率 `<=0.50`）且每次晋升重新检查本类，`auto` 只晋升实验生成的 `learned` pending 且需新正证据，同批/窗口竞争、人工批准、拒绝/禁用/暂停优先，自动规则遇新竞争暂停并清除观察；中文同音、短语待审、普通歧义词始终人工。Observe 模式不改展示文本但 auto 仍可更新数据库规则。

### 5.5 日志、错误码与常见现象

- S2T 日志位置：`~/.local/share/nvim/s2t/logs/s2t.log`（一般由 `stdpath("data")/s2t/logs/s2t.log` 推导，可用 `vim.fn.stdpath("data")` 确认）。`tail -f` 观察，搜索模块名 `Memory` 与错误码；日志不记录正文。若发现正文出现在日志中视为缺陷需修复。
- 常见错误码：
  - `not_ready`：数据目录未初始化或 `memory.data_dir`/`--data-dir` 不一致；执行 `:S2TMemory init` 或 `s2t-memory --data-dir "$MEM" memory init` 后重试。
  - `timeout` / `cli_unavailable` / `cli_failed` / `invalid_response`：`correct` 按设计回退原文并丢弃迟到返回，编辑不受影响；检查 `command -v s2t-memory`、`memory.bin`、协议版本和耗时。
  - `db_corrupt` / `schema_too_new` / `migration_failed`：停止写入，检查备份与二进制版本；`correct` 仍回退原文。
  - `stale_generation`：事件来自 `memory clear` 之前的旧代次，属预期隔离；`stale_event`：录音超出 24 小时接收窗口或时钟异常。
  - `conflict`：同一 `source` 已有另一条 `active`；在 `:S2TMemory review` 确认目标后显式带 `--confirm-conflict` 批准并切换，或先禁用旧规则。
  - `policy_not_evaluated` / `confirmation_required` / `policy_version_mismatch`：auto 策略需要同版本至少一个合格类别（可判定 `n>=20`、一致率 Wilson 下界 `>=0.80`、未知率 `<=0.50`），并显式 `--confirm-version dynamic-v2`；策略版本升级会让旧自动 active 退回 pending 并把模式退到 shadow。
  - `revision_mismatch`：批量批准或带预期版本批准时规则 revision 已变化；整批未写入，重新读取审核列表后再确认。
  - `invalid_policy_mode`：模式只接受 `legacy`/`shadow`/`auto`；非法模式不写库。
- 新规则首次只进入 `pending`；单字素（如 `狗 → Go`）、保护原因、英译英、标识符子串不会自动替换。验证某条规则用 `memory review` 与 `correct` 输入非敏感测试句。

### 5.6 Linux 补跑

- Linux 使用相同 CLI 回归命令（`cargo fmt/clippy/test`、roundtrip、engine bench、release build）；平台目录按 XDG 规则。当前本机为 macOS arm64，原生 Linux runner 构建/测试需在 Linux 环境补跑，细节见 `REPORT.md`。

## 规则匹配模式操作（schema 6）

- 默认模式：所有新规则与迁移后的旧规则均为 `exact`；查看现有模式：`memory list` / `memory review --group-by-term`。
- 只读预览：`memory preview --source "Open Code" --target Opencode --match-mode normalized --text "用OPEN-CODE写"`；未传 `--text` 会标记模拟示例。批量审阅：`memory mode-preview --ids id1,id2 [--samples samples.jsonl] [--to-mode normalized] [--details] [--output manifest.json]`。
- 显式写入：`memory add ... --match-mode normalized`、`memory edit ID --match-mode case_insensitive`、`memory approve ID --expected-revision N --match-mode normalized`、`memory approve-batch`（JSON 项含可选 `match_mode`/`preview_token`）、`memory confirm`（add/approve 可选 `match_mode`/`preview_token`）、`memory mode-apply --manifest manifest.json`。
- 两字符及以下纯英文来源放宽模式（如 `go`）先运行 `memory preview`，把返回的 `preview_token` 传给写入；缺失 `preview_required`，过期 `stale_suggestion`，均零写入。`normalized` 拒绝语法不合法的来源（`invalid_rule`/`unsupported_source`）。
- 冲突与保护：同区间按 exact > case_insensitive > normalized；同层异目标保留原文并报告 `ambiguous`；保护区/标识符及全角邻接边界始终优先；精确短规则压制长宽松规则时在预览中显示 `shadowed_by_exact` 和获胜 ID。
- 撤销/反馈：合法变体（如 `OPEN-CODE`）整段匹配原规则后暂停一次并增加 reverted 证据，反馈归因原规则/revision，不生成大小写别名；非法来源、额外前后缀、错误目标、断开 UTF-8 范围不暂停。
- 回滚：单个误改可用 `mode-apply` 输出的 `reverse_manifest` 恢复变更前模式（版本再次递增，不会覆盖后续编辑）；若需回退旧二进制，先停写并保留当前库副本，再在独立目录恢复迁移前备份 `memory.sqlite3.bak.v5`（0600）并用旧二进制验证；旧版不得直接打开 schema 6 库，恢复备份会丢失升级后变更，保留新版副本以便对账。
- 逐条确认首字母拆分（例如已有 `Cmax -> DemoTerm`）：确认前 `C max` 保持原文。先用只读 `memory split-preview --id <ID> [--text "文本"]` 查看 `baseline_rule`/`proposed_rule`、覆盖样例（大小写、全角宽度、0–4 空格、可选短横线）、冲突与阻碍原因；`applicable:false` 时不发 `preview_token`，不可提交。用户确认后执行 `memory split-apply --id <ID> --expected-revision <N> --preview-token <T>`，规则变为来源 `C max`、`match_mode:"normalized"`，`revision+1`。确认后 `Cmax`、`C Max`、`c  max`、`C-max`、`Ｃ　ｍａｘ` 均替换为 `DemoTerm`（`applied.from` 为实际命中原文、字节范围保留），而 `C maximum`、`ABC max`、`Cm ax`、`I am` 不变。
- 取消与恢复：取消只需丢弃预览，零写入。提交响应中的 `reverse` 字段（仅规则字段和变更后版本）用于恢复：先 `memory split-preview --restore '<JSON>'` 取得新令牌，再经用户确认执行 `memory split-apply --restore '<JSON>' --preview-token <T>`；恢复以更高 `revision` 写回原来源和原模式，不回退版本号，也不会复活已暂停规则。丢失 `reverse` 时可用 `memory edit <ID> --source Cmax --match-mode exact` 手动恢复。
- 仅通过二进制回滚不会撤销已确认的拆分扩展（schema 6 仍按 `normalized` 匹配 `"C max"`）；回滚行为用上述反向描述恢复，或恢复迁移前备份。
- 合成分层评测与性能验证：`python3 scripts/generate_match_mode.py --check --out testdata/match-mode`、`python3 scripts/test_replay_match_mode.py -v`、`python3 scripts/test_match_mode_e2e.py --bin target/release/s2t-memory --baseline "$BASELINE_BIN"`、`python3 scripts/replay_match_mode.py --baseline "$BASELINE_BIN" --bin target/release/s2t-memory --data testdata/match-mode --split holdout`、`python3 scripts/bench_match_mode.py --baseline "$BASELINE_BIN" --bin target/release/s2t-memory`。

## P0/P1 经验增强操作与回滚

- 已实现的 P0/P1 开关默认开启：`correct.experience.{context_v2,aliases_v2,technical,project_enabled,document_enabled,session_enabled}`、`learn.experience.{learning_guard,project_enabled}`、`analyze.experience.learning_guard` 缺省均为 `true`；请求不携带 `experience` 也会启用。`setup` 的 `experience_capabilities` 提供 `default_enabled`、`requires_caller_context`、`experimental` 与回滚说明，供客户端协商。
- 逐项关闭：在请求中发送对应字段 `false` 即可只关闭该项；完整复现 P0 之前行为可发送 `correct: {"experience":{"context_v2":false,"aliases_v2":false,"technical":false,"project_enabled":false,"document_enabled":false,"session_enabled":false}}`、`learn: {"experience":{"learning_guard":false,"project_enabled":false}}`、`analyze: {"experience":{"learning_guard":false}}`。关闭后不返回新增的 `guard`/`guard_diagnostics`/`format_preferences` 等可选项，旧字段语义不变。
- 需要调用方提供上下文的功能：`project_enabled`/`project_id` 需要本机已存项目包的不透明 ID（不传 `project_id` 不读取项目表）；`document_enabled`/`document_terms` 需要适配层按需提取最多 32 项候选（`correct` 自身永不扫描项目文件）；`session_enabled`/`session_terms` 需要适配层维护会话（最多 64 项、`age_seconds < 1800`）；`format` 与 `memory project preview|refresh` 是显式命令，需调用方展示预览并支持取消/撤销。没有调用方上下文时这些通道不会凭空产生候选。
- 仍属实验、不随默认开关开启：跨语言音译（独立 `scripts/translit_experiment.py`，未接入生产 CLI）、`correct --enhance index`（不进入默认正式构建）、自动学习策略（仍需类别资格与显式 `dynamic-v2` 确认）。
- `format` 为独立只读命令（无需数据库）；预览 `edits` 可撤销，取消/关闭不写入任何学习证据。测试钩子 `S2T_MEMORY_FORMAT_ENGINE=off|unavailable` 可验证引擎不可用回退。
- `memory reject-suggestion` 事务性拒绝未入库个人词对或项目词对，需要显式 `db_generation`、`related_rules`/项目 `revision`；确认与拒绝互斥，失败零写入。确认仍走 `memory confirm` 的显式确认流程，项目 `scope=project` 确认返回 `invalid_request`，项目候选保存走 `memory project save`。
- `memory project preview|refresh|pin|forget` 仅按需读取固定/当前/最近模块 README/根 README 的 Markdown，受 7 路径/5 文件/128 KiB/384 KiB 预算、忽略与符号链接安全限制；不写库、不记录正文/绝对路径。持久项目包通过 `memory project import|enable|disable|rollback|save|unreject|allow-export` 管理，均需显式项目与代次/revision 校验；schema 4 新增项目表（迁移前备份 `bak.v3`）；schema 5 新增版本化候选词库（迁移前备份 `bak.v4`，0600）。
- `memory export-hotwords --sort relevance [--limit N] [--project-id ID]` 仅导出确认 active 与显式授权且来源版本有效的项目目标，原子写入 0600。
- 回滚：优先逐项发送 `experience` 字段 `false`（或全关）；需要回退二进制时先停写、保留当前库副本，再换回兼容旧 schema 的旧二进制并恢复对应迁移前备份 `memory.sqlite3.bak.v<old>`（0600）。项目/文档/会话数据与个人规则隔离，`clear --yes` 清除项目表但保留库外文件。故障注入测试钩子 `S2T_MEMORY_FAULT=migration_abort|project_import_abort|project_rollback_abort|reject_abort` 仅用于隔离夹具，验证事务回滚且不改变正常路径。
- 验证入口：`python3 scripts/generate_experience.py --check --out testdata/experience`、`python3 scripts/test_experience_metrics.py`、`python3 scripts/test_experience.py -v`；公平对照使用 `python3 scripts/replay_experience.py --baseline <BASE> --bin <NEW> --enhance unicode,pinyin,spelling --stage all --split validation --out validation.json`，兼容性对照加 `--baseline-supported-only` 与 `--variant off`，单开消融用 `--variant <switch>`，新版本自身对照可用 `--baseline <NEW> --baseline-variant off|all`（独立音译实验：`python3 scripts/translit_experiment.py evaluate --split validation|test`）。


## 字典导入、版本管理与授权热词（schema 6）

```bash
BIN=./target/release/s2t-memory
DIR=/path/to/explicit/data-dir

# 只读预览（不迁移/不清理/不创建文件）：返回 pending_add/pending_remove/invalid/conflicts 与 preview_token
$BIN --data-dir "$DIR" memory dictionary import \
  --input draft.json --format json --name editor --scope personal
# 用户确认后携带同一份输入与预览凭据原子提交
$BIN --data-dir "$DIR" memory dictionary import \
  --input draft.json --format json --name editor --scope personal \
  --apply --preview-token <dtok-...>
# TXT 每行一个标准词，来源/许可由参数补齐
$BIN --data-dir "$DIR" memory dictionary import \
  --input terms.txt --format txt --name editor --scope personal \
  --source "user-list" --license MIT --source-type user
# 查看/启停/回滚/删除（均需 explicit scope 与 expected-revision；删除需 --yes）
$BIN --data-dir "$DIR" memory dictionary list --scope personal
$BIN --data-dir "$DIR" memory dictionary show --name editor --scope personal [--version 1]
$BIN --data-dir "$DIR" memory dictionary disable --name editor --scope personal --expected-revision 1
$BIN --data-dir "$DIR" memory dictionary enable --name editor --scope personal --expected-revision 2
$BIN --data-dir "$DIR" memory dictionary rollback --name editor --scope personal --expected-revision 3 [--to-version 1]
$BIN --data-dir "$DIR" memory dictionary delete --name editor --scope personal --expected-revision 4 --yes
# 授权与导出（项目词库需同时 --scope project --project-id <ID>）
$BIN --data-dir "$DIR" memory dictionary allow-export --name editor --scope personal --expected-revision 5 --target Neovim
$BIN --data-dir "$DIR" memory export-hotwords --output hotwords.txt --dictionary editor --scope personal
$BIN --data-dir "$DIR" memory dictionary revoke-export --name editor --scope personal --expected-revision 6 --target Neovim
```

- `memory import` 默认仍是旧导出 JSON；CSV 纠错词对使用 `--format csv`，预览只读，`--apply` 需 `--preview-token`，批准前不改正文；批准后成为个人 active 规则并走精确匹配。
- 字典预览/列表/查看在数据目录不可写时仍只读工作；旧 schema（如 4/5）只读预览返回 `not_ready`，不会隐式迁移；显式 `memory init` 才升级并保留 `memory.sqlite3.bak.v4`（0600）。
- 停用后不参与 `correct` 检索与导出；回滚保留启停状态并清除授权；更新/回滚/删除清除旧授权，上一版授权不会复活；删除只删该库版本/索引/授权，不删除独立个人规则与拒绝记录；同名重建获得新库 ID。
- 字典检索仅产生只读建议，`correct` 的 `applied`/正文不会因词库改变；修改输入、库或冲突状态后旧 `preview_token` 返回 `stale_suggestion`，需重新预览；并发提交只有一个成功；失败注入后指针/索引/内容保持原状。
- Skill 生成草稿与私有基线位于项目目录之外（建议 `~/.local/share/s2t-memory-dictionary/<project-digest>/`，目录 `0700`、文件 `0600`），只存元数据不存正文；清空记忆或删除词库不会自动删除这些外部草稿/基线文件，请按 Skill 文档位置手动清理。验收与性能/回滚结论见 `docs/reports/dictionary.md`。
