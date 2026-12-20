# s2t-memory

从 S2T.nvim 每次终态人工编辑的文本差异中学习个人术语记忆的本地 Rust CLI。默认只读、无网络、无后台服务；`observe`/`active` 模式由 S2T.nvim 适配层按需调用。

支持平台：macOS、Linux。不提供 Windows 支持。

## 组成

| 路径 | 职责 |
|---|---|
| `crates/memory-core` | 纯函数：UTF-8 字素映射、Myers diff、无损重建、学习判断/保护/歧义、规则匹配与范围追踪 |
| `crates/memory-storage` | SQLite（bundled）schema/migration、单事务 learn、审核状态机、去重、隐私清理、导出导入 |
| `crates/memory-cli` | 二进制 `s2t-memory`；stdin/stdout 单 JSON 协议、按需打开数据库 |
| `testdata/golden/` | 22 条合成金样（无真实语音正文） |
| `docs/` | 协议、基线、依赖、运维与回滚说明 |

设计/验收依据：`s2t-memory-rust-development-plan.md`。

## 构建与运行

固定工具链见 `rust-toolchain.toml`（`1.100.1`），最低支持 Rust `1.89`（由锁定的 `rusqlite 0.44` 等依赖决定）。

```bash
cargo build --release --locked -p memory-cli --bin s2t-memory
./target/release/s2t-memory --version
# 0.1.0 (protocol 1, schema 1)

printf '%s\n' '{"v":1,"before":"用牛维姆。","after":"用Neovim。","applied":[]}' |
  ./target/release/s2t-memory analyze
```

`analyze` 永远不打开数据库，可在不可写目录运行：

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

## 本地记忆使用流程

```bash
BIN=./target/release/s2t-memory
DIR="$HOME/Library/Application Support/s2t-memory"   # macOS；Linux 见 docs/operations.md

# 1. 初始化私有目录（0700）与数据库（0600）；重复 init 保持 db_generation
$BIN --data-dir "$DIR" memory init

# 2. 终态成功后由适配层提交一次 learn（自动读取 v/db_generation/events）
printf '%s\n' '{"v":1,"event_id":"e-01","created_at":"2026-12-20T02:00:00Z","utterance_id":"u-01","db_generation":"<init 返回值>","segments":[{"stage":"asr","before":"用牛维姆。","after":"用Neovim。","applied":[]}]}' |
  $BIN --data-dir "$DIR" learn

# 3. 审核；首次候选只进入 pending
$BIN --data-dir "$DIR" memory review
$BIN --data-dir "$DIR" memory approve <rule-id>

# 4. 下次由 S2T.nvim 在确认窗前读取 active 规则（只读）
printf '%s\n' '{"v":1,"text":"用牛维姆打开"}' |
  $BIN --data-dir "$DIR" correct
```

- `correct` 只读 `active`；DB 未初始化/损坏/版本更高时返回原文与 `not_ready:true`，退出码仍为 0，原流程不中断。
- 单个汉字（如「狗 → Go」）、英文标识符子串（`Go` 不匹配 `Google`）以及路径/URL/命令/参数/密钥样式片段不会被自动替换。
- 检测到针对当前 `rule.revision` 的唯一精确改回时，`learn` 暂停该规则并写入 `reverted` 证据，不创建反向规则。
- 详细协议见 `docs/protocol-v1.md`；安装、迁移、清空与回滚见 `docs/operations.md`。

## 接入 S2T.nvim

插件仓库新增：

- `lua/s2t/memory/client.lua`：`vim.system` 命令数组 JSON 调用、协议/范围校验、100 ms 纠错超时、迟到返回忽略。
- `lua/s2t/memory/session.lua`：录音级 `utterance_id`、阶段快照、已应用范围校验、单次终态 learn、取消/关闭清理。
- `lua/s2t/config/defaults.lua` / `schema.lua`：新增 `memory` 配置段。
- `lua/s2t/core/orchestrator.lua` / `ui/nui/confirm.lua`：确认前后真实全文快照、远端 `filled/submitted` 才算成功、本地插入成功信号、`on_close` 丢弃未解决窗口。
- `lua/s2t/commands.lua`：`:S2TMemory` 管理入口。
- `lua/s2t/ai/deepseek.lua`：`active` 时跳过内置 `terms.correct`，避免二次覆盖。

S2T 配置文件（默认 `stdpath("data")/s2t/config.json`）中的记忆段示例：

```json
{
  "memory": {
    "mode": "off",
    "bin": "s2t-memory",
    "data_dir": "~/Library/Application Support/s2t-memory",
    "timeout_ms": 100,
    "learn_timeout_ms": 2000,
    "manage_timeout_ms": 5000,
    "highlight": true
  }
}
```

