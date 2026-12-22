# 依赖清单与实际解析版本

依据根 `Cargo.toml`（3 个生产成员）、三个 crate 的 `Cargo.toml`、`Cargo.lock`、独立实验工程 `experiments/memory-suggest/` 与 `experiments/memory-nlp/` 及各自独立 `Cargo.lock` 生成。验证工具链 `cargo 1.100.1`，最低 Rust `1.89`（见 `docs/baseline.md`）。`experiments/memory-suggest`、`experiments/memory-nlp` 均自带 `[workspace]` 与锁文件，**不属于生产 workspace**，生产 `s2t-memory` 不依赖它们；生产依赖表只复用已锁定 crate 并把 `unicode-segmentation` 加入 `memory-cli` 的现有依赖边，没有新增第三方发音/分词/索引库。

## 运行时依赖

| 依赖 | 解析版本 | 许可证 | 使用位置 | 启用特性/用途 |
|---|---|---|---|---|
| `serde` | 1.0.230 | MIT OR Apache-2.0 | core / storage / cli / experiment | `derive`；请求、响应、规则、导出与实验包/建议结构 |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | cli / experiment / dev tests | CLI 单 JSON 协议、实验工具本地包/建议/回放 JSON；存储/CLI 测试与被导入夹具校验 |
| `similar` | 3.3.0 | Apache-2.0 | core | `capture_diff_slices`、`Algorithm::Myers`（对照示例用 `Patience`） |
| `unicode-segmentation` | 1.14.0 | MIT OR Apache-2.0 | core | `grapheme_indices(true)` 扩展字素及字节偏移 |
| `aho-corasick` | 1.1.5 | Unlicense OR MIT | core（schema 6 匹配模式）；cli `index` feature | core 直接依赖；用 `ascii_case_insensitive(true)` + `MatchKind::Standard` + `find_overlapping_iter` 批量查找 case_insensitive 字面来源和 normalized 首片段候选起点；feature 仅 `default`/`std`/`perf-literal`，无额外重复版本 |
| `unicode-normalization` | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | core（schema 6 匹配模式）；cli `unicode` feature | core 直接依赖（与 cli feature 同版本合并）；仅对允许的全角英数、全角空格、全角连字符逐字符 NFKC，禁止全文 NFKC；`default`/`std` |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | core / storage | 可匹配错误类型与稳定错误码 |
| `rusqlite` | 0.44.0 | MIT | storage | `bundled`；SQLite 事务、参数绑定、短锁等待 |
| `libsqlite3-sys` | 0.41.0 | MIT | storage（传递） | `bundled` 编译 C SQLite，不依赖系统库 |
| `time` | 0.3.55 | MIT OR Apache-2.0 | storage | `formatting`、`parsing`；RFC3339 时间、30 天/24 小时窗口 |
| `clap` | 4.6.10 | MIT OR Apache-2.0 | cli / experiment | `derive`；子命令、全局 `--data-dir`、`--version` 握手；实验工具 `packs/suggest/replay` 入口 |
| 插件端 | Neovim 内置 | — | S2T.nvim | `vim.system`、`vim.schedule`、Lua 5.1；不引入插件编译依赖 |

## 仅开发/测试/基准

| 依赖 | 解析版本 | 许可证 | 使用位置 | 用途 |
|---|---|---|---|---|
| `proptest` | 1.12.0 | MIT OR Apache-2.0 | core dev | 双向重建与不切破字素的属性测试；关键回归以 `PROPTEST_CASES=4096` 运行 |
| `insta` | 1.49.0 | Apache-2.0 | core dev（未使用） | 金样当前直接用 `testdata/golden/cases.json` 精确断言固定，不依赖快照运行状态 |
| `criterion` | 0.8.2 | Apache-2.0 OR MIT | core dev/bench | `engine` bench（`harness = false`），纯算法微基准 |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | storage/cli/experiment dev | 隔离临时数据目录、并发进程测试与词典包生命周期测试 |
| `assert_cmd` | 2.2.2 | MIT OR Apache-2.0 | cli dev | 保留的 CLI 测试依赖；当前进程测试直接使用 `CARGO_BIN_EXE_s2t-memory` 与 `std::process::Command` 以便并发 spawn 与逐字控制 stdin |
| `serde_json`（dev） | 1.0.157 | MIT OR Apache-2.0 | core dev/example | 解析金样夹具与对照示例 |
| `rusqlite`（dev） | 0.44.0 | MIT | cli dev | CLI 进程测试中直接核对 `commits`/`evidence`/反馈表与模拟更高 schema |

