# 12. 实验 C：Rust PoC 与规模性能基准结果

- 研究日期：2026-12-20
- 负责 Agent：F2（实验 C：Rust PoC + 规模性能）
- 代码产物：`research/asr-correction/rust/phoneme-poc/`（独立 crate `phoneme-poc 0.1.0`，不在产品 workspace 内，不接入生产）
- 基准脚本：`research/asr-correction/benchmarks/`（`gen_lexicon.py`、`run_bench.py`、`run_f1_supplement.py`）
- 原始结果：`research/asr-correction/results/bench/`（`*.json`、`*.csv`、`raw/`、`tables.md`、`run-bench.log`）
- 复核文档：`docs/research/asr-correction/11-poc-experiments.md`（F1，准确率实验）、`docs/research/asr-correction/09-rust-ecosystem.md`（Agent E，Rust crate 与 BK-tree 度量结论）

证据等级标注约定：

- 【实际运行已验证】：本机实际执行命令得到的数据/输出，附来源文件与命令。
- 【源码已验证】：通过阅读本仓库/原型源码确认的行为。
- 【源码推断】：由源码逻辑或实测数据推算，未经单独测量。
- 【未验证】：尚未测试或需要另一平台/规模验证。
- 【建议】：基于证据给出的工程建议。

除特别注明外，本文所有性能数字均来自同一台机器、同一 release 构建、同一次 `run_bench.py` 运行（2026-12-20 18:12–18:15），命令为：

```bash
cd research/asr-correction
python3 benchmarks/run_bench.py --sizes 100 1000 10000 50000 100000 \
  --rounds 3 --iterations 5 --cold-samples 10 --startup-samples 30 \
  --retrieval-samples 200 --s2t-iterations 50 --s2t-timeout 0.5
```

数据文件映射：环境/load → `results/bench/environment.json`；构建 → `build.{json,csv}`；查询延迟 → `query_latency.json`、`latency.{csv}`、`tables.md` §3；冷启动 → `cold_start.{json,csv}`；内存 → `memory.{json,csv}`；CLI 启动 → `cli_startup.{json,csv}`；s2t-memory 基线 → `s2t_baseline.{json,csv}`、`s2t_rss.json`；召回结构 → `retrieval.{json,csv}`；BK-tree → `bkcheck.json`；F1 补充 → `f1_supplement.json`；二进制/索引大小 → `artifacts.json`。**每个指标至少 3 轮，报告 3 轮中位数；每轮原始值与 load average 保存在 JSON/CSV 与 `raw/`。**

---

## 0. 关键结论摘要（TL;DR）

1. **索引构建与快照规模【实际运行已验证】**：100k 条 synthetic 词表（20k exact / 40k zh_to_en / 40k en_near）的 `build` 内部耗时中位数 **193.9 ms**（加载词表 + 拼音/G2P 派生 180.4 ms，写快照 12.5 ms），快照 **7,533,702 B（7.18 MiB）**；1k 条仅 **2.16 ms / 70,489 B（0.067 MiB）**。`build` 进程峰值 RSS 从 31.2 MiB（100 条，主要由每次加载 CMUdict 造成）到 72.5 MiB（100k 条）。
2. **冷启动是最大瓶颈【实际运行已验证】**：进程启动 + 快照解码 + 重建索引的中位 wall time：
   - 1k 条：exact **5.68 ms**，hybrid **9.54 ms**；
   - 10k 条：exact **23.36 ms**，hybrid **40.88 ms**；
   - 50k 条：exact **121.99 ms**，hybrid **214.01 ms**；
   - 100k 条：exact **276.70 ms**，hybrid **472.92 ms**（P95 分别为 309.6 / 505.5 ms）。
   - 50k 以上**超过 100 ms 插件超时**；10k hybrid 冷启动 P95 44.7 ms 已接近 50 ms 目标，叠加查询延迟后处于边界。
3. **进程内单句纠错延迟远低于预算【实际运行已验证】**：
   - exact 路径在 200 字符文本下 P95：1k 条 **0.015 ms**、10k **0.012 ms**、100k **0.013 ms**，几乎不随词表规模变化；
   - fuzzy 路径 200 字符文本 P95：1k **9.44 ms**、10k **9.96 ms**、50k **13.86 ms**、100k **21.53 ms**（100k P99 29.15 ms）；100 字符 P95 在 3.3–10.5 ms；
   - hybrid 路径 200 字符文本 P95：1k **8.83 ms**、10k **8.73 ms**、50k **12.72 ms**、100k **17.18 ms**（100k P99 22.04 ms）。
   - 即 **引擎本身**在 100k 条、200 字符下仍低于 50 ms P95 目标；真正超预算的是每次冷启动重建索引。
4. **内存【实际运行已验证】**：hybrid 模式峰值 RSS / 常驻 RSS：1k 条 **4.50 / 4.17 MiB**（现有 s2t-memory 1000 规则 `correct` 峰值 4.16 MiB，量级相当）；10k **23.47 / 22.44 MiB**；50k **86.69 / 79.16 MiB**；100k **163.67 / 167.45 MiB**。精确路径 100k 为 96.95 / 100.41 MiB。
5. **现有 s2t-memory 基线【实际运行已验证】**：`scripts/bench_cli.py`（release 二进制 3,657,120 B = 3.49 MiB，iterations=50，timeout=0.5 s）在 1000 条 active 规则下 `correct` P50 **4.88 ms**、P95 **6.80 ms**、max 10.53 ms，3 轮 0 timeout / 0 error；10k 条规则 P95 **12.44 ms**。10k 规则下 P50 比 0 规则（4.41 ms）增加约 5.2 ms。
6. **英文近形召回结构【实际运行已验证】**：SymSpell d=1 建索引最省（100k 键 42.8 ms），但不覆盖 2-edit 查询（70%/30% 混合查询下 recall@1≈0.50）；SymSpell d=2 在 10k 键下 recall@5 0.90、建索引 50.4 ms（50k/100k 未测，受 10k 上限跳过）；trigram 倒排建索引仅 7.3 ms@100k、recall@5 0.895、查询 P95 0.326 ms（候选数随规模增长到约 2938，但 top-32 截断控制耗时）；prefix2 索引召回最低（recall@5 0.645–0.745）；Levenshtein BK-tree（真度量）recall@5 0.880–0.900，查询 P95 从 0.004 ms（100 键）增长到 2.71 ms（100k 键），建树 55.0 ms@100k。
7. **BK-tree 非度量剪枝实验【实际运行已验证】**：64 音素统一表存在 **45 组无序 / 90 项有序**三角不等式违反；加权音素 BK-tree 在 756 条序列 ×5 个半径、共 3780 次检查中 **800 次（21.16%）结果与暴力检索不一致**，累计漏报 1387 条；具体反例：query `["l"]`、radius 0.5，暴力结果为 `n/l/r`，BK-tree 只返回 `n/l`，漏掉真实距离 0.40 的 `["r"]`（仅访问 2 个节点）。对照单位 Levenshtein BK-tree 240 次检查 0 不一致。**结论：加权拼音/音素距离不可直接配 BK-tree 剪枝。**
8. **F1 数据集补充【实际运行已验证】**：用 F1 `datasets/positives.jsonl` 的 `known_mapping` 150 条映射构建词典、300 条 positive 句子作查询（known→exact 150 条、unseen→fuzzy 150 条）：exact 路径平均命中 1.00、P50 0.0005 ms；fuzzy 路径 P50 0.37–0.69 ms、P95 1.05–1.30 ms（延迟表现与 synthetic 小规模一致；fuzzy 平均命中仅 0.68/0.23，说明启发式阈值未调优，准确率由 F1 实验评估）。

---

## 1. 环境、数据与方法学

### 1.1 测试环境【实际运行已验证】

来源：`results/bench/environment.json`、`artifacts.json`，命令 `python3 benchmarks/run_bench.py ...`。

| 项目 | 值 |
|---|---|
| 主机 | Apple M1 Pro，8 核，16 GB 内存（17,179,869,184 B） |
| 系统 | macOS Darwin 24.6.0 / arm64（`platform.platform()`） |
| Rust | `rustc 1.100.1 (20ddd0171 2026-11-25)`、`cargo 1.100.1 (3acc79c0c 2026-11-05)` |
| Python | 3.14.7 |
| PoC 构建 | `cargo build --release`，`strip = true`；依赖 `pinyin 0.10.0`、`aho-corasick 1.1.5`、`serde 1.0.230`、`serde_json 1.0.157`（`memchr 2.8.4` 传递依赖） |
| s2t-memory | `target/release/s2t-memory`，`0.1.0 (protocol 1, schema 2)`，3,657,120 B，SHA256 `840dd2d3794a…` |
| PoC 二进制 | `phoneme-poc` 1,613,376 B（1.54 MiB），SHA256 `b39fa51e7422…` |
| CMUdict | `rust/data/cmudict.dict` 3,618,488 B（3.45 MiB），commit `74790861f652b15e4ac49015a90074ad62a27690` |

