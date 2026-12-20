# 09 Rust 技术栈、crate 实测与检索算法分析

- 调研日期：2026-12-20
- 负责：Agent E
- 证据等级说明：
  - 【源码已验证】：阅读本地 crate 源码、`Cargo.toml`、仓库 LICENSE 或项目现有源码后确认。
  - 【实际运行已验证】：在 `/tmp/s2t-research/rust-crate-check` 独立工程中实际 `cargo add` / `cargo build` / `cargo run` 或查询 API 后观察到的结果。
  - 【官方文档声明】：crates.io API、GitHub API、crate README/文档中的声明（未逐项复现）。
  - 【源码推断】：由已读源码/元数据推理出的结论，未单独运行验证。
  - 【未验证】：本次未实际验证（例如 Linux 构建、未编译的 G2P crate）。
  - 【建议】：本报告的架构/选型建议，不修改产品代码。

## 0. 结论摘要（TL;DR）

### 0.1 推荐依赖清单（仅建议，未改产品代码）

| 分层 | crate / 版本 | 用途 | 关键依据 |
|---|---|---|---|
| **Tier 0 保持现状** | 现有 `serde 1.0.230`、`rusqlite 0.44.0 (bundled)`、`unicode-segmentation 1.14.0`、`similar 3.3.0`、`thiserror 2.0.21` | 协议、存储、字素切分、diff | 【源码已验证】`Cargo.toml`/`Cargo.lock`/`docs/dependencies.md`；本次独立编译 `unicode-segmentation` 1 包 / 0.34s 通过【实际运行已验证】 |
| **Tier 1 低风险优先候选** | `pinyin 0.11.0` | 汉字→无声调拼音音节；多音字通过 `to_pinyin_multi()` 检测并保守返回未知 | 0 依赖、MIT、1 包 2.37s 编译通过；主读音 `重庆→zhong qing` 错误、多音字可枚举已验证【实际运行已验证】 |
| **Tier 1** | `unicode-normalization 0.1.26` | 仅用于**比较键**的 NFKC/NFKD+去组合记号归一化；绝不改显示文本与字节范围 | 1 依赖 `tinyvec`、0.64s；全角 `Ｎｅｏｖｉｍ→Neovim`、拼音声调 NFKC 不去声调而 NFKD+`is_combining_mark` 可去已验证【实际运行已验证】 |
| **Tier 1** | `strsim 0.11.1`（已通过 `clap_builder` 传递锁定） | Levenshtein / true DL / OSA / Jaro-Winkler 等基础度量 | 0 依赖、MIT、MSRV 1.56、0.32s；`Cargo.lock` 已有 `strsim 0.11.1`（`cargo tree -i strsim` 显示来自 `clap_builder`）【实际运行已验证】 |
| **Tier 1 备选（与 strsim 二选一）** | `rapidfuzz 0.5.0` | 更快的编辑距离、`score_cutoff`、`BatchComparator`、`fuzz::ratio` | 0 依赖、1.08s；支持 `.chars()` Unicode、true DL=2/OSA=3 已验证；但 crate 自 2023-12 未发新版【实际运行已验证】；许可元数据 MIT 与仓库 README 双许可存在表述差异【源码已验证】 |
| **Tier 2 条件候选** | `aho-corasick 1.1.5` 或 `daachorse 5.1.0` | 精确多模式扫描（规则数/文本长度显著增长时） | 两者均 0–1 依赖、纯 Rust、MIT/Apache 或 Unlicense/MIT；实测字节偏移与 `LeftmostLongest` 行为【实际运行已验证】 |
| **Tier 2 条件候选** | `pinyin_pro 3.29.4` | 需要词语级上下文多音字消歧时（`重庆→chóng qìng`、`银行→yín háng`） | 实测正确；但仅 1 star、单维护者、依赖 `regex`、6 包 2.19s、进程全局自定义词典状态【实际运行已验证】【源码已验证】 |
| **Tier 2 条件候选** | `inputx-phonetic-edit 1.4.0` | 普通话拼音模糊对（zh/z、in/ing 等）加权编辑距离的参考实现/成本表 | 0 依赖、0.3/0.2 成本表、1.09s；但 **MSRV 1.95 > 项目 1.89**、6 stars、仓库仅见 Apache LICENSE 文件【实际运行已验证】【源码已验证】 |
| **Tier 2 条件候选** | `symspell 0.5.2` | 大规模**静态**词表、距离≤2 的删除邻域召回 | 纯 Rust（**不依赖 Python**）、MSRV 1.85、15 包 6.42s；`UnicodeStringStrategy` 对汉字有效；但每次短进程重建索引成本高，不能表达同音不同字【实际运行已验证】【源码已验证】 |
| **Tier 2 条件候选** | `bk-tree 0.5.0` | 已证明为度量且用自定义字符/字素度量时的大规模距离检索 | 0.86s；内置 `metrics::Levenshtein` 按 **UTF-8 字节**计算，不适合中文；无 delete；非度量加权距离会漏召回【实际运行已验证】【源码已验证】 |
| **Tier 2 条件候选** | `radix_trie 0.3.1` / `trie-rs 0.4.2` | 前缀/最长前缀/静态 LOUDS 词典索引 | 1.23s / 4.48s；API 已实测；非模糊检索【实际运行已验证】 |
| **Tier 2（限精确/前缀）** | `fst 0.4.7` | 大型静态词典压缩、精确/前缀/子序列查询 | 1.19s（开 `levenshtein` feature）；**0.4.7 的 Levenshtein 自动机对中文查询实测失效**，不可用于 CJK 模糊检索【实际运行已验证】【源码已验证】 |
| **不推荐（当前）** | 见 0.2 | — | — |

### 0.2 不推荐清单（当前不引入）

| 类别 | crate | 主要原因 | 证据 |
|---|---|---|---|
| 中文/英文音素编码 | `rphonetic`、`metaphone3`、`metaphone`、`soundex`、`soundex-rs`、`phonetics`、`verbora-phonetics`、`eudex`、`nysiis` | 面向拉丁/英语姓名；`rphonetic` Soundex 对汉字 **panic**（索引越界）；`metaphone`/`soundex` 许可证字段 `non-standard` | 【实际运行已验证】【官方文档声明】 |
| IPA 距离 | `phonetics-rs`（中文场景） | IPA 音素距离只覆盖英语/IPA；输入汉字被 tokenizer 清空，`distance("牛维姆","牛维母")==0.0`，带调拼音也会丢字符 | 【实际运行已验证】 |
| G2P 中文 | `dengjen-pinyin-phonemizer`（GPL + ONNX/ort）、`espeak-ng`（GPL）、`piper-phonemize`/`piper-phonemize-sys`（GPL + C FFI/espeak-ng）、`sayd-g2p`（链接系统 `libespeak-ng`） | 许可证/原生依赖/体积/模型下载不满足离线 MIT 产品约束 | 【源码已验证】【官方文档声明】 |
| G2P 英文/其他 | `misaki-rs`（仅英语，解包约 20MB）、`loqui-g2p`（仅英语，MSRV 1.92，解包约 19MB）、`text-to-phonemes`（仅英语 CMUdict）、`tinyg2p`（7 语言无中文）、`haqumei`（日语 + ONNX）、`phonetisaurus-g2p`（需外部 FST 模型）、`g2p2-core`（需外部 `.g2p` 模型 blob，仓库 404）、`floravox-g2p`（MSRV 1.97，仓库 404） | 无中文或不可自包含/不成熟 | 【官方文档声明】【源码已验证】 |
| G2P 许可风险 | `shabdakosh`（GPL-3.0-only）、`open-english-pronouncing-dictionary`（CC-BY-SA-4.0，英语 28MB 解包）、`grapheme_to_phoneme`（BSD-4-Clause，2020 年） | 许可证或陈旧度不适合 MIT 产品 | 【官方文档声明】【源码已验证】 |
| 中文 G2P（评估） | `piper-plus-g2p 0.5.4` | 确实含中文 pinyin→IPA（MIT、可编译运行），但输出是带 PUA 音调标记的 Piper TTS token，不是可读 IPA；23 包、内嵌约 2.6MB 拼音数据；当前 pinyin 音节方案已够用 | 【实际运行已验证】【源码已验证】 |
| 中文分词 | `jieba-rs` | 属于 AGENTS.md 明确排除的 v1 范围（不做分词）；仅作对比记录 | 【源码已验证】 |
| 拼音替代 | `mandarin-to-pinyin`、`pinyin-converter`、`rust-mando`、`bpmf_py`、`findx2-pinyin`、`az-pinyin` | 用量/维护/依赖/生态均不如 `pinyin`；`pinyin-converter` MSRV 1.95；`rust-mando` 依赖分词 | 【官方文档声明】 |
| 其他模糊/索引 | `fuzzy-aho-corasick`（当日发布、12 stars、中文替换评分偏低，原型可试）、`fast_symspell`（无仓库地址）、`symspell_rs`（MSRV 1.91）、`symspellrs`（编译期宏）、`b-k-tree`（仓库 404）、`bktree`（2021）、`liblevenshtein`（42 依赖/体积大）、`memory-indexer`（**AGPL-3.0-or-later**）、`qp-trie`（**MPL-2.0**）、`strsimd`（0 star 分叉）、`rust-fuzzy-search`（GitLab、陈旧）、`fuzzy-matcher`（交互式 skim 风格）、`phonetic`（占位 0.0.0，仓库 404）、`prettify_pinyin`（仅声调符号显示） | 过度设计/维护/许可/不适用 | 【官方文档声明】【实际运行已验证（部分）】 |
| 向量检索 | 无（HNSW/embedding 等） | 违反 v1 范围（无 AI、无向量检索、无网络）；对短文本个人术语确定性纠正不划算 | 【建议】【源码已验证】`AGENTS.md` |

### 0.3 G2P / IPA 现状一句话结论

- **成熟的纯 Rust 中文 G2P 并不缺，但不是为 ASR 校正设计的**：`piper-plus-g2p 0.5.4`（MIT，中文 Hanzi→拼音→IPA，可编译运行）与 `dengjen-pinyin-phonemizer`（GPL，依赖 ONNX 模型）是本次找到的两个真实中文 G2P；前者输出 Piper TTS 的 PUA token 序列而非通用 IPA 字符串，后者许可证不可接受。【实际运行已验证】【源码已验证】
- **纯 Rust 英文 G2P 较多**（`misaki-rs`、`loqui-g2p`、`text-to-phonemes` 等），但均内嵌数 MB–数十 MB 英语词典，且不能直接用于普通话。【源码已验证】
- **Rust IPA/音素距离库 `phonetics-rs` 仅面向前端英语 IPA**，不能安全接收汉字或带调拼音；**不存在**面向普通话、可直接用于生产的中文音素距离/索引 crate。中文同音/近音匹配应基于 `pinyin`（或 `pinyin_pro`）的音节序列 + 自实现保守规则/加权距离。【实际运行已验证】【建议】

### 0.4 许可证风险总览

| 风险级别 | crate / 情况 | 说明 | 证据 |
|---|---|---|---|
| 高风险/禁用 | `memory-indexer`（AGPL-3.0-or-later）、`espeak-ng`/`piper-phonemize`/`piper-phonemize-sys`/`dengjen-pinyin-phonemizer`/`shabdakosh`（GPL-3.0）、`dengjen` 内 `ort` ONNX | 与 MIT 产品不兼容 | 【官方文档声明】【源码已验证】 |
| 数据/内容许可 | `open-english-pronouncing-dictionary`（CC-BY-SA-4.0） | 内嵌词典需署名+相同方式共享；避免嵌入 | 【官方文档声明】【源码已验证】 |
| 弱 copyleft | `qp-trie`（MPL-2.0） | 文件级 copyleft；避免不必要引入 | 【官方文档声明】 |
| 声明不一致/需保留 notice | `rapidfuzz`：crates.io 元数据 `MIT`，仓库 `LICENSE-APACHE`+`LICENSE-MIT` 且 README 声明双许可；`unicode-normalization`：`(MIT OR Apache-2.0) AND Unicode-3.0`，需保留 Unicode LICENSE；`aho-corasick`/`fst`/`csv`：crates.io `Unlicense/MIT`，GitHub `/license` 只识别 `Unlicense`，仓库实际同时有 `UNLICENSE` 与 `LICENSE-MIT`；`rphonetic`/`inputx-phonetic-edit`：仓库 LICENSE 为 Apache-2.0 正文，GitHub 分类器显示 `NOASSERTION` | 引入时保留 LICENSE/NOTICE，并按实际可用许可（Apache-2.0 或 MIT）择一遵守 | 【源码已验证】【实际运行已验证】 |
| 无仓库/无 LICENSE 文件/元数据不一致 | `espeak-ng` 仓库根目录未找到 LICENSE 文件（crates.io 标 GPL-3.0-or-later）；`fast_symspell`/`sayd-g2p`/`piper-phonemize*`/`az-pinyin` 无 repository；`phonetic`/`b-k-tree`/`floravox-g2p`/`g2p2-core` 仓库 404；`metaphone`/`soundex` crates.io 许可证为 `non-standard`；`phonetic` 无 stable 版本 | 不引入或先做法律/来源确认 | 【实际运行已验证】`license_files_check.txt`、`crates.json` |
| 兼容（MIT/Apache/Unlicense） | `pinyin`、`pinyin_pro`、`strsim`、`aho-corasick`、`daachorse`、`fst`、`symspell`、`symspell_rs`、`bk-tree`、`radix_trie`、`trie-rs`、`fuzzy-aho-corasick`、`phonetics-rs`、`prettify_pinyin`、`csv`、`rayon`、`serde`、`rusqlite`、`unicode-segmentation` | 均为宽松许可；注意保留版权与许可文本 | 【实际运行已验证】`crates.json` + `licenses/` |

- 以上为技术尽调记录，不构成法律意见。【建议】

## 1. 调研方法与可复现产物

### 1.1 元数据抓取

- 脚本：`research/asr-correction/scripts/fetch_crates_meta.py`（仅 Python 标准库；User-Agent `s2t-research/1.0`；支持 `--out-dir`、`--extra-crates`、`--no-github`）。
- 查询内容：
  - crates.io 搜索 API（`https://crates.io/api/v1/crates?q=<keyword>&per_page=25&sort=relevance`），关键词：`pinyin`、`phonetic`、`g2p`、`phoneme`、`ipa`、`fuzzy`、`symspell`、`bk-tree`、`trie`、`soundex`、`metaphone`、`double-metaphone`、`grapheme-to-phoneme`、`phonemizer`、`levenshtein`（15 个）。
  - crates.io crate 元数据、最新稳定版本、最近版本列表、该版本依赖列表。
  - GitHub REST API：仓库信息、默认分支最新 commit、`/license` 解码后的 LICENSE 文件（保存到 `licenses/`）；本机已登录 `gh`，脚本通过 `gh auth token` 取本地 token，不落盘。
  - 负向名称检查（确认不存在）：`rapidfuzz-rs`、`rapidfuzz_rs`、`double-metaphone`、`double_metaphone`、`doublemetaphone`、`piper-phonemizer`（均 HTTP 404）。
- 结果：`crates.json` 共 **71** 个 crate 记录；`search_log.json` 共 15 个查询；`licenses/` 共 **58** 个仓库 LICENSE 文件；`negative_checks.json` 6 个 404 记录。
- 仓库字段异常 10 个（已保留在 `crates.json` 的 `github.error`）：无 repository 的 `az-pinyin`、`fast_symspell`、`piper-phonemize`、`piper-phonemize-sys`、`sayd-g2p`；GitLab 的 `rust-fuzzy-search`；GitHub 404 的 `phonetic`（`wouterdebie/phonetic`）、`b-k-tree`（`8000thCube/b-k-tree`）、`floravox-g2p`（`willwade/floravox`）、`g2p2-core`（`gladiaio/g2p2`）。
- 搜索观察（【实际运行已验证】）：`g2p` 搜索排名第一的 crate 是有限域算术库 `g2p 1.2.2`，与 grapheme-to-phoneme 无关；`double-metaphone` 关键词 total=0；真实 Double Metaphone 实现位于 `rphonetic` 等综合音素 crate。完整前 25 结果见 `search_log.json`。

### 1.2 独立编译与 API 验证环境

