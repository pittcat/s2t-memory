# s2t-memory 开发与验收报告

## 当前最终验收（2026-12-20，P0/P1 学习、推断与纠正计划 U1–U9）

> 本节为最新状态：**protocol 1、schema 3、当前策略版本 `dynamic-v2`**。下方旧章节保留初始 schema 1 交付的历史记录，其中版本号、测试数和旧策略示例不代表当前状态。

### 交付清单

| 单元 | 交付内容 | 直接证据 |
|---|---|---|
| U1 | 固定种子 mock 生成器、校验清单、教学/词典回放与反馈夹具 | `scripts/generate_mock.py`、`testdata/learning/mock/{terms,splits,manifest}.json`、`crates/memory-cli/tests/replay.rs`；生成校验通过 |
| U2 | 候选分支前保护：代码/命令/URL/路径/参数/密钥/邮箱与混合句 | `crates/memory-core/src/protection.rs` 及 boundary/learning/matching/features 接线；保护切片改/建议 0；Unicode 参数测试通过 |
| U3 | 完整词对边界、共享前后缀/相邻英文片段、额外命中送审 | `crates/memory-core/src/{learning,matching,model,features}.rs`、`core/tests/{learning,golden,roundtrip,sequences}.rs`；教学回放 test 141/150、错改 0 |
| U4 | schema 3 事务反馈、保底归因、撤销只暂停、保留与 clear | `0003_feedback.sql`、迁移/仓储/实验模块；`storage.rs` 28 项与 `shadow.rs` 13 项通过；schema 1/2 升级与回滚演练通过 |
| U5 | `dynamic-v2` 类别资格、Wilson 区间、阻断原因、自动晋升闸门 | `core/src/{features,policy}.rs`、`storage/src/experiment.rs`、CLI 状态命令与测试；空/冲突/未知/边界序列通过 |
| U6 | 按术语分组审核、显式审核词形与 revision 校验批量批准 | `review_rules_grouped`、`approve-batch`、CLI 测试；过期 revision/未确认冲突整批回滚 |
| U7 | 确认目标热词导出与独立词典包生命周期 | `memory export-hotwords`、`experiments/memory-suggest/src/packs.rs` 与 `tests/packs.rs`；文件模式 0600、禁用/卸载隔离 |
| U8 | 建议-only 通道、上下文消歧/弃答、只读快照与 replay | `experiments/memory-suggest/src/{pipeline,lexicon,phones}.rs`、`tests/poc.rs`；AE6/AE7、穷举范围、稳定排序、快照不可读与生产隔离通过 |
| U9 | 验证/测试双集评估、Python 单测、报告、文档与两套 skill 同步 | `scripts/{replay_memory,test_replay_memory}.py`、`docs/reports/memory-mock-evaluation.md`、`README.md`、`docs/{protocol-v1,operations,dependencies}.md`、两套 `skills/`；最终评测见下 |

### 最终验证命令与结果（2026-12-20，macOS arm64，rustc/cargo 1.100.1）

- `cargo fmt --all -- --check` 与 `cargo fmt --manifest-path experiments/memory-suggest/Cargo.toml -- --check`：通过。
- `cargo clippy --workspace --all-targets --locked -- -D warnings` 与实验工程锁定 clippy `--all-targets -- -D warnings`：通过。
- `cargo test --workspace --locked`：**110 passed, 0 failed**（memory-cli 15 + replay 2；memory-core 3 unit + features 4 + golden 1 + learning 21 + matching 9 + policy 4 + roundtrip 2 + sequences 2；memory-storage storage 34 + shadow 13；doc-test 0）。
- `PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip`：`diff_roundtrip_is_lossless` 通过（4096 cases）。
- `cargo test --locked --manifest-path experiments/memory-suggest/Cargo.toml`：**9 passed, 0 failed**（packs 3 + poc 6）。
- `python3 scripts/test_replay_memory.py -v`：5 项通过（泄漏检查、总是弃答分母为 `null`、正例错改/负例误建议/撤销分列、Top-1 错选与校准冲突、确定性报告形状）；`scripts/generate_mock.py --check` 通过。
- 最终 mock 评估（release 二进制 + release 实验工具，固定种子 `20261220`；数据校验值与失败 ID 见 `docs/reports/memory-mock-evaluation.md`）：
  - 教学基线：validation 54/60（90.0%）提取/批准回放、错改 0；test 143/150（95.3%）、错改 0。
  - 实际精确策略：负例误改与保护违规均为 0；正例错改 validation 2/120（1.67%，调参集保留列示）、test 2/300（0.67%，≤1% 达标）。
  - 离线影子：`fixed-1/2/3` 与 `dynamic-v1/v2` 一致/冲突/未知分列为 174/116/58/58/58 与 0/0，unknown 3/2/1/1/1、策略覆盖率 177/118/59/59/59，全部 `auto_enabled=false`；仅 `term_like` 合格，作为机制对照而非真实部署质量。
  - 推断 `all_channels`：未见 Top-1/Top-3 召回 validation 48/60（80.0%）、test 126/150（84.0%），均 ≥70%；首选精确率两套均 100%（107/107、270/270）；负例建议 0/120、0/300；保护违规 0/20、0/50；中性弃答 24/24、30/30；上下文首选 16/16、20/20（`no_context` 为 0）；`phonetic_only` 仍有 validation 2/test 4 条错误建议，只作辅助通道。
  - 撤销探针：`paused=1`、`feedback.reverted=1`、`post_revert_applied=0`、`reverse_rule_created=false`、`user_reverted=1`，与正例改错/负例误改分列。