### 1.2 数据：synthetic 主基准与 F1 补充数据明确区分

**（A）主基准——全部 synthetic【实际运行已验证】**

由 `benchmarks/gen_lexicon.py --out-dir benchmarks/data --sizes 100 1000 10000 50000 100000` 生成，种子 `20261220`，5 个规模为前缀嵌套（100 条是 1000 条的前缀，依此类推），因此规模曲线单调可比。`benchmarks/data/manifest.json` 记录元数据。

| 规模 | exact | zh_to_en | en_near | 含拼音条目 | 查询条数 |
|---:|---:|---:|---:|---:|---:|
| 100 | 20 | 40 | 40 | — | 270 |
| 1,000 | 200 | 400 | 400 | 493 | 270 |
| 10,000 | 2,000 | 4,000 | 4,000 | — | 270 |
| 50,000 | 10,000 | 20,000 | 20,000 | — | 270 |
| 100,000 | 20,000 | 40,000 | 40,000 | 50,091 | 270 |

- 词条字段 `{id, source, target, kind, freq}`；词频服从指数分布（1–1000）。
- `zh_to_en`：中文源由 82 个无声调音节组（每组 2–4 个同音/近音常用汉字，共 314 字）拼成 3–5 字；字符组的拼音来自 `pinyin-data 0.16.2`（commit `5294a278fbb187bd8fe966b7e83151e0416f22b3`）并用 `pinyin` 0.10.0 逐字校验一致。目标为由固定英文音节块拼出的 5–16 字符 synthetic 名称。
- `en_near`：目标英文名称的 1 次随机编辑（替换/删除/插入/相邻交换）作为 source。
- `exact`：2–3 字中文或 3–8 字符 ASCII 别名（如 `KP2`/`chunk42`）。
- 查询：每个规模 270 条，按 `kind ∈ {exact, fuzzy}` × `bucket ∈ {10,30,100,200,multi}` 组织；每个 10/30/100/200 桶 30 条，multi 桶 15 条/kind（3–5 句拼接，约 150–226 字符）。实际字符数中位数：桶 10 → 12–14，桶 30 → 31–34，桶 100 → 101–104，桶 200 → 201–204，multi → 171–189（`query_latency.json` 每个桶记录 `text_chars_min/median/max`）。句子中约 38% 的内容 token 来自词表 source/fuzzy 变体（`zh_to_en` 变体为同音字替换，30% 概率再换成近似声母/韵母如 zh↔z、in↔ing；`en_near` 变体为目标词的 1-edit，20% 为 2-edit），并插入 5% 概率的保护上下文 token（URL/path/parameter/command）。
- **明确限制**：synthetic 词表不是真实 ASR 错误分布；英文目标由有限音节块组合，词表内部近似词较多（影响近形召回的 recall@k 天花板）。本文的召回与平均命中数**不是准确率结论**。

**（B）F1 补充数据——公共术语名 + synthetic 错误形式【实际运行已验证】**

为了在“非纯随机合成”的真实术语上补测延迟，`benchmarks/run_f1_supplement.py` 读取 F1 的 `research/asr-correction/datasets/positives.jsonl`（不在 F2 所有权内，只读）：
- 词典：`known_mapping` split 的 150 条唯一 `(corrupted, target)` 映射（134 条中文源 `zh_to_en`、16 条拉丁源 `en_near`）；术语名为公共开源项目/技术名（F1 manifest 标注 public provenance），错误形式为 synthetic。
- 查询：全部 300 条 positive 句子；`known_mapping` 150 条标为 `kind=exact`，`unseen`（phoneme_generated 88 + manual_constructed 62）150 条标为 `kind=fuzzy`。
- 产物：`benchmarks/data/f1-known-lexicon.jsonl`、`benchmarks/data/f1-positives-queries.jsonl`、`results/bench/f1_supplement.json`。**不计入 synthetic 规模曲线**，单独见 §10。

### 1.3 测量方法

| 指标 | 方法 | 样本 / 轮次 |
|---|---|---|
| 索引构建 | `phoneme-poc build --lexicon ... --out ... --cmudict ...`，外层 `/usr/bin/time -l` 捕获峰值 RSS；记录内部 `total_ms/load_lexicon_ms/write_snapshot_ms` 与含 CMUdict 加载的 wall | 每规模 3 轮 |
| 索引加载 | `bench` 进程内拆分 `decode_ms`、`ac_build_ms`、`phonetic_build_ms`、`load_exact_ms`、`load_hybrid_ms` | 每规模 3 轮，取中位数 |
| 冷启动 | Python `subprocess.run` 逐次启动 `phoneme-poc query --index ... --text <30 字样本> --mode exact\|hybrid`，wall 计时；同时读取进程内 `load_ms/query_ms` | 每规模×模式每轮 10 次，3 轮 |
| 单句延迟 | `phoneme-poc bench` 进程内预热 1 遍后计时；每查询每轮重复 5 次；每个桶样本数：单桶 30 查询×5=150（hybrid 混合 exact+fuzzy 为 60×5=300），multi 15×5=75（hybrid 30×5=150）。P50/P95/P99 采用与 `scripts/bench_cli.py` 相同的最近秩公式 `idx=round((n-1)*q)` | 3 轮中位数 + 每轮原始值 |
| 峰值 RSS | `/usr/bin/time -l` 的 `maximum resident set size`（macOS 单位为 bytes；已用 `/usr/bin/true` 验证量级） | 每规模×模式 3 次 |
| 常驻 RSS | `phoneme-poc serve --index ... --mode ...` 就绪后 `ps -o rss=`（macOS 单位 KB），发一条查询确认存活后退出 | 每规模×模式 3 轮，每轮 3 次采样取中位 |
| CLI 启动 | `phoneme-poc --version/--help`、`s2t-memory --version/--help`，逐次 `subprocess.run` 计时 | 每命令每轮 30 次，3 轮 |
| s2t-memory 基线 | `python3 scripts/bench_cli.py --bin target/release/s2t-memory --iterations 50 --timeout 0.5`（临时 `--data-dir`，隔离库） | 3 轮 |
| 英文召回对比 | `phoneme-poc retrieval-bench --index ... --samples 200 --symspell2-max-entries 10000`：从 EnNear 目标的唯一规范键确定性生成 70% 1-edit / 30% 2-edit 查询 | 每规模 3 轮 |
| BK-tree 实验 | `phoneme-poc bkcheck`（纯计算，确定性） | 3 轮一致性检查 |

所有 PoC 计时为 `--release` 构建。未使用任何性能剖析器/采样器；未修改产品代码、根 Cargo.toml/Cargo.lock、testdata、scripts。

### 1.4 噪声说明

- 调研期间多个 Agent 并行编译/测试。`run_bench.py` 每轮在 JSON/CSV 内记录 `os.getloadavg()` 三元组；本次全量运行期间观测 load average（1 分钟值）在 **5.03–11.77** 间波动（1k/10k 查询阶段约 5.4–5.8；冷启动阶段约 5.3–6.0；s2t 基线三阶段前为 6.99 / 9.07 / 8.75，RSS 测量阶段 6.35；100k 构建/查询阶段 5.0–5.7）。【实际运行已验证】
- 3 轮重复性总体良好：
  - 100k fuzzy 200 字符 P95 三轮原始值 `21.341 / 21.910 / 21.527 ms`（极差约 2.7%）；
  - 100k cold hybrid wall 中位数三轮 `472.92 / 496.54 / 472.72 ms`（极差约 5%）；
  - s2t-memory 1000 规则 P50 三轮 `4.878 / 4.531 / 4.988 ms`（极差约 10%），P95 `6.796 / 6.125 / 8.256 ms`；
  - 100k build 内部 total_ms 三轮 `193.92 / 197.55 / 193.47 ms`（极差约 2%）。
- 敏感性说明：进程启动类指标（CLI `--version`、冷启动 wall）在共享主机上有约 5–30% 抖动（例如 CLI 启动 P95 约 9.5–10.2 ms，远高于 P50 约 5 ms）；同一轮内各指标按顺序测量，CPU 频率/缓存/其他 Agent I/O 可能影响绝对值。**核心结论（冷启动在 50k+ 超出 100 ms、进程内查询在 100k 仍 <50 ms、参数规模线性关系）在原始轮次间方向一致，不依赖单轮噪声。**
- **低负载复测（2026-12-20 18:24–18:25）【实际运行已验证】**：在全量运行结束后，当 load average 降至约 **3.5–3.9** 时，对 1,000 与 100,000 两档执行 `query` + `cold` 步骤 3 轮复测（结果存于 `results/bench/recheck/{environment,query_latency,cold_start}.json`）：
  - 1k fuzzy 100 字符 P95：原 `6.130 ms` → 复测 `6.013 ms`（P50 `2.349 → 2.347`）；1k hybrid 200 字符 P95 `8.825 → 8.664 ms`；
  - 100k fuzzy 200 字符 P95：原 `21.527 ms` → 复测 `21.290 ms`（P50 `5.713 → 5.724`）；100k hybrid 200 字符 P95 `17.176 → 16.558 ms`；100k exact 200 字符 P95 原 `0.013 ms` → 复测 `0.022 ms`（亚毫秒量级噪声）；
  - 100k 冷启动 exact wall 中位 `276.70 → 277.63 ms`，hybrid `472.92 → 486.09 ms`（P95 `505.50 → 505.01 ms`）；1k exact `5.68 → 5.36 ms`，1k hybrid `9.54 → 9.16 ms`；
  - 100k `load_hybrid_ms` 中位 `447.08 → 429.28 ms`（略降约 4%）。
  - 结论：负载从 ~5–6 降到 ~3.5–3.9 对进程内延迟与冷启动结论影响 <5%，未改变任何预算判断；绝对数值仍受本机用户态应用（load 3.5+ 并非完全空闲）影响【未验证】完全空闲环境。
