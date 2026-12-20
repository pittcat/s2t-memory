# 阶段 00 基线报告

记录时间：2026-12-20（本地时区 Asia/Shanghai）。本文件只记录实际观察到的版本、命令与结果；未执行的平台/实机项在 `REPORT.md` 的“未验证”中列出。

## 1. 工具链与机器

| 项目 | 实测值 |
|---|---|
| 系统 | Darwin 24.6.0，arm64（macOS） |
| CPU | Apple M1 Pro |
| rustc | `rustc 1.100.1 (20ddd0173 2026-11-25)` |
| cargo | `cargo 1.100.1 (3acc79c0e 2026-11-05)` |
| 固定工具链文件 | `rust-toolchain.toml`：`channel = "1.100.1"`，组件 `clippy`/`rustfmt` |
| 最低 Rust 版本（Cargo `rust-version`） | `1.89`（锁文件依赖的最大声明 MSRV 来自 `rusqlite 0.44.0` = 1.89.0） |
| Edition | 2021 |

说明：本机没有单独安装 1.89 工具链做降级编译，`1.89` 来自 `cargo metadata` 中锁定依赖的 `rust_version` 上界；所有验证使用 1.100.1。

## 2. S2T.nvim 基线

- 计划文档指定起点提交：`5dd57f28b1d3c776d4f0b4026222074bc363573c`（存在，且是当前 HEAD 的祖先）。
- 核对时 `main` 已前进到：`3281ec96d020c83b8d0b2320e43cb7b9c5bd6c40`（`fix(receiver): make runtime versions diagnostic and harden target listing`），工作区干净。
  - 相对计划起点新增提交：
    - `0a37728 feat(targets): scope candidate listing to workspace or current directory`
    - `3281ec9 fix(receiver): make runtime versions diagnostic and harden target listing`
- 计划文档标注的旧提交 `5dd57f2` 之后 Line 锚点有偏移，因此阶段 05 接线以实际函数名和读到的源码为准，文件中记录实际行范围。

原始测试入口（在 `/Users/pittcat/Dev/lua/S2T.nvim`，插件尚未改动前）：

```bash
nvim --headless -u tests/minimal_init.lua -l tests/run.lua
```

实测退出码 0（`EXIT:0`），耗时约 132.83 s。输出末尾关键行：

- `PASS target unit suite`、`PASS dispatch unit suite`、`PASS receiver integration suite`、`PASS confirm integration suite`
- `PASS hub contract (python)` 与 `PASS hub contract (go)` 的全部子项
- `PASS external contract suites`
- `SKIP cmux` / `SKIP live cmux`（未设置只读/实机环境变量，属于设计内跳过）

## 3. Cargo Workspace 与 bundled SQLite 探针

- 根 `Cargo.toml` 为虚拟 workspace，成员 `crates/memory-core`、`crates/memory-storage`、`crates/memory-cli`，`Cargo.lock` 已生成并锁定。
- `rusqlite = { version = "0.44", features = ["bundled"] }` 编译成功；`libsqlite3-sys 0.41.0` 使用 bundled 模式。
- 交付二进制不动态链接系统 SQLite：

```text
$ otool -L target/debug/s2t-memory | grep -i sqlite
no dynamic sqlite reference
```

- 阶段 00 创建后的首次属性测试已实际跑出 256 个 proptest case（`crates/memory-core/tests/roundtrip.rs`），后续回归按计划用 `PROPTEST_CASES=4096`。

## 4. 金样与合成样本

- `testdata/golden/cases.json`：22 条合成金样，覆盖计划第 3.3 节字节金样、第 7 节最小验收矩阵中的候选/保护/歧义/Unicode 场景；由 `crates/memory-core/tests/golden.rs` 逐条核对 `from`/`to`/`reason` 与原始字节范围。
- 没有可用的“经用户同意的脱敏真实语音样本”，因此本仓库不伪造真实样本；报告将实机个人样本回放列为未验证项。合成测试文本均为非敏感构造文本。

## 5. Myers 与 Patience 对照

命令：

```bash
cargo run --release --locked -p memory-core --example compare
```

