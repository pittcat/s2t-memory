# s2t-memory 开发与验收报告

记录日期：2026-12-20（Asia/Shanghai）。实现依据：`s2t-memory-rust-development-plan.md`。本报告区分“已通过”“失败/外部阻塞”“未验证”；所有数值来自实际命令输出。

## 1. 交付物与当前状态

| 交付物 | 路径 | 状态 |
|---|---|---|
| Rust Workspace（3 crates） | `Cargo.toml`、`Cargo.lock`、`crates/memory-{core,storage,cli}` | 已实现并锁定 |
| 纯算法核心 | `crates/memory-core/src/{diff,boundary,learning,matching,model}.rs` | 已实现；47 项测试全绿 |
| SQLite 存储与审核 | `crates/memory-storage/{migrations,src}/` | 已实现；迁移/回滚/并发/清理/导出导入测试通过 |
| CLI `s2t-memory` | `crates/memory-cli/` | 已实现；JSON 协议、管理命令、版本握手、release 构建 |
| 金样夹具 | `testdata/golden/cases.json`、`testdata/README.md` | 22 条合成金样 |
| 基线/选型文档 | `docs/baseline.md`、`docs/dependencies.md` | 已完成 |
| 协议与运维文档 | `docs/protocol-v1.md`、`docs/operations.md`、`README.md` | 已完成 |
| 基准与打包脚本 | `crates/memory-core/benches/engine.rs`、`examples/compare.rs`、`scripts/bench_cli.py`、`scripts/package_release.sh` | 已实现并实际运行 |
| S2T.nvim 适配层 | `lua/s2t/memory/{client,session}.lua`、config/orchestrator/confirm/commands/init/deepseek 接线、`tests/unit/memory_client.lua`、`tests/integration/memory.lua` | 已实现；含真实 release CLI 测试 |
| Release 包 | `dist/s2t-memory-0.1.0-aarch64-apple-darwin.tar.gz` | 已生成（见 §5） |
| 规划起点文件 | `s2t-memory-rust-development-plan.md`（未改动） | 保留 |

## 2. 阶段验收结果

| 阶段 | 结果 | 直接证据 |
|---|---|---|
| 00 基线与选型 | 通过 | Workspace 成员与 `Cargo.lock`；`otool -L` 无动态 SQLite；S2T.nvim 起点核对与原始套件退出 0；22 条金样；`docs/baseline.md`、`docs/dependencies.md`；Myers/Patience 对照实际运行 |
| 01 无状态 analyze | 通过 | `analyze` 不创建数据目录/不打开库；金样字节范围 `[3,12]`/`[3,9]`；roundtrip 属性测试双向重建；CLI 错误码稳定且不泄漏正文 |
| 02 学习判断 | 通过 | `memory-core/tests/{golden,learning}.rs`：22 条夹具 + 14 项学习测试对照具体 from/to、保护原因、歧义跳过、精确回退与单字/重复删除 |
| 03 SQLite 与审核 | 通过 | `memory-storage/tests/storage.rs` 14 项；`memory-cli/tests/cli.rs` 6 项；20 次回放只计一次；8 进程并发批准无双 active；迁移失败回滚与损坏库不覆盖；删除/清空/30 天清理；权限 0700/0600 |
| 04 correct 与撤销 | 通过 | `matching.rs` 7 项 + CLI 全流程测试；重启进程后仍生效；精确改回暂停 revision 且不产生反向规则；冲突/同起点最长/交叉跳过确定；1000 规则 Criterion 基准 |
| 05 Neovim 接入 | 通过（有外部并发阻塞说明，见 §4） | `tests/unit/memory_client.lua`；`tests/integration/memory.lua` 覆盖 observe/active、超时/not_ready 降级、待纠正取消与迟到回调、跨 Tab pending、远端 accepted/unknown（含 `ok=true`）不学习、重试 submitted 仅一次、重复成功回调不重复提交、远端润色阶段、`:S2TMemory`、真实 release CLI+SQLite 端到端 `PASS memory real CLI`；原 S2T 套件回归通过 |
| 06 回放与发布 | 通过（未实机项见 §4） | `README.md`、`docs/protocol-v1.md`、`docs/operations.md`、版本握手（`--version`、init 响应、客户端 schema 检查）、release 构建与 tar.gz+sha256、CLI 延迟基准、本报告 |

## 3. 实际验证命令与结果

### 3.1 Rust 回归

```text
$ cargo fmt --all -- --check
(exit 0)

$ cargo clippy --workspace --all-targets --locked -- -D warnings
Finished dev profile ... (exit 0)

$ cargo test --workspace --locked
memory-cli:  6 passed
memory-core: 3 unit + 1 golden + 14 learning + 7 matching + 2 roundtrip = 27 passed
memory-storage: 14 passed
合计 47 passed, 0 failed（另有 0 个 doc-test）
```