`mode` 支持 `off`（默认，不启动任何记忆进程）、`observe`（只收集待审项，不改展示文本）、`active`（应用已批准规则，可选高亮与原文标记）。首次启用时会说明：用户批准的纠错文字可能随既有润色或投递流程发送。

## 验证

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip
cargo bench --locked -p memory-core --bench engine
cargo build --release --locked -p memory-cli --bin s2t-memory
python3 scripts/bench_cli.py --bin target/release/s2t-memory
```

S2T.nvim 回归（在插件仓库根目录）：

```bash
S2T_MEMORY_BIN=/path/to/s2t-memory nvim --headless -u tests/minimal_init.lua -l tests/run.lua
```

## 数据位置、效果查看与排查

测试与开发不会触碰默认目录；只有显式把 S2T 配置 `memory.mode` 设为 `observe`/`active` 或手动执行 `memory init` / `:S2TMemory init` 后才会创建本地库。默认位置（macOS，本机实测路径如下）：

| 内容 | 路径 |
|---|---|
| 记忆数据库 | `~/Library/Application Support/s2t-memory/memory.sqlite3` |
| 迁移备份 | `~/Library/Application Support/s2t-memory/memory.sqlite3.bak.v<旧版本>` |
| 导出文件 | `memory export --output PATH` 指定（`0600`） |
| S2T 配置 | `~/.local/share/nvim/s2t/config.json`（默认 `stdpath("data")/s2t/config.json`） |
| S2T 日志 | `~/.local/share/nvim/s2t/logs/s2t.log` |
| S2T 原有历史（独立） | `~/.local/share/nvim/s2t/history.json` |

Linux 默认记忆目录为 `${XDG_DATA_HOME:-~/.local/share}/s2t-memory/`。路径优先级：CLI `--data-dir` > 环境变量 `S2T_MEMORY_DATA_DIR` > 平台默认；插件使用配置 `memory.data_dir` 并以 `--data-dir` 传给 CLI，手动排查请用同一目录（macOS 路径含空格，需加引号）。

查看效果与定位问题：

```vim
:S2TMemory review
:S2TMemory list --state active
```

```bash
MEM="$HOME/Library/Application Support/s2t-memory"
s2t-memory --data-dir "$MEM" memory review
s2t-memory --data-dir "$MEM" memory list --state active

DB="$MEM/memory.sqlite3"
sqlite3 -readonly "$DB" "PRAGMA user_version;"
sqlite3 -readonly "$DB" "SELECT * FROM meta;"
sqlite3 -readonly "$DB" "SELECT id,state,origin,revision,source,target,updated_at FROM rules ORDER BY created_at DESC;"
sqlite3 -readonly "$DB" "SELECT r.source,r.target,e.utterance_id,e.kind,e.occurrences,e.stage,e.created_at FROM evidence e JOIN rules r ON r.id=e.rule_id ORDER BY e.created_at DESC LIMIT 50;"
```

- 手动验证某句话的 `active` 应用/`observe` 只读行为：`printf '%s\n' '{"v":1,"text":"用牛维姆打开"}' | s2t-memory --data-dir "$MEM" correct`；加 `"observe":true` 不改文本。
- 手动看 `analyze` 的候选与原因：`printf '%s\n' '{"v":1,"before":"用牛维姆。","after":"用Neovim。","applied":[]}' | s2t-memory analyze`（不需要数据库）。
- 完整表结构、启用顺序、备份/恢复、错误码与日志排查见 `docs/operations.md` §1.3–§1.4 与 §5；协议字段见 `docs/protocol-v1.md`。
- 记忆库不保存完整句子、音频、左右上下文、目标参数或模型提示词；S2T 日志只记录状态/长度/错误码，不记录正文。清空记忆不会删除 S2T 原有 `history.json`。

## 隐私与限制

- 数据库目录权限 `0700`，数据库/导出/备份权限 `0600`；导出仅含规则与版本，不含证据、历史正文或音频。
- 不持久化完整句子、左右上下文、音频、目标参数或模型提示词；未审项与相关证据 30 天清理，已批准规则保留至用户删除；事件接收窗口 24 小时，去重记录保留 30 天。
- 清空记忆不会删除 S2T.nvim 原有 ASR 历史。
- 不做拼音/分词/AI 分类/向量检索/常驻服务；v1 仅做精确 UTF-8 文本规则。
- Linux 原生 runner 与部分真实接收端/个人样本验收需在对应环境补跑，详见 `REPORT.md`。