- 独立工程隔离：`cargo metadata --locked --no-deps` 只包含三个生产 crate；生产 `--help`/`setup` 不含 `memory-suggest` 命令；删除实验目录不影响生产构建路径。
- Release CLI 基准（`python3 scripts/bench_cli.py --bin target/release/s2t-memory --iterations 50 --timeout 0.5`）：
  - `correct`：0 条规则 P95 30.991 ms；100 条 28.112 ms；**1000 条 P50 8.020 ms / P95 33.524 ms / max 34.781 ms**；10000 条 P95 33.085 ms；所有组超时率 0、错误 0。目标 1000 条 active P95 ≤50 ms 达标。
  - 学习：1000 规则/5000 观察 P50 13.618 ms、P95 36.090 ms、max 36.308 ms、错误 0；8 并发 learn 耗时 87.597 ms、failures 0、lock_errors 0。
- 临时库升级/回滚演练：schema 1 与 schema 2 数据库经 `memory init` 均升级到 schema 3（`migrated_from=1/2`、`policy_version=dynamic-v2`、`db_generation` 保留）；生成 `memory.sqlite3.bak.v1` / `.bak.v2` 模式 `0600`；升级后 active 规则可 `correct`；恢复对应备份后 `PRAGMA user_version` 回到 1/2，当前只读 `correct` 对旧 schema 返回原文与 `not_ready:true`，不隐式迁移。
- Skill 工作流合成目录验证（`SKILL_WORKFLOW_OK`）：`setup`/`--help` 不创建文件；空库 `stats` 报告 `feedback`、资格 false 与 `insufficient_decided_samples` blocker；`auto` 无确认/错版本/无合格类别分别返回 `confirmation_required`/`policy_version_mismatch`/`policy_not_evaluated`；分组审核后批量批准两条、第三条保持 pending，过期 revision 返回 `revision_mismatch` 且整批不写；`export-hotwords` 输出 0600、仅 `Neovim\n`，常规 `memory export` 仍为规则 JSON；`stats/evaluate/observations/explain` 前后数据库字节一致；learn→approve→explain 资格字段→correct→learn 撤销计 `feedback.reverted=1` 并暂停规则。

### 文档与 Skill 同步记录（R12）

- `README.md`、`docs/protocol-v1.md`、`docs/operations.md`、`docs/dependencies.md` 已更新为 schema 3、`dynamic-v2`、反馈/资格、分组审核/批量批准、热词导出、独立实验工具边界与升级回滚。
- 两套 skill 均已更新并逐项验证：`s2t-memory-setup` 更新安装/升级/schema 3 备份/auto 合格类别与版本确认/热词与审核权限边界/实验工具隔离及 evals；`s2t-memory-analyze` 更新 schema 3 版本检查、反馈与 Wilson 资格字段、auto 闸门、分组审核只解释不批准、实验工具隔离及 evals/references/report.md。
- `references/sample-draft.json` 保持既有 U1 序列形状（`version: 1`、固定合成 ID/时间、跨天/竞争、`predicted` 历史策略标签），现有 `sequences.rs` 测试继续验证其结构与分层；无需改动其字段。
- CLI `--help`、`help setup`、`setup` 的实际输出已在 ABI 验证中核对：报告 schema 3、policy_version `dynamic-v2` 与 `--confirm-version dynamic-v2` 自动步骤，不出现生产 CLI 的实验命令。