- `analyze` 金样断言：`"用牛维姆。" -> "用Neovim。"` 返回 `raw_changes[0] = {before_bytes:[3,12], after_bytes:[3,9], from:"牛维姆", to:"Neovim"}`，唯一候选 `term_like`。
- 边界/保护覆盖：`克劳德扣和牛维姆` 两条独立候选；`Claude 扣 -> Claude Code` 完整短语；`neo vim`/`github` 规范化；数字仅 `protected_number`；`Python -> Rust`、否定、整句新增、参数、路径、URL、命令、密钥、单字素（狗/Go）均零候选；Unicode emoji/组合重音/CRLF/空串双向重建。
- 匹配保护：单字素规则永不全局替换；`Go` 不匹配 `Google`/`Django`；路径、URL、命令、参数、密钥样式命中跳过；非递归替换；同起点最长、交叉跳过；多次命中 range 追踪正确。
- 存储：20 次同请求仅 1 commit/1 evidence；同句 3 次映射 `occurrences=3` 且独立证据 1；revert 暂停当前 revision 不产生反向规则；旧 revision 不影响新规则；拒绝/禁用抑制、删除后可重学；清空更换代次隔离迟到事件；24h 事件窗口；迁移前备份且失败回滚、损坏库不覆盖；并发批准后 active 数量恒为 1；30 天清理保留 active 证据。

属性测试按计划命令实际执行（过滤后确认非 0 个测试）：

```text
$ PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip
tests/roundtrip.rs: test diff_roundtrip_is_lossless ... ok (4096 cases, 8.98 s)
```

### 3.2 纯算法基准（Criterion）

`cargo bench --locked -p memory-core --bench engine`（release 优化，Gnuplot 缺失时 plotters 后端）：

| benchmark | 时间估计 |
|---|---:|
| `diff_raw_sentence` | 1.7530–1.7964 µs |
| `analyze_sentence` | 13.727–19.287 µs |
| `correct_1000_rules_short_text` | 101.04–101.90 µs |

### 3.3 Myers vs Patience（同输入 + 完整学习层）

`cargo run --release --locked -p memory-core --example compare`，22 条金样 × 500 轮：

| 算法 | 重建失败 | 候选不匹配 | 错误候选 | 歧义跳过 | 原始变化总数 | 平均分配/次 | 额外峰值/次 | 平均耗时/轮（22 条） |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Myers（生产） | 0 | 0 | 0 | 1000 | 13500 | 3038 B | 2432 B | 88.08 µs |
| Patience | 0 | 0 | 0 | 1000 | 13500 | 4936 B | 4136 B | 108.38 µs |

两者在该合成语料上结果一致；Patience 分配/耗时更高，生产继续 Myers，Patience 仅保留在诊断对照入口。

### 3.4 真实 release CLI 延迟（fresh process，50 次/组）

`python3 scripts/bench_cli.py --bin target/release/s2t-memory --iterations 50 --timeout 0.5`。每组首行是首启 `correct`，随后 50 次独立进程；每次包含进程启动、只读 SQLite 打开、加载 active 规则、JSON 解析/输出；超时阈值 500 ms（测量值，非插件 100 ms 超时）。0 条规则组文本含术语但无命中，其余组命中 2 条 active（其中一条为保护上下文跳过）：

| 规则数 | 首启 ms | 连续 P50 ms | 连续 P95 ms | 最大 ms | 超时率 | 错误数 |
|---:|---:|---:|---:|---:|---:|---:|
| 0 | 5.026 | 4.137 | 5.976 | 6.229 | 0.0 | 0 |
| 100 | 4.433 | 4.099 | 5.783 | 6.916 | 0.0 | 0 |
| 1000 | 5.269 | 4.811 | 7.045 | 8.19 | 0.0 | 0 |
| 10000 | 10.014 | 9.735 | 15.034 | 16.403 | 0.0 | 0 |

目标“1000 条规则、常用短句端到端 P95 ≤ 50 ms”实测 P95 = 7.045 ms，达标；10000 条规则 P95 = 15.034 ms、0 超时。新增等待即上表 `correct` 时间，插件初始超时 100 ms 远高于 P95。

### 3.5 S2T.nvim 回归

- 原始基线（插件尚未改动前）：

```text
$ nvim --headless -u tests/minimal_init.lua -l tests/run.lua
EXIT:0  （约 132.83 s）
PASS target/dispatch/receiver/confirm/hub contract(python,go)/external contract 等
SKIP cmux / SKIP live cmux（未开只读/实机变量，设计内跳过）
```

- 接入 s2t-memory 后（含新 `tests/unit/memory_client.lua`、`tests/integration/memory.lua`；运行前构建 release 二进制并传 `S2T_MEMORY_BIN`）：