- 构建命令含 `/usr/bin/time -l` 包装器；`build total_ms` 不含 CMUdict 解析（约 130 ms/进程，见 §3 含 CMUdict wall 列），不含进程启动。

---

## 2. Rust PoC 设计与实现摘要【源码已验证】

源码：`research/asr-correction/rust/phoneme-poc/src/`；详细模块说明见 crate `README.md`。单元+集成测试 17 个（8 个单元 + 9 个集成）在 `cargo test --release` 全部通过；`cargo clippy --release --all-targets` 无警告（【实际运行已验证】）。

### 2.1 模块与管线

- `src/phones.rs`：统一 64 音素字母表（拼音声母/韵母 + ARPAbet 归并，如 `AA/AH→a`、`AO→ao`、`IY/IH→i`、`UW→u`、`ZH→zh`、`NG→ng`），预计算对称替换代价矩阵（`zh/z=0.25`、`ch/c=0.25`、`sh/s=0.25`、`n/l=0.4`、`in/ing=0.25`、`en/eng=0.25`、`an/ang=0.25`、`f/h=0.5` 等），insert/delete=1.0 的加权 Levenshtein；短序列使用栈上缓冲避免分配；拼音音节切分为 initial+final token；`split_pinyin_stream` 贪心最长匹配（423 音节表在 `src/syllables.rs`）。
- `src/g2p.rs`：CMUdict 解析（126,006 个词条，去重后；strip 重音数字、忽略 `(2)` 变体）与规则回退 G2P（`Neovim → n e o v i m`）。
- `src/lexicon.rs`：JSONL 读取、特征派生、快照 `S2TPHP01`（8B magic + version + count + 每条的 id/kind/freq/source/target/拼音音节/源音素/目标音素；字符串 u32 长度 + UTF-8，音素为 u8 id）。
- `src/index.rs`：`ExactIndex`（Aho-Corasick 标准匹配，重叠扫描后过滤/排序）；`PhoneticIndex`（ZhToEn 源音节 bigram 倒排、目标 phone bigram 与粗粒度 7 类 phone-class bigram 倒排；EnNear 的 source/target 小写化后的 SymSpell d=1 删除哈希、字符 trigram、prefix2 倒排）；通用 `BkTree<T>`（BTreeMap 子节点、量化距离）。
- `src/pipeline.rs`：`correct_text(index, cfg, text, mode)`，`mode ∈ {exact, fuzzy, hybrid}`。
- `src/bench.rs`：查询延迟统计、召回结构对比、BK-tree 度量实验。

### 2.2 精确路径

1. Aho-Corasick 扫描所有 source（含 exact/zh_to_en/en_near 的 source 字面量），得到全部重叠匹配。
2. 过滤：`source == target` 跳过；`source` 字素数 ≤1 永不自动应用；ASCII 首/尾为 `[A-Za-z0-9._+#-]` 时要求外部相邻字符不是同类（完整标识符边界）；deny 列表优先；简化保护上下文（URL 含 `://` 或 `www.`；path 含 `/`/`\`；parameter 以 `-` 开头或行含 ` -- ` 或 `key=`；command 行首 `$ ` / `# `；secret `sk-`/`ghp_`/`api_key`）。
3. 排序：`start asc → end desc（最长优先）→ rule_id asc`；交叉冲突跳过（`start < last_end`）。
4. 与现有 s2t-memory 的差异：使用 Aho-Corasick（现有为逐规则 `match_indices` 线性扫描）；保护上下文为简化近似；字素数用 `chars().count()` 近似（未使用 unicode-segmentation）。**两者均不是生产实现。**

### 2.3 模糊路径与混合决策

- **中文窗口**：对每个 CJK 连续段预计算每字无声调拼音与音节音素；对长度 2..=5 字符的滑动窗口（`max_span_chars=5`）：
  - 召回：源音节 bigram 倒排（每命中 bigram 计 4 票）+ 目标粗粒度 phone-class bigram 倒排（每命中计 1 票；每个 class-bigram postings 按步长最多抽样 8 条，控制 100k 规模查询开销）；按票数降序取前 `zh_candidate_cap=32` 个候选。
  - 排序：`pin_sim = syl_seq_sim(查询音节, 词条源音节)`，`cross_sim = phone_sim(查询拼音音素, 词条目标英文音素)`，`score = max(pin_sim, cross_sim)`，`rank = score + 0.02·ln(1+freq)/ln(1+max_freq)`；同 target 合并取最佳。
  - 决策：deny 过滤；allow 列表绕过阈值/margin；否则要求 `score ≥ 0.78` 且与次优不同 target 的 `margin ≥ 0.05`（分差不足视为歧义放弃）。
- **英文 token**：对 `[A-Za-z0-9_-]+` 去首尾 `-` 后小写化；长度 <4（`min_en_len=4`）或纯数字跳过；SymSpell d=1 删除哈希 + trigram 倒排 top-16 合并候选；`sim = max(1 - lev(key, source)/maxlen, 1 - lev(key, target)/maxlen)`；阈值 `0.80`、margin `≥0.05`（长度 ≥8 时 margin 允许 ≥0.025）；保护上下文在 token 上检查。
- **重叠消解与输出**：exact 优先且不与 fuzzy 交叉；fuzzy 候选按 `rank desc → 更长 → start asc → entry` 贪心选取互不重叠区间；最终按 `start` 单遍拼接输出，**不对替换结果递归匹配**。`Correction` 返回 `output`、`matches`（含 path `exact|fuzzy_zh|fuzzy_en`、score、margin、字节范围）与 `skipped` 原因计数。
- 测试覆盖：精确边界/单字素/保护/最长匹配/不递归（`tests/poc.rs::exact_path_*`）；同音异字变体、歧义放弃、deny/allow（`fuzzy_zh_*`）；英文近形与短词禁止（`fuzzy_en_*`）；跨语言相似度与召回（`cross_lingual_*`）；混合多段（`hybrid_*`）；快照 roundtrip；BK-tree 度量实验；召回结构返回（`retrieval_methods_*`）。

---

## 3. 索引构建、快照大小、加载耗时与冷启动【实际运行已验证】

### 3.1 索引构建与快照文件大小

来源：`results/bench/build.{json,csv}`、`artifacts.json`；命令 `python3 benchmarks/run_bench.py ...`（3 轮中位数；内部 `total_ms` 不含 CMUdict 解析与进程启动；含 CMUdict 的 wall 另列）。

| 规模 | exact / zh_to_en / en_near | build total 中位数 (ms) | load lexicon (ms) | write snapshot (ms) | 索引大小 (bytes) | 索引大小 (MiB) | build 峰值 RSS (MiB) | 含 CMUdict 加载 wall 三轮 (ms) |
|---:|---|---:|---:|---:|---:|---:|---:|---|
| 100 | 20 / 40 / 40 | 0.536 | 0.281 | 0.219 | 7,025 | 0.0067 | 31.16 | 526.87* / 127.72 / 139.84 |
| 1,000 | 200 / 400 / 400 | 2.162 | 1.840 | 0.320 | 70,489 | 0.0672 | 31.67 | 140.83 / 132.46 / 146.02 |
| 10,000 | 2,000 / 4,000 / 4,000 | 19.234 | 17.747 | 1.360 | 725,816 | 0.6922 | 34.75 | 149.63 / 145.80 / 147.86 |
| 50,000 | 10,000 / 20,000 / 20,000 | 98.366 | 91.123 | 6.072 | 3,752,699 | 3.5789 | 54.72 | 230.70 / 229.56 / 229.31 |
| 100,000 | 20,000 / 40,000 / 40,000 | 193.924 | 180.364 | 12.516 | 7,533,702 | 7.1847 | 72.55 | 329.13 / 340.35 / 335.73 |