## 未引入的候选（按计划留待需要时）

- `rust-pinyin`：当前正式 v1 工作区默认不启用；可选术语建议 features（见下节）按需编译，默认构建不链接。`aho-corasick` 自 schema 6 起作为 `memory-core` 常驻直接依赖接入规则匹配模式（CLI 的 `index` 实验 feature 继续按需使用同一锁定版本）。实验特征模块 `memory-core/src/features.rs` 与独立 `memory-suggest` 的音素通道使用自撰的保守无声调音节表/技术词发音表（无外部数据许可问题、零新依赖、MSRV 不变）；缺失或多音字返回未知，不猜音，也不进入自动替换。独立工具的真实依赖仅复用上表已锁定 crate。
- `jieba-rs` 0.12.1（MIT）只进入 `experiments/memory-nlp` 的对照实验包（`memory-nlp-jieba-compact` 使用 `default-features = false` 并在运行时加载同一合成词表；`memory-nlp-jieba-full` 启用 `default-dict` 单独构建）。U5 结果显示轻量最长匹配 C 在完整提取上不劣于 Jieba D/E，生产 CLI 选择 C，**不链接、不打包 `jieba-rs`**；详见 `docs/reports/lightweight-nlp.md`。
- `imara-diff`：只用 `similar` 的 Myers 与 Patience 做同输入对照；不把第二套引擎带入发布包。
- `anyhow`：CLI 使用稳定错误码结构，内部错误已由 `CoreError`/`StorageError` 携带，不额外引入。
- 异步运行时/服务：无 Tokio、无后台 daemon、无原生动态库；每次调用为同步 Rust 子进程。

## 许可与安全审查备注

- 直接依赖全部为 MIT/Apache-2.0/Unlicense 兼容许可（`unicode-normalization` 另附 Unicode-3.0 数据许可）；未拉入 GPL/AGPL 依赖。独立实验工程的 `Cargo.lock` 与生产 lock 分开锁定，删除该工程不影响生产 workspace 构建。
- 生产依赖不读取网络、不调用模型；`serde_json` 只处理本地 stdin/stdout、导入导出文件与 `setup`/诊断 JSON。
- 独立 SQLite 探针见 `docs/baseline.md`：`otool -L` 未发现动态 `libsqlite3`。

## 可选术语建议增强 features（`crates/memory-cli`，默认启用正式组合）

默认 Cargo features 为 `unicode,pinyin,spelling` 正式发布组合；运行时仍由 `correct --enhance` 显式开启，省略/空列表保持基线建议。`index` 为显式 opt-in 实验项（实测整进程 P95 无 ≥10% 收益，不进入正式构建）；基线构建使用 `--no-default-features`：

| 依赖 | 解析版本 | 许可证 | 使用位置/特性 | 说明与数据来源 |
|---|---|---|---|---|
| `unicode-normalization` | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | core 常驻（schema 6）；`unicode` feature | core 仅逐字符白名单 NFKC；`unicode` feature 用于建议 NFC 规范化 |
| `pinyin` | 0.11.0 | MIT | `pinyin` feature，`default-features=false`，启用 `plain`/`with_tone`/`with_tone_num_end`/`heteronym` | 多音枚举 `ToPinyinMulti`；内置 `pinyin-data/pinyin.txt` 词音数据（rust-pinyin MIT，随 crate 分发），不下载网络数据 |
| `rapidfuzz` | 0.5.0 | MIT | `spelling` feature | `distance::levenshtein` 整词距离（无额外依赖） |
| `aho-corasick` | 1.1.5 | Unlicense OR MIT | core 常驻（schema 6）；`index` feature（实验） | Standard 重叠匹配；core 用于候选起点扫描；`index` 仅加速已知词排除区 |
| `tinyvec`（传递） | 1.13.3 | MIT OR Apache-2.0 | `unicode-normalization` 传递 | 小数组优化 |