- 环境：Apple M1 Pro / macOS 15.7.3 (Darwin 24.6.0) / arm64；`rustc 1.100.1 (20ddd0171 2026-11-25)`；`cargo 1.100.1`；项目 MSRV `1.89`（`Cargo.toml` `workspace.package.rust-version = "1.89"`，`docs/dependencies.md`）。
- 目录：每个 crate 一个独立工程 `/tmp/s2t-research/rust-crate-check/<name>/`（`cargo init --bin --vcs none`，`cargo add <name>@<version>`，`cargo build` 默认 debug，记录 `/usr/bin/time -p` 的 `real`；随后 `cargo run` 运行最小示例）。`metric_check` 为 release 构建（2.13s 含编译+运行）。未改全局 cargo 配置，未改产品仓库的 `Cargo.toml/Cargo.lock`。
- 说明：所有编译耗时是**本机首次/clean debug 构建**值（含少量依赖，例如 `symspell` 的 `derive_builder`），不是 release 体积/耗时；平台仅 macOS arm64 实测，**Linux 未实测**【未验证】（纯 Rust crate 无平台特定调用时预期可编译）。
- 编译结果汇总见 `research/asr-correction/results/rust-ecosystem/compile/summary.tsv`；每个工程的完整日志与 `cargo tree --edges normal` 见 `compile/*.build.log`、`compile/*.tree.txt`；最小示例源码与运行输出见 `examples/*_main.rs`、`examples/*.run.log`。

### 1.3 实际编译/运行项目汇总