\* 第一轮 526.87 ms 为明显的首次运行/页面缓存冷启动离群值（当时 load 6.0），后两轮 127.7–139.8 ms；CMUdict 解析约 130 ms/进程，且 `build` 峰值 RSS 约 31 MiB（100–1000 条）主要来自这一步。对照实测（2026-12-20 18:28，`/usr/bin/time -l phoneme-poc build --lexicon benchmarks/data/lexicon-100.jsonl --out /tmp/... [--cmudict ...]`，各 3 次）：不带 `--cmudict` 峰值 RSS 恒为 **2,113,536 B（2.02 MiB）**，带 `--cmudict` 为 32,489,472 / 32,636,928 / 32,653,312 B（中位 **31.13 MiB**）；两者对 lexicon-100 产出的快照均为 7,025 B。查询时不加载 CMUdict。【实际运行已验证】

- 快照体积近似线性：100k 条 7.18 MiB，约为对应 JSONL 词表 9.3 MB 的 0.77 倍（decimal MB vs 字节数 7.53 MB / 9.3 MB）。【源码推断/由文件大小计算】
- 构建内部时间近似线性（1k→100k 约 90×，规模 100×）；快照只存预计算特征、不存倒排/自动机，所以写快照只占 5–6%。

### 3.2 加载耗时（进程内拆分，3 轮中位数）

来源：`results/bench/query_latency.json` 的 `load_meta`（`phoneme-poc bench` 内部计时；含 `default_space()` 64×64 代价矩阵初始化约 1 ms 计入 `phonetic_build_ms`）。

| 规模 | decode (ms) | AC build (ms) | phonetic build (ms) | `load_exact` (ms) | `load_hybrid` (ms) |
|---:|---:|---:|---:|---:|---:|
| 100 | 0.137 | 0.502 | 1.213 | 0.639 | 1.852 |
| 1,000 | 0.901 | 1.104 | 2.233 | 1.994 | 4.258 |
| 10,000 | 8.364 | 10.198 | 13.890 | 18.646 | 32.824 |
| 50,000 | 42.439 | 69.723 | 76.776 | 112.136 | 189.822 |
| 100,000 | 85.844 | 181.081 | 179.560 | 265.373 | 447.085 |

- 100k 时 decode（快照反序列化 + 音节 re-tokenize）85.8 ms，AC build 181.1 ms，phonetic build 179.6 ms（含 SymSpell d=1 删除哈希、音节/phone-class/trigram 倒排）；合计 `load_hybrid≈447 ms`。
- 若只走精确路径，仍要 decode + AC（265.4 ms@100k）；若未来把 AC 自动机或倒排表直接序列化/mmap 或懒加载，加载耗时有望显著下降，但**本次未实现也未验证**（【建议】【未验证】）。

### 3.3 冷启动（子进程 spawn + decode + 索引构建 + 单次 30 字样本查询）

来源：`results/bench/cold_start.{json,csv}`（每规模×模式 3 轮 ×10 spawn，wall 取每轮中位数再取 3 轮中位数；内部 load/query 取中位数）。

| 规模 | 模式 | 冷启动 wall 中位数 (ms) | wall P95 (ms) | 内部 load (ms) | decode (ms) | AC build (ms) | phonetic build (ms) | 样本 query (ms) |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 100 | exact | 4.305 | 7.877 | 0.617 | 0.123 | 0.494 | 0 | 0.001 |
| 100 | hybrid | 6.401 | 7.593 | 1.826 | 0.116 | 0.481 | 1.226 | 1.128 |
| 1,000 | exact | 5.683 | 7.946 | 2.023 | 0.880 | 1.153 | 0 | 0.002 |
| 1,000 | hybrid | 9.544 | 10.309 | 4.302 | 0.887 | 1.111 | 2.273 | 1.517 |
| 10,000 | exact | 23.358 | 28.287 | 18.832 | 8.459 | 10.289 | 0 | 0.005 |
| 10,000 | hybrid | 40.884 | 44.709 | 32.892 | 8.400 | 10.303 | 14.043 | 1.855 |
| 50,000 | exact | 121.991 | 134.501 | 112.276 | 42.370 | 69.701 | 0 | 0.006 |
| 50,000 | hybrid | 214.006 | 226.211 | 190.175 | 43.049 | 68.111 | 78.810 | 3.323 |
| 100,000 | exact | 276.696 | 309.620 | 260.804 | 85.118 | 174.401 | 0 | 0.008 |
| 100,000 | hybrid | 472.915 | 505.502 | 428.169 | 85.361 | 175.379 | 167.040 | 5.135 |

- 进程固定开销约 4–5 ms（与 §8 CLI 启动 `--version` 的 5 ms 一致）：100 条 exact 冷启动 wall 4.30 ms 中内部 load 仅 0.62 ms。
- **关键阈值**：50k exact 冷启动 P50 122 ms、P95 134.5 ms，已超过 100 ms 插件超时；100k exact P95 309.6 ms、hybrid P95 505.5 ms。10k hybrid P95 44.7 ms 仍在 100 ms 内，但接近 50 ms P95 目标（再叠加查询延迟）。
- 冷启动轮间原始值示例：100k hybrid 三轮 wall 中位 `472.92 / 496.54 / 472.72 ms`；100k exact `276.70 / 298.58 / 275.86 ms`。100k 轮次 load 约 5.0–6.0。

---

## 4. 单句纠错延迟与文本长度影响【实际运行已验证】

来源：`results/bench/query_latency.json`、`latency.csv`、`tables.md` §3。每查询每轮重复 5 次，3 轮取中位数；实际文本长度见 §1.2 与 CSV。下列为正文字符桶（10/30/100/200）与多句桶（multi，~170–190 字符）的延迟（ms）。**这是进程内引擎延迟，不含进程启动与索引加载；加上冷启动见 §9。**

### 4.1 精确匹配路径（`Mode::Exact`，对 `kind=exact` 查询）

| 规模 | 桶（实际中位字符） | P50 | P95 | P99 | 平均命中 |
|---:|---|---:|---:|---:|---:|
| 100 | 10 (12) / 30 (33) / 100 (102) / 200 (203) / multi (180) | 0.000 / 0.001 / 0.004 / 0.007 / 0.006 | 0.001 / 0.002 / 0.006 / 0.014 / 0.008 | 0.001 / 0.003 / 0.007 / 0.025 / 0.012 | 1.47 / 3.37 / 8.30 / 13.00 / 13.87 |
| 1,000 | 10 (12) / 30 (31) / 100 (103) / 200 (203) / multi (184) | 0.001 / 0.001 / 0.004 / 0.008 / 0.007 | 0.001 / 0.002 / 0.007 / 0.015 / 0.011 | 0.001 / 0.003 / 0.008 / 0.016 / 0.012 | 1.57 / 2.83 / 8.20 / 13.53 / 14.40 |
| 10,000 | 10 (12) / 30 (34) / 100 (103) / 200 (203) / multi (181) | 0.001 / 0.001 / 0.005 / 0.009 / 0.008 | 0.001 / 0.002 / 0.006 / 0.012 / 0.010 | 0.001 / 0.003 / 0.006 / 0.012 / 0.011 | 1.43 / 3.57 / 8.17 / 13.77 / 13.60 |
| 50,000 | 10 (12) / 30 (33) / 100 (103) / 200 (203) / multi (189) | 0.001 / 0.001 / 0.005 / 0.008 / 0.008 | 0.001 / 0.002 / 0.007 / 0.013 / 0.012 | 0.002 / 0.002 / 0.008 / 0.014 / 0.013 | 1.90 / 2.90 / 8.03 / 11.43 / 14.27 |
| 100,000 | 10 (12) / 30 (33) / 100 (102) / 200 (203) / multi (182) | 0.001 / 0.001 / 0.005 / 0.009 / 0.008 | 0.001 / 0.002 / 0.008 / 0.013 / 0.013 | 0.001 / 0.003 / 0.009 / 0.013 / 0.014 | 1.47 / 2.40 / 7.40 / 10.13 / 12.93 |

**解读**：exact 路径延迟由文本长度主导（AC 扫描 + 匹配过滤 + 输出拼接），在 100k 条/200 字符下 P95 13 µs，**不随词表规模显著增长**；multi 桶与 ~180 字符文本相当。100 条/200 字符 P95 14 µs 与 100k 条 13 µs 处于同一噪声量级。

### 4.2 模糊 / 音素召回路径（`Mode::Fuzzy`，对 `kind=fuzzy` 查询）