### 独立验收修复记录（2026-12-20 后续轮次）

独立审查发现并修复了以下缺陷，回归与复验证据见 `VALIDATION_REPORT.md`（该轮最终验收以 `VALIDATION_REPORT.md` 为准）：

- 迁移/备份并发串行化，数据库/备份/导出路径符号链接拒绝与原子 `0600` 写入，非 init 零字节库不改写，写路径权限收紧。
- 反馈 occurrence 去重按 utterance 隔离、规则反馈按 revision 展示、自动规则竞争暂停与多 occurrence 撤销归因修正；legacy applied 坐标校验与伪造 applied 引用防护。
- 保护范围收窄到邮箱/内联代码/混合行/路径子区间，修复 CJK 邻接路径、行内反引号、URL/参数/秘密行级污染。
- 词典包根/子目录符号链接、卸载顺序、并发安装状态锁与内容 digest 校验。
- 建议管道所有通道遵守快照 veto；策略覆盖率按录音去重；显式 cleanup 返回实际删除计数；observations limit 0 与 mock 音节组/报告指标修正。
- 同步修复文档示例、skill eval 可执行性、Top-1 错选指标、revert probe 与校准冲突记录。

### 已知限制与未宣称项

- 评估 mock 在 U9 修正过歧义上下文/未覆盖音节/否定字夹具，并修复 Unicode 参数保护、重叠范围取长与无上下文 fallback 弃答；test 在最终锁定前用于核对缺陷修复，因此不宣称完全未见；后续调参需使用新的独立测试集。详细数字与失败 ID 以 `docs/reports/memory-mock-evaluation.md` 为准。
- 未见拉丁变体只覆盖单字符增删改与相邻换位，test 召回 51/75（68.0%）；跨语言 fallback 单独使用会产生少量错误建议（test 6 条），因此只作辅助并在无上下文弃答。
- 影子校准序列为一致反馈，不含冲突/未知噪声；不能由此推断真实用户自动启用收益。默认仍为 `legacy`/`shadow`，开启 auto 需用户确认版本与合格类别。
- 推断只产生建议，不修改正文；mock 结果不能代替真实 ASR 音频、个人文本、S2T.nvim 现网或 Linux 原生运行验证。旧章节中的 S2T.nvim 外部阻塞与历史 schema 1 数字仍作为历史记录保留。

---

## 历史章节：初始 schema 1 交付记录

记录日期：2026-12-20（Asia/Shanghai）。实现依据：`s2t-memory-rust-development-plan.md`。本报告区分“已通过”“失败/外部阻塞”“未验证”；所有数值来自实际命令输出。以下历史章节保留初始 schema 1 交付记录，版本、策略与测试计数已被上方“当前最终验收”取代。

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

---

## 9. V2 自适应学习交付记录（2026-12-20）

本记录对应 `docs/plans/2026-12-20-1608-feat-adaptive-learning-shadow-evaluation-plan.md`。实现保持 protocol 1，显式升级到 schema 2；旧客户端对 schema 2 的降级与兼容矩阵见 §9.4。

### 9.1 交付物