| 工程 (# cargo add 规格) | 唯一包数 | 首次构建 real(s) | 退出码 | 备注 |
|---|---:|---:|---:|---|
| `pinyin 0.11.0`（默认 features） | 1 | 2.37 | 0 | 多音字/声调实测 |
| `pinyin_pro 3.29.4` | 6 | 2.19 | 0 | 上下文多音字实测 |
| `prettify_pinyin 2.0.0` | 1 | 1.11 | 0 | 声调数字→符号 |
| `unicode-normalization 0.1.26` | 2 | 0.64 | 0 | 全角/声调实测 |
| `unicode-segmentation 1.14.0` | 1 | 0.34 | 0 | 字素/字节偏移 |
| `rapidfuzz 0.5.0` | 1 | 1.08 | 0 | 距离/cutoff/BatchComparator |
| `strsim 0.11.1` | 1 | 0.32 | 0 | 度量穷举测试（与 rapidfuzz 共用 `metric_check`） |
| `metric_check`（strsim 0.11.1 + rapidfuzz 0.5.0，release） | 2 | 2.13（含 run） | 0 | 三角不等式穷举 + 反例 |
| `aho-corasick 1.1.5` | 2 | 1.42 | 0 | MatchKind/重叠/字节 span |
| `fst 0.4.7` + feature `levenshtein` | 2 | 1.19（clean） | 0 | ASCII 正常；**中文 Levenshtein 异常** |
| `daachorse 5.1.0` | 1 | 1.06 | 0 | bytewise/charwise/LeftmostLongest |
| `radix_trie 0.3.1` | 4 | 1.23 | 0 | subtrie/ancestor |
| `trie-rs 0.4.2` | 9 | 4.48 | 0 | predictive/common_prefix |
| `symspell 0.5.2` | 15 | 6.42 | 0 | UnicodeStringStrategy 中文测试 |
| `symspell_rs 7.0.1` | 19 | 19.18 | 0 | 编译通过但 MSRV 1.91 > 1.89 |
| `bk-tree 0.5.0` | 3 | 0.86 | 0 | 字节度量/自定义非度量反例 |
| `fuzzy-aho-corasick 0.8.1` | 3 | 5.06 | 0 | grapheme 模糊 AC |
| `inputx-phonetic-edit 1.4.0` | 1 | 1.09 | 0 | 拼音加权距离成本表 |
| `rphonetic 4.0.4` | 22 | 7.71 | 0 | Soundex 汉字 panic（已 catch） |
| `phonetics-rs 0.3.1` | 1 | 1.44 | 0 | IPA 距离；汉字 token 为空 |
| `piper-plus-g2p 0.5.4`（`default-features=false, features=[chinese,bundled-dicts]`） | 23 | 3.90（clean） | 0 | 中文 G2P 输出 PUA token |
| `csv 1.4.0` | 6 | 3.24 | 0 | 仅通用验证 |
| `rayon 1.12.0` | 6 | 1.32 | 0 | 仅通用验证 |

- 以上 23 个工程（含 `metric_check`）在 Rust 1.100.1 / macOS arm64 全部构建成功并运行示例成功。【实际运行已验证】
- 说明：`compile/summary.tsv` 由各 `*.build.log` 聚合，包含上表 22 个具名 crate 工程（不含 release 的 `metric_check`；`metric_check` 的 release 构建+运行日志见 `examples/metric_check.run.log`，其中 real 2.13s）。
- 注：`strsim 0.11.1` 已作为 `clap_builder 4.6.10` 的传递依赖出现在项目 `Cargo.lock`，见 `cargo tree --locked -i strsim` 输出；把它变为直接依赖不会引入新的版本包。【实际运行已验证】

## 2. 候选 crate 总表（含未编译的 G2P/音素候选）

> 表中“发布/提交”来自 crates.io 最新稳定版本 `created_at` 与 GitHub 默认分支最新 commit（API 时间，UTC 日期）；许可证同时列出 crates.io 元数据与仓库 LICENSE 判定；星标/下载为 2026-12-20 API 值，仅供生态成熟度参考。完整字段见 `crates.json`。

### 2.1 核心/检索/索引 crate

| crate | 最新稳定 | crates.io / GitHub | 许可证（API / 仓库） | 发布 / 最近 commit | MSRV / edition | 主要依赖 | 实测结论与建议 |
|---|---|---|---|---|---|---|---|
| `pinyin` | 0.11.0 | https://crates.io/crates/pinyin ; https://github.com/mozillazg/rust-pinyin | MIT / MIT（`LICENSE`） | 2026-01-01 / 2026-04-19 | 无 / 2018 | 无（build.rs 内嵌 pinyin-data） | 【实际运行已验证】1 包 2.37s；【建议】Tier 1 音节提取；多音字主读音不可信 |
| `pinyin_pro` | 3.29.4 | https://crates.io/crates/pinyin_pro ; https://github.com/argsno/pinyin-pro-rust | MIT / MIT | 2026-09-13 / 2026-09-13 | 无 / 2021 | `regex`（+可选 napi/wasm/serde） | 【实际运行已验证】6 包 2.19s，上下文多音字正确；【建议】需词语消歧时评估，维护风险高（1 star） |
| `prettify_pinyin` | 2.0.0 | https://crates.io/crates/prettify_pinyin ; https://github.com/sotch-pr35mac/prettify_pinyin | MIT / MIT | 2023-06-03 / 2023-06-03 | 无 / 2021 | 无 | 【实际运行已验证】1 包 1.11s；仅数字声调→符号，非转换工具；不必要 |
| `unicode-normalization` | 0.1.26 | https://crates.io/crates/unicode-normalization ; https://github.com/unicode-rs/unicode-normalization | `(MIT OR Apache-2.0) AND Unicode-3.0` / 仓库含 APACHE+MIT+UNICODE，GitHub API 识别 Apache-2.0 | 2026-10-16 / 2026-10-29 | 1.36 / 2018 | `tinyvec` | 【实际运行已验证】2 包 0.64s；【建议】Tier 1，仅归一化比较键 |
| `unicode-segmentation` | 1.14.0 | https://crates.io/crates/unicode-segmentation ; https://github.com/unicode-rs/unicode-segmentation | MIT OR Apache-2.0 / 仓库 APACHE+MIT | 2026-12-08 / 2026-12-18 | 1.85.0 / 2018 | 无 | 【实际运行已验证】1 包 0.34s；产品已使用，保持 |
| `strsim` | 0.11.1 | https://crates.io/crates/strsim ; https://github.com/rapidfuzz/strsim-rs | MIT / MIT | 2024-04-02 / 2026-12-13 | 1.56 / 未标 | 无 | 【实际运行已验证】1 包 0.32s；【建议】Tier 1，零依赖基础度量 |
| `rapidfuzz` | 0.5.0 | https://crates.io/crates/rapidfuzz ; https://github.com/rapidfuzz/rapidfuzz-rs（crates.io 写 `maxbachmann/rapidfuzz-rs`，重定向） | crates.io: MIT；仓库有 `LICENSE-APACHE`+`LICENSE-MIT`，README 称双许可 / GitHub API 识别 Apache-2.0 | 2023-12-01 / 2026-12-12 | 无 / 2021 | 无 | 【实际运行已验证】1 包 1.08s；【建议】与 strsim 二选一；crate 版本陈旧、0.x |
| `aho-corasick` | 1.1.5 | https://crates.io/crates/aho-corasick ; https://github.com/BurntSushi/aho-corasick | Unlicense OR MIT / 仓库 `UNLICENSE`+`LICENSE-MIT` | 2026-08-03 / 2026-08-10 | 1.60.0 / 2021 | `memchr`（默认），可选 `log` | 【实际运行已验证】2 包 1.42s；【建议】规则数量/文本增长后用于精确多模式扫描 |
| `daachorse` | 5.1.0 | https://crates.io/crates/daachorse ; https://github.com/daac-tools/daachorse | MIT OR Apache-2.0 / Apache-2.0 | 2026-10-18 / 2026-10-18 | 1.77 / 2021 | 无 | 【实际运行已验证】1 包 1.06s；CJK 可考虑 charwise；精确 AC 替代 |
| `fst` | 0.4.7 | https://crates.io/crates/fst ; https://github.com/BurntSushi/fst | Unlicense/MIT / 仓库 `UNLICENSE`+`LICENSE-MIT` | 2021-06-06 / 2024-09-25 | 无 / 2018 | 可选 `utf8-ranges`（`levenshtein` feature） | 【实际运行已验证】2 包 1.19s；精确/前缀可用；**CJK Levenshtein 自动机失效**；发布陈旧 |
| `radix_trie` | 0.3.1 | https://crates.io/crates/radix_trie ; https://github.com/michaelsproul/rust_radix_trie | MIT / MIT | 2026-11-30 / 2026-11-30 | 无 / 2024 | `endian-type`、`nibble_vec`（可选 serde） | 【实际运行已验证】4 包 1.23s；前缀/最长前缀索引可用 |
| `trie-rs` | 0.4.2 | https://crates.io/crates/trie-rs ; https://github.com/laysakura/trie-rs | MIT OR Apache-2.0 / Apache-2.0 | 2024-05-12 / 2025-03-14 | 无 / 2021 | `louds-rs`（可选 mem_dbg/serde） | 【实际运行已验证】9 包 4.48s；静态 LOUDS 前缀查询可用 |
| `fast_radix_trie` | 1.2.1 | https://crates.io/crates/fast_radix_trie ; https://github.com/bluecatengineering/fast_radix_trie | MIT / MIT | 2026-11-07 / 2026-11-07 | 1.85.0 / 2024 | `memchr` | 【官方文档声明】未编译；radix_trie 的内存优化替代，仅记录 |
| `bk-tree` | 0.5.0 | https://crates.io/crates/bk-tree ; https://github.com/eugene-bulkin/rust-bk-tree | MIT / MIT | 2023-03-17 / 2023-03-17 | 无 / 未标 | `triple_accel`（可选 fnv/serde） | 【实际运行已验证】3 包 0.86s；内置度量按字节，仅自定义真度量可用；无删除 |
| `symspell` | 0.5.2 | https://crates.io/crates/symspell ; https://github.com/reneklacan/symspell | MIT / MIT | 2026-03-22 / 2026-12-13 | 1.85 / 2024 | `strsim`、`unidecode`、`derive_builder`（serde/wasm 可选/目标相关） | 【实际运行已验证】15 包 6.42s；**纯 Rust 无 Python**；中文 char 级删除邻域可用；短进程重建成本高 |
| `symspell_rs` | 7.0.1 | https://crates.io/crates/symspell_rs ; https://github.com/wolfgarbe/symspell_rs | MIT / MIT | 2026-10-05 / 2026-10-29 | **1.91** / 2024 | `ahash`、`itertools`、`smallvec`、`unicode-normalization`、`winapi`（目标相关） | 【实际运行已验证】19 包 19.18s；**MSRV 1.91 与项目 1.89 冲突**，不采用 |
| `fuzzy-aho-corasick` | 0.8.1 | https://crates.io/crates/fuzzy-aho-corasick ; https://github.com/kakserpom/fuzzy-aho-corasick-rs | MIT / MIT | **2026-12-20** / 2026-12-20 | 1.85 / 2024 | `memchr`、`unicode-segmentation`（可选 `unicode-normalization`） | 【实际运行已验证】3 包 5.06s；grapheme 级模糊匹配可运行，但新 crate、中文替换相似度偏低，需调阈值 |
| `inputx-phonetic-edit` | 1.4.0 | https://crates.io/crates/inputx-phonetic-edit ; https://github.com/goliajp/inputx | MIT OR Apache-2.0 / 仓库仅见 Apache-2.0 LICENSE（GitHub NOASSERTION） | 2026-05-27 / 2026-12-18 | **1.95** / 2024 | 无（`no_std` 可选） | 【实际运行已验证】1 包 1.09s；拼音模糊对成本表有价值；MSRV 冲突，仅借鉴 |
| `rphonetic` | 4.0.4 | https://crates.io/crates/rphonetic ; https://github.com/Dalvany/rphonetic | Apache-2.0 / 仓库 Apache-2.0 声明（GitHub NOASSERTION） | 2026-12-15 / 2026-12-15 | 1.80.0 / 2021 | `document-features`、`either`、`enum-iterator`、`nom`、`regex`、`serde`、`thiserror` | 【实际运行已验证】22 包 7.71s；**Soundex 对汉字 panic**；仅英语姓名场景，不采用 |
| `phonetics-rs` | 0.3.1 | https://crates.io/crates/phonetics-rs ; https://github.com/JackDanger/phonetics | MIT / MIT | 2026-05-13 / 2026-05-13 | 无 / 2021 | 无（`transcriptions` feature 增可选依赖） | 【实际运行已验证】1 包 1.44s；IPA 距离仅英语；汉语/带调拼音输入危险，不用于中文 |

### 2.2 G2P / IPA 候选总表

| crate | 最新稳定 | crates.io / GitHub | 许可证（API / 仓库） | 发布 / commit | MSRV / 主要依赖 | 语言/资源现状 | 结论 |
|---|---|---|---|---|---|---|---|
| `piper-plus-g2p` | 0.5.4 | https://crates.io/crates/piper-plus-g2p ; https://github.com/ayutaz/piper-plus | MIT / MIT | 2026-11-13 / 2026-12-19 | 无 / `quick-xml`、`regex`、`serde`、`serde_json`、`thiserror`、`tracing` | 支持 8 语言（默认 features 含 `chinese` 等 7 个；`japanese` 为可选 feature）；内嵌 `pinyin_single.json` 692KB、`pinyin_phrases.json` 1.9MB；`bundled-dicts` feature 提供 `new_bundled()` | 【实际运行已验证】23 包 3.90s；输出 PUA token，不是可读 IPA；中文 G2P 可用但面向 Piper TTS；当前不需要 |
| `dengjen-pinyin-phonemizer` | 5.1.0 | https://crates.io/crates/dengjen-pinyin-phonemizer ; https://github.com/ZirekHQ/dengjen | GPL-3.0-or-later / GPL-3.0 | 2026-12-12 / 2026-12-19 | 无 / `ort`(=2.0.0-rc.15)、`tokenizers`、`ndarray`、`serde` 等 | 中文拼音 G2P；README 称多音字经 G2PW ONNX 模型消歧；依赖 ONNX Runtime/模型 | 【未验证】未编译；许可证+原生/模型依赖不可接受 |
| `espeak-ng` | 0.3.0 | https://crates.io/crates/espeak-ng ; https://github.com/eugenehp/espeak-ng-rs | **GPL-3.0-or-later** / 仓库根目录未找到 LICENSE 文件 | 2026-11-28 / 2026-11-29 | 无 / `bitflags`、`thiserror` + 100+ 可选 `espeak-ng-data-dict-*`（含 `cmn`） | 纯 Rust 移植 eSpeak NG；需启用对应语言字典 | 【未验证】未编译；GPL 与体积/数据规模不适合 |
| `misaki-rs` | 0.12.0 | https://crates.io/crates/misaki-rs ; https://github.com/MicheleYin/misaki-rs | MIT / MIT | 2026-12-13 / 2026-12-13 | 无 / `regex`、`fancy-regex`、`num2words`、`serde_json`、`unicode-normalization` 等；可选 `espeak-rs` | 仅英语（US/GB）；解包约 20MB 内嵌词典/POS 权重 | 【未验证】未编译；仅英语 |
| `loqui-g2p` | 0.4.0 | https://crates.io/crates/loqui-g2p ; https://github.com/Awakened-Labs/loqui | MIT / MIT | 2026-10-20 / 2026-10-20 | **1.92** / `fancy-regex`、`libm`、`serde`、`serde_json`、`thiserror`、`unicode-normalization` | 仅英语；解包约 19MB，内嵌神经 OOV 模型 | 【未验证】未编译；仅英语 + MSRV 1.92 |
| `floravox-g2p` | 0.8.14 | https://crates.io/crates/floravox-g2p ; https://github.com/willwade/floravox（404） | Apache-2.0 OR MIT / 无法确认（仓库 404） | 2026-12-18 / — | **1.97** / `fst`、`memmap2`、`serde_json`（可选 misaki-rs/ort） | 属 TTS 引擎 floravox；FST 词典 + OOV fallback | 【未验证】未编译；仓库不可达、MSRV 1.97 |
| `g2p2-core` | 0.3.0 | https://crates.io/crates/g2p2-core ; https://github.com/gladiaio/g2p2（404） | MIT OR Apache-2.0 / 无法确认（仓库 404） | 2026-11-07 / — | 无 / 默认零依赖（可选 `num2words2-core`、serde） | 源码 `lang.rs` 含 `zh`/`cmn` 词表项，`tone.rs` 含普通话三声变调；README 说明模型需外部 `.g2p` blob（`Model::from_bytes`） | 【源码已验证】未编译；无内嵌中文模型、仓库 404、用量 532，暂不采用 |
| `haqumei` | 0.12.4 | https://crates.io/crates/haqumei ; https://github.com/o24s/haqumei | Apache-2.0 / Apache-2.0 | 2026-11-16 / 2026-11-16 | 无 / 19 个普通依赖（`daachorse`、`rayon`、`sha2` 等）+ 可选 `ort` | 日语 G2P；仓库内置 `yomi_model/nani_*.onnx`（解包 2.9MB） | 【未验证】未编译；非中文 |
| `phonetisaurus-g2p` | 0.1.1 | https://crates.io/crates/phonetisaurus-g2p ; https://github.com/lastleon/phonetisaurus-g2p-rs | MIT / MIT | 2025-04-08 / 2025-04-08 | 无 / `anyhow`、`rustfst` | 需外部 Phonetisaurus 训练的 OpenFST 模型 | 【未验证】未编译；无中文模型，0 stars |
| `text-to-phonemes` | 0.1.0 | https://crates.io/crates/text-to-phonemes ; https://github.com/PartiiGames/text-to-phonemes | MIT OR Apache-2.0 / Apache-2.0 | 2026-11-25 / 2026-11-25 | 1.85 / `serde_json`、`unicode-normalization` | 英语 CMUdict + OOV 模型，内嵌约 4MB | 【未验证】未编译；仅英语 |
| `tinyg2p` | 0.2.0 | https://crates.io/crates/tinyg2p ; https://github.com/lars76/tinyg2p | MIT / MIT | 2026-12-09 / 2026-12-11 | 1.88 / `libm`、`rayon`、`rustc-hash`、`serde`、`unicode-normalization`、`unicode-script`（可选 `pyo3`/`flate2`） | 语言：de/en/fr/es/it/pt/ko（README 表），无中文；`models` feature 内嵌约 0.8MB | 【未验证】未编译；无中文、0 stars |
| `sayd-g2p` | 0.1.0 | https://crates.io/crates/sayd-g2p ; 无 repository URL | MIT / 无法确认 | 2026-08-13 / — | 1.87 / `sayd-misaki-en` | 英语 Kokoro；README 要求链接系统 `libespeak-ng`（原生依赖） | 【未验证】未编译；原生库依赖，不采用 |
| `piper-phonemize` / `piper-phonemize-sys` | 1.6.1 | https://crates.io/crates/piper-phonemize ; https://crates.io/crates/piper-phonemize-sys ；无 repository URL | **GPL-3.0-or-later** / 无法确认 | 2026-11-21 / — | 无 / FFI 绑定 espeak-ng C API | 使用 espeak-ng 转 IPA，含原生构建 | 【未验证】未编译；GPL + C FFI，不采用 |
| `shabdakosh` | 2.0.0 | https://crates.io/crates/shabdakosh ; https://github.com/MacCracken/shabdakosh | **GPL-3.0-only** / GitHub NOASSERTION | 2026-04-01 / 2026-11-18 | 1.89 / `hashbrown`、`serde`、`svara`、`thiserror` | 英语 CMUdict 约 1 万词 + IPA/ARPABET 映射 | 【未验证】未编译；GPL，不采用 |
| `open-english-pronouncing-dictionary` | 0.1.0 | https://crates.io/crates/open-english-pronouncing-dictionary ; https://github.com/JackDanger/open-english-pronouncing-dictionary | **CC-BY-SA-4.0** / CC-BY-SA-4.0 | 2026-05-13 / 2026-05-14 | 无 / `phonetics-rs` | 约 28 万英语词 IPA JSON（解包约 28MB） | 【未验证】未编译；数据许可+英语，不采用 |
| `ipa-translate` | 0.2.0 | https://crates.io/crates/ipa-translate ; https://github.com/tirimid/ipa-translate | MIT / MIT | 2023-10-17 / 2023-10-17 | 无 / `lazy_static` | 仅 IPA↔XSAMPA/Praat/Branner/SIL 记法互转，不做 G2P | 【未验证】未编译；与需求无关 |
| `grapheme_to_phoneme` | 0.1.0 | https://crates.io/crates/grapheme_to_phoneme ; https://github.com/echelon/grapheme_to_phoneme.rs | **BSD-4-Clause** / GitHub NOASSERTION | 2020-10-13 / 2020-10-13 | 无 / `arpabet`、`ndarray`、`ndarray-npy` | 英语 ARPABET（旧） | 【未验证】未编译；陈旧+BSD-4 advertising clause |

### 2.3 其他已检索/评估但不推荐的 crate（速览）

| crate | 版本 | 许可证 | 发布/commit | 不推荐原因（证据） |
|---|---|---|---|---|
| `jieba-rs` | 0.12.1 | MIT | 2026-12-14 / 2026-12-14 | 中文分词，999 stars；属 v1 排除范围；仅对比记录【官方文档声明】 |
| `mandarin-to-pinyin` | 0.0.2 | MIT | 2025-07-03 / 2025-07-03 | 低用量/维护不明（2 stars）【官方文档声明】 |
| `pinyin-converter` | 0.1.0 | MIT | 2026-05-08 / 2026-05-08 | MSRV 1.95【官方文档声明】 |
| `rust-mando` | 0.1.2 | MIT | 2026-03-10 / 2026-03-10 | 依赖分词/5 依赖、3 stars【官方文档声明】 |
| `bpmf_py` | 0.1.0 | MIT | 2024-03-26 / 2024-03-26 | 注音/拼音小众、0 stars【官方文档声明】 |
| `findx2-pinyin` | 0.1.0 | MIT | 2026-12-09 / 2026-12-19 | 新 crate、18 stars、低用量【官方文档声明】 |
| `az-pinyin` | 2026.5.10 | MIT OR Apache-2.0 | 2026-05-20 / — | 无 repository URL，极低用量【官方文档声明】 |
| `metaphone3` | 0.2.0 | MIT | 2026-11-10 / 2026-11-10 | 英语 Metaphone3；0 stars；仓库未检出 LICENSE 文件【官方文档声明】 |
| `metaphone` | 0.1.1 | **non-standard** | 2018-12-28 / 2018-12-28 | 2018 年、许可证字段非标准（仓库有 MIT 文件）【官方文档声明】 |
| `soundex` | 0.2.0 | **non-standard** | 2017-06-05 / 2015-08-24 | 2015–2017 陈旧、许可证非标准【官方文档声明】 |
| `soundex-rs` | 0.1.8 | MIT | 2023-12-08 / 2026-09-01 | 英语 Soundex，对中文不适用【官方文档声明】 |
| `phonetics` | 0.1.0 | MIT | 2025-03-31 / 2025-03-31 | 英语音素编码；6 stars【官方文档声明】 |
| `verbora-phonetics` | 0.2.0 | MIT | 2026-08-21 / 2026-08-31 | 英语音素编码（Soundex/Metaphone/Double Metaphone/NYSIIS 等）；0 stars、依赖 regex/verbora 系列【官方文档声明】 |
| `eudex` / `nysiis` | 0.1.1 / 1.2.0 | MIT | 2016 / 2026-09-10 | 英语音素哈希/编码，与中文无关【官方文档声明】 |
| `fast_symspell` | 0.1.10 | MIT | 2025-01-17 / — | 无 repository 元数据、10 个普通依赖、来源不明【官方文档声明】 |
| `symspellrs` | 0.1.4 | MIT OR Apache-2.0 | 2025-10-26 / 2025-10-26 | 编译期宏生成词典（phf），非运行时通用实现【源码已验证】 |
| `symspell_complete_rs` | 0.0.5 | MIT | 2026-10-31 / 2026-10-31 | MSRV 1.91、补全场景、4 stars【官方文档声明】 |
| `b-k-tree` | 0.5.0 | MIT | 2025-07-31 / — | GitHub 仓库 404、2.5k 下载【官方文档声明】 |
| `bktree` | 1.0.1 | MIT | 2021-05-18 / 2023-03-23 | 2021 年、依赖 `num`、8 stars【官方文档声明】 |
| `levenshtein` | 1.0.5 | MIT | 2021-02-22 / 2024-08-01 | 单一 Levenshtein 函数；能力小于 strsim/rapidfuzz【官方文档声明】 |
| `strsimd` | 0.11.0 | MIT | 2026-12-12 / 2025-11-27 | 0 stars、仓库名与 strsim 相似但不同 owner（`robjtede/strsim-rs`），未验证、不引入【官方文档声明】 |
| `rust-fuzzy-search` | 0.1.1 | MIT OR Apache-2.0 | 2021-07-14 / — | GitLab 托管、2018 edition、2021 后无发布，trigram【官方文档声明】 |
| `fuzzy-matcher` | 0.3.7 | MIT | 2020-10-04 / 2023-11-14 | skim 风格交互式模糊匹配，不适合规则/词典候选召回【官方文档声明】 |
| `liblevenshtein` | 0.9.1 | Apache-2.0 | 2026-06-15 / 2026-10-13 | 42 个普通依赖（多为可选但默认依赖树庞大）、包体 1.8MB；最新提交为 4.0.0-rc.5 预发布；4 stars，过度设计【官方文档声明】 |
| `memory-indexer` | 0.5.0 | **AGPL-3.0-or-later** | 2026-12-07 / 2026-12-07 | 许可证不可接受（另有可选 pinyin/jieba-rs）【官方文档声明】 |
| `qp-trie` | 0.8.2 | **MPL-2.0** | 2023-10-03 / 2023-10-03 | 文件级 copyleft；无必要【官方文档声明】 |
| `trie` | 0.3.0 | Apache-2.0 OR MIT | 2026-03-02 / 2026-03-02 | 通用 trie；不如 radix_trie/trie-rs 针对性强【官方文档声明】 |
| `phonetic` | 无 stable（0.0.0） | 无/元数据 MIT | 2022-03-18 / — | 占位/无稳定版、仓库 404【实际运行已验证】 |

## 3. 逐 crate 详表（最相关候选）

> 本节对每个候选给出：URL、版本/许可证、发布时间/最近 commit、依赖与编译实测、API/行为验证、平台/离线判断、是否值得引入与替代。未单独注明时，URL/许可证/时间为 crates.io+GitHub API 元数据【官方文档声明】；编译/运行数字来自本机实测【实际运行已验证】；API 细节来自本地 registry 源码【源码已验证】。

### 3.1 拼音相关

#### `pinyin 0.11.0`

- URL：https://crates.io/crates/pinyin ；https://github.com/mozillazg/rust-pinyin
- 许可证：MIT（crates.io 元数据 + 仓库 `LICENSE`，已保存 `licenses/pinyin__LICENSE.txt`）；发布 2026-01-01；最近 commit 2026-04-19；241 stars、1,407,156 downloads。
- 依赖/编译：普通依赖 0；`build.rs` 生成内嵌 `pinyin-data/pinyin.txt` 数据表；默认 features：`compat`、`plain`、`with_tone`、`with_tone_num`、`with_tone_num_end`、`heteronym`；edition 2018，无 `rust-version`。独立工程 1 包、2.37s 编译成功，示例运行成功（`examples/pinyin.run.log`）。【源码已验证】【实际运行已验证】
- API/行为（详见 `examples/pinyin_main.rs`）：
  - `use pinyin::{Pinyin, ToPinyin, ToPinyinMulti};`
  - `"重庆银行长大了".to_pinyin()` 逐字符返回 `Option<Pinyin>`；`.plain()` 无声调，`.with_tone()` 声调符号，`.with_tone_num()`（`pi1n` 风格）与 `.with_tone_num_end()`（`pin1` 风格），`.first_letter()` 首字母。
  - 实测主读音：`plain() = ["zhong","qing","yin","xing","zhang","da","le"]`；`with_tone() = ["zhòng","qìng","yín","xíng","zhǎng","dà","le"]`。即 **`重庆`→`zhong qing`、`银行`→`yin xing` 是错的主读音**（词典按单字首读音，无短语消歧）。
  - `to_pinyin_multi()`：`重 = ["zhòng","chóng","tóng"]`、`行 = ["xíng","háng","héng","xìng","hàng"]`、`长 = ["zhǎng","cháng"]`；`PinyinMulti::count()/get()/get_opt()/into_iter()`。
  - 非汉字返回 `None`（`.flatten()` 会跳过）；不修改原文本。UTF-8 字符映射无问题（示例 `用Neovim写代码` 得到 `yong, <none>×6, xie, dai, ma`，flatten 后 `["yong","xie","dai","ma"]`）。【实际运行已验证】
- 离线/原生：纯 Rust、无网络、无 C/C++/Python、无系统库；macOS arm64 实测；Linux 未实测【未验证】（纯 Rust 预期可用）。
- 结论/替代：【建议】Tier 1 引入用于音节提取，但必须保守处理多音字：若 `to_pinyin_multi().count() > 1` 则返回未知/不走自动纠正（与现有 `features.rs` 对多音字返回 `polyphonic_or_unknown` 的哲学一致）；需要短语级正确拼音时评估 `pinyin_pro`（见下），不要依赖 `pinyin` 主读音做全量同音替换。

#### `pinyin_pro 3.29.4`

- URL：https://crates.io/crates/pinyin_pro ；https://github.com/argsno/pinyin-pro-rust
- 许可证：MIT / MIT；发布 2026-09-13；最近 commit 2026-09-13；1 star、3,406 downloads；描述为 JS `pinyin-pro v3.29.4` 的 Rust 移植。
- 依赖/编译：必需 `regex`；可选 `napi`/`napi-derive`/`serde`/`serde_json`/`wasm-bindgen`（feature `napi`/`wasm`）；6 个唯一包、2.19s 编译成功，示例运行成功（`examples/pinyin_pro.run.log`）。【实际运行已验证】【源码已验证】
- API/行为：`pinyin_pro::pinyin(text, PinyinOptions)` 返回 `PinyinOutput::{Str,Arr,All}`；`PinyinOptions` 含 `pattern`（`Pinyin/Initial/Final/FIRST/...`）、`tone_type`（`Symbol/Num/None`）、`mode`/`surname`/`tone_sandhi`/`segmentit`/`non_zh`/`separator` 等；另有 `get_all_pinyin`、`polyphonic`、`match_pinyin`、`convert`、`segment`、自定义词典（进程全局 `store`）。
  - 实测：`重庆银行长大了` 默认输出 `"chóng qìng yín háng zhǎng dà le"`；`ToneType::None` 输出 `"chong qing yin hang zhang da le"`；`PatternKind::Initial` → `"ch q y h zh d l"`；`PatternKind::Final` → `"ong ing in ang ang a e"`；`get_all_pinyin("重") = ["zhòng","chóng"]` 等。【实际运行已验证】
- 离线/原生：纯 Rust（`regex` 纯 Rust），无网络；内嵌数据表（crate 未压缩大小未在本次记录；编译正常）。macOS arm64 实测；Linux 未实测【未验证】。
- 风险/结论：单一维护者、1 star、新移植（2026-09 发布），数据/行为正确性主要依赖其与 JS 版差分测试声明【官方文档声明】；进程全局自定义词典/字典状态对并发/测试隔离不友好（源码 `store`）；引入会增加 `regex` 等编译时间与二进制体积。**结论：【建议】仅在需要"上下文多音字消歧"时作为 Tier 2 原型评估；当前保守方案（`pinyin` 多音字返回未知）更符合安全/可解释原则。** 替代：`pinyin 0.11`；更重替代 `jieba-rs` 分词（超出 v1 范围）。

#### `prettify_pinyin 2.0.0`

- URL：https://crates.io/crates/prettify_pinyin ；https://github.com/sotch-pr35mac/prettify_pinyin；MIT / MIT；发布/commit 2023-06-03；4 stars；0 依赖；1 包 1.11s 编译成功。
- API/行为：`prettify_pinyin::prettify("ni3 hao3") -> "nǐ hǎo"`；支持 `nu:3`/`nv3`→`nǚ`；仅将**空格分隔、数字声调**的拼音转声调符号，不处理汉字→拼音、不处理非数字格式；示例输出 `"zhong1 guo2"→"zhōng guó"`、`"ma"→"ma"`。【实际运行已验证】
- 结论：当前匹配不需要；若未来 protocol 需要展示带调拼音可用，但 2023 后未更新、4 stars；可自写小映射替代。

#### 其他拼音 crate

`mandarin-to-pinyin`、`pinyin-converter`、`rust-mando`、`bpmf_py`、`findx2-pinyin`、`az-pinyin` 均为真实存在但用量/维护/依赖/生态不足以替代 `pinyin`（详见 2.3 与 `crates.json`）【官方文档声明】【建议】不引入。

### 3.2 Unicode 归一化、字素与编辑距离

#### `unicode-normalization 0.1.26`

- URL：https://crates.io/crates/unicode-normalization ；https://github.com/unicode-rs/unicode-normalization
- 许可证：crates.io `(MIT OR Apache-2.0) AND Unicode-3.0`；仓库文件 `LICENSE-APACHE`、`LICENSE-MIT`、`LICENSE-UNICODE`（`license_files_check.txt`）；GitHub `/license` 自动识别为 Apache-2.0（仅其中一个）。发布 2026-10-16；最近 commit 2026-10-29；212 stars；780,141,594 downloads。
- 依赖/编译：普通依赖 `tinyvec`；MSRV 1.36；edition 2018；2 个唯一包、0.64s 编译成功。纯 Rust、无原生依赖、离线；macOS arm64 实测；Linux 未实测【未验证】。
- API/实测行为（`examples/unicode-normalization_main.rs`）：
  - `UnicodeNormalization` trait：`nfc/nfd/nfkc/nfkd`；`unicode_normalization::char::is_combining_mark`。
  - 全角：`"Ｎｅｏｖｉｍ（）１２３".nfkc() -> "Neovim()123"`；`nfc()` 保持全角不变。
  - 拼音声调：`"nǐ hǎo · zhōng guó"` 的 `nfkc()` **仍带声调**（`"nǐ hǎo · zhōng guó"`）；`nfkd()` 分解为基字母+组合记号，配合 `is_combining_mark` 过滤得到 `"ni hao · zhong guo"`（NFKC 后再 strip 同样得到无声调）。即：**规范化不会自动把带调拼音变成普通拼音，需要显式剥离组合记号**；同时声调信息在剥离后丢失，若需要声调需先保留原串或单独提取。
  - 兼容字符：`"① ㈱ ℡ ﬁ".nfkc() -> "1 (株) TEL fi"`；说明 NFKC 的兼容映射会改变含义/字符数（如 `㈱` 变 `(株)`），**绝不能对显示文本做 NFKC 或反向替换**，只能生成比较键，并保持原文本 byte ranges 不变。
  - 混合文本：`"重庆 Neovim ＡＢＣ　全角空格".nfkc() -> "重庆 Neovim ABC 全角空格"`；`e\u{301}` NFC 后为单个 é（UTF-8 2 字节），NFD 为 2 个 char，strip marks 得 `"e"`。
  - 结论：【建议】Tier 1 引入，专用于比较键（如 NFKC 处理后 + 可选去组合记号）；保持显示与 `applied.from/to`、协议 byte ranges 原样；遵守 Unicode-3.0 数据许可（保留 notice）。

#### `unicode-segmentation 1.14.0`

- 已有直接依赖（产品 `memory-core` 使用 `grapheme_indices(true)`）；URL：https://crates.io/crates/unicode-segmentation ；https://github.com/unicode-rs/unicode-segmentation；MIT OR Apache-2.0（仓库 `LICENSE-APACHE`+`LICENSE-MIT`）；发布 2026-12-08；最近 commit 2026-12-18；688 stars；0 普通依赖；MSRV 1.85.0；1 包 0.34s 编译成功。
- 实测：`"用牛维姆。"` 的 `grapheme_indices` 为 `[(0,"用"),(3,"牛"),(6,"维"),(9,"姆"),(12,"。")]`，UTF-8 字节偏移为 0,3,6,9,12；`"e\u{301}"` 为单个字素（3 字节）；`"👨‍👩‍👧‍👦"` ZWJ 序列为单个字素（7 char/25 字节）；`"ＡＢ"` 为 2 个字素/6 字节。【实际运行已验证】
- 结论：保持现状。任何编辑距离/窗口切分必须基于字素或预先 NFC 规整，避免把组合记号/全角字符计数错误；但协议范围始终是 UTF-8 字节偏移，字素只用于文本匹配与边界计算。

#### `strsim 0.11.1`

- URL：https://crates.io/crates/strsim ；https://github.com/rapidfuzz/strsim-rs；MIT / MIT；发布 2024-04-02；最近 commit 2026-12-13；498 stars；1,434,946,886 downloads；0 依赖；MSRV 1.56；edition 未标；1 包 0.32s 编译成功。
- 项目内状态：`Cargo.lock` 已有 `strsim 0.11.1`，`cargo tree --locked -i strsim` 显示由 `clap_builder 4.6.10` 传递引入；作为直接依赖不会新增包版本。【实际运行已验证】
- API（`src/lib.rs`）：`hamming`、`levenshtein`、`normalized_levenshtein`、`osa_distance`、`damerau_levenshtein`（true DL）、`normalized_damerau_levenshtein`、`jaro`、`jaro_winkler`、`sorensen_dice`，以及 `generic_*` 按元素迭代版本。【源码已验证】
- 实测（`examples/metric_check.run.log`）：
  - `"CA" vs "ABC"`：lev=3、osa=3、damerau_levenshtein=2（true DL 允许先转置 CA→AC 再插入 B）；`"CA" vs "AC"`：osa=1、dl=1；`"martha" vs "marhta"`：osa=1、dl=1、lev=2、jaro_winkler=0.9611；中文按 char 比较 `"重庆" vs "重新"` lev/dl=1。
  - 穷举字母表 `{a,b,c}` 长度 1..=4 共 120 个字符串（14,400 对、1,728,000 个三角不等式三元组）：Levenshtein 0 违例；OSA **252** 违例；true DL **0** 违例；`1-jaro` **145,248** 违例；`1-jaro_winkler` **183,174** 违例。详见第 5 节。
- 结论：【建议】Tier 1 可引入；若只需要简单、稳定、零依赖的度量最合适；其函数按 Unicode `char` 计算，不会自动按字素或 NFC 归一化，调用前应自行处理（例如 NFKC/NFC 比较键或字素序列）。

#### `rapidfuzz 0.5.0`

- 真实包名核实：crates.io 上存在的是 **`rapidfuzz` 0.5.0**；`rapidfuzz-rs`、`rapidfuzz_rs` 在 crates.io 均为 **404**（`negative_checks.json`）。GitHub 仓库为 https://github.com/rapidfuzz/rapidfuzz-rs（crates.io repository 字段为 `https://github.com/maxbachmann/rapidfuzz-rs`，会重定向到 rapidfuzz 组织）；URL：https://crates.io/crates/rapidfuzz 。
- 许可证：crates.io 最新版本元数据 `MIT`；仓库根同时有 `LICENSE-APACHE`（Apache-2.0）与 `LICENSE-MIT`（MIT），README 声明 dual Apache-2.0/MIT；GitHub `/license` 仅识别 Apache-2.0（`licenses/rapidfuzz__LICENSE-APACHE.txt`）。因此按 **MIT OR Apache-2.0** 双许可理解更安全，但需注意 crates.io 字段与 README 不完全一致【源码已验证】。
- 发布/维护：最新稳定版 **0.5.0 发布于 2023-12-01**；GitHub 最近 commit 2026-12-12（clone 的仓库仅浅克隆一条 `update logo`，不能据此判断历史）；77 stars；13,739,824 downloads。**crate 版本距今约 3 年未发布新版**。【实际运行已验证】【官方文档声明】
- 依赖/编译：0 普通依赖；`#![forbid(unsafe_code)]`（`src/lib.rs`）；edition 2021；无 `rust-version`；1 包、1.08s 编译成功，示例运行成功（`examples/rapidfuzz.run.log`）。纯 Rust、离线、无原生依赖；macOS arm64 实测；Linux 未实测【未验证】。
- API/行为（`examples/rapidfuzz_main.rs`）：
  - `rapidfuzz::distance::{levenshtein, damerau_levenshtein, osa, jaro_winkler, lcs_seq, hamming, indel, jaro, prefix, postfix}`；每个模块提供 `distance/similarity/normalized_distance/normalized_similarity` 以及 `*_with_args`、`BatchComparator`。
  - 输入类型是 `IntoIterator` 的序列，通常传 `"text".chars()` 或 `.bytes()`（ASCII 更快）；支持 `Args::default().score_cutoff(n)`，超过阈值返回 `None`。
  - 实测：`levenshtein("kitten".chars(),"sitting".chars())=3`；bytes 同样 3；`osa("CA","ABC")=3`、`damerau_levenshtein("CA","ABC")=2`（与 strsim 一致）；`lcs_seq("kitten","sitting")=3`；`jaro_winkler::similarity("martha","marhta")=0.961111`；`fuzz::ratio("abc","abd")=0.666667`；`score_cutoff(2)` 对 distance=3 返回 `None`，cutoff=3 返回 `Some(3)`；`BatchComparator::new("牛维姆".chars())` 对 `"牛维母"` 距离 1、对 `"流为母"` 距离 3；Unicode 汉字按 char 正常；大小写敏感（`NeoVim` vs `neovim` = 2）。【实际运行已验证】
- 结论：【建议】与 `strsim` 二选一：如果需要 `score_cutoff`、`BatchComparator`、ASCⅡ bytes 快速路径、`fuzz::ratio` 则 `rapidfuzz` 更合适；若看重稳定发布节奏与最小 API 则 `strsim`。**不建议同时引入两者**。注意 0.x 版本与长期未发版风险，固定精确版本并锁定 `Cargo.lock`。

### 3.3 多模式匹配、词典与模糊索引

#### `aho-corasick 1.1.5`

- URL：https://crates.io/crates/aho-corasick ；https://github.com/BurntSushi/aho-corasick；许可证 crates.io `Unlicense OR MIT`，仓库 `UNLICENSE` + `LICENSE-MIT`（`license_files_check.txt`；GitHub `/license` 识别 Unlicense）；发布 2026-08-03；最近 commit 2026-08-10；1,323 stars；1,592,019,524 downloads。
- 依赖/编译：默认特性依赖 `memchr`（可选 `log`）；MSRV 1.60；edition 2021；2 唯一包、1.42s 编译成功，示例运行成功（`examples/aho-corasick.run.log`）。纯 Rust、离线、无原生依赖；macOS arm64 实测；Linux 未实测【未验证】。
- API/行为：
  - `AhoCorasick::new(patterns)` 或 `AhoCorasickBuilder::new().match_kind(MatchKind::LeftmostLongest).build(patterns)`；方法 `find/find_iter/find_overlapping/find_overlapping_iter/is_match/replace_all*`；builder 支持 `MatchKind::{Standard,LeftmostFirst,LeftmostLongest}`、`ascii_case_insensitive`、`prefilter`、`kind`（NFA/DFA/Packed）等。
  - 默认 `Standard` 的 `find_iter` 返回非重叠匹配；`find_overlapping_iter` 返回重叠匹配；span 为 UTF-8 **字节**范围；`LeftmostLongest` 需显式 builder。
  - 实测：patterns `["Neovim","vim","NeoVim"]` 在 `"用Neovim和vim，不用NeoVim。"` 中默认 `find_iter` 返回 `3..9 "Neovim"`、`12..15 "vim"`、`24..30 "NeoVim"`；overlapping 额外返回 `6..9 "vim"`；`LeftmostLongest` 对 `NeoVimX` 匹配 `0..6 "NeoVim"`；`ascii_case_insensitive(true)` 对 `"NeoVim"` 匹配 `0..6`；中文 pattern `牛维姆` 匹配 `3..12`；`patterns_len=3`、`memory_usage=1124` 字节。【实际运行已验证】
- 结论：【建议】Tier 2：当前 `correct()` 对 ~1000 条规则、短文本逐条 `match_indices` 已很简单且确定；规则数或输入长度显著增大时可换 AC 一次扫描。**注意**：AC 只负责精确多模式匹配，LeftmostLongest 不理解 ASCII 标识符边界、受保护上下文、rule_id/revision 排序与交叉冲突跳过；必须收集所有候选后沿用现有 `has_complete_boundary`、`is_protected_occurrence` 与 `(start, longest, rule_id, revision)` 规则过滤排序，不能用 AC 的替换 API 直接改写。

#### `daachorse 5.1.0`

- URL：https://crates.io/crates/daachorse ；https://github.com/daac-tools/daachorse；MIT OR Apache-2.0 / Apache-2.0（仓库 LICENSE-APACHE）；发布 2026-10-18；最近 commit 2026-10-18；290 stars；0 普通依赖；MSRV 1.77；edition 2021；1 包、1.06s 编译成功，示例运行成功（`examples/daachorse.run.log`）。
- API/行为：
  - `DoubleArrayAhoCorasick<V>`（bytewise，按 UTF-8 字节）与 `CharwiseDoubleArrayAhoCorasick<V>`（内部按 Unicode code point，CJK 更快）；`new(patterns)` / `with_values`；`find_iter`、`find_overlapping_iter`、`leftmost_find_iter`（builder `MatchKind::LeftmostLongest`）；返回对象 `start()/end()/value()`，span 仍为**字节偏移**（源码 charwise 示例 `(0,9)` 与实测 `牛维姆牛维母` 得到 `(0,9)`、`(9,18)`）；`num_states()`、`heap_bytes()`（实测 `num_states=13, heap_bytes=69668`，含默认 64KiB 2-gram prefilter；可用 builder `use_prefilter(false)` 关闭）。
  - 实测 bytewise：`Neovim/vim/NeoVim` 匹配 `(3,9)`、`(12,15)`、`(24,30)`；`LeftmostLongest` 对 `abcab` 与 `["ab","abc","b"]` 返回 `abc`(0..3)、`ab`(3..5)；charwise 中文匹配正常。【实际运行已验证】【源码已验证】
- 结论：【建议】如需 exact 多模式匹配且中文 pattern 多，`daachorse` 是 `aho-corasick` 的有力替代（零依赖、charwise、活跃）；同样只负责匹配，边界/保护/优先级由调用方处理。当前规则规模下无需急着替换。

#### `fst 0.4.7`

- URL：https://crates.io/crates/fst ；https://github.com/BurntSushi/fst；Unlicense/MIT（crates.io `Unlicense/MIT`；仓库 `UNLICENSE` + `LICENSE-MIT`）；发布 **2021-06-06**；最近 commit 2024-09-25；2,133 stars；38,990,175 downloads；edition 2018；无 `rust-version`；普通依赖 0，开启 `levenshtein` feature 时依赖 `utf8-ranges`；2 包 1.19s（clean）编译成功，示例运行成功（`examples/fst.run.log`）。
- API/行为（`examples/fst_main.rs`）：
  - `Set::from_iter` / `Map::from_iter` / `MapBuilder`；**key 必须按字节字典序升序插入**（中文 key 顺序按 UTF-8 字节：实测 `["流为母","牛维姆","牛维母"]`；乱序会报 `out-of-order key`）；`contains`/`get`/`len`；`Set::search(Str::new("neo").starts_with())`（需 `use fst::Automaton;`）做前缀；`Subsequence::new("牛母")` 做子序列；`Map::get` 查值。
  - ASCII `Levenshtein::new("neovm",1)` 在 `{"apple","maple","neovim","nvim","vim"}` 返回 `["neovim"]`。
  - **中文 Levenshtein 自动机实测异常**（fst 0.4.7，开启 `levenshtein` feature）：keys `["流为母","牛维姆","牛维母"]`；`Levenshtein::new("牛维母", 0)` 返回 `["牛维母"]`，但 `Levenshtein::new("牛维母", 1)` 返回 `[]`、`Levenshtein::new("牛维母", 3)` 返回 `[]`；`Levenshtein::new("流为母", 3)` 返回 `["牛维姆","牛维母"]`。这与字符编辑距离（`牛维母` vs `牛维姆` 仅 1 次替换）矛盾。【实际运行已验证】
  - 源码原因推断【源码推断】：`src/automaton/levenshtein.rs` 的 `DfaBuilder::build_with_limit` 对查询中每个满足 `lev_state[i] <= dist` 的字符调用 `add_utf8_sequences(true, ...)`，在共享相同 UTF-8 首字节（如汉字普遍以 `E4–E9` 开头）时后一个字符的字节转移覆盖前一个字符的转移。因此查询在 `d>=1` 时多个汉字共享首字节导致精确字符路径被覆盖，ASCII 字符无此冲突；d=0 时每个状态只有一个 `i=0` 满足条件所以精确匹配仍正常。fst 0.4.7 的 `Levenshtein` 文档本身也标注 "experimental / proof of concept"、"can use enormous amounts of memory (tens of MB)"、默认状态上限 10_000（源码 `DEFAULT_STATE_LIMIT = 10_000`）。【源码已验证】
- 结论：【建议】`fst` 可用于大型静态词典的精确/前缀/子序列检索与压缩，但**不能把 0.4.7 的 `Levenshtein` 用于中文**（若要 FST 模糊匹配 CJK 需自己写正确 automaton，成本高且发布陈旧）；当前 s2t-memory 规模不需要 FST。替代：`radix_trie`、`trie-rs`、`HashMap`/排序数组 + `aho-corasick`/`daachorse`。

#### `radix_trie 0.3.1` / `trie-rs 0.4.2`

- `radix_trie 0.3.1`：https://crates.io/crates/radix_trie ；https://github.com/michaelsproul/rust_radix_trie；MIT / MIT；发布/commit 2026-11-30；220 stars；依赖 `endian-type`、`nibble_vec`（可选 serde）；MSRV 无；edition 2024；4 包、1.23s 编译成功；API 实测：`Trie<String,u32>` `insert/get/remove/subtrie/get_ancestor_value/keys`；`get_ancestor_value("neovimplug")==Some(2)`，`subtrie("neo")` 返回 `neo`、`neovim`；中文 key 正常；支持可变插入与最长前缀查询；非模糊检索。【实际运行已验证】
- `trie-rs 0.4.2`：https://crates.io/crates/trie-rs ；https://github.com/laysakura/trie-rs；MIT OR Apache-2.0 / Apache-2.0；发布 2024-05-12；最近 commit 2025-03-14；137 stars；依赖 `louds-rs`（可选 `mem_dbg`/`serde`）；MSRV 无；edition 2021；9 包、4.48s 编译成功；API 实测：`TrieBuilder::new().push(...)` → LOUDS 静态 `Trie`；`exact_match`、`predictive_search`（前缀）、`common_prefix_search`（查询前缀中的词典词）；中文 `"牛维"` 前缀返回 `["牛维姆","牛维母"]`；构建后不可变、内存紧凑；非模糊。【实际运行已验证】
- `fast_radix_trie 1.2.1`：MIT、MSRV 1.85、依赖 memchr、发布 2026-11-07、26 stars，仅元数据核对，未编译【未验证】。
- 结论：【建议】如果以后需要把规则编码成音节序列/前缀做最长前缀匹配或词典压缩，`radix_trie`（可变、最长前缀方便）或 `trie-rs`（静态 LOUDS 紧凑）可用；`fst` 也可以但发布更旧；当前精确规则用 HashMap/排序数组 + AC 已足够。

#### `symspell 0.5.2`（特别核实：不依赖 Python）

- URL：https://crates.io/crates/symspell ；https://github.com/reneklacan/symspell；MIT / MIT；发布 2026-03-22；最近 commit 2026-12-13；145 stars；215,708 downloads；MSRV 1.85；edition 2024；**纯 Rust，无 Python、无 PyO3、无 C 库**。依赖：普通 `derive_builder`、`strsim`；非 wasm 目标 `unidecode`；可选 `serde`；wasm 目标 `serde-wasm-bindgen`/`wasm-bindgen`。独立工程实测 15 个唯一包、6.42s 编译；纯 Rust 离线；macOS arm64 实测；Linux 未实测【未验证】。【源码已验证】【实际运行已验证】
- API（源码 `src/symspell.rs` / `src/string_strategy.rs` / `src/suggestion.rs`）：
  - `SymSpell<AsciiStringStrategy>` / `SymSpell<UnicodeStringStrategy>`；`SymSpellBuilder::default().max_dictionary_edit_distance(2).prefix_length(7).count_threshold(1)`；`load_dictionary_line(line, term_index, count_index, sep)`、`load_dictionary(path,..)`、`lookup(input, Verbosity::{Top,All}, max_edit_distance) -> Vec<Suggestion>`；`Suggestion { term, distance, count }`；另有 `lookup_compound`、`word_segmentation`。
  - `AsciiStringStrategy::prepare` 使用 `unidecode` 去重音（"čičina"→"cicina"）；`UnicodeStringStrategy` 不做预处理、按 `chars()` 长度/切片/删除，因此可直接处理汉字。
  - 实测（`examples/symspell_main.rs`）：词典 `neovim 100 / vim 80 / nvim 60 / emacs 40 / 牛维姆 50 / 牛维母 10`；`lookup("neovm", Top, 2) -> [("neovim",1,100)]`；`lookup("牛维木", Top, 2) -> [("牛维姆",1,50)]`；`lookup("牛维母", All, 2) -> [("牛维母",0,10), ("牛维姆",1,50)]`。说明 Unicode 策略下汉字字符级删除邻域有效；但注意 `Suggestion` 的 `Ord` 只比较 `distance`/`count`，不能覆盖同距离同频次的确定性 tie-break（需要调用方排序规则补充 rule_id/revision）。【实际运行已验证】
- 边界：SymSpell 只为**编辑距离（删除邻域）**生成候选，不是同音索引：`牛维姆` vs 同音异字如 `流为母` 编辑距离 3 不会召回（若 max_edit_distance=1/2）；且它是整词/术语词典查找，不是句中多模式扫描；需要在进程内先加载词表生成 delete index（当前 CLI 每次短进程调用都会重建，10k 规则成本需要基准测试）；`lookup_compound` 依赖空格分词，对中文不适用（README 称词典需小写）。
- 结论：【建议】Tier 2，仅当未来有大型静态词表（数万+）且能 amortize 索引构建或常驻/序列化索引时考虑；当前 1000 条规则 + 短进程不适合；更低成本替代：线性扫描 + 字符 n-gram/长度过滤 + true DL / pinyin 音节比较。`symspell_rs 7.0.1` 因 MSRV 1.91 与 19 包 19.18s 不采用；`fast_symspell` 无仓库信息不采用；`symspellrs` 为编译期宏方案不采用。

#### `bk-tree 0.5.0`

- URL：https://crates.io/crates/bk-tree ；https://github.com/eugene-bulkin/rust-bk-tree；MIT / MIT；发布/commit 2023-03-17；最近 push 2023-11-28；41 stars；803,152 downloads；依赖 `triple_accel`（可选 `fnv`/`serde`）；无 `rust-version`；3 唯一包、0.86s 编译成功；纯 Rust 离线；macOS arm64 实测；Linux 未实测【未验证】。
- API/行为（`src/lib.rs`、`src/metrics.rs`、`examples/bk-tree_main.rs`）：
  - `Metric<K>` trait 要求 `distance(&self,&K,&K)->u32` 与 `threshold_distance(..., threshold)->Option<u32>`；源码注释明确要求 metric axioms（zero/symmetry/triangle inequality），并提醒非度量会得到“困惑的结果”。`BKTree<K, M = metrics::Levenshtein>::new(metric)`、`add`、`find(key, tolerance) -> Iterator<(u32, &K)>`、`find_exact`；**无删除 API**（规则变更需重建树）。【源码已验证】
  - 内置 `metrics::Levenshtein` 对 `a.as_ref().as_bytes()` 做字节级 SIMD/DP（`triple_accel`）-- 对中文汉字按 UTF-8 字节计距离，不等价于字符/字素距离：实测 `重庆` 与 `重新` 字节距离=3（单字替换 3 字节），`重庆` 与 `重要` 也=3，无法区分单字变化与更大多字变化；自定义 `Metric<str>` 才能按字符/字素计算。
  - 非度量反例实测（`WeightedFn`：sub a↔b=1、b↔c=1、a↔c=3、ins/del=10）：`BKTree` 插入 a,b,c 后 `find("c", 1)` 仅返回 `c`（0），而暴力枚举返回 `c`（0）和 `b`（1）；剪枝错误漏掉 `b`，证明三角不等式不成立时 BK-tree 不安全。【实际运行已验证】
- 结论：【建议】仅在未来规则数量很大、且距离函数被证明满足度量性质（如单位代价 Levenshtein / true DL，且自定义字符或字素级 metric）时考虑；中文必须禁用内置 byte metric；当前规则规模线性扫描/分组索引更简单可靠。替代：线性扫描、Trie、SymSpell、字符 n-gram 倒排。

#### `fuzzy-aho-corasick 0.8.1`

- URL：https://crates.io/crates/fuzzy-aho-corasick ；https://github.com/kakserpom/fuzzy-aho-corasick-rs；MIT / MIT；发布/commit **2026-12-20**（调研当日）；12 stars；10,702 downloads；依赖 `memchr`、`unicode-segmentation`（可选 `unicode-normalization`）；MSRV 1.85；edition 2024；3 包、5.06s 编译；示例运行成功（`examples/fuzzy-aho-corasick.run.log`）。
- API/行为：`FuzzyAhoCorasickBuilder::new().fuzzy(FuzzyLimits::new().edits(1)).case_insensitive(true).build([...])`；`search(text, &SearchOptions::new().threshold(..).order(Order::Greedy/Default).overlap(Overlap::NonOverlapping/Keep)) -> Result<FuzzyMatches, _>`；`FuzzyMatch` 含 `insertions/deletions/substitutions/swaps/edits/pattern_index/pattern/start/end(byte)/similarity(f32)/text`；基于 grapheme 的 Levenshtein/转置模糊匹配，支持 beam/prefilter。【源码已验证】
- 实测：`helllo` vs `hello` → edits=1 sim=0.896；`hellp` 同时返回 deletion 1（sim 0.818）和 substitution 1（sim 0.714）；中文 `用牛维母写代码` 对 pattern `牛维姆` 在 threshold=0.0 返回 substitution 1 `牛维母` sim=0.523 与 deletion 1 `牛维` sim=0.697；但 threshold=0.6 时只返回 deletion 匹配（substitution sim 0.523 < 0.6）。即 3 字中文 1 次替换的相似度被压到约 0.52，与 3 字符英文（0.714）不同，使用阈值需谨慎。【实际运行已验证】
- 结论：【建议】作为原型候选关注（Unicode/grapheme 感知、API 完整），但发布仅当日、12 stars、中文替换评分/阈值行为需进一步验证；不纳入 Tier 1。替代：精确 AC + rapidfuzz/strsim/pinyin 自行生成候选。

#### `inputx-phonetic-edit 1.4.0`

- URL：https://crates.io/crates/inputx-phonetic-edit ；https://github.com/goliajp/inputx；crates.io `MIT OR Apache-2.0`；仓库 `LICENSE-APACHE`（保存文件；GitHub 显示 NOASSERTION，未见 MIT 文件）；发布 2026-05-27；最近 commit 2026-12-18；6 stars；1,268 downloads；0 普通依赖；`#![forbid(unsafe_code)]`、支持 `no_std`；**MSRV 1.95**（edition 2024，`Cargo.toml` 声明）；1 包、1.09s 编译成功，示例运行成功（`examples/inputx-phonetic-edit.run.log`）。
- API/行为：`edit_distance(a, b, &table) -> f64`；`EditCostTable::from_pairs`/`EMPTY`；`MANDARIN_DEFAULT` 9 对：zh↔z/sh↔s/ch↔c/f↔h/r↔l 各 0.3，n↔l/in↔ing/en↔eng/an↔ang 各 0.2；插入/删除按**字节**成本 1.0；多字节段替换为任意长度 `(from,to,cost)` 表项。实测：`zhongguo` vs `zongguo`=0.300；`zhin` vs `zing`=0.500；`xing` vs `xin`=0.200；`牛维姆` vs `牛维母`=3.000（非 ASCII 按字节，不适用汉字原文，只能先转拼音）；`niú` vs `liú`（带调非 ASCII）=0.200（按字节碰巧）。【实际运行已验证】【源码已验证】
- 结论：【建议】不能直接引入（MSRV 1.95 与项目 1.89 冲突；许可证文件仅见 Apache；6 stars 新项目），但其 **MANDARIN_DEFAULT 成本表与加权 DP 思路**可参考；若需要，可在 `memory-core` 纯 Rust 实现小表（注意：加权编辑距离不一定满足三角不等式，不能直接配 BK-tree，除非证明/验证成本矩阵满足度量性质）。

### 3.4 音素 / 发音编码（英语为主，中文不适用）

#### `rphonetic 4.0.4`

- URL：https://crates.io/crates/rphonetic ；https://github.com/Dalvany/rphonetic；Apache-2.0（crates.io；仓库 `LICENSE` 为 Apache-2.0 授权声明，GitHub API 分类 NOASSERTION）；发布 2026-12-15；最近 commit 2026-12-15；18 stars；1,893,052 downloads；MSRV 1.80.0；依赖 `document-features`、`either`、`enum-iterator`、`nom`、`regex`、`serde`、`thiserror`；22 唯一包、7.71s 编译成功，示例运行成功（`examples/rphonetic.run.log`）。
- API/行为：`Encoder` trait；`Soundex::default()`、`Metaphone::new(Some(8))`、`DoubleMetaphone::default()`（`encode`/`encode_alternate`）、Caverphone、Cologne、Daitch-Mokotoff、NYSIIS、Phonex、RefinedSoundex、Beider-Morse（需外部规则目录）等。实测英文：Smith/Smyth Soundex 均为 `S530`；DoubleMetaphone `Schmidt` primary=`XMT`, alternate=`SMT`。**对中文输入：`Soundex::encode("牛维姆")` 与 `"张三"` 均 panic：`index out of bounds: the len is 26 but the index is 29210`**（`catch_unwind` 捕获后记录；Metaphone/DoubleMetaphone 未 panic 但也不适用）。README 明确说明多数算法面向拉丁/英语姓名。【实际运行已验证】【源码已验证】
- 结论：不适用于普通话；仅当未来要为英文专有名词/人名做 Soundex/DoubleMetaphone 候选分桶时可考虑，但需先做 ASCII 校验防止 panic，且依赖较重。替代：对英文技术术语直接用编辑距离（true DL/Levenshtein）通常更有效。

#### `phonetics-rs 0.3.1`

- URL：https://crates.io/crates/phonetics-rs ；https://github.com/JackDanger/phonetics（crate library 名为 `phonetics`）；MIT / MIT；发布 2026-05-13；最近 commit 2026-05-13；1 star；670 downloads；普通依赖 0（`transcriptions` feature 才引入 serde/serde_json/thiserror）；1 包、1.44s 编译成功，示例运行成功（`examples/phonetics-rs.run.log`）。
- API/行为：`phonetics::distance(p1,p2)` 单音素声学距离（IPA，[0,1]）；`phonetics::levenshtein::{distance,distance_from_tokens}` 加权 Damerau-Levenshtein（indel=1.0、transpose=0.8、substitution=声学距离）；`confusion::distance`（Gotoh affine-gap + 弱音素 indel 折扣 + 经验混淆）；`tokens(input, boundaries)` 只保留 IPA 符号。实测：`distance("i","ɪ")=0.060056`、`distance("ə","ə")=0`、`levenshtein("kæt","kʌt")=0.145085`、`levenshtein("kæt","kæɪt")=1.0`；**`tokens("牛维姆")=[]` 且 `levenshtein("牛维姆","牛维母")=0.0`（两个不同汉字串距离为 0，危险）**；`tokens("niú wéi mǔ")=["n","i","w","i","m"]`（丢失带调字符），`levenshtein("niú wéi mǔ","liú wéi mǔ")=0.235`。对 9 个单 IPA 音素做三角不等式检查 0 违例（样本极小，仅支持有限结论）。【实际运行已验证】【源码已验证】
- 结论：仅英语 IPA 研究/英文 ASR 误差分析可能有价值；**中文场景不引入，且必须防止把汉字/带调拼音直接传入**。替代：普通话 pinyin 音节 + 自实现音节权重；当前 v1 不需要。

#### 其他音素 crate

- `phonetics 0.1.0`（MIT，2025-03-31，6 stars）：小型英语音素编码；`verbora-phonetics 0.2.0`（MIT，2026-08-21，0 stars，含 Soundex/Metaphone/Double Metaphone/NYSIIS 等，依赖正则/verbora-core/verbora-tokenizers）；`metaphone3 0.2.0`（MIT，2026-11-10，0 stars，无仓库 LICENSE 检测）；`soundex-rs 0.1.8`（MIT，2023-12-08）；`eudex 0.1.1`（MIT，2016 发布/2021 push）；`nysiis 1.2.0`（MIT，2026-09-10）——全部面向英语/拉丁语，**对普通话无直接价值**，不引入。【官方文档声明】
- `metaphone 0.1.1` crates.io 许可证字段为 `non-standard`（仓库有 MIT）；`soundex 0.2.0` 许可证 `non-standard`、最后发布 2017；`phonetic` 无 stable 版本（0.0.0，仓库 404）；`double-metaphone` 名称在 crates.io 不存在（`negative_checks.json`；Double Metaphone 由 `rphonetic`/`verbora-phonetics` 等提供）。不引入。【实际运行已验证】【官方文档声明】

### 3.5 G2P / IPA crate 补充结论

> 元数据/源码核对见 2.2 表；本节只补关键事实与判断。

- **真实性**：crates.io 搜索 `g2p` 的头部结果 `g2p 1.2.2` 是有限域算术库，不是 G2P；`double-metaphone` 无此 crate；真实的 G2P 候选是 2.2 表中列出的 crate。
- **唯一实测可用的中文 G2P：`piper-plus-g2p 0.5.4`**（MIT）。使用 `default-features = false, features = ["chinese","bundled-dicts"]` 编译（23 包、clean 3.90s）并运行 `ChinesePhonemizer::new_bundled().phonemize_with_prosody(...)`：
  - 输出示例（`examples/piper-plus-g2p.run.log`）：`"重庆银行长大了" -> tokens=["\u{e026}","\u{e030}", ...] prosody_len=20`；`"牛维姆"` 与 `"牛维母"` 输出**完全相同的 token 序列** `["n","\u{e033}","\u{e047}","\u{e03d}","\u{e047}","m","u","\u{e048}"]`（两者拼音相同 niu2 wei2 mu3，符合同音）。
  - 该输出含 Private Use Area 音调/音素 token（0xE000 区），需要配套 token map 才能解释；不是直接可读 IPA 字符串。`new_bundled()` 本身受 `bundled-dicts` feature 控制（默认 feature 仅包含 `chinese` 不含 `bundled-dicts`，需显式启用）。【实际运行已验证】【源码已验证】
  - 结论：若未来需要普通话 IPA 音素级混淆（而非拼音音节级），它是本次调研中最现实的中文 G2P 候选；但对 s2t-memory 当前“保守同音音节+人工审核”路径过重，不推荐立即引入。
- **其他中文 G2P**：`dengjen-pinyin-phonemizer`（GPL-3.0-or-later，`ort` 2.0.0-rc.15 ONNX Runtime + tokenizers；README 称多音字经 G2PW ONNX 模型消歧）许可证与模型/原生依赖不可接受；`espeak-ng`（GPL-3.0-or-later；仓库未找到 LICENSE 文件；纯 Rust 移植但可选 100+ 语言字典 Data crate，含 `cmn`）同样 GPL 且数据庞大；不采用。
- **API/源码核对但未编译的 G2P**：
  - `g2p2-core 0.3.0`：默认零依赖、源码 `lang.rs` 含 `zh`/`cmn` 表项、`tone.rs` 有普通话三声变调处理，但 README 明确模型需从外部 `.g2p` 文件加载（`Model::from_bytes(&std::fs::read("fr.g2p")?)`），crate 无内嵌中文模型；仓库 `gladiaio/g2p2` 404、532 下载，不能立即使用。【源码已验证】【官方文档声明】
  - `loqui-g2p 0.4.0` / `misaki-rs 0.12.0`：仅英语，解包 19MB / 20MB 词典；`loqui-g2p` MSRV 1.92 且嵌入神经 OOV 模型；`misaki-rs` 可选 `espeak-rs`；不采用。【源码已验证】
  - `floravox-g2p 0.8.14`：MSRV 1.97、仓库 404、属 TTS 引擎子 crate；不采用。
  - `phonetisaurus-g2p 0.1.1`：仅提供对 Phonetisaurus 训练出的 OpenFST 模型的推理，crate 本身 56KB 无模型；无中文模型、0 stars；不采用。
  - `text-to-phonemes`、`sayd-g2p`、`tinyg2p`、`haqumei`：英语/其他语言，理由见 2.2；不采用。
  - `open-english-pronouncing-dictionary`：CC-BY-SA-4.0 英语 IPA 数据；`ipa-translate` 仅 IPA 记法互转；`grapheme_to_phoneme` BSD-4-Clause 旧英语库；不采用。
- **G2P 结论**：中文 G2P 生态在 2026 年已出现可运行实现（`piper-plus-g2p` MIT、`dengjen-pinyin-phonemizer` GPL），但都面向 TTS、体积/依赖/输出格式不适合作为 s2t-memory 核心依赖；**当前没有“小、纯、确定性、无外部模型、直接输出普通话 IPA/音节”的成熟 Rust 中文 G2P 标准库**。基于 `pinyin` 的无声调音节表（现有 `features.rs` 已有保守表）+ 显式多音字未知策略，仍是 v1/v1.x 最小且最可解释的方案。【建议】

### 3.6 现有/通用依赖（核对结论）

| crate | 版本 / 许可证 | 实测/源码事实 | 结论 |
|---|---|---|---|
| `rusqlite` | 0.44.0 / MIT / MSRV 1.89.0 | bundled SQLite 需 C 编译器；产品已使用；离线本地 | 保持，不涉及新依赖 |
| `serde` | 1.0.230 / MIT OR Apache-2.0 / MSRV 1.71 | 发布 2026-12-08，仓库活跃；产品已使用 | 保持 |
| `csv` | 1.4.0 / Unlicense/MIT / MSRV 1.73 | 6 包 3.24s 编译；活跃 | 仅未来导入外部词典 CSV 时考虑；当前不引入 |
| `rayon` | 1.12.0 / MIT OR Apache-2.0 / MSRV 1.80 | 6 包 1.32s 编译 | 当前 CLI 短进程/小规则集无收益；不建议进入热路径，除非批量导出/导入实测需要 |
| `unicode-segmentation` | 1.14.0 / MIT OR Apache-2.0 / MSRV 1.85 | 产品已使用；字素/字节偏移实测 | 保持 |
| `serde_json`、`similar`、`thiserror`、`clap` | 见 `docs/dependencies.md` 与 `Cargo.lock` | 现有产品基线 | 保持 |

## 4. 关键专项核实

### 4.1 rapidfuzz 的包名与 API

- **包名是 `rapidfuzz`（crates.io）**，仓库为 `rapidfuzz/rapidfuzz-rs`（crates.io metadata 的 `maxbachmann/rapidfuzz-rs` 会重定向）；crates.io 不存在 `rapidfuzz-rs` 或 `rapidfuzz_rs`（HTTP 404，`negative_checks.json`）。【实际运行已验证】
- API 不是 C++/Python RapidFuzz 的 `process.extract` 风格，而是 Rust 泛型迭代器 API：`rapidfuzz::distance::<metric>::distance(s1, s2)`，需要传 `.chars()` 或 `.bytes()`；可选参数用 `Args::default().score_cutoff(n)` + `*_with_args`；单查询多候选用 `BatchComparator::new(query.chars())`；另有 `rapidfuzz::fuzz::ratio/partial_ratio/...`。支持 `levenshtein`、`damerau_levenshtein`（true DL）、`osa`、`jaro`、`jaro_winkler`、`lcs_seq`、`indel`、`hamming`、`prefix`/`postfix` 等。【实际运行已验证】【源码已验证】
- 版本最新为 0.5.0，发布于 2023-12-01；仓库 2026-12-12 仍有 commit（浅克隆显示 `update logo`，不能证明 API 维护强度）。与 `strsim` 相比：`rapidfuzz` 提供 cutoff/BatchComparator/归一化距离/更多优化；`strsim` 更小、更稳定、已被 clap 锁定。二者度量语义一致（实测 CA vs ABC 的 OSA/DL 与 Jaro-Winkler 数值相同）。【实际运行已验证】

### 4.2 `pinyin` crate 的多音字与无声调 API

- 无声调用 `Pinyin::plain()`；声调用 `with_tone()`（`zhōng`）；数字声调有 `with_tone_num()`（源码文档示例 `pi1n`、`yi1n`，数字插入韵母中；源码 `with_tone_num`）和 `with_tone_num_end()`（实测 `zhong4 qing4 ...`，数字在末尾）；首字母 `first_letter()`（实测 `z/q/y/x/z/d/l`）。均返回 `&'static str`，零分配。【源码已验证】【实际运行已验证】
- 多音字：`ToPinyinMulti` for `char`/`&str`，返回 `PinyinMulti`（`count()`/`get()`/`get_opt()`/`IntoIterator<Item=Pinyin>`）。实测 `重` 3 个读音、`行` 5 个读音、`长` 2 个读音；非多音字 `count()==1`。**注意**：单字主读音无上下文，`重庆`/`银行` 主读音实测错误（`zhong qing`/`yin xing`），不能直接用于全量同音替换；应使用 `count() > 1` 判为多音字（保守），或采用 `pinyin_pro` 之类提供短语词典的 crate。【实际运行已验证】
- 数据来源：README 声明来自 `pinyin-data`（https://github.com/mozillazg/pinyin-data）；`build.rs` 在编译期读取 crate 内 `pinyin-data/pinyin.txt` 生成表（`Cargo.toml` include 列表）；无运行时文件/网络。【源码已验证】
- 可选 features：默认全部开启；可关闭默认 features 仅启用 `plain` 等以减小数据（`Cargo.toml` features 定义可见：`compat/plain/with_tone/with_tone_num/with_tone_num_end/heteronym`；是否可独立无冲突编译本次未单独测试，标【未验证】）。【源码已验证】

### 4.3 `unicode-normalization` 对拼音与全角的处理

- 全角 ASCII：NFKC 将 `Ｎｅｏｖｉｍ（）１２３` 转成 `Neovim()123`；NFC 不转换。可用于比较键消除全角/半角差异，**不可用于写回显示文本**。
- 拼音声调：NFC/NFKC **保留**声调符号（`nǐ hǎo` 不变）；NFD/NFKD 分解为基字母与组合记号（如 `i` + U+030C），用 `unicode_normalization::char::is_combining_mark` 过滤可得到无声调 `ni hao`。这允许两种比较策略：(a) 带调音节直接比较；(b) NFKD+去组合记号后比较无声调基音节（注意 `ü` 分解为 `u`+diaeresis，去记号后变 `u`，可能把 `lü` 与 `lu` 混同；如需区分 ü，应保留原/转写为 `v` 或使用 `pinyin` 的 plain 输出，`pinyin` 的 plain 对 `ü` 输出什么本次未显式验证【未验证】）。
- 兼容字符注意：NFKC 会转换 `①→1`、`㈱→(株)`、`ﬁ→fi` 等（示例实测）；因此只对比较键做 NFKC，且建议在比较前记录原文本映射用于回写/定位；或使用 NFC + 显式全角转半角（仅 U+FF01–U+FF5E）避免兼容汉字含义变化。【建议】【实际运行已验证】

### 4.4 `aho-corasick` 版本与 API

- 最新稳定版 **1.1.5**（crates.io 2026-08-03 发布；MSRV 1.60；许可证 Unlicense OR MIT）。API 为 `AhoCorasick::new` / `AhoCorasickBuilder`，支持 `MatchKind::{Standard,LeftmostFirst,LeftmostLongest}`、`ascii_case_insensitive`、`find_iter`/`find_overlapping_iter`、`replace_all*`、stream 接口、`AhoCorasickKind` 自动选择 NFA/DFA/packed。返回 span 为 UTF-8 字节偏移，适配 s2t-memory protocol byte ranges。LeftmostFirst 已确认非左最长，需要显式 `LeftmostLongest` 才能左最长；即便如此，它仍无规则边界/保护上下文/rule_id 优先级概念。【实际运行已验证】【源码已验证】

### 4.5 `symspell` 是否依赖 Python

- **不依赖 Python**：`symspell 0.5.2` 的 `Cargo.toml` 为纯 Rust，普通依赖是 `derive_builder`、`strsim`、`unidecode`（非 wasm 目标）；无 `pyo3`、无 Python FFI、无 build.rs 调用 Python；`src/wasm.rs` 仅用于 wasm 目标 JS 绑定。独立工程编译与运行成功（15 包、6.42s），中文 `UnicodeStringStrategy` 可用（实测 `牛维木→牛维姆`）。因此判定为**可用但当前场景不划算**（索引构建成本/无同音等价），而不是“因依赖 Python 不适用”。真正与 Python 无关且无原生依赖。【源码已验证】【实际运行已验证】

### 4.6 G2P / IPA 是否成熟

- 英语 G2P：有多个纯 Rust/内嵌词典实现（`misaki-rs`、`loqui-g2p`、`text-to-phonemes`）和带原生/ONNX 的（`piper-phonemize`、`espeak-ng`、`haqumei`），但面向 TTS 发音而非 ASR 纠错，且很多体积 10–30MB、许可证 GPL/BSD-4/CC-BY-SA。
- 中文 G2P：`piper-plus-g2p`（MIT，可编译运行，中文 PUA token）、`dengjen-pinyin-phonemizer`（GPL+ONNX）是真实实现；但没有小而干净、纯文本 IPA/拼音输出的标准库。**结论：不存在可直接作为 s2t-memory 核心依赖的中文 G2P；如需音素级中文建模，可评估 `piper-plus-g2p` 的中文输出/token 映射，或基于 `pinyin` 自建音节表。**【实际运行已验证】【源码已验证】【建议】
- 普通话音素/同音库缺口：`phonetics-rs` 只认 IPA 字符，`rphonetic` 只认拉丁字母且 Soundex 对汉字 panic，`pinyin`/`pinyin_pro` 只产音节不产 IPA 混淆距离。中文同音匹配需要自建（现有 `memory-core/src/features.rs` 的保守无声调音节表 + 多音字未知策略已是合理起点）。【实际运行已验证】【源码已验证】

### 4.7 fst 0.4.7 中文 Levenshtein 自动机异常

- 复现命令与结果：见 `examples/fst_main.rs`、`examples/fst.run.log`；关键输出：
  - `ASCII Levenshtein('neovm', 1) -> ["neovim"]`
  - `zh Levenshtein("牛维母", 0) -> ["牛维母"]`
  - `zh Levenshtein("牛维母", 1) -> []`
  - `zh Levenshtein("牛维母", 3) -> []`
  - `zh Levenshtein("流为母", 3) -> ["牛维姆", "牛维母"]`（字符距离 3 与 2，且 keys 顺序见日志）
- 中文 key 插入必须按 UTF-8 字节序（否则 `Error inserting out-of-order key`，实测；`流为母` < `牛维姆` < `牛维母`）。【实际运行已验证】
- 源码解释（【源码推断】，基于 `src/automaton/levenshtein.rs`）：`Levenshtein::new` 构造 DFA 时，`build_with_limit` 对每个 `lev_state[i] <= dist` 的查询字符调用 `add_utf8_sequences(true, dfa_si, next_si, c, c)`；`add_utf8_range` 在 `overwrite=true` 时覆盖同一字节边。对多字节汉字（普遍共享 UTF-8 前导字节 E4–E9），当 `d>=1` 时同一 DFA 状态会先后添加多个查询字符的转移，后面的字符覆盖前面共享首字节/前缀的转移，导致有效匹配路径缺失；纯 ASCII 每个字符首字节不同，不触发。`d=0` 时每个状态仅第一个字符（`state[i]<=0`）被添加，因此精确匹配仍正常。fst 文档也说明该自动机是 "experimental/proof of concept"、内存开销大（默认 state limit 10_000）。【源码已验证】
- 结论：fst 0.4.7 只应用于精确/前缀/子序列词典；不得用于中文模糊匹配。若必须 FST 模糊查询，考虑自写基于字符/字素的 automaton，或换 BK-tree/Trie/直接 DP。

### 4.8 `rphonetic` Soundex 对汉字 panic

- `rphonetic 4.0.4`：`Soundex::default().encode("牛维姆")` 触发 `index out of bounds: the len is 26 but the index is 29210`（`soundex.rs:101`）；`"张三"` 同类 panic（`examples/rphonetic.run.log` 中通过 `catch_unwind` 捕获并记录 `soundex_ok=false`）。Metaphone/DoubleMetaphone 对该输入未 panic 但输出无意义。【实际运行已验证】
- 结论：非拉丁输入不可直接调用；不适用于中文；若仅用于英文，先做 ASCII 校验/小写收缩，避免 panic。

## 5. 检索算法对比

### 5.1 候选召回（recall）→ 候选排序（ranking）→ 最终决策（decision）的分工

| 环节 | 目标 | 适合的算法/结构 | 不适合/注意 | 在 s2t-memory 中的位置【建议】 |
|---|---|---|---|---|
| **候选召回 recall** | 从规则/词典中高召回地生成小候选集，确定性、可解释、低延迟 | 精确匹配：`HashMap` 源短语→规则、Aho-Corasick / daachorse 多模式；规范化键（NFKC/NFC）哈希；拼音音节序列字典；前缀 Trie/Radix Trie（最长前缀/分词窗口）；字符/音节 n-gram 倒排；长度差过滤；删除邻域 SymSpell（大规模静态词典）；BK-tree（仅度量成立时）；子序列/通配 FST（精确键） | Jaro-Winkler 不适合作为唯一召回过滤器（非度量、漏召回无界）；隐藏高成本全量 O(N·L²) 扫描；过度依赖主读音多音字；对未归一化全角/组合字符做精确哈希；把模糊候选直接自动替换 | 优先精确 + 保守拼音/字符相似候选；召回输出 `(span, rule_id, features)`，保留原 byte range，不生成替换文本 |
| **候选排序 ranking** | 对少量候选打分、可并列但需稳定排序 | true Damerau-Levenshtein / Levenshtein（字符或音节序列）；加权编辑距离（拼音声母/韵母混淆成本、IPA 声学成本，需校准）；LCS/indel 归一化相似度；n-gram Dice/Jaccard；Jaro-Winkler（拉丁短词）；SymSpell 的 distance/count；规则先验/类别/保护标记 | 把不同量纲分数直接相加未校准；只用距离忽略保护/边界；用 OSA 冒充 true DL；用 Jaro-Winkler 距离做 BK-tree（非度量）；非确定性 hash 遍历顺序决定并列 | 分数与 tie-break 完全确定：例如 `(score desc, distance asc, rule_id asc, revision desc)`；记录可解释特征（距离、音节、类别） |
| **最终决策 decision** | 是否替换/标为候选/送人工审核；fail-open、可审计 | 阈值 + top1/top2 margin 消歧；类别特定策略（如单字永远不自动替换、多音字未知不自动、保护上下文直接否决）；学习阶段人工 approve/review 状态机；shadow/auto 分阶段阈值；跨类别优先级与回滚 | 单看相似度自动接受；把候选生成/分类当意图证明；对已 applied 文本递归替换；忽略否定词/路径/URL/命令/参数/secret 保护；改变 v1 `correct()` 的精确匹配语义 | 任何模糊候选默认不改变 `correct` v1 语义；通过新版本协议/adapter 显式启用；保护/边界 veto 优先于分数；失败返回原文本（fail-open） |

### 5.2 度量性质与 BK-tree 安全条件

BK-tree 的查询剪枝依赖三角不等式：当前节点 key 与查询距离为 d 时，只递归距离桶 `[d-tol, d+tol]`；若距离函数不满足 `d(x,z) <= d(x,y)+d(y,z)`，真实在容差内的候选可能位于被剪掉的分支。`bk-tree` crate 的 `Metric` 文档也明确要求 zero/symmetry/triangle。【源码已验证】

| 距离/相似度 | 公式/定义要点 | 对称 | 零同一 | 三角不等式 | 实测（`examples/metric_check.run.log`，字母表 `{a,b,c}` 长度 1..=4，120 串/1,728,000 三元组） | 可用于 BK-tree？ |
|---|---|---|---|---|---|---|
| Levenshtein（单位代价） | ins=del=sub=1，DP | 是 | 是 | **是**（标准度量） | 0 违例 | **是**（需按字符/字素而非字节；内置 bk-tree byte 度量另行评估） |
| True Damerau-Levenshtein（单位代价） | 无限制相邻转置（Lowrance-Wagner） | 是 | 是 | **是**（经典结果；本次穷举 0 违例；限定长度≤4 的实测证据，非完整证明） | 0 违例；`CA` vs `ABC`=2 | **是**，但需用 true DL（非 OSA）且自定义字符度量 |
| OSA（Optimal String Alignment） | 限制子串不可被二次编辑的“受限 DL”DP | 是 | 是 | **否** | **252 违例**；例：`d(ab,ba)=1 + d(ba,bca)=1 < d(ab,bca)=3`；`d(CA,ABC)=3`（true DL=2） | **否**；仅可排序 |
| 加权编辑距离（任意成本表/ins-del权重） | 按字符/音节/片段自定义替换/插入/删除成本 | 取决于成本表（符号成本需对称） | 通常是（需正成本） | **不一定** | 反例：sub a↔b=1、b↔c=1、a↔c=3、ins=del=10 → `d(a,b)=1, d(b,c)=1, d(a,c)=3 > 2`；BK-tree 实测漏掉 `b` | **默认否**；只有证明成本满足度量且实现精确（含浮点/舍入）才可用 |
| `inputx-phonetic-edit` 的 `MANDARIN_DEFAULT` | 字节插入/删除 1.0 + 多字节替换对成本 0.2/0.3（zh/z、in/ing 等） | 是（成对对称） | 是（相同串 0） | 未做全局证明；按构造是加权编辑距离的一种，不能默认假设成立 | 未做穷举/完整验证【未验证】 | 需先验证才可用于 BK-tree；更宜只做排序 |
| `phonetics-rs` IPA 加权 DL / confusion | indel=1.0，transpose=0.8，sub∈[0,1] 声学距离；confusion 为 affine-gap | 源码双向对称（按实现） | 是 | 未证明；对 9 个单 IPA 音素 0 违例（样本过小）【有限实测】 | 汉字输入距离恒 0（危险），与中文无关 | 不用于 BK-tree；仅英语 IPA 研究 |
| LCS / indel distance | 经典 indel distance `= len(a)+len(b)-2*LCS`（只允许 ins/del，是度量）；但 **rapidfuzz `lcs_seq::distance` 定义为 `max(len(a),len(b)) - LCS`**（源码注释与实测 `kitten/sitting = 7-4 = 3`），不能与 indel 距离混同 | 是 | 是 | 经典 indel 是度量【源码推断】；rapidfuzz `lcs_seq` 变体未证明度量【未验证】 | 未单独穷举（本次未跑 LCS 三角检查）【未验证】；rapidfuzz `lcs_seq(kitten,sitting)=3`【实际运行已验证】 | 仅作排序/相似度；若需 BK-tree 需使用/验证经典 indel 公式 |
| Jaro / Jaro-Winkler（1−similarity） | 窗口匹配 + transposition + 前缀加权 | 是（原始相似度对称） | 是（1-sim 对同串为 0） | **否** | `1-jaro` **145,248** 违例；`1-jw` **183,174** 违例；例：`1-jw(a,aa)=0.15 + 1-jw(aa,ba)=0.333 < 1-jw(a,ba)=1.0` | **否**；仅排序（短拉丁词/姓名） |
| N-gram / Jaccard / Dice / cosine | 集合或向量相似度（无编辑距离定义） | 通常对称 | 同串若非空通常为零距离 | 通用字符串上不满足（集合 Jaccard 距离对等长 token 集合可成度量，字符串编辑语义不保证；Dice 非度量） | 本次未穷举【未验证】；仅建议作打分/召回特征 | 一般不用于 BK-tree |
| 语音编码相等（Soundex/Metaphone/pinyin 音节相等） | 离散编码（相等 1/差异 ∞ 或 0/1） | 是 | 是 | 取离散度量（0/1）时是度量但极粗；作为序列需再用编辑距离 | 编码碰撞与覆盖依赖语言/算法 | 不直接用 BK-tree；可哈希分桶 |

**关键结论（【实际运行已验证】【建议】）：**

1. 加权的“编辑距离”不是天然度量。反例 `sub(a,c)=3`、`sub(a,b)=sub(b,c)=1`、`ins=del=10` 给出 `d(a,c)=3 > d(a,b)+d(b,c)=2`；把它交给 BK-tree 后查询 `"c"` 容差 1 只返回 `c`，漏掉 `b`（暴力枚举应返回 `c,b`）。任何“ phonetic weighted distance + BK-tree”的组合必须先验证三角不等式（并注意浮点取整/权重目录/非对称成本）。【实际运行已验证】
2. `CA` vs `ABC` 是区分 OSA 与 true DL 的标准例子：OSA=3（受限，不能“转置后插入”），true DL=2（先 CA→AC 再插入 B）。两库的 API 区分见：`strsim::osa_distance` vs `strsim::damerau_levenshtein`；`rapidfuzz::distance::osa` vs `rapidfuzz::distance::damerau_levenshtein`。【实际运行已验证】
3. Jaro-Winkler 作为相似度可以是对短英文串好的排序特征，但其距离变换不满足三角不等式，**绝不能用于 BK-tree 剪枝或作为唯一召回下界**。反例 `a → aa → ba` 已在本机用 `strsim::jaro_winkler` 复现（0.15+0.333<1.0）。【实际运行已验证】
4. BK-tree 额外限制：`bk-tree` crate 内置 Levenshtein 是 **UTF-8 字节级**（`metrics.rs` 使用 `as_bytes()` + `triple_accel`），汉字的单字替换可能产生 3 字节差异，且不同汉字共享字节前缀会造成不直观距离；必须实现字符/字素级 `Metric`（本次实现了 `Metric<str>`/`Metric<String>` 自定义加权度量并验证 API）。树不支持删除（无 `remove`），规则增删需重建；插入顺序影响树形状但并不影响正确性（前提是度量成立）。【源码已验证】【实际运行已验证】

### 5.3 各算法适用边界与 s2t-memory 结合

| 算法/结构 | 定位与复杂度 | 正确使用边界 | 本仓库适配判断【建议】 |
|---|---|---|---|
| **Levenshtein** | 字符/字素 DP `O(mn)`，可带状优化/cutoff；`strsim`/`rapidfuzz` 可用 | 需按字素或归一化后 char；全角/组合字符先规范化比较键；仅 ins/del/sub 单位成本；结果可解释 | 英文技术术语和拼音音节序列的默认排序 distance；适用于长度接近的短词；1k 规则暴力可接受 |
| **True DL** | `O(mn)`（哈希 last-seen），比 Levenshtein 常数大（rapidfuzz 源码用 Hash），支持相邻转置 OFL | 必须用 true DL 而非 OSA；单位成本是度量；中文按 char/grapheme 计算 | 英文拼写相邻换位（`teh`→`the` 类）比 Levenshtein 更符合直觉；可作为排序特征、BK-tree 度量 |
| **OSA** | `O(mn)` 简单 DP | 非度量；不能做 BK-tree 剪枝，只能排序；和 true DL 在多次转置/转置+插入时不同 | 不推荐用于核心距离；若引入第三方只能选明确提供的 true DL 版本 |
| **Weighted Edit Distance** | DP + 片段/音素成本表 `O(mn·k)`；可 `no_std` | 需定义成本表；任意表不保证度量；需对成本/浮点/对称性做审计；字节级实现不适用于汉字原文 | 拼音声母/韵母混淆（inputx 九对）、英语字母键盘误触/OCR 混淆可用；适合排序/候选分数，不默认用于 BK-tree；权重需校准与测试 |
| **LCS / indel** | `O(mn)`；rapidfuzz `lcs_seq`；注意 `lcs_seq::distance = max(len1,len2) - LCS`（源码；与经典 indel `len(a)+len(b)-2LCS` 不同） | 无替换概念，替换可能被计为两次编辑或按 max 长度计；经典 indel 是度量，rapidfuzz 的 `lcs_seq` 变体度量性质未验证；不能直接用于 BK-tree 剪枝 | 可作排序/解释对齐特征；不如 true DL 适合“错一个字”；按需 |
| **Jaro-Winkler** | `O(m)` 窗口匹配（短串快） | 非度量；对长度、前缀、字符集敏感；空串/短串有特殊值；仅排序特征 | 英文短技术词可作为辅助排序特征；中文/长短差异大差异不稳定，不用于召回剪枝 |
| **N-gram** | 字符 bigram/trigram 提取 + 倒排/集合相似度 `O(L)` 建索引 | 非度量；阈值/长度影响召回；短串（<3）退化；需处理 UTF-8 字素/归一化 | 适合规则/词典较大时的**召回**倒排（如音节 bigram、英文 trigram）并配精确/编辑距离排序；当前规则少可不做 |
| **BK-tree** | 建立 `O(N log N)` 期望；查询按度量剪枝 | 必须度量（Levenshtein/true DL 等），必须字符/字素级；无删除，需重建；阈值内返回全部但需排序；非度量实测漏召回 | 规则数上万且度量明确时考虑；1000 条规则下线性扫描/哈希更简单；中文不要用内置 byte 度量 |
| **SymSpell** | 预计算词典每个词的删除变体（prefixed deletes）`O(sum C(len,k))` 内存/构建；查询 `O(L^k)` 时延 | 依赖空格词表/整词查询（`lookup_compound` 需分词）；Unicode 逐 char 可处理中文词但无同音等价；字典需小写；索引随规则变动需重建/序列化 | 适合大规模静态英语/术语词表；当前短进程 CLI + 小规则集不划算；中文同音仍需拼音索引；可作长期候选 |
| **Trie / Radix Trie** | 插入/查询 `O(L)`；LOUDS 静态压缩 | 仅前缀/精确/最长前缀；非模糊；`radix_trie` 可变、`trie-rs` 静态 LOUDS；keys 需类型/顺序约束（trie-rs 支持任意 Label，LOUDS 构建前推入） | 适合音节序列前缀、最长规则/词典前缀匹配、未来多 token 规则切分；`radix_trie` 优先 |
| **FST** | 静态有序 map/set，压缩前缀/后缀；automaton（Str/Subsequence/Levenshtein） | keys 必须按字节序插入；只读构建后可内存映射；`levenshtein` feature 实验级、内存大；**0.4.7 对 CJK Levenshtein 有覆盖 bug** | 只考虑大型静态精确/前缀词典压缩；不要用于中文模糊检索；当前规模无必要 |
| **Aho-Corasick** | 多模式精确匹配 `O(text + matches)`；NFA/DFA/packed；左最长需 `LeftmostLongest` | 只精确匹配；返回字节 span；无边界/保护/优先级语义，需后处理；一次构建适用大量规则 | 规则数显著增长时替换逐条 `match_indices`；`aho-corasick`（成熟）或 `daachorse`（CJK charwise）；保持现有边界/保护/冲突排序逻辑 |
| **Phonetic Index** | 文本→音素码/音节码，哈希分桶或序列比较 | 语言相关（中文拼音/英文 Soundex 等）；多音字/声调/变体影响；编码碰撞需二次验证；`rphonetic`/`phonetics-rs` 不支持中文 | 中文采用 `pinyin` 音节序列（多音字保守未知，或 `pinyin_pro` 上下文）；英文可考虑编辑距离而非 Soundex；可构建“音节→候选规则”倒排；无成熟现成中文音素索引 crate |
| **向量检索** | embedding + ANN（HNSW 等） | 需要模型、向量存储、近似召回、非确定性/可解释性弱；违反 v1“不做向量搜索/AI/网络” | **排除**；不在 v1.x 范围。个人术语短文本用精确+拼音/编辑距离足够，确定性与隐私更可控 |

## 6. 结合 s2t-memory 现有能力的候选架构建议（仅建议，不改产品代码）

### 6.1 现有能力基线（已核对源码）

- `crates/memory-core/src/matching.rs` 的 `correct()`：
  - 只对原文一次性精确匹配 `text.match_indices(&rule.source)`，不做递归替换；
  - 跳过空 source、`source == target`、`grapheme_count(source) <= 1`；
  - 用 `has_complete_boundary` 检查 ASCII 标识符边缘（`is_identifier_char` = ASCII 字母数字及 `. + # - _`）；
  - 用 `is_protected_occurrence` 跳过 path/url/secret/parameter/command 上下文（token 与 line 级别）；
  - 全部候选按 `(start asc, end desc, rule_id asc, revision asc)` 排序，跳过与已选跨度交叉的候选；
  - 输出基于原 byte 偏移一次性拼接，`AppliedRef` 记录 `source_bytes`/`display_bytes` 与 rule_id/revision。
- `crates/memory-core/src/features.rs`：实验特征 `CaseSeparator/TermLike/LatinNear/CjkHomophone`；中文用内置保守无声调音节表 `pinyin_for`，多音字/未知返回错误不猜音；英文 near 要求全 ASCII 标识符、等长、长度≥4、Levenshtein 距离 1（大小写不敏感）。
- `AGENTS.md` 约束：protocol v1 兼容、UTF-8 byte-range、无损 diff 重建、事务性存储、隐私（不存全文/上下文）、无网络/无后台/无 AI/无向量检索/无分词；`correct` fail-open；短路同步单 JSON stdin/stdout。
- 上面的现有行为必须在任何演进中保持不变；fuzzy/pinyin 能力只能作为新阶段/新策略（如 shadow/auto 的候选召回与排序）引入，不能改变 `correct` 的 v1 精确语义。【源码已验证】【建议】

### 6.2 建议的分层候选流水线（仅新增实验/可选路径）

```text
原文 (保留 bytes/graphemes)
  ├─ 精确路径：现有 exact rules（可选用 AC/daachorse 加速；boundary + protection + deterministic order 不变）
  ├─ 比较键生成（仅内存，不回写）：
  │    - 字素切分（unicode-segmentation）
  │    - 可选 NFC/定点全角→半角或 NFKC（比较键）
  │    - 中文：pinyin 音节序列（多音字 count>1 → Unknown；或未来 pinyin_pro 上下文）
  │    - 英文：lowercase/ASCII 标识符（保留原始大小写用于展示）
  ├─ 候选召回（高召回、小集合）：
  │    - 精确/前缀索引（HashMap/radix_trie；规则多时 AC/daachorse）
  │    - 音节相等/音节 n-gram 倒排、长度差过滤、首尾字母过滤
  │    - 需要模糊时再上 BK-tree（仅真度量）或 SymSpell（仅大规模静态词表）
  └─ 排序（确定性）：
       - 中文：音节相等 + 音节级编辑/加权距离（参考 inputx 9 对成本表，需自建/校准）
       - 英文/技术术语：true DL / Levenshtein（strsim 或 rapidfuzz，字符/字素级）
       - 辅助特征：长度差、类别、多音字未知标记、保护/边界否决、规则统计
     → 最终决策：阈值 + top1/top2 margin + 保护上下文 veto + 类别策略 → 人工审核/候选，不自动替换默认
```

### 6.3 依赖落地分阶段建议

| 阶段 | 建议引入 | 明确不引入 | 理由 |
|---|---|---|---|
| **阶段 A：最小拼音/归一化能力（若产品决定做中文同音候选）** | `pinyin 0.11.0`、`unicode-normalization 0.1.26`、`strsim 0.11.1`（已锁定；或二选一 `rapidfuzz 0.5.0`） | G2P、`rphonetic`、`phonetics-rs`、`jieba-rs`、`symspell*`、`fst`、向量库 | 三者均纯 Rust、离线、宽松许可、MSRV ≤1.85（符合 1.89）；总编译增量小（约 1 包/2.4s + 2 包/0.6s；strsim 已在 lock 中）；无原生依赖；中文多音字可保守处理。注意 `unicode-normalization` 的 Unicode-3.0 notice。 |
| **阶段 B：规模/性能驱动（有基准证明瓶颈后）** | 精确多模式：`daachorse 5.1.0` 或 `aho-corasick 1.1.5`；前缀：`radix_trie 0.3.1`；大规模度量检索：`bk-tree 0.5.0`（自定义字符 metric）；大规模静态等价词典：`symspell 0.5.2`（仅当索引构建可 amortize） | `fst` Levenshtein（CJK bug）、`liblevenshtein`、`memory-indexer`、`qp-trie`、`symspell_rs`（MSRV 1.91） | 保持确定性与可审计；每次 CLI 启动重建索引的成本需实测（目标 P95 ≤50ms）；不要为 1000 条规则引入重型结构。 |
| **阶段 C：仅当需要音素级建模时** | 原型评估 `piper-plus-g2p 0.5.4`（MIT，中文 pinyin→IPA，注意 PUA token 与数据体积）；或自写音节/声母韵母混淆表 | `dengjen-pinyin-phonemizer`（GPL+ONNX）、`espeak-ng`/`piper-phonemize*`（GPL/原生）、`open-english-pronouncing-dictionary`（CC-BY-SA）、`shabdakosh`（GPL） | 当前无小而纯的中文 IPA 标准库；音素级收益需与 pinyin 音节方案做准确率对比实验（参见 Agent F PoC）。 |

### 6.4 关键实现注意点（建议）

1. **比较键与显示文本分离**：NFKC/NFKD/去声调/小写/拼音只存在于临时 key 结构；`correct` 输出和 `AppliedRef` 仍基于原 UTF-8 byte 范围，确保协议 byte-range 与无损回写不变量；不要把 NFKC 扩展（`㈱→(株)`）写回文本。【实际运行已验证】【建议】
2. **多音字不猜音**：`pinyin` 的主读音在 `重庆`/`银行` 等词错误；用 `to_pinyin_multi().count() > 1` 判为未知并阻止自动纠正（或仅作审核提示），与现有 `features.rs` 策略一致。若采用 `pinyin_pro`，需评估其单一维护者/体积/进程全局状态风险。【实际运行已验证】【建议】
3. **英文用 true DL/Levenshtein，不要 OSA/JW 做剪枝**：对 ASCII 标识符先保持现有边界与保护逻辑，再做小写比较；OSA 仅可排序，Jaro-Winkler 只可作为辅助特征；加权距离未验证度量前禁止配 BK-tree。【实际运行已验证】【建议】
4. **索引与动态规则**：`bk-tree` 无删除、SymSpell 需重建/序列化，规则增删（approve/reject/edit/disable/clear）频繁，短期优先无状态扫描/哈希；若将来缓存索引，需在存储 mutation 后代次/失效，并保持 db_generation 一致性。【源码已验证】【建议】
5. **确定性与隐私**：任何候选评分和 tie-break 必须显式排序（rule_id/revision 等），不依赖 HashMap 迭代；不把上下文/音素/完整句子写入日志或数据库；保持 fail-open 与短进程同步模型。【源码已验证】【建议】
6. **MSRV 守门**：项目声明 MSRV 1.89；避免 `symspell_rs`（1.91）、`inputx-phonetic-edit`（1.95）、`loqui-g2p`（1.92）、`floravox-g2p`（1.97）、`pinyin-converter`（1.95）等；如确需，先评估是否提高 MSRV 或仅借鉴算法自实现。【源码已验证】
7. **性能验证**：按 `AGENTS.md` 目标（`correct` 1000 active rules P95 ≤50ms）做基准；重点测量 CLI 短进程启动 + pinyin/归一化 + 候选扫描/索引构建开销；本次未跑产品级 bench【未验证】。

## 7. 许可证与合规风险（汇总表）

| 许可证/风险 | 涉及 crate | 建议/义务 | 证据 |
|---|---|---|---|
| MIT / Apache-2.0 / Unlicense | `pinyin`(MIT)、`pinyin_pro`(MIT)、`prettify_pinyin`(MIT)、`strsim`(MIT)、`rapidfuzz`(MIT/Apache 双)、`aho-corasick`(Unlicense OR MIT)、`daachorse`(MIT/Apache)、`fst`(Unlicense/MIT)、`radix_trie`(MIT)、`trie-rs`(MIT/Apache)、`fast_radix_trie`(MIT)、`symspell`(MIT)、`symspell_rs`(MIT)、`bk-tree`(MIT)、`phonetics-rs`(MIT)、`fuzzy-aho-corasick`(MIT)、`csv`(Unlicense/MIT)、`rayon`(MIT/Apache)、`serde`(MIT/Apache)、`rusqlite`(MIT)、`unicode-segmentation`(MIT/Apache) | 可商用/再分发；保留 LICENSE/NOTICE 与版权声明；`rapidfuzz` 建议同时保留 `LICENSE-MIT` 与 `LICENSE-APACHE` | 【实际运行已验证】`licenses/`、`license_files_check.txt` |
| 含数据额外许可 | `unicode-normalization`：`(MIT OR Apache-2.0) AND Unicode-3.0` | 需保留 Unicode-3.0 LICENSE/notice（仓库含 `LICENSE-UNICODE`）；不能只按 MIT/Apache 声明 | 【源码已验证】`license_files_check.txt` |
| Apache-2.0 声明文件不规范 | `rphonetic`、`inputx-phonetic-edit` | 仓库 LICENSE 为 Apache-2.0；`inputx` 未见 MIT 文件，若采用应明确取 Apache-2.0 并保留 NOTICE/声明；或仅自写算法 | 【源码已验证】 |
| GPL/AGPL | `memory-indexer`（AGPL-3.0-or-later）、`espeak-ng`/`piper-phonemize`/`piper-phonemize-sys`/`dengjen-pinyin-phonemizer`/`shabdakosh`（GPL-3.0） | 不与 MIT 产品混合分发；排除 | 【官方文档声明】【源码已验证】 |
| 内容/数据共享许可 | `open-english-pronouncing-dictionary`（CC-BY-SA-4.0） | 署名+相同方式共享；避免嵌入 | 【官方文档声明】 |
| 弱 copyleft | `qp-trie`（MPL-2.0） | 文件级 copyleft，避免 | 【官方文档声明】 |
| 非标准/缺失/不可确认 | `metaphone`、`soundex`（crates.io `non-standard`）；`grapheme_to_phoneme`（BSD-4-Clause）；`phonetic`（无稳定版本/仓库 404）；`espeak-ng` 仓库根无 LICENSE 文件；`fast_symspell`/`sayd-g2p`/`piper-phonemize*`/`az-pinyin` 无 repository；`b-k-tree`/`floravox-g2p`/`g2p2-core` 仓库 404；`strsimd` 0 stars 来源不明 | 不引入；如必须用先做来源与法律确认 | 【实际运行已验证】【官方文档声明】 |
| 本项目 MIT 分发注意 | 本项目 `LICENSE` 为 MIT | 新依赖必须兼容 MIT；在产品 `NOTICE`/文档中列出新依赖及许可；本报告不构成法律意见 | 【源码已验证】【建议】 |

## 8. 未验证项与限制

- **平台**：全部编译/运行仅在 macOS 15.7.3 arm64 / rustc 1.100.1 上完成；Linux 未实际构建/运行（纯 Rust crate 预期可移植，但涉及 `sig`、SIMD/`triple_accel`、文件权限等未验证），Windows 不在项目支持范围。标【未验证】。
- **未编译的 crate**：G2P/音素表中除 `piper-plus-g2p` 外仅做 crates.io/GitHub API、Cargo.toml/README/源码静态检查，未实际编译；其 libc/ONNX/系统库/体积结论基于源码与 README【未验证】。
- **度量性质**：Levenshtein/true DL 的三角不等式穷举仅覆盖 3 字母长度 1..=4（120 串、1.7M 三元组）；未形式化证明所有长度；`inputx-phonetic-edit`/`phonetics-rs`/加权表仅有限样本检查；任何 BK-tree 上线前需针对具体度量/字符串集做系统验证（含浮点精度/取整）。标【有限实测】/【未验证】。
- **fst 中文 bug**：实测现象明确；原因解释来自阅读 `fst 0.4.7` 源码（【源码推断】），未检查上游是否有修复 issue/分支（最新稳定仍 0.4.7、2021 发布）【未验证】。
- **维护性**：stars/downloads/commit 时间为 2026-12-20 单时点 API 快照；`rapidfuzz-rs` 浅克隆只有 1 条 commit，无法从其历史判断项目活跃度；`pinyin_pro`/`piper-plus-g2p` 等新项目长期维护风险未验证。
- **性能**：未运行项目级 `scripts/bench_cli.py` 或 `cargo bench`；本报告编译耗时只是 debug 构建单次观测，不代表运行时延迟或发布二进制体积。
- **许可证**：基于 API 与仓库 LICENSE 文本的技术核对，不构成法律意见；若正式引入需法务/维护者确认 `rapidfuzz` 双许可、`unicode-normalization` Unicode-3.0 与 `inputx` 许可证文件。

## 9. 产物清单

| 路径 | 内容 |
|---|---|
| `docs/research/asr-correction/09-rust-ecosystem.md` | 本报告 |
| `research/asr-correction/scripts/fetch_crates_meta.py` | 可重复运行的 crates.io/GitHub 元数据抓取脚本（stdlib-only，含搜索/负向 404 检查/许可证文件保存） |
| `research/asr-correction/results/rust-ecosystem/crates.json` | 71 个 crate 的 crates.io 元数据、版本、依赖、GitHub 仓库/最新 commit/许可证文件信息 |
| `research/asr-correction/results/rust-ecosystem/search_log.json` | 15 个关键词搜索 API 的原始查询 URL、total、前 25 结果 |
| `research/asr-correction/results/rust-ecosystem/negative_checks.json` | 不存在的 crate 名 404 核实（rapidfuzz-rs、double-metaphone 等） |
| `research/asr-correction/results/rust-ecosystem/fetch_crates_meta.log` | 抓取过程日志 |
| `research/asr-correction/results/rust-ecosystem/license_files_check.txt` | GitHub 仓库根 LICENSE 文件清单（双重确认）与 404 仓库记录 |
| `research/asr-correction/results/rust-ecosystem/licenses/` | 58 个仓库 LICENSE 原文（`<crate>__<file>.txt`） |
| `research/asr-correction/results/rust-ecosystem/compile/summary.tsv` | 22 个独立 crate 工程编译汇总（唯一包数、build real 秒、exit；不含 release 的 `metric_check`） |
| `research/asr-correction/results/rust-ecosystem/compile/*.build.log` | 各 crate 的 `Cargo.toml`、rustc/cargo 版本、`/usr/bin/time -p cargo build` 完整日志 |
| `research/asr-correction/results/rust-ecosystem/compile/*.tree.txt` | 各工程 `cargo tree --edges normal` 依赖树 |
| `research/asr-correction/results/rust-ecosystem/compile/toolchain.txt` | 实测环境（macOS/arm64/rustc 1.100.1） |
| `research/asr-correction/results/rust-ecosystem/examples/*_main.rs` / `*.run.log` | 最小示例源码与运行输出（pinyin、pinyin_pro、unicode-normalization、rapidfuzz、aho-corasick、fst、daachorse、radix_trie、trie-rs、symspell、bk-tree、fuzzy-aho-corasick、inputx-phonetic-edit、rphonetic、phonetics-rs、piper-plus-g2p、metric_check 等） |

> 重跑方式：`python3 research/asr-correction/scripts/fetch_crates_meta.py`（默认输出到 `research/asr-correction/results/rust-ecosystem/`；重新编译示例需按 `compile/*.build.log` 中的 `Cargo.toml` 在 `/tmp/s2t-research/rust-crate-check/` 重建独立工程；本次未改动产品仓库任何源码/依赖/测试/脚本/非本任务文档，也未执行 git commit/push）。