- 版本均锁定在根 `Cargo.lock`（features 合并入单一 CLI 后不再有独立 v2 lockfile）；`cargo build --locked` 不复解析。
- 工具链验证：固定 `rustc 1.100.1`，声明 MSRV `1.89`；四个直接库均兼容。
- 体积/资源：正式组合相对无 features 基线二进制增量 0.71 MiB（<2 MiB 预算），峰值 RSS 增量 0.73 MiB（<8 MiB 预算）；详见 `docs/reports/term-suggestions.md`。
- 隐私与数据：所有推断本地完成；不持久化输入句、上下文、拼音序列或比较索引；`unicode`/`pinyin`/`spelling`/`index` 不读取网络或外部资源；合成夹具 `testdata/learning/term-suggestions.json` 由 `scripts/generate_term_cases.py` 自撰生成并随仓库 MIT 分发。

## 独立 NLP 实验工程（`experiments/memory-nlp`）

- 独立 `[workspace]` 与 `Cargo.lock`（不加入生产 workspace）；根包 `memory-nlp` 只复用生产锁定的 `serde` 1.0.230、`serde_json` 1.0.157、`unicode-segmentation` 1.14.0、`tempfile` 3.27（dev/test 隔离）并 path 引用 `memory-core`/`memory-storage`。
- 对照包 `memory-nlp-jieba-compact` 与 `memory-nlp-jieba-full` 是唯一新增直接依赖：
  | 依赖 | 解析版本 | 许可证 | 使用位置 | 特性/说明 |
  |---|---|---|---|---|
  | `jieba-rs` | 0.12.1 | MIT | `memory-nlp-jieba-compact` / `memory-nlp-jieba-full` | compact：`default-features = false`，由运行时同一合成词表构建空词库并单独切换 HMM；full：`features = ["default-dict"]` 嵌入默认词典单独构建 |
  | `jieba-macros` | 0.12.1 | MIT | 上述依赖（传递） | 宏生成默认词典访问 |
  | `include-flate` / `include-flate-compress` | 0.3.5 | MIT/Apache-2.0 | 上述依赖（传递） | full 变体的内嵌压缩词典解码 |
  | `zstd` / `zstd-safe` | 0.14.5 / 8.4.0 | MIT OR Apache-2.0 | 上述依赖（传递） | 内嵌词典压缩 |
- 实验自撰数据与许可：`testdata/nlp/{terms,splits,lexicon,auto_risk,manifest}.json` 由 `scripts/generate_nlp.py` 以固定种子 `20261220` 生成，全部为自撰合成词形与公开技术名称，无真实语音/个人文本，随仓库以 MIT 许可分发；`lexicon.json` SHA-256 `9f9d1a449f2d6e08a8f7f66cfd1727306fce7b62a91561acf9d7cd08d7587d9c`。
- 编译/工具链：实验工程使用 `edition = "2021"`、`rust-version = "1.89"`，本地以固定工具链 `1.100.1` 验证；`jieba-rs 0.12.1` 自身兼容 Rust 2024 edition，仅解析于独立 lockfile。

## 主 CLI 轻量 NLP 增强与词表资源

- `crates/memory-cli/src/nlp/` 复用自实验获胜方案 C（字素对齐、轻量最长匹配、个人混淆/语境建议、自动规则风险拦截）；默认构建只使用已锁定依赖 `unicode-segmentation` 1.14.0 与 `memory-core`/`memory-storage` path crate，术语建议增强依赖中 `unicode-normalization`、`pinyin`、`rapidfuzz` 属于默认启用的正式组合 features，`aho-corasick` 为实验性 `index` feature；`Cargo.toml` 与锁定版本见上文“可选术语建议增强 features”，`--no-default-features` 基线构建不链接它们，全部为兼容许可。
- 词表资源 `crates/memory-cli/resources/lexicon.json`（22,193 字节，SHA-256 `9f9d1a449f2d6e08a8f7f66cfd1727306fce7b62a91561acf9d7cd08d7587d9c`）通过 `include_str!` 嵌入二进制，内容与实验 C 使用的合成词频表一致，来源为仓库自撰脚本 `scripts/generate_nlp.py`/MIT，不含第三方词典或模型数据；运行时可用 `--resources-dir`/`S2T_MEMORY_RESOURCES_DIR` 覆盖。
- dev 测试新增依赖均为既有锁定版本：`rusqlite` 0.44.0（bundled，已有）、`tempfile` 3.27.0（已有）；进程级 E2E 覆盖建议只读、确认事务、回退和失败降级。
- 生产发布包含单一 `s2t-memory` 二进制，不包含 `jieba-rs`、Jieba 词典/模型资源或独立实验工程；体积与峰值 RSS 记录见 `docs/reports/lightweight-nlp.md`。