| 单元 | 交付 | 验证证据 |
|---|---|---|
| U1 | `testdata/learning/sequences.json`、`testdata/README.md`、`crates/memory-core/tests/sequences.rs` | 合成序列覆盖 AE1/AE2、同音、受保护、润色推翻、重复、无修改与跨日；v1 `analyze` 分类逐条核对 |
| U2 | `crates/memory-storage/migrations/0002_learning.sql`、migration/db/repository、`storage.rs` | schema 1→2 备份 `0600`、代次/规则/审批保留、旧 active 不作已确认；删除/清空/暂停清历史；30 天清理；导出不含观察/统计/录音 ID |
| U3 | `crates/memory-core/src/features.rs`、`tests/features.rs` | 英文近形（等长≥4、距离 1、技术目标资格）、中文同音（自撰无声调表，多音/缺失返回未知）、受保护/润色不进入观察；未新增外部依赖 |
| U4 | `crates/memory-core/src/policy.rs`、`crates/memory-storage/src/experiment.rs`、`tests/shadow.rs` | 四策略逐事件回放与 U1 对齐；一致/冲突/未知/已应用/保护/推翻分组；重试/陈旧代次/事务回滚不重复统计；跨 UTC 日与窗口 |
| U5 | repository/u5 逻辑与 `tests/shadow.rs`、`storage.rs` | 仅晋升实验生成 `learned` pending 且需新证据；手动/导入/历史 pending 不晋升；拒绝/禁用/暂停/竞争/人工批准优先；自动遇新竞争暂停清观察；撤销暂停且无反向规则；自动→shadow/legacy 退回 pending；人工确认版本保留 |
| U6 | `crates/memory-cli/src/commands.rs`、`tests/cli.rs`、`docs/protocol-v1.md` | `stats`/`evaluate`/`observations list`/`explain --source`/`memory policy`；空报告/纯 unknown 拒绝 auto；非法模式不写；只读命令不建库；AE3 解释；完整进程链路与 schema 兼容 |
| U7 | `skills/s2t-memory-analyze/{SKILL.md,references/report.md,references/sample-draft.json,evals/cases.json}`、`skills/s2t-memory-setup/{SKILL.md,evals/cases.json}`、CLI `setup` | 项目内与全局 `~/.agents/skills`、`~/.claude/skills` 均可发现；`s2t-memory --help`/`help setup`/`setup` 输出 agent 安装升级步骤；触发语/只读命令/输出预期/脚本注入与生成草稿用例；示例草稿通过 core 序列格式测试；隔离 CLI trace 验证只读且 stats 不变 |
| U8 | `README.md`、`docs/operations.md`、`docs/baseline.md`、`docs/dependencies.md`、`scripts/bench_cli.py`、`tests/cli.rs` | 记录平台、样本、耗时、并发锁、升级/降级/回滚结果；明确隔离验收与真实外部环境未验证边界 |

### 9.2 最终验证命令与结果

```text
$ cargo fmt --all -- --check
exit 0

$ cargo clippy --workspace --all-targets --locked -- -D warnings
exit 0

$ cargo test --workspace --locked
CLI 10, core 35, storage 26 = 71 tests passed, 0 failed

$ PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip
tests/roundtrip.rs: diff_roundtrip_is_lossless ... ok

$ cargo build --release --locked -p memory-cli --bin s2t-memory
Finished release profile
$ ./target/release/s2t-memory --version
s2t-memory 0.1.0 (protocol 1, schema 2)

$ python3 scripts/bench_cli.py --bin target/release/s2t-memory --iterations 50 --learn-iterations 30 --timeout 0.5 --learn-timeout 2.0
correct 1000 active: P50 4.891 ms, P95 6.546 ms, max 10.1 ms, timeout 0, errors 0
learn 1000 active + 5000 observations: P50 134.115 ms, P95 141.556 ms, max 143.239 ms, timeout 0, errors 0
learn 8 concurrent: elapsed 1056.352 ms, failures 0, lock_errors 0
```

### 9.3 AE1–AE3 与 Done 对照

- AE1：U1 夹具与 `shadow.rs` 回放验证同录音两次 `Cmax -> Cmux` 得 1 票/2 次出现、零预测；第二次独立录音仅 `fixed-1` 基于历史一致命中，`shadow` 无新增 active。
- AE2：前三次一致、第四次改为非候选 `CMake` 时四个策略均记冲突；`shadow` 保持 pending 且竞争标记阻止晋升；`auto` 下竞争/同批竞争均阻止晋升并暂停已自动生效规则。
- AE3：CLI 与 Skill trace 验证 `explain --source` 区分一票不足与 `no_record`，不从全局跳过计数推断；空/纯 unknown 报告拒绝启用 auto。
- P0/P1：U1、U2、U3、U4、U6、U7 可在空库与合成序列演示；U3–U6 否决、撤销、可选晋升、关闭与版本升级恢复均有端到端测试；U8 给出兼容矩阵与回滚步骤。

### 9.4 兼容矩阵与回滚记录（隔离环境）