```text
$ S2T_MEMORY_BIN=/Users/pittcat/Dev/lua/s2t-memory/target/release/s2t-memory \
  nvim --headless -u tests/minimal_init.lua -l tests/run.lua
EXIT:0 （约 135.43 s）
... PASS memory real CLI
... PASS external contract suites
```

- 交叉 Tab 场景后来追加到 `tests/integration/memory.lua`。由于插件工作区在并行开发中出现了与本任务无关的 `cmux.lua` 语法错误（见 §4），追加后用基线 `cmux.lua` 模块注入单跑确认：

```text
$ (load baseline HEAD:lua/s2t/output/cmux.lua) S2T_MEMORY_BIN=... nvim ... dofile("tests/integration/memory.lua")
PASS memory real CLI
INTEGRATION_OK
```

### 3.6 nvim-mcp 实时实例端到端验证（2026-12-20）

使用 `nvim-mcp 0.7.2` 启动独立隔离实例并通过 MCP 工具实际驱动插件（不使用用户现有 Neovim 会话）：

```text
实例：/Users/pittcat/.local/share/bob/v0.13.0/bin/nvim --headless --listen /tmp/s2t-e2e-nvim/nvim.sock -u /tmp/s2t-e2e-nvim/init.lua
身份：pid=48961, cwd=/Users/pittcat/Dev/lua/S2T.nvim, version=0.13.0, project_root=/Users/pittcat/Dev/lua/S2T.nvim
连接：connection_id=e67656b, generation=1
工具：inspect_instance → connect(expected pid/servername) → debug_get_environment → exec_lua（连接后动态工具从 15 增至 44）
配置：独立 /tmp/s2t-e2e-nvim 数据目录；memory.mode=active；真实 release CLI /Users/pittcat/Dev/lua/s2t-memory/target/release/s2t-memory
```

实际步骤与观察结果（全部通过 nvim-mcp `exec_lua` 在活实例内执行并返回结果）：

1. 执行 `:S2TMemory init`：返回 `db_ready=true`，数据库 `/tmp/s2t-e2e-nvim/memory/memory.sqlite3` 创建；消息为 `S2T memory 已就绪：schema=1 generation=g-03475983785867744798410e1ab4452a`。
2. 模拟本地转写终态 `用牛维姆打开`（仅替换豆包回调，不调用云服务）：确认浮窗实际打开为 `relative=win` 窗口，确认 buffer 文本 `用牛维姆打开`，原目标 buffer 仍为空。
3. 在确认 buffer 中改为 `用Neovim打开` 并发送 `<CR>`：确认窗关闭，目标 buffer 实际变为 `用Neovim打开`；随后 `s2t-memory memory review` 查到由插件提交的真实待审规则 `r-7b6c751337ff3ce692a8f9dbb30c38c7`（`牛维姆 -> Neovim`，`state=pending`，`origin=learned`），`evidence` 表存在 `correction/asr` 记录。
4. 在活实例执行 `:S2TMemory approve r-7b6c751337ff3ce692a8f9dbb30c38c7`：SQLite 状态变为 `active`、`revision=2`；消息为 `S2T memory: 牛维姆 -> Neovim [active] rev=2`。
5. 再次模拟转写 `用牛维姆打开`：确认 buffer 文本为 `用Neovim打开`；在确认 buffer 的真实 extmark 中观察到 `hl_group=S2TMemoryChanged`、范围 `row 0 col 3..9`、虚拟文本 ` ← 牛维姆`。
6. 接受第二个确认窗：目标 buffer 实际粘贴 `用Neovim打开`；DB 核对 `rules=1, evidence=1, commits=1`，未因 corrected 文本未再编辑而重复 learn。

覆盖范围：真实 Neovim 插件代码 + 真实 nui 浮窗 + 真实 release CLI 子进程 + 真实 SQLite，完整经过插件命令、确认窗、人工编辑、learn 待审、approve、active 纠正、高亮和再次投递。未使用真实音频/云端 ASR/真实远端接收端；这些仍属于 §7 未验证项。验证后已停止隔离实例、断开 MCP 连接并清理临时目录。

## 4. 失败 / 外部阻塞与处理