| 规模 | 桶（实际中位字符） | P50 | P95 | P99 | 平均命中 |
|---:|---|---:|---:|---:|---:|
| 100 | 10 (12) / 30 (33) / 100 (103) / 200 (201) / multi (171) | 0.043 / 0.316 / 0.789 / 3.510 / 1.741 | 0.737 / 1.170 / 3.334 / 7.043 / 5.624 | 0.796 / 1.347 / 4.283 / 9.267 / 5.732 | 1.30 / 2.77 / 6.37 / 12.13 / 11.67 |
| 1,000 | 10 (12) / 30 (32) / 100 (102) / 200 (202) / multi (188) | 0.231 / 0.641 / 2.349 / 3.823 / 3.631 | 1.117 / 1.936 / 6.130 / 9.437 / 5.316 | 1.284 / 2.683 / 7.444 / 10.481 / 5.441 | 1.37 / 2.73 / 6.93 / 11.13 / 11.27 |
| 10,000 | 10 (12) / 30 (33) / 100 (102) / 200 (202) / multi (183) | 0.111 / 0.640 / 2.397 / 5.009 / 4.713 | 1.008 / 2.632 / 6.151 / 9.955 / 9.064 | 1.226 / 3.323 / 6.652 / 10.827 / 9.273 | 1.23 / 2.70 / 7.13 / 11.80 / 9.93 |
| 50,000 | 10 (12) / 30 (33) / 100 (104) / 200 (202) / multi (182) | 0.184 / 0.758 / 3.950 / 3.943 / 6.130 | 2.456 / 4.137 / 10.499 / 13.857 / 13.565 | 3.421 / 5.004 / 11.269 / 16.245 / 14.825 | 1.37 / 2.60 / 7.27 / 10.10 / 11.00 |
| 100,000 | 10 (14) / 30 (33) / 100 (101) / 200 (204) / multi (174) | 0.252 / 1.659 / 3.998 / 5.713 / 7.639 | 1.728 / 6.380 / 8.997 / 21.527 / 20.807 | 2.164 / 9.468 / 14.890 / 29.151 / 21.820 | 1.03 / 2.83 / 5.13 / 10.70 / 10.27 |

**解读**：

- 文本长度影响显著：同一规模下 10 → 200 字符延迟约增长 5–10 倍（CJK 滑动窗口数量随长度线性增长；每个窗口需候选召回 + 打分）；multi 桶（~175 字）与 200 字符桶同量级。
- 词汇规模影响温和：200 字符 P95 从 100 条的 7.04 ms 增至 100k 条的 21.53 ms（约 3×，规模 1000×）；原因是（1）`zh_candidate_cap=32` 限制每窗口打分数，（2）class-bigram postings 抽样 8 条，以及（3）SymSpell/trigram 查询本身 sub-ms；但候选 postings 收集与排序仍随 N 增长。**该上限是召回率/延迟折衷，未在本实验评估召回损失（accuracy 由 F1 负责）【建议】【未验证】。**
- 100k/200 字符轮的 P95 原始值 `21.341 / 21.910 / 21.527 ms` 非常稳定；P99 为 29.15 ms，仍低于 50 ms。
- 模糊路径平均命中数随规模变化（如 200 字符桶 1k 为 11.13、100k 为 10.70），与合成查询中插入的变体 token 数量大致一致，但**不代表准确率**（例如部分命中可能是错误候选或漏检，需结合 F1 评估）。

### 4.3 混合路径（`Mode::Hybrid`，exact + fuzzy 查询混合）

| 规模 | 桶（实际中位字符） | P50 | P95 | P99 | 平均命中 |
|---:|---|---:|---:|---:|---:|
| 100 | 10 (12) / 30 (33) / 100 (102) / 200 (203) / multi (177) | 0.007 / 0.169 / 0.521 / 1.318 / 0.762 | 0.700 / 1.017 / 3.254 / 6.379 / 5.518 | 0.740 / 1.275 / 4.123 / 9.146 / 5.943 | 1.38 / 3.07 / 7.33 / 12.57 / 12.77 |
| 1,000 | 10 (12) / 30 (32) / 100 (102) / 200 (203) / multi (187) | 0.020 / 0.198 / 0.891 / 1.972 / 2.129 | 0.928 / 1.799 / 4.422 / 8.825 / 5.284 | 1.251 / 2.679 / 7.067 / 10.180 / 5.739 | 1.47 / 2.78 / 7.57 / 12.33 / 12.87 |
| 10,000 | 10 (12) / 30 (33) / 100 (103) / 200 (202) / multi (183) | 0.029 / 0.246 / 1.073 / 1.944 / 1.131 | 0.912 / 2.053 / 5.439 / 8.733 / 7.966 | 1.200 / 3.272 / 6.454 / 10.716 / 8.956 | 1.33 / 3.13 / 7.68 / 12.80 / 11.73 |
| 50,000 | 10 (12) / 30 (33) / 100 (103) / 200 (203) / multi (189) | 0.079 / 0.295 / 2.315 / 1.181 / 2.629 | 1.196 / 2.699 / 9.913 / 12.715 / 11.311 | 3.196 / 4.700 / 10.816 / 16.049 / 13.301 | 1.63 / 2.75 / 7.70 / 10.80 / 12.67 |
| 100,000 | 10 (13) / 30 (33) / 100 (102) / 200 (204) / multi (181) | 0.033 / 0.510 / 1.920 / 2.160 / 3.277 | 0.968 / 3.794 / 8.329 / 17.176 / 14.524 | 2.042 / 7.074 / 10.732 / 22.036 / 15.538 | 1.25 / 2.67 / 6.43 / 10.60 / 11.73 |

**解读**：hybrid 在混合 exact/fuzzy 查询上，因为 exact 文本命中后不会进入 CJK 窗口模糊扫描（整段或窗口被跳过），整体 P50/P95 低于纯 fuzzy 路径；最坏情况（全部为 fuzzy 文本）应参考 §4.2 的 fuzzy 表。100k/200 字符 hybrid P95 17.18 ms（P99 22.04 ms），仍在 50 ms 内。

---

## 5. 内存（峰值 RSS 与常驻 RSS）【实际运行已验证】

来源：`results/bench/memory.{json,csv}`、`s2t_rss.json`。峰值 RSS 来自 `/usr/bin/time -l`（3 轮中位数，MiB = bytes/1,048,576）；常驻 RSS 来自 `serve` 进程就绪后 `ps -o rss=`（3 轮 ×3 次采样中位数，MiB = KB/1024）。这些是**整个进程**的内存，包含快照条目、字符串、AC 自动机、倒排表、SymSpell 哈希表等。

| 规模 | 模式 | 峰值 RSS (MiB) | 常驻 RSS (MiB) |
|---:|---|---:|---:|
| 100 | exact / fuzzy / hybrid | 2.72 / 2.38 / 3.03 | 2.70 / 2.17 / 3.14 |
| 1,000 | exact / fuzzy / hybrid | 3.73 / 3.59 / 4.50 | 3.72 / 3.23 / 4.17 |
| 10,000 | exact / fuzzy / hybrid | 12.41 / 17.20 / 23.47 | 12.00 / 16.84 / 22.44 |
| 50,000 | exact / fuzzy / hybrid | 47.97 / 64.77 / 86.69 | 48.73 / 65.55 / 79.16 |
| 100,000 | exact / fuzzy / hybrid | 96.95 / 126.11 / 163.67 | 100.41 / 126.36 / 167.45 |

- 1k hybrid 峰值 4.50 MiB / 常驻 4.17 MiB，与现有 s2t-memory 在 1000 active 规则下 `correct` 的峰值 RSS **4.16 MiB**（`results/bench/s2t_rss.json`，3 次 4,292,608–4,702,208 B 中位数 4,358,144 B，load 6.35）同一量级；`s2t-memory --version` 峰值 2.03 MiB。
- 100k hybrid 峰值 163.67 MiB / 常驻 167.45 MiB（常驻略高于 `query` 进程峰值，因为 `serve` 是长驻进程且多一个查询缓冲；两者采样方式不同）。fuzzy 层在 100k 增加约 29–30 MiB（相对 exact 96.95 MiB）；AC 精确层与条目占剩余大部分。SymSpell 删除哈希与 trigram/phone-class 倒排的内存占比未单独拆分（【未验证】）。
- 构建 `build` 峰值 RSS：31.16 MiB（100）→ 72.55 MiB（100k，`build.json`）；其中 100 条带 `--cmudict` 31.13 MiB vs 不带 2.02 MiB（§3.1 对照实测），即固定 CMUdict 解析占约 29 MiB，不含运行时倒排表。查询进程不加载 CMUdict。

---

## 6. 英文近形召回结构对比【实际运行已验证】

来源：`results/bench/retrieval.{json,csv}`、`tables.md` §7；命令 `phoneme-poc retrieval-bench --index ... --samples 200 --symspell2-max-entries 10000`（每规模 3 轮中位数）。键为 EnNear 词条唯一规范化目标名（1k 规模 400 个键，100k 规模 40,000 个键）；查询为确定性 70% 1-edit / 30% 2-edit 变异（200 条；若变异后恰好等于其他键或原键则丢弃重采）。排名统一按实际 Levenshtein 距离取 top-5。