| 场景 | 结果 | 证据 |
|---|---|---|
| 旧客户端只接受 schema ≤1，面对新 init 返回 `schema_version: 2` | 停止写入/降级原文（按客户端规则） | CLI 兼容测试断言 schema_version=2；文档明确握手边界 |
| 新二进制对 schema 1 旧库执行只读 `correct` | 返回原文、`applied:[]`、`not_ready:true`，user_version 仍为 1，无备份/隐式迁移 | `policy_version_change_exits_auto_and_v1_database_degrades_without_implicit_migration` |
| 部署兼容客户端后显式 `memory init` 升级 schema 1→2 | `schema_version:2`、`migrated_from:1`、代次保留、`memory.sqlite3.bak.v1` 为 `0600` | 同一 CLI 测试与 `schema_one_upgrade_backs_up_and_preserves_rules_without_implicit_confirmation` |
| 升级后兼容客户端 `correct` 应用已有 active 规则 | 原文被替换，`not_ready:false`，命中旧 `rule_id` | CLI 兼容测试 |
| 缺失、损坏、未来版本库 | `correct` 退出 0、返回原文、`not_ready:true`；损坏库不被覆盖 | 既有 CLI/storage 回归 |
| 回滚到旧二进制 | 停写、保留新库副本、恢复 `memory.sqlite3.bak.v1` 为 `memory.sqlite3`（`0600`）；升级后新增数据不在备份中 | 已写入 `docs/operations.md` §4；未在真实用户库执行（隔离验证） |

### 9.5 未验证与限制

| 项目 | 状态/原因 |
|---|---|
| 真实外部 S2T.nvim 插件与 schema 2 客户端握手、无编辑终态提交、真实 applied 坐标端到端 | 未在本仓库执行；外部插件仓库不在本任务范围。按 U8 仅交付隔离实验版，需兼容客户端先部署并在插件仓库实测后才进入真实部署 |
| 真实语音/个人样本的准确率、冲突率、漏学与阈值建议 | 未执行；不使用真实个人数据，仅合成夹具与隔离进程验证 |
| Linux 原生 runner 全量回归 | 未执行（当前 macOS arm64）；需在 Linux 环境按同命令补跑 |
| 真实环境 `auto` 长期效果与误替换率 | 未执行；默认模式仍为 `legacy`，`shadow` 先行，`auto` 需人工确认版本和同版本可判定样本 |
| 外部平台 release 打包与发布 | 未生成新发布包；按 Goal Capsule 由维护者决定发布。release 二进制已在本地构建并用于基准与 Skill trace |

已知实验限制（按设计）：中文同音特征使用小型内置保守无声调表，仅覆盖部分常用字，缺失/多音返回未知；它永不自动生效。英文近形/中文到拉丁的自动通道受目标技术特征或人工确认限制；观察仅保存词对、类别、计数、接收时间与录音标识，不保存完整句子、上下文或音频。

## 规则匹配模式（schema 6，2026-12-22）

- 新增 `rules.match_mode`（`exact` 默认 / `case_insensitive` / `normalized`），迁移 `0006_match_mode.sql`；旧库升级保留 revision/状态/证据/时间/激活关系并生成 `memory.sqlite3.bak.v5`（0600）。旧 `schema 5` 二进制不得写 schema 6 库。
- `memory-core` 共用匹配内核覆盖 exact/ci/normalized、同区间层优先级、同层歧义保留、exact 压制与保护区/边界/全角邻接；`analyze`/`learn` 返回可选 `rule_suggestions`；`correct` 支持可选 `diagnostics`；撤销与反馈校验整段模式匹配并按原规则归因。
- 管理面：`memory preview`（只读，真实/模拟、shadowed_by_exact 获胜 ID、短词预览令牌）、`memory mode-preview` / `memory mode-apply`（代次/版本/旧模式/冲突/令牌事务校验与 `reverse_manifest`），`list`/`review --group-by-term` 展示模式、推荐、覆盖示例与冲突；`add/edit/approve/approve-batch/confirm/import` 支持模式与令牌；CSV 新增可选 `match_mode` 列并给出行号/原因。
- 合成评测：`testdata/match-mode/`（seed 20261222，10,000 句、200 族、固定矩阵、200 反馈序列、30 存储场景，可 `--check` 复现）；`scripts/replay_match_mode.py` 在 holdout 5 组 2,000×5 契约全通过，E 组显式意图集 Precision/Recall 1.0、负样本误改率 0、净收益 1096；自然语言歧义子集单独披露普通词误改族（f131–f134，误改率 0.34，不默认批量升级）。报告见 `docs/reports/match-mode-evaluation.md`。
- 性能：`scripts/bench_match_mode.py` 在同机 release、1,000 规则短句 holdout 硬门槛通过（各轮 P95 ≤ 6 ms，exact 相对基线 P50 无 >10% 回退）；二进制 +0.65 MiB，峰值子进程 RSS 约 23.9 MiB；详细数据 `docs/reports/match-mode-bench.md`。
- 未验证项：外部 S2T.nvim 仓库 headless 回归（本仓无该套件，协议/CLI 侧已验证）；真实个人语音准确率不作声明。
