# 依赖清单与实际解析版本

依据根 `Cargo.toml`、三个 crate 的 `Cargo.toml`、`Cargo.lock` 与 `cargo metadata --locked` 生成。验证工具链 `cargo 1.100.1`，最低 Rust `1.89`（见 `docs/baseline.md`）。

## 运行时依赖

| 依赖 | 解析版本 | 许可证 | 使用位置 | 启用特性/用途 |
|---|---|---|---|---|
| `serde` | 1.0.230 | MIT OR Apache-2.0 | core / storage / cli | `derive`；请求、响应、规则与导出结构 |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | cli / dev tests | CLI 单 JSON 协议；存储/CLI 测试与被导入夹具校验 |
| `similar` | 3.3.0 | Apache-2.0 | core | `capture_diff_slices`、`Algorithm::Myers`（对照示例用 `Patience`） |
| `unicode-segmentation` | 1.14.0 | MIT OR Apache-2.0 | core | `grapheme_indices(true)` 扩展字素及字节偏移 |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | core / storage | 可匹配错误类型与稳定错误码 |
| `rusqlite` | 0.44.0 | MIT | storage | `bundled`；SQLite 事务、参数绑定、短锁等待 |
| `libsqlite3-sys` | 0.41.0 | MIT | storage（传递） | `bundled` 编译 C SQLite，不依赖系统库 |
| `time` | 0.3.55 | MIT OR Apache-2.0 | storage | `formatting`、`parsing`；RFC3339 时间、30 天/24 小时窗口 |
| `clap` | 4.6.10 | MIT OR Apache-2.0 | cli | `derive`；子命令、全局 `--data-dir`、`--version` 握手 |
| 插件端 | Neovim 内置 | — | S2T.nvim | `vim.system`、`vim.schedule`、Lua 5.1；不引入插件编译依赖 |

## 仅开发/测试/基准

| 依赖 | 解析版本 | 许可证 | 使用位置 | 用途 |
|---|---|---|---|---|
| `proptest` | 1.12.0 | MIT OR Apache-2.0 | core dev | 双向重建与不切破字素的属性测试 |
| `insta` | 1.49.0 | Apache-2.0 | core dev | 计划选定的快照工具；当前金样以 `testdata/golden/cases.json` 精确断言固定 |
| `criterion` | 0.8.2 | Apache-2.0 OR MIT | core dev/bench | `engine` bench（`harness = false`），纯算法微基准 |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | storage/cli dev | 隔离临时数据目录与并发进程测试 |
| `assert_cmd` | 2.2.2 | MIT OR Apache-2.0 | cli dev | 计划选定的 CLI 测试工具；当前进程测试直接使用 `CARGO_BIN_EXE_s2t-memory` 与 `std::process::Command` 以便并发 spawn 与逐字控制 stdin |
| `serde_json`（dev） | 1.0.157 | MIT OR Apache-2.0 | core dev/example | 解析金样夹具与对照示例 |
| `rusqlite`（dev） | 0.44.0 | MIT | cli dev | CLI 进程测试中直接核对 `commits`/`evidence` 表与模拟更高 schema |

## 未引入的候选（按计划留待需要时）

- `aho-corasick`、`rust-pinyin`、`jieba-rs`：当前规则扫描不是瓶颈；不做运行时模糊纠正。实验特征模块 `memory-core/src/features.rs` 使用自撰的保守无声调音节表（无外部数据许可问题、零新依赖、MSRV 不变）；缺失或多音字返回未知，不猜音，也不进入自动替换。
- `imara-diff`：只用 `similar` 的 Myers 与 Patience 做同输入对照；不把第二套引擎带入发布包。
- `anyhow`：CLI 使用稳定错误码结构，内部错误已由 `CoreError`/`StorageError` 携带，不额外引入。
- 异步运行时/服务：无 Tokio、无后台 daemon、无原生动态库；每次调用为同步 Rust 子进程。

## 许可与安全审查备注

- 直接依赖全部为 MIT 或 Apache-2.0 兼容许可；未拉入 GPL/AGPL 依赖。
- 生产依赖不读取网络、不调用模型；`serde_json` 只处理本地 stdin/stdout、导入导出文件与 `setup`/诊断 JSON。
- 独立 SQLite 探针见 `docs/baseline.md`：`otool -L` 未发现动态 `libsqlite3`。