| 规模（键数） | 方法 | build ms | recall@1 | recall@5 | 平均候选数 | P50 ms | P95 ms |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1,000 (400) | symspell_d1 | 0.30 | 0.540 | 0.540 | 0.8 | 0.000 | 0.001 |
| | symspell_d2 | 3.85 | 0.850 | 0.895 | 1.4 | 0.007 | 0.019 |
| | trigram_inverted | 0.09 | 0.910 | 0.965 | 21.1 | 0.004 | 0.010 |
| | prefix2_index | 0.01 | 0.700 | 0.715 | 6.1 | 0.001 | 0.003 |
| | bktree_levenshtein | 0.25 | 0.850 | 0.895 | 1.1 | 0.027 | 0.034 |
| 10,000 (4,000) | symspell_d1 | 3.16 | 0.505 | 0.510 | 0.8 | 0.001 | 0.001 |
| | symspell_d2 | 50.45 | 0.830 | 0.900 | 2.9 | 0.011 | 0.021 |
| | trigram_inverted | 0.74 | 0.880 | 0.905 | 227.4 | 0.018 | 0.031 |
| | prefix2_index | 0.06 | 0.635 | 0.680 | 55.0 | 0.009 | 0.026 |
| | bktree_levenshtein | 3.45 | 0.830 | 0.900 | 1.5 | 0.210 | 0.273 |
| 50,000 (20,000) | symspell_d1 | 19.61 | 0.495 | 0.500 | 0.8 | 0.001 | 0.001 |
| | symspell_d2 | skipped（键数 > 10,000 上限） | — | — | — | — | — |
| | trigram_inverted | 3.37 | 0.845 | 0.905 | 1407.2 | 0.075 | 0.158 |
| | prefix2_index | 0.38 | 0.660 | 0.715 | 279.8 | 0.054 | 0.144 |
| | bktree_levenshtein | 24.67 | 0.815 | 0.885 | 1.3 | 0.973 | 1.389 |
| 100,000 (40,000) | symspell_d1 | 42.84 | 0.510 | 0.525 | 0.8 | 0.001 | 0.002 |
| | symspell_d2 | skipped（键数 > 10,000 上限） | — | — | — | — | — |
| | trigram_inverted | 7.32 | 0.830 | 0.895 | 2938.3 | 0.150 | 0.326 |
| | prefix2_index | 0.73 | 0.680 | 0.745 | 584.0 | 0.111 | 0.297 |
| | bktree_levenshtein | 55.03 | 0.810 | 0.880 | 1.5 | 1.831 | 2.708 |

**解读与边界**：

- **SymSpell d=1**：建索引与查询极快、候选极少（<1 个/查询），但只覆盖 ≤1 编辑；30% 的 2-edit 查询直接召回不到，因此 recall@1 约 0.50 是结构性上限（不是实现错误）。d=2 将 recall@5 提升到 0.895–0.900，但建索引增至 3.85 ms@400 键、50.45 ms@4,000 键（d=2 删除哈希数量约 O(L²)/词），50k/100k 键因内存/构建开销主动跳过（未测实际资源消耗【未验证】）。
- **Trigram 倒排**：建索引最便宜（7.32 ms@40k 键），recall@5 0.895–0.965，查询 P95 即使 100k 键也只有 0.326 ms；代价是候选数随规模增长到 2,938（top-32 截断后才算编辑距离），大词表上应结合候选截断/分桶。
- **Prefix2 索引**：建索引最便宜但召回明显不足（recall@5 0.645–0.745），只适合前缀保留错误或作为辅助过滤，不适合单用。
- **Levenshtein BK-tree（真度量）**：候选极少（~1–2）、recall@5 0.880–0.900，但查询延迟随键数增长明显（P95 0.034 ms@400 → 2.708 ms@40k，约 80×），建树 55 ms@40k；在 100k 级别比 trigram 慢约 8×（P95）。适合小/中词表且距离确为度量时使用。
- **recall 未达 1.0 的原因**：合成目标名由相同音节块拼接，词典内存在大量距离 1–2 的近邻；top-5 排序在等距候选间可能把 ground truth 挤出（且 d=1 不覆盖 2-edit、prefix2 不覆盖前缀错误）。这是**结构对比**而非真实 ASR 准确率。
- **变体组合建议【建议】**：在线英文近形可采用 `SymSpell d=1 删除哈希 + trigram 倒排（top-K 截断）` 作为候选层，再按加权/Levenshtein 距离 + 先验排序；对 2-edit 需求可扩大 trigram 截断或使用 d=2 但需限制词表规模/按需构建。

---

## 7. BK-tree 非度量剪枝实验【实际运行已验证】

来源：`results/bench/bkcheck.json`（`phoneme-poc bkcheck`，3 轮输出完全一致 `deterministic_across_rounds=true`；单元/集成测试 `bk_tree_metric_experiment_demonstrates_unsafe_pruning` 亦断言）。

### 7.1 加权音素替换代价矩阵违反三角不等式

统一 64 音素表的替换代价为启发式（见 §2.1）。穷举全部有序三元组发现：

- **90 项有序违反**，对应 **45 组无序三音素组合**；例如：
  - `d(ch, c) = 0.25`，`d(c, s) = 0.50`，但 `d(ch, s) = 1.0 > 0.25 + 0.50 = 0.75`（`example_triangle_violations[0]`：`a=ch, b=c, c=s, d_ab=0.25, d_bc=0.50, d_ac=1.0, gap=0.25`）；
  - `d(n, l) = 0.40`，`d(l, r) = 0.40`，但 `d(n, r) = 1.0 > 0.80`。
- 原因：相似音素（zh/z、n/l 等）给了 <1 的代价，但某些两跳组合的直连代价仍为默认 1.0，且不同相似对并非按传递闭包/度量设计。**即使全部代价对称，也不满足三角不等式。**

### 7.2 加权 BK-tree 漏报 vs 单位 Levenshtein 零漏报

- 语料：27 个音素符号的全部长度 1 与长度 2 符号序列（27+729=756 条）；查询同一组 756 条序列；半径 `[0.3, 0.5, 0.8, 1.0, 1.2]`；对每条查询比较 BK-tree 结果集合与暴力计算 `phone_lev ≤ radius` 的结果集合。
- 结果：**3,780 次检查中 800 次不一致（21.16%）**，累计漏报 1,387 条候选（BK-tree 未产生假阳性，问题全在剪枝漏召回）。
- 具体最小反例（`weighted_phone_bktree.example_miss`）：
  - query `["l"]`，radius `0.5`；
  - 暴力检索返回 `[["n"], ["l"], ["r"]]`；
  - BK-tree 只返回 `[["n"], ["l"]]`，漏掉 `["r"]`（真实距离 `d(l,r)=0.40 ≤ 0.5`），仅访问 2 个节点即剪枝；
  - 机制：输入顺序使根为 `["n"]`；`["l"]` 经边 0.40 插入，`["r"]` 经边 `d(n,r)=1.0` 挂为根子节点；查询 `["l"]` 在根处 `d=0.40`，只搜索子边范围 `[0.40-0.5, 0.40+0.5] = [-0.10, 0.90]`，边 1.0 被剪掉——但 `d(l,r)=0.40`，三角不等式 `|d(l,n) - d(r,n)| ≤ d(l,r)` 前提不成立（`|0.4 - 1.0| = 0.6 > 0.4`）。
- 对照（同一 BK-tree 实现 + 单位 Levenshtein 距离，满足度量公理）：120 个 4–6 字符词，半径 1 和 2 共 **240 次检查 0 次不一致**；证明树实现本身正确，不一致完全来自非度量距离。
- 与 Agent E 的独立结论一致：`docs/research/asr-correction/09-rust-ecosystem.md` 第 338、340 行（以及第 486 行讨论）指出 `bk-tree 0.5.0` 源码要求 metric axioms，并实测了非度量 `WeightedFn` 的漏报反例；第 28 行表格亦总结“非度量加权距离会漏召回”【源码已验证】【实际运行已验证】。（行号以 2026-12-20 18:26 版本为准。）
- **建议**：加权拼音/音素编辑距离**不要**直接配 BK-tree 剪枝；本原型在线路径采用“倒排召回 + 全量加权打分”。若未来要用 BK-tree，必须先把距离函数证明/验证为度量（例如对代价矩阵做闭包或仅用单位代价 Levenshtein，并定义在字符/字素序列上）；即便满足度量，§6 显示 100k 级键数下 BK-tree 查询也慢于 trigram 倒排。

---

## 8. CLI 启动开销与现有 s2t-memory 基线对比【实际运行已验证】

### 8.1 进程启动开销（无数据库、无索引工作）

来源：`results/bench/cli_startup.{json,csv}`；每命令每轮 30 次 spawn，3 轮中位数（load 运行期间约 7–8）。

| 命令 | 中位数 (ms) | P50 (ms) | P95 (ms) |
|---|---:|---:|---:|
| `phoneme-poc --version` | 5.032 | 5.016 | 9.915 |
| `phoneme-poc --help` | 4.993 | 4.989 | 9.776 |
| `s2t-memory --version` | 4.982 | 4.976 | 9.510 |
| `s2t-memory --help` | 5.065 | 5.059 | 10.188 |