1. **本仓库自身测试失败**：无。最终 Rust 回归 47/47，clippy/fmt 通过，真实 release CLI 插件测试通过。
2. **S2T.nvim 工作区的并发外部修改（非本任务代码）**：在任务进行期间，另一个编辑者/进程同时修改了 `S2T.nvim` 的 `core/target.lua`、`output/cmux.lua`、`output/tmux.lua`、`ui/fzf/targets.lua`、`tests/*` 并新增 `output/indicator.lua`。其中当前工作区 `lua/s2t/output/cmux.lua:516` 出现无效 Lua（`cb = cb or function() {}`，空花括号不是函数体），导致 `require("s2t.output.cmux")` 报 `unexpected symbol near '{'`，从而阻塞当前组合树的完整 `tests/run.lua`。该文件不属于 s2t-memory 改动，遵循“不修复与本任务无关的既有/并发代码”，未改动它。处理：全量回归在外部修改发生前已通过；新增交叉 Tab 用例通过注入基线 `cmux.lua` 验证。恢复后应重新执行一次 §3.5 的完整命令并确认退出 0。
3. 初次运行 `cargo test -p memory-cli --locked` 因新增 dev-dependency 需要更新 `Cargo.lock`，已用离线 `cargo test` 更新锁文件，之后所有命令使用 `--locked` 通过。

## 5. Release 产物与版本信息

- 二进制：`target/release/s2t-memory`，大小 `3,307,088` bytes；`--version` 输出 `s2t-memory 0.1.0 (protocol 1, schema 1)`；`otool -L` 无动态 `libsqlite` 依赖。
- 发布包：`dist/s2t-memory-0.1.0-aarch64-apple-darwin.tar.gz`，大小 `1,659,965` bytes；包含 `s2t-memory`、`README.md`、`LICENSE`、`docs/protocol-v1.md`、`docs/operations.md`。
- SHA-256：`cc9d5506f8b26925e5d56a8bf1ba433dc4d3a3af9196b3449f69d552969902c8`（同目录 `.sha256`）。
- 版本握手：CLI `--version` 暴露 protocol/schema；`memory init` 返回 `binary_version`、`protocol_version:1`、`schema_version:1`；客户端拒绝 `v != 1`，更高 schema 在 init 返回 `schema_too_new`，`correct` 降级原文。

## 6. 依赖版本摘要

完整表见 `docs/dependencies.md`。生产解析版本：`serde 1.0.230`、`serde_json 1.0.157`、`similar 3.3.0`、`unicode-segmentation 1.14.0`、`thiserror 2.0.21`、`rusqlite 0.44.0`（bundled；`libsqlite3-sys 0.41.0`）、`time 0.3.55`、`clap 4.6.10`；全部 MIT/Apache-2.0 兼容许可。测试/基准：`proptest 1.12.0`、`criterion 0.8.2`、`tempfile 3.27.0`、`insta 1.49.0`、`assert_cmd 2.2.2`。工具链固定 `rust-toolchain.toml` = `1.100.1`；最低 Rust `1.89`（由锁定依赖声明上界得出）。

## 7. 未验证项与已知限制

| 项目 | 状态/原因 |
|---|---|
| Linux 原生 runner 构建与完整回归 | 未执行（当前机器仅 macOS arm64）；使用相同 workspace/CLI 回归命令，需在 Linux runner 补跑 |
| Live cmux（`S2T_CMUX_PROBE=1` / `S2T_CMUX_LIVE=1`） | 未执行；离线 cmux 套件照常运行 |
| 真实个人语音脱敏样本回放与人工抽检误替换/漏报 | 未执行；仓库只有合成金样，无经同意的真实样本，不伪造数据 |
| 真实云端豆包 ASR 与 DeepSeek 润色网络调用 | 未执行；需凭证/真实音频；插件路径用 fake doubao/provider + 真实 nui 确认窗和真实本地 CLI/SQLite 验证 |
| 真实 Claude Code / Pi / OMP 接收端投递与版本矩阵实机 | 未执行；确认窗使用 fake dispatch 覆盖 filled/submitted/accepted/unknown/failed/revalidate 契约，未向真实会话发送内容 |
| 当前 S2T.nvim 组合工作区完整套件 | 被外部并发 `cmux.lua` 语法错误阻塞；见 §4。外部修复后重跑 `nvim --headless -u tests/minimal_init.lua -l tests/run.lua` |

已知限制（按设计）：仅精确 UTF-8 文本规则、无拼音/分词/AI 分类/向量检索/后台服务；v1 自动学习只来自 ASR 人工编辑，润色阶段仅诊断；单个字素和平凡多义词不允许全局自动替换；真实样本规模尚小；release 包当前只构建了 macOS arm64。

## 8. 回滚步骤

1. 将 S2T.nvim 配置 `memory.mode` 设为 `off` 并重载/重启 Neovim，确认不再启动 `s2t-memory`。
2. 关闭未解决确认窗口（丢弃内存快照）并停止待处理转写/学习。
3. 如需更换二进制，先保留当前数据目录副本；只有确认需要旧数据时才从匹配版本备份恢复 `memory.sqlite3`。旧二进制遇到更高 schema 会以 `schema_too_new` 拒绝写入，不覆盖数据库。
4. 保留 S2T.nvim 原历史与接收端数据；验证原流程与测试套件。完整操作见 `docs/operations.md` §4。