输入：`testdata/golden/cases.json` 的 22 条样本，每算法重复 500 轮（共 11,000 次 `analyze`）。同一份合成文本分别走 `similar` 的 `Algorithm::Myers` 与 `Algorithm::Patience`，两者都经过完整学习层（边界、保护、候选分类），不是只测底层速度。内存由示例进程的计数 GlobalAllocator 记录（每次 `analyze` 的累计分配字节均值与额外峰值）。

| 算法 | 重建失败 | 候选不匹配 | 错误候选 | 歧义跳过 | 原始变化总数 | 平均分配/次 | 额外峰值/次 | 平均耗时/轮（22 条） |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Myers（生产） | 0 | 0 | 0 | 1000 | 13500 | 3038 B | 2432 B | 88.08 µs |
| Patience | 0 | 0 | 0 | 1000 | 13500 | 4936 B | 4136 B | 108.38 µs |

结论：在这组金样上两种算法产生完全相同的原始变化数、候选与歧义跳过，均无重建失败。Patience 分配更多、耗时更高，因此生产路径继续使用 Myers；Patience 只保留为对照能力（`memory_core::learning::analyze_with_algorithm`），不进入 CLI 或发布包的行为选择。

限制：样本规模为 22 条合成句，不代表真实语音回放分布；真实样本上的对齐差异留待有授权的回放数据验证。

## 6. Schema 2 自适应学习基线（历史记录，2026-12-20）

> 当前 schema 与最新验收结果见 `REPORT.md` 与 `VALIDATION_REPORT.md`；下方为 schema 2 阶段的保留记录。

本阶段在相同工具链（`rustc 1.100.1`，macOS arm64）上交付 schema 2（protocol 1 保持兼容）。验证命令与实测结果：

- `cargo fmt --all -- --check`：通过。
- `cargo clippy --workspace --all-targets --locked -- -D warnings`：通过。
- `cargo test --workspace --locked`：通过。CLI 10 项、core 35 项（lib 3 + features 3 + golden 1 + learning 14 + matching 7 + policy 3 + roundtrip 2 + sequences 2）、storage 26 项（storage 17 + shadow 9，含旧 schema 升级/备份、影子序列回放、自动晋升/暂停/版本升级、删除/清空/过期）；合计 71 项测试通过，0 失败。
- `PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip`：通过（`diff_roundtrip_is_lossless`，4096 cases，约 7.54 s）。
- `cargo build --release --locked -p memory-cli --bin s2t-memory`：通过；`./target/release/s2t-memory --version` 输出 `0.1.0 (protocol 1, schema 2)`。
- `python3 scripts/bench_cli.py --bin target/release/s2t-memory --iterations 50 --learn-iterations 30 --timeout 0.5 --learn-timeout 2.0`（本机 Apple M1 Pro，release，每项独立进程）：

| 场景 | 首启 ms | P50 ms | P95 ms | 最大 ms | 超时率 | 错误数 |
|---|---:|---:|---:|---:|---:|---:|
| correct，0 条 active | 4.263 | 4.516 | 5.812 | 7.628 | 0.0 | 0 |
| correct，100 条 active | 4.958 | 4.397 | 5.613 | 6.827 | 0.0 | 0 |
| correct，1000 条 active | 5.034 | 4.891 | 6.546 | 10.1 | 0.0 | 0 |
| correct，10000 条 active | 9.957 | 9.587 | 11.297 | 13.387 | 0.0 | 0 |
| learn（shadow，1000 条 active + 5000 条合成观察） | 134.578 | 134.115 | 141.556 | 143.239 | 0.0 | 0 |

- 并发写锁（8 个并行 `learn`，同一库）：总耗时 1056.352 ms，失败 0，锁错误 0。`learn` P95 = 141.556 ms，低于目标 2000 ms；`correct` 1000 active P95 = 6.546 ms，低于目标 50 ms。
- Skill 只读路径实测：在隔离库用 release CLI 学习一条 `Tmax -> Tmux` 观察后，`explain --source Tmax` 返回 `insufficient`/1 票、`NeverSeenWord` 返回 `no_record`、命令式词形仅作数据且 `stats` 前后完全一致；`observations list` 默认无词形字段。

限制：以上为合成数据与隔离进程测试，不是真实语音样本或真实外部 S2T.nvim 插件握手结果；真实环境准确率、外部插件升级矩阵与 Linux 原生运行需按后续 rollout 步骤单独验证。