两者二进制大小不同（1.54 vs 3.49 MiB），但最小进程启动开销基本相同（~5 ms 中位，P95 ~10 ms）；该开销由 macOS 进程创建/动态链接/运行时初始化主导，是每次短进程 CLI 调用的固定底噪。

### 8.2 现有 s2t-memory release 基线（`scripts/bench_cli.py`，1000 active 规则等）

来源：`results/bench/s2t_baseline.{json,csv}`、`raw/s2t-baseline-r{1,2,3}.txt`。命令 `python3 scripts/bench_cli.py --bin target/release/s2t-memory --iterations 50 --timeout 0.5`（3 轮，每轮临时目录 + 隔离 `--data-dir`，未触碰默认库；load 各轮 6.99–11.77）。

| active rules | first_ms（中位） | P50 ms（3 轮中位） | P95 ms（3 轮中位） | max ms | timeout_rate | errors | P50 原始三轮 | P95 原始三轮 |
|---:|---:|---:|---:|---:|---:|---:|---|---|
| 0 | 4.484 | 4.411 | 6.652 | 9.525 | 0.0 | 0 | 4.411 / 4.049 / 4.501 | 6.652 / 8.377 / 6.459 |
| 100 | 4.599 | 4.368 | 6.097 | 8.288 | 0.0 | 0 | 4.203 / 4.425 / 4.368 | 6.006 / 6.097 / 6.261 |
| **1,000** | **5.575** | **4.878** | **6.796** | **10.533** | **0.0** | **0** | 4.878 / 4.531 / 4.988 | 6.796 / 6.125 / 8.256 |
| 10,000 | 9.999 | 9.615 | 12.438 | 13.797 | 0.0 | 0 | 9.615 / 9.572 / 9.874 | 12.438 / 12.594 / 11.905 |

- 同脚本附带：`learn`（1000 active + 5000 合成观察，schema 2 shadow）P50 **136.35 ms**、P95 **144.85 ms**、max 147.91 ms，errors 0；8 进程并发 learn 总耗时中位 **1085.70 ms**（raw 1085.70 / 1068.83 / 1135.58），failures 0、lock_errors 0。
- 说明：0 规则 P50 4.41 ms ≈ CLI 启动底噪 5 ms；1000 规则相对 0 规则只增加约 0.47 ms（P50）/0.14 ms（P95 中位），说明现有精确规则线性扫描在 1000 规则下开销很小；10k 规则增加到 P50 9.62 ms（+5.2 ms）、P95 12.44 ms，仍远低于 50 ms P95 目标与 100 ms 超时。
- 环境提示：脚本首轮 0 规则 P95 8.38 ms 高于其余轮 6.46–6.65 ms，是噪声例子；以 3 轮中位为准并保留原始值。

### 8.3 二进制与索引文件大小

来源：`results/bench/artifacts.json`（`ls -l`/SHA256，2026-12-20）。

| 产物 | 字节 | MiB | 说明 |
|---|---:|---:|---|
| `target/release/s2t-memory` | 3,657,120 | 3.488 | 现有产品 release（含 bundled SQLite、clap、serde、time 等） |
| `rust/phoneme-poc/target/release/phoneme-poc` | 1,613,376 | 1.539 | PoC release（含 `pinyin` 内嵌数据、aho-corasick、serde_json） |
| `rust/data/cmudict.dict` | 3,618,488 | 3.451 | 构建期 G2P 数据，运行时不需要；未嵌入二进制 |
| `index-100.bin` | 7,025 | 0.007 | `S2TPHP01` 快照 |
| `index-1000.bin` | 70,489 | 0.067 | 同上 |
| `index-10000.bin` | 725,816 | 0.692 | 同上 |
| `index-50000.bin` | 3,752,699 | 3.579 | 同上 |
| `index-100000.bin` | 7,533,702 | 7.185 | 同上 |

---

## 9. 性能预算评估（50 ms P95 目标 / 100 ms 插件超时）

目标回顾（AGENTS.md / 开发计划）：`correct` 端到端 **P95 ≤ 50 ms**（1000 active rules）；S2T.nvim 插件侧超时约 **100 ms**。以下为把 §3.3 冷启动与 §4 查询延迟相加的**保守估算**（分别取各自中位数/P95；并非同一分布上的联合 P95，真实组合分布未测【源码推断】）：

| 规模 | 路径 | 冷启动 wall 中位 (ms) | 冷启动 P95 (ms) | 进程内查询 P95 @100/200 字符 (ms) | 保守总计中位/ P95 估算 (ms) | 50 ms P95 目标 | 100 ms 超时 |
|---:|---|---:|---:|---|---:|---|---|
| 1,000 | exact | 5.68 | 7.95 | 0.007 / 0.015 | ~5.7 / ~7.9 | 通过 | 通过 |
| 1,000 | fuzzy | 9.54 (hybrid) | 10.31 | 6.13 / 9.44 | ~14–19 / ~20 | 通过 | 通过 |
| 1,000 | hybrid | 9.54 | 10.31 | 4.42 / 8.83 | ~14–18 / ~19 | 通过 | 通过 |
| 10,000 | exact | 23.36 | 28.29 | 0.006 / 0.012 | ~23.4 / ~28.3 | 通过 | 通过 |
| 10,000 | fuzzy | 40.88 (hybrid) | 44.71 | 6.15 / 9.96 | ~47–51 / ~55 | 边界/略超 | 通过（余量小） |
| 10,000 | hybrid | 40.88 | 44.71 | 5.44 / 8.73 | ~46–50 / ~53 | 边界/略超 | 通过（余量小） |
| 50,000 | exact | 121.99 | 134.50 | 0.007 / 0.013 | ~122 / ~134 | 超 | **超** |
| 50,000 | hybrid | 214.01 | 226.21 | 9.91 / 12.72 | ~224–227 / ~239 | 超 | **超** |
| 100,000 | exact | 276.70 | 309.62 | 0.008 / 0.013 | ~277 / ~310 | 超 | **超** |
| 100,000 | hybrid | 472.92 | 505.50 | 8.33 / 17.18 | ~481–490 / ~523 | 超 | **超** |

**评估结论【实际运行已验证 + 源码推断】：**

1. **1,000 active 规则（当前 v1 目标规模）下，原型两条路径都满足 50 ms P95 与 100 ms 超时**：exact 总耗时 ~5–8 ms（甚至低于现有 s2t-memory 1000 规则 P95 6.80 ms 的同一量级）；hybrid 含模糊召回后 ~19 ms P95 估算，约为现有基线的 2.8×，但仍低于 50 ms 的一半。前提是 CLI 采用快照并只加载所需索引层（本次设计）。
2. **10,000 规则是边界**：hybrid/fuzzy 冷启动 P95 44.7 ms 已逼近 50 ms 目标，叠加查询延迟后估算 P95 ≈ 53–55 ms，超过 50 ms 目标但仍在 100 ms 插件超时内。exact 路径仍充裕（~28 ms P95）。
3. **≥50,000 规则时，当前“每进程反序列化快照 + 重建 AC/倒排”的设计无法满足 100 ms 超时**：50k exact 冷启动 P50 122 ms/P95 134.5 ms，100k hybrid P95 505.5 ms。即使只看精确路径，100k 也需要 decode 85 ms + AC build 181 ms。
4. **瓶颈是冷启动加载/重建而非查询**：进程内 100k 条、200 字符文本全部路径 P95 ≤ 21.6 ms（fuzzy，200 字符）且 exact ≤ 13 µs；50 ms 预算的问题只在 50k+ 的冷启动。若要支持 10k–100k 规则且保持短进程 CLI，需要从工程上消除或削减每进程重建成本，例如：
   - 仅序列化/加载必要结构（AC 自动机、分片索引、mmap 快照）或懒加载 phonetic 层（精确路径先服务，模糊层按需构建）——【建议】【未验证】；
   - 在插件侧常驻进程内缓存索引而非每次 spawn（与当前“无常驻进程/无 daemon”的 v1 约束冲突，需产品层面决策）——【建议】【未验证】；
   - 设定规则规模上限（例如 fuzzy 索引仅覆盖 top-N 高频/活跃规则，或 10k 以内）——【建议】；
   - 对 100k 规模的预测是 PoC 压力测试，现有 s2t-memory 目标为 1000 active rules，生产是否真的需要 50k+ 需要产品确认【建议】。
5. **内存预算**：1000 规则 hybrid 4.5 MiB 峰值/4.17 MiB 常驻，与现有 s2t-memory（4.16 MiB 峰值）相当，对插件环境友好；10k hybrid 23.5 MiB 尚可；100k hybrid 164–167 MiB 对按需启动的 CLI 偏高，若生产仅 1k–10k 规则则不是问题。精确路径 100k 97–100 MiB。
6. **推荐索引结构【建议】**：
   - 精确匹配：Aho-Corasick（多模式、单遍扫描）——查询延迟对规模不敏感；
   - 中文拼音召回：源音节 bigram 倒排 + 粗粒度 phone-class bigram 倒排（跨语言/近似），加权距离全量重排；不把加权距离配 BK-tree；
   - 英文近形召回：SymSpell d=1 删除哈希 + trigram 倒排 top-K 候选，Levenshtein/加权距离重排；若词表小（≤10k）且需 2-edit，可考虑 d=2 但注意建索引/内存；
   - 前缀索引仅作辅助；
   - 以快照 + 懒加载层解决加载成本（需要额外实现与验证）。