## P0/P1 经验增强新增依赖（2026-12-21）

| 依赖 | 解析版本 | 许可证 | 使用位置 | 说明 |
|---|---|---|---|---|
| `pulldown-cmark` | 0.12.2 | MIT | `crates/memory-cli` `documents.rs` | 按需读取 Markdown 结构（表格/标题/代码块/链接/HTML/行内代码），不枚举目录、不建后台索引；仅本地解析。 |
| `pulldown-cmark-escape` | 0.11.0 | MIT | 传递依赖 | pulldown-cmark 的转义辅助。 |
| `libc` | 0.2.192 | MIT OR Apache-2.0 | `crates/memory-cli` `documents.rs` | 以根目录句柄逐层 `openat`/`O_NOFOLLOW`/`fstat` 实现可信根内安全读取与符号链接拒绝；不引入异步或动态库。 |

新增嵌入资源 `crates/memory-cli/resources/technical.json` 为自撰有限技术词典（MIT），由 `include_str!` 嵌入二进制；`--resources-dir` 可覆盖。`testdata/experience/` 为种子 `20261221` 的自撰合成 P0/P1 数据集（10,000 条主集 + resources/manifest/smoke），`testdata/translit-config.json` 为独立音译实验仅用 calibration 调参、validation 冻结的配置；均不含真实语音/转写/令牌/用户数据。生产发布仍为单一 `s2t-memory` 二进制，不包含实验工具或 Jieba 词典。


## 代理词典导入、索引与增量维护（2026-12-21）

- CSV 纠错词对解析器为仓库自撰的 RFC 4180 子集状态机（`memory-cli/src/dictionary.rs`），支持 BOM/CRLF、标准引号与双引号转义、逗号字段和稳定行号；**未新增 CSV 解析 crate**，生产锁文件与 MSRV 不变。
- JSON/TXT 解析使用既有 `serde`/`serde_json`；词典版本、不可变内容、索引与导出授权继续使用已锁定 `rusqlite` bundled SQLite（迁移 `0005_dictionaries.sql`）。事实校验与哈希为自撰确定性 FNV 辅助函数，不引入加密/序列化新依赖。
- 检索索引 `dictionary_index` 在导入时按能力版本生成：`literal_v1` 始终生成；`unicode_fold_v1` 复用现有可选 `unicode-normalization`；`pinyin_v1` 复用 `pinyin` 与保守唯一读音读取；`spelling_v1` 复用 `rapidfuzz` 拼写距离。未编译对应 feature 时不生成也不伪报该通道，请求缺能力时在 `dictionary_report.skipped_channels` 报告；不新增分词、向量或网络依赖。
- `s2t-memory-dictionary` Skill 的 `scripts/refresh.py` 仅使用 Python 3 标准库（`hashlib`/`json`/`subprocess`/`os`），只读 Git 元数据与文件摘要，不执行项目内容、不写 SQLite。

## 规则匹配模式依赖核验（schema 6）

- `cargo tree -d --locked` 仅显示既有 dev/试验重复：`similar` 2.7（`insta` dev）与 3.3（core）；`aho-corasick` 1.1.5、`unicode-normalization` 0.1.26 各仅一个解析版本，无重复生产版本。
- `cargo tree -e features -p memory-core --locked`：`aho-corasick feature "default"/"std"/"perf-literal"`、`unicode-normalization feature "default"/"std"`、`unicode-segmentation feature "default"`；CLI 默认构建共享同一版本，`--no-default-features` 不为 CLI 启用可选 feature，但 core 仍常驻 `aho-corasick`/`unicode-normalization` 以保证三种匹配模式在所有构建中语义一致（不会静默退回 exact）。
- 未引入 `regex`、`convert_case`、`fst`、`strsim`：候选验证采用逐段有限连接符检查（见 `docs/reports/match-mode-evaluation.md` 与 bench 说明），未新增正则依赖或分词库；建议通道继续使用既有 `rapidfuzz`、`pinyin`。
- 体积记录：release 二进制在默认 features 下相对 schema 5 基线增大约 0.65 MiB（以 `scripts/bench_match_mode.py` 实际输出为准），仍远低于既有增强预算；详见评测报告。