7. **风险**：
   - 启发式阈值与 `zh_candidate_cap=32`/class-bigram 抽样 8 是延迟折衷，可能降低召回（F1 补充中 fuzzy 平均命中仅 0.68/0.23 表明准确率需调优；准确率结论以 F1 实验为准）；
   - 拼音使用 `pinyin` 0.10.0 单字默认读音，无多音字/词组消歧；G2P 回退较粗糙；
   - 合成词表/查询的英文近邻密集，recall 曲线不能直接外推到真实 ASR 数据；
   - 加权编辑距离非度量（§7），若未来在其他模块引入 BK-tree 会静默漏报；
   - 共享主机噪声与单平台（仅 Apple M1 Pro / macOS arm64 实测，Linux/x86 未测【未验证】）。

---

## 10. F1 数据集补充测试【实际运行已验证】

来源：`results/bench/f1_supplement.json`；命令 `python3 benchmarks/run_f1_supplement.py`（2026-12-20 18:17，load before build `[9.12, 8.46, 8.49]`）；输入 `datasets/positives.jsonl`（F1）。

- 词典：150 条 `known_mapping` 映射（134 `zh_to_en` + 16 `en_near`）；快照 `benchmarks/data/indices/f1-known-index.bin` 大小 **10,377 B**；`build` 内部 `total_ms=0.7426 ms`（输入解析+派生+写快照；外层 wall 125.34 ms 含进程启动与 CMUdict 解析）。
- 查询：300 条 positive 句子；exact 150 条、fuzzy 150 条。3 轮 ×5 次/查询。

| 路径 | 桶（文本字符） | 查询数 | P50 (ms) | P95 (ms) | P99 (ms) | 平均命中 |
|---|---|---:|---:|---:|---:|---:|
| exact | 10 (≤15 字符) | 135 | 0.0005 | 0.0007 | 0.0008 | 1.00 |
| exact | 30 (16–40 字符) | 15 | 0.0005 | 0.0005 | 0.0005 | 1.00 |
| fuzzy | 10 | 119 | 0.6900 | 1.0495 | 1.2709 | 0.6807 |
| fuzzy | 30 | 31 | 0.3744 | 1.3000 | 1.4165 | 0.2258 |
| hybrid | 10 | 254 | 0.3990 | 0.9654 | 1.2364 | 0.8543 |
| hybrid | 30 | 46 | 0.3760 | 0.9103 | 1.3511 | 0.4783 |

**解读**：在更真实的 150 条公共技术术语映射上，延迟与 synthetic 小规模（使用 100–1000 条表）一致：exact 亚毫秒、fuzzy/hybrid P95 ~0.9–1.4 ms；exact 路径对 150 条已知映射句子平均命中恰为 1.00，说明精确/边界/保护过滤在 F1 正例文本上正常触发。fuzzy 路径平均命中低于 1（unseen 变体仅部分被 0.78/0.80 阈值与 margin 规则接受），**说明 PoC 的启发式阈值未针对准确率调优；本实验只报告延迟，不评价准确率**（见 F1 的 11/13 号文档）。

---

## 11. 方法与实现局限

1. **数据 synthetic**：主规模曲线基于随机音节/块组合词表，不是真实用户术语表或 ASR 错误分布；仅 F1 补充用了 100 个公共技术名的 150 条 known 映射。所有查询文本为程序生成（含 F1 的 synthetic 错误形式），不含真实转写/音频/个人文本。
2. **平台单一**：仅 Apple M1 Pro / macOS 24.6.0 arm64 / Rust 1.100.1 实测；Linux、x86_64、其他磁盘文件系统、冷缓存条件未测【未验证】。
3. **噪声**：见 §1.4；load 5–12，绝对值可能偏高 5–30%（尤其进程启动类），核心结论由轮间一致的方向性支撑；未在完全空闲主机复测（【未验证】）。`/usr/bin/time -l` 与 `ps` 的 RSS 口径/取整不同，峰值与常驻相差可正可负。
4. **索引加载路径**：当前快照不含 AC/倒排，每次进程加载都重建；这是实测冷启动成本的主要来源，未实现/验证 mmap、序列化自动机、分片或懒加载优化（【未验证】）。
5. **算法限制**：
   - 保护上下文为简化子集（path/url/parameter/command/secret 的近似字符串规则），不是生产安全实现，也未做系统对抗测试；
   - 保护检查基于空白/标点扩展 token，中文连续文本中若 path/URL 紧邻中文可能过度/不足保护；仅覆盖测试用例；
   - 拼音：`pinyin` crate 单字默认读音；未处理多音字/词组（如“银行”）、儿化、轻声；`split_pinyin_stream` 贪心最长匹配有切分歧义；
   - G2P：CMUdict 未收录词用粗略字母规则（例如 `Neovim → n e o v i m`），跨语言相似度仅用于 PoC 排序，未经真实 ASR 校准；
   - 加权编辑距离非度量，BK-tree 剪枝不安全（§7）；本原型在线路径不使用 BK-tree；
   - 召回截断（每窗口 top-32、class-bigram 抽样 8、trigram top-16）可能漏掉正确候选；本实验只测延迟，未量化召回损失；
   - 模糊路径遍历 CJK 滑动窗口 2..=5 字，长文本下延迟线性增长；未实现词典驱动的窗口剪枝/分词。
6. **测量方法**：进程内查询延迟来自预热后的单进程循环，不含文件系统冷缓存或进程启动；`build total_ms` 不含 CMUdict 解析；F1 补充词典构建/冷启动未单独多次测（只做了 3 轮 bench）。
7. **s2t-memory 基线**：`bench_cli.py` 的 synthetic 规则为中文源 `术语{i} → Term{i}`，与本文 synthetic 词表不同；比较仅用于量级对照，不是同数据的准确对比；RSS 仅测了 1000 active 规则 `correct`（未测 0/10k）。

---

## 12. 产物清单与复现

### 12.1 产物

- Rust PoC：`research/asr-correction/rust/phoneme-poc/`
  - `Cargo.toml`、`Cargo.lock`、`README.md`
  - `src/{lib,phones,syllables,g2p,lexicon,index,pipeline,bench,main}.rs`
  - `tests/poc.rs`
  - `data/cmudict.dict`、`data/CMUDICT_LICENSE`
- 基准与数据：
  - `research/asr-correction/benchmarks/{gen_lexicon.py,run_bench.py,run_f1_supplement.py,README.md}`
  - `research/asr-correction/benchmarks/data/{lexicon-*.jsonl,queries-*.jsonl,manifest.json,indices/*.bin,f1-*.jsonl}`
- 结果：
  - `research/asr-correction/results/bench/{environment,build,query_latency,cold_start,memory,cli_startup,s2t_baseline,s2t_rss,retrieval,bkcheck,f1_supplement,artifacts}.json`
  - 对应 `*.csv`（`build.csv`、`latency.csv`、`latency_summary.csv`、`cold_start.csv`、`memory.csv`、`cli_startup.csv`、`s2t_baseline.csv`、`retrieval.csv`）
  - `research/asr-correction/results/bench/raw/`（每轮/每次原始输出）
  - `research/asr-correction/results/bench/tables.md`、`run-bench.log`
- 文档：`docs/research/asr-correction/12-benchmark-results.md`（本文）
- 复现脚本段落：`research/asr-correction/reproduce.sh`（见该文件 bench 段落）

### 12.2 复现命令

```bash
# 1) 生成 synthetic 数据（确定性，种子 20261220）
cd research/asr-correction
python3 benchmarks/gen_lexicon.py --out-dir benchmarks/data --sizes 100 1000 10000 50000 100000

# 2) 构建并测试独立 Rust PoC（release）
(cd rust/phoneme-poc && cargo build --release && cargo test --release && cargo clippy --release --all-targets)

# 3) 全量基准（每指标 >=3 轮，记录每轮 load average）
(cd ../.. && cargo build --release --locked -p memory-cli --bin s2t-memory)
python3 benchmarks/run_bench.py --sizes 100 1000 10000 50000 100000 \
  --rounds 3 --iterations 5 --cold-samples 10 --startup-samples 30 \
  --retrieval-samples 200 --symspell2-max 10000 \
  --s2t-iterations 50 --s2t-timeout 0.5

# 4) 可选：F1 数据集补充检查（需要 datasets/positives.jsonl）
python3 benchmarks/run_f1_supplement.py

# 5) 仅重生成表格（复用已有结果 JSON）
python3 benchmarks/run_bench.py --sizes 100 1000 10000 50000 100000 --steps tables
```
