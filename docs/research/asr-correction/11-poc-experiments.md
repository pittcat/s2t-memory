# 实验 B/D：独立数据集与 Python PoC 准确率评测

- 调研日期：2026-12-20
- 负责人：Agent F1
- 代码与结果：`research/asr-correction/python/`、`research/asr-correction/datasets/`、`research/asr-correction/results/poc/`
- 复现：`bash research/asr-correction/reproduce.sh`（POC 段；F2 基准测试段单独合并）
- 证据等级：【源码已验证】【实际运行已验证】【源码推断】【未验证】【建议】

## 实验总览

本文件覆盖 **实验 B（独立数据集 + Python PoC 准确率评测）** 与 **实验 D（跨语言音素匹配、上下文辅助、7 种提供方式、§6.4 反例）**，给出设计、实现、实测结果与结论。其他实验由对应 agent 提供，本文件只做引用/对照：

| 实验/主题 | 负责人/文档 | 状态 |
|---|---|---|
| 当前 s2t-memory 架构审计（T01） | `01-current-architecture.md` | 由主 Agent 提供 |
| 开源全景（T10） | `02-open-source-landscape.md` | 由主 Agent 提供 |
| asr-hotword 源码与实跑（T02，实验 A 相关） | `03-asr-hotword-analysis.md` | 由 Agent A 提供 |
| Veery / dsh-voice-memory / Yap / ByeType（T03） | `04-veery-analysis.md`、`05-personal-memory-analysis.md` | 由 Agent B 提供 |
| 外部词典/输入法词库（T04） | `06-external-dictionaries.md` | 由 Agent C 提供 |
| CapsWriter / FunASR / TTS→ASR（T05，实验 E 相关） | `07-asr-native-hotwords.md` | 由 Agent D 提供 |
| 跨语言音素综合结论（T11） | `08-cross-language-phonetics.md` | 由主 Agent 汇总；本文件 §6.2 提供其实测依据 |
| Rust crate / 检索算法（T06） | `09-rust-ecosystem.md` | 由 Agent E 提供 |
| 许可证/数据集/MyVoiceTyping（T09） | `10-dataset-and-license.md` | 由 Agent G 提供 |
| Rust PoC + 规模性能（T08，实验 C） | `12-benchmark-results.md`、`research/asr-correction/rust/`、`results/bench/` | 由 Agent F2 提供；本文件不写入其目录 |
| **数据集 + Python PoC（T07，实验 B/D）** | **本文件**、`13-accuracy-and-failure-cases.md` | **已完成** |
| ASR 模型差异（真实模型对比） | 无 | **【未验证】本机离线 PoC 未运行真实 ASR 模型** |

**核心结论（均来自合成/构造测试集，实际运行已验证）：**
1. 当前 s2t-memory `exact` 精确规则在 `known_maps` 词典下对已知错误映射召回 1.000（known 切片）、unseen 切片召回 0.000、负例误纠正率 0.000；它能精确复现人工确认规则，但**不能泛化到未见错误形式**。真实 CLI 的 `analyze → learn → pending → approve → correct` 全流程在隔离目录实测跑通【实际运行已验证】。
2. 只给正确术语（`term_only`）时，纯拼音方法对中文谐音召回 0（没有中文形式可比较）；跨语言音素匹配 `cross_phoneme` 可达到中文谐音端到端召回 0.4144（Top-1 0.790），但负例误纠正率高达 0.360；混合方法 `hybrid_context` 在 `term_only` 下中文谐音召回 0.491、正例总召回 0.557、负例误纠正率 0.143。**只给术语能在部分情形召回中文谐音（尤其 Neovim：`hybrid_context/term_only` 在 7 条 Neovim 正例上全部纠正），但误纠正代价高，不能作为默认方案**【实际运行已验证】。
3. 增加一个中文别名（`term_alias`）后效果显著跃升：`pinyin_fuzzy` 中文谐音召回 0.8784（负例 FCR 0.013），`hybrid_context` 正例总召回 0.860（known 0.933 / unseen 0.787）、FCR 0.040、保护场景违规 0【实际运行已验证】。
4. 提供多个已知错误映射（`known_maps`）时最佳方法 `hybrid_context` 正例召回 0.883（known 1.000 / unseen 0.767）、Precision 0.982、F1 0.930、Top-1 0.987、Top-3/5 0.993、负例 FCR 0.010、保护违规 0、正负合并 F1 0.925【实际运行已验证】。**unseen 切片仍有约 23% 漏纠**，主要来自 ASCII 拼写/换位/替换错误与部分近音字替换。
5. 纯字符串模糊（`string_ratio` / `string_levenshtein`）在 `term_only` 下几乎无法召回中文谐音（0.000–0.047）；在 `known_maps` 下对已知错误接近 1.0，但 unseen 仅 0.307–0.507，且不实现保护规则时保护场景违规 7–50 条（标准 `hybrid` 实现了保护规则，违规为 0；当前 Rust `exact_cli` 仍有 1–2 条保护缺口）【实际运行已验证】。
6. 上下文辅助（`hybrid_context` vs `hybrid_no_context`）在四个词典模式下均**零正例损失**，分别增加 25/17/14/19 条正例纠正，并改善歧义场景上下文成功率（0.50→0.65 in `known_maps`）；负例伤害为 0–1 条/模式【实际运行已验证】。

---

## 1. 研究问题与范围

目标：在**离线、无网络、无 LLM** 的条件下，回答：
- 仅靠正确术语，能否纠正 ASR 输出的中文谐音/外文术语误识？
- 字符串模糊、拼音、跨语言音素、混合匹配各自的有效边界是什么？
- §6.1 的 7 种提供方式哪些真实有效、效果多少？
- 保护规则、歧义拒绝、阈值/分差如何影响误纠正率？
- 跨语言音素匹配的工程可行性（CMUdict 覆盖、回退 G2P、声调、多音字、缩写、自定义发音词典）？

不在本实验范围：修改产品业务代码；真实 ASR 解码器热词注入实测（见 §6 模式 6）；真实语音/转写数据评测；Rust 实现与规模性能（F2）。

## 2. 数据集设计与生成

数据集位于 `research/asr-correction/datasets/`，详细说明见其 `README.md`。

| 切片 | 数量 | 说明 |
|---|---|---|
| 术语 | 100 | 公开开源项目/技术名，9 个领域，带 `source` URL 与 `provenance: public` |
| 正例 known_mapping | 150 | 错误形式在训练/词典侧（alias ∪ known_error_maps）；含 prompt 的 11 个示意映射，均为 `prompt_example: true` |
| 正例 unseen | 150 | 错误形式不在词典侧：88 条 `phoneme_generated`（Confused_Chinese 同音/近音字替换）+ 62 条 `manual_constructed`（ASCII 空格/大小写/删字/换位/替换） |
| 负例 | 300 | 80 中文同音词/普通句 + 80 英文混淆词（Cloud/Claude、Google Cloud、Cloud Native、Google/Go、rust/swift 等）+ 70 无关句 + 70 其他技术名/规范术语提及 |
| 歧义 | 50 | 10 组术语对 × (3 中性 abstain + 2 上下文可判定 correct) |
| 保护 | 50 | path 10、url 8、command 10、parameter 8、secret 8、code 6 |
| 验证集 | 300 | 120 正例（60 known+60 unseen）+ 120 负例 + 40 歧义 + 20 保护；句子/unseen 形式与测试集不重叠 |

**生成与防泄漏**（`build_datasets.py` 强制断言，`splits.json` 记录）【实际运行已验证】：
- 词典侧（`terms.json`）只包含术语、alias、known_error_maps、personal_confirmed_maps 与上下文关键词；unseen 测试形式不写入 `terms.json`。
- `lexicon.jsonl`（供 F2）只含 100 个正确术语及其发音，不含别名/错误映射/上下文关键词。
- 测试集 known 形式 ⊆ 词典侧；unseen 形式 ∉ 词典侧；验证集 unseen 形式与测试集不相交；验证文本与测试文本不相交；负例不含词典侧形式（保护切片除外，故意包含）；歧义形式不在词典侧。
- **所有错误形式、句子、负例、歧义与保护场景均为合成/构造数据，不是真实 ASR 统计**；prompt 中的“牛维姆/纽维姆/尼奥维姆/牛威姆/Neo Vim/克劳德/扣得克斯/听马克思/get hub/type script/杰金斯”仅作为示意示例收录并明确标注。

**局限**【源码推断】：合成数据主要衡量方法相对差异与失效模式，绝对指标不能外推到真实用户；长音译（如 OpenTelemetry、PostgreSQL）和部分不常见术语的中文近似音译人为性较强；真实 ASR 错误分布（模型、口音、中英混说）未验证。

## 3. 方法与实现

实现位于 `research/asr-correction/python/s2t_poc/`，统一接口 `correct(text, method=..., mode=..., min_score=..., min_margin=...) -> list[Applied]`，评测入口 `python -m s2t_poc.evaluate`。方法列表：

| 方法 | 实现要点 | 是否带保护/守卫 |
|---|---|---|
| `noop` | 不修改 | — |
| `exact_cli` | 构建 debug 二进制；在每个 mode 的独立临时 `--data-dir` 中 `memory init` + 对每个规则 `memory add --state active`，再调用真实 `s2t-memory correct`（8 线程并发，只读） | 产品自带（移植前真实边界启发式） |
| `string_ratio` | RapidFuzz `fuzz.ratio`（区分大小写）对可见形式取 max | 无 |
| `string_levenshtein` | RapidFuzz `Levenshtein.normalized_similarity`（区分大小写） | 无 |
| `pinyin_strict` | pypinyin `Style.NORMAL`（无声调）拼音字符串 RapidFuzz ratio；仅比较中文形式 | 无 |
| `pinyin_fuzzy` | 无声调 + 模糊声母/韵母归一化：`zh→z, ch→c, sh→s, n→l, f→h, r→l, b→p, g→k, d→t`；韵母 `ang→an, eng→en, ing→in, iang→ian, uang→uan`（来源：Confused_Chinese README 公开混淆表 + 常见汉语模糊音表） | 无 |
| `cross_phoneme` | 中文 pinyin→共享音素；英文 CMUdict/回退 G2P→共享音素；加权编辑距离；C 级无权重 Levenshtein top-10 级联加速 | 无 |
| `hybrid_no_context` | 词典精确映射（oracle）+ 混合分（pinyin/phoneme/fuzzy 加权，按可用分量归一化）+ 路径/URL/命令/参数/密钥/代码围栏保护 + 短语黑名单 + 普通英文词/中文停用词/短词保护/长度惩罚 | 是（无上下文加权/门控） |
| `hybrid_context` | `hybrid_no_context` + 上下文关键词加权 + 普通英文词语境门控 + 小写/大小写差异需上下文支持 | 是 |

### 3.1 候选生成与选择
- CJK 连续串枚举 2–10 字子串；ASCII 生成单词与最多 3 个相邻 token（单空格分隔）组合；补充紧邻 CJK+ASCII 混合候选（如 叉特GPT、麦SQL、麦克OS）。
- 跳过与规范术语名完全相同的 span；ASCII 大小写仅差异默认不改写（除非为词典形式，或 `hybrid_context` 有上下文支持）。
- 保护检测 `protection.py` 逐条移植 `crates/memory-core/src/boundary.rs` 的 `looks_like_path/url/parameter/command/secret` 及 token/line 语义；额外扩展多行代码围栏和行内 `$` 提示符（文档标注为相对当前 Rust 实现的改进）。
- `hybrid` 额外拒绝：包含常见中文停用词（如 配置/文件/路径/目录/命令/日志/处理/打开/查看 等）的 CJK 候选；以英文功能词开头/结尾的多词 ASCII 候选；仅包含在规范术语内部的小 span（如 `Google Cloud` 中的 `Google`）；目标术语无中文词典形式时的 2 字 CJK 候选附加 0.10 短词惩罚；超过目标最长中文形式长度按 0.06/字惩罚。
- 重叠选择：加权区间调度；精确词典匹配权重 `100 + score×len`；模糊候选权重 `score + 0.02×len`。若精确子串匹配被更长的、分数 ≥ exact − 0.03 且不同目标的已接受 span 包含，则丢弃精确子串（避免“尼奥威姆”被“威姆→Vim”截断、“给特哈布”被拆成“Git+哈布”）。对包含且分数接近的模糊子 span 也做同样抑制。

### 3.2 拼音与跨语言音素设计（详见 §6.2）
- 声调：**忽略**（`Style.NORMAL`）；设计理由是兼容 ASR 声调误识并匹配 Confused_Chinese 的无声调混淆表。
- 英文 G2P：本地 `cmudict.dict`（commit `74790861f652b15e4ac49015a90074ad62a27690`）+ 回退规则（digraph、软 c/g、哑音 e、韵母表）+ 字母名读法（缩写/纯辅音 token）+ CamelCase/标点拆词（如 TypeScript→Type+Script、Node.js→Node+js）。
- 共享音素：ARPAbet 去重音并拆分双元音（OW→o+u、EY→e+i、AO→a+o、AY→a+i、AW→a+o、OY→o+i）；拼音声母/韵母拆为音素（iu→i+o+u、wei→w+e+i、iu 等）。声母 q→ch、x→sh（近似）。
- 加权编辑距离：插入/删除 0.8；元音-元音替换 0.45；模糊辅音对 0.35（b/p、d/t、g/k、z/s、zh/sh、ch/sh、j/zh、n/ng、n/l、l/r、f/h、v/w、th/s、dh/z 等）；其余替换 0.9；相似度 `max(0,1 - dist/max(len))`。
- 多读法：CMUdict 交替项按词部分拼接包含（例如 Jenkins 两种读音）；**拼音主流程只用 pypinyin 短语感知默认读音，未展开多音字全组合**【源码已验证】。
- 级联加速：先用 C 级无权重 Levenshtein（音素编码为私有区单字符）筛 top-10 术语再做加权 DP。该级联对所有方法一致，但会近似 Top-5 排序（未做逐案全量等价性验证）【源码推断】。

### 3.3 阈值与调参
- 每个 `(method, mode)` 在 `validation.jsonl` 的 120 正例 + 120 负例上做两轮坐标搜索：`min_score ∈ {0.25, 0.30, …, 0.95}`，`min_margin ∈ {0, 0.03, 0.05, 0.08, 0.12, 0.16, 0.20, 0.30}`；以 validation F1 最大、tp 次优、fp 更少选择；若 validation 无任何正确纠正则回退 `(0.75, 0.10)` 并标记 `fallback_used`。测试集只用于报告指标与敏感性曲线，不参与调参【实际运行已验证】。
- 指标定义：正例 Recall = 输出完全等于 `expected_text` 的比例；正例 Precision = 完全正确 / 发生修改；Top-1 Accuracy / Top-3 Recall / Top-5 Recall 基于 gold 错误 span 对 100 个术语的排序（`rank_terms`，纯方法为原始打分，`hybrid_context` 带上下文加权）；负例 False Correction Rate = 被修改的负例比例；Abstention Rate = 未修改比例；保护违规 = 保护切片中被修改条数；Combined F1 合并 300 正例 + 300 负例（负例任何修改计 FP，正例错误修改计 FP）。
- 评估环境：Apple M1 Pro / macOS 15.7.3 / Python 3.12.13 / pypinyin 0.55.0 / rapidfuzz 4.0.1 / Rust 1.100.1；完整评测 157.7 秒（`environment.json`）。`hybrid_context` 各模式平均决策 2.2–3.5 ms/case（debug 纯 Python，含候选打分）；真实 CLI 平均 2.1–5.7 ms/次（含进程启动；`known_maps` 401 条规则）。

## 4. 实验结果

完整数据见 `results/poc/results.json`、`summary.md`、`threshold_sensitivity.md`。核心结果（测试集 300 正例：known 150 + unseen 150；负例 300；歧义 50；保护 50）：

| 方法/mode | known recall | unseen recall | 正例 Precision | 正例 F1 | Top-1 / Top-3 / Top-5 | 负例 FCR | 保护违规 | Combined F1 |
|---|---:|---:|---:|---:|---|---:|---:|---:|
| `noop`（任意） | 0.000 | 0.000 | 0.000 | 0.000 | 0 / 0 / 0 | 0.000 | 0 | 0.000 |
| `exact_cli/term_only` | 0.000 | 0.000 | 0.000 | 0.000 | 0 / 0 / 0 | 0.000 | 0 | 0.000 |
| `exact_cli/term_alias` | 0.667 | 0.000 | 0.935 | 0.491 | 0.333 / 0.333 / 0.333 | 0.000 | 1 | 0.491 |
| `exact_cli/known_maps` | 1.000 | 0.000 | 0.968 | 0.659 | 0.500 / 0.500 / 0.500 | 0.000 | 2 | 0.659 |
| `exact_cli/personal_memory` | 0.320 | 0.000 | 0.960 | 0.274 | 0.160 / 0.160 / 0.160 | 0.000 | 1 | 0.274 |
| `string_ratio/term_only` | 0.033 | 0.240 | 0.820 | 0.234 | 0.257 / 0.283 / 0.283 | 0.077 | 7 | 0.220 |
| `string_ratio/term_alias` | 0.760 | 0.373 | 0.749 | 0.645 | 0.903 / 0.953 / 0.963 | 0.133 | 47 | 0.600 |
| `string_ratio/known_maps` | 0.987 | 0.307 | 0.840 | 0.731 | 0.943 / 0.980 / 0.990 | 0.063 | 50 | 0.706 |
| `string_levenshtein/term_alias` | 0.827 | 0.453 | 0.906 | 0.750 | 0.940 / 0.970 / 0.970 | 0.057 | 47 | 0.726 |
| `string_levenshtein/known_maps` | 1.000 | 0.507 | 0.922 | 0.829 | 0.960 / 0.990 / 0.990 | 0.083 | 50 | 0.793 |
| `pinyin_strict/term_only` | 0.000 | 0.000 | 0.000 | 0.000 | 0 / 0 / 0 | 0.000 | 0 | 0.000 |
| `pinyin_strict/term_alias` | 0.827 | 0.493 | 0.975 | 0.787 | 0.723 / 0.733 / 0.737 | 0.003 | 41 | 0.786 |
| `pinyin_strict/known_maps` | 0.893 | 0.407 | 0.970 | 0.778 | 0.727 / 0.733 / 0.737 | 0.013 | 44 | 0.772 |
| `pinyin_fuzzy/term_alias` | 0.787 | 0.513 | 0.995 | 0.786 | 0.723 / 0.733 / 0.733 | 0.013 | 38 | 0.780 |
| `pinyin_fuzzy/known_maps` | 0.893 | 0.513 | 0.986 | 0.821 | 0.727 / 0.733 / 0.733 | 0.030 | 44 | 0.807 |
| `cross_phoneme/term_only` | 0.433 | 0.473 | 0.677 | 0.543 | 0.790 / 0.913 / 0.937 | 0.360 | 35 | 0.447 |
| `cross_phoneme/term_alias` | 0.900 | 0.700 | 0.960 | 0.873 | 0.953 / 0.987 / 0.990 | 0.183 | 50 | 0.793 |
| `cross_phoneme/known_maps` | 1.000 | 0.587 | 0.992 | 0.881 | 0.970 / 0.993 / 0.993 | 0.103 | 50 | 0.834 |
| `cross_phoneme/personal_memory` | 0.673 | 0.427 | 0.829 | 0.661 | 0.893 / 0.947 / 0.950 | 0.127 | 46 | 0.615 |
| `hybrid_no_context/term_only` | 0.440 | 0.507 | 0.686 | 0.560 | 0.813 / 0.913 / 0.937 | 0.143 | 0 | 0.516 |
| `hybrid_no_context/term_alias` | 0.907 | 0.700 | 0.956 | 0.873 | 0.977 / 0.987 / 0.990 | 0.037 | 0 | 0.856 |
| `hybrid_no_context/known_maps` | 1.000 | 0.673 | 0.965 | 0.896 | 0.987 / 0.993 / 0.993 | 0.010 | 0 | 0.892 |
| `hybrid_no_context/personal_memory` | 0.713 | 0.467 | 0.876 | 0.705 | 0.927 / 0.943 / 0.943 | 0.007 | 0 | 0.702 |
| `hybrid_context/term_only` | 0.500 | 0.613 | 0.746 | 0.637 | 0.840 / 0.920 / 0.937 | 0.143 | 0 | 0.589 |
| `hybrid_context/term_alias` | 0.933 | 0.787 | 0.970 | 0.912 | 0.977 / 0.987 / 0.990 | 0.040 | 0 | 0.893 |
| `hybrid_context/known_maps` | 1.000 | 0.767 | 0.982 | 0.930 | 0.987 / 0.993 / 0.993 | 0.010 | 0 | **0.925** |
| `hybrid_context/personal_memory` | 0.753 | 0.553 | 0.887 | 0.752 | 0.927 / 0.943 / 0.950 | 0.007 | 0 | 0.750 |

**关键观察**【实际运行已验证】：
- **精确匹配上限由词典决定**：`exact_cli/known_maps` 对 known 1.000、unseen 0.000；`hybrid_context/known_maps` 借助拼音/音素/模糊对 unseen 达到 0.767。
- **纯拼音方法只对存在中文形式的目标有效**：`term_only` 下全部指标为 0（`pinyin` 方法在 300 条正例上完全放弃）；一旦提供中文别名，`pinyin_strict/alias` 正例 F1 0.787、`pinyin_fuzzy/alias` 0.786，且负例 FCR 仅 0.003–0.013【实际运行已验证】。保护违规 38–44 说明纯算法基线必须叠加保护规则。
- **跨语言音素匹配本身可用但不稳健**：`cross_phoneme/term_only` Top-1 0.790 / Top-3 0.913，说明排序有效；但负例 FCR 0.360、保护违规 35，说明必须与阈值、分差、保护与上下文拒绝组合。`cross_phoneme` 对拉丁脚本 unseen（拼写/空格错误）只有 0.411（alias）到 0.333（known_maps），因为音素相同/相近的拼写变体较多、音素模型对拼写错误不敏感；字符串/混合方法在此更合适【实际运行已验证】。
- **混合方法兼顾两者**：`hybrid_context/known_maps` 正例 F1 0.930、负例 FCR 0.010、保护违规 0；`hybrid_context/term_alias` 正例 F1 0.912、FCR 0.040；`hybrid_context/term_only` 正例 F1 0.637、FCR 0.143【实际运行已验证】。
- **歧义切片**：`hybrid_context/known_maps` 中性歧义（30 条）abstain 0.567、误纠 0.433；上下文可判定（20 条）成功率 0.65、错纠 0.30、漏纠 0.05。歧义仍是最薄弱环节（见 §13 文档失败分析）。
- **保护切片**：纯基线（无保护）违规 7–50；`hybrid_*` 全部 0；真实 `exact_cli/known_maps` 违规 2/50（`TEST-PROT-049` 行内 `$` 提示符与 `TEST-PROT-050` 多行代码围栏），`term_alias` 1/50，`personal_memory` 1/50。即**当前 Rust 保护规则存在真实缺口**（见 13 文档 §6.4）【实际运行已验证】。
- **阈值敏感性**（`threshold_sensitivity.json`，固定调好的 margin）：`hybrid_context/known_maps` 在 `min_score=0.75/0.80/0.85` 时测试正例 F1 分别 0.918/0.930/0.897、负例 FCR 0.053/0.010/0.007（验证集选出 0.80/0.05）；`term_only` 在 0.55/0.65/0.75 时 F1 0.295/0.589/0.450、FCR 0.710/0.143/0.010——低阈值会引入大量误纠正，阈值与保护/上下文缺一不可【实际运行已验证】。

### 4.1 真实 CLI 验证
- 12 条抽样（含正例、负例、路径、命令、URL）全部返回协议字段 `v=1`、`not_ready=false`、`db_generation` 非空（`exact_cli_consistency.json`）。
- `learn_flow.json`（隔离临时目录，设置 `S2T_MEMORY_NOW`/`S2T_MEMORY_GENERATION`）：`analyze("用牛维姆写代码"→"用Neovim写代码")` 产生 1 个 candidate；`learn` 返回 `candidates: 1`；pending 规则 source=牛维姆 target=Neovim origin=learned；`approve` 后 revision 1→2 active；`correct` 输入“牛维姆”输出 “Neovim”，输入 unseen “纽维姆”保持不变。证明模式 4（个人确认记忆）与真实 CLI 规则语义一致【实际运行已验证】。

## 5. §6.1 七种提供方式验证

| 方式 | 是否实测 | 实测结果/说明 | 证据 |
|---|---|---|---|
| (1) 只提供正确术语 | **实测** | 最佳 `hybrid_context/term_only`：正例 F1 0.637、known 0.500 / unseen 0.613、负例 FCR 0.143；`pinyin_*` 0.000；`cross_phoneme` 正例 F1 0.543/FCR 0.360；`exact_cli` 0.000。**能有限召回中文谐音，但误纠正高** | 【实际运行已验证】 |
| (2) 术语 + 一个中文别名 | **实测** | `hybrid_context` 正例 F1 0.912、known 0.933 / unseen 0.787、FCR 0.040；`pinyin_fuzzy` 0.786/FCR 0.013；`string_levenshtein` 0.750/FCR 0.057。别名使拼音方法从 0 提升到中文谐音 0.8784，是**性价比最高的最小输入** | 【实际运行已验证】 |
| (3) 多个已知错误映射 | **实测** | `hybrid_context` 正例 F1 0.930、known 1.000 / unseen 0.767、FCR 0.010；`exact_cli` known 1.000/unseen 0.000。主要提升 known 覆盖，unseen 仍依赖音素/拼音泛化 | 【实际运行已验证】 |
| (4) 人工确认的个人记忆（s2t active/learn 后规则） | **实测（模拟）** | Python 侧用每术语 2 个 `personal_confirmed_maps`：`hybrid_context` 正例 F1 0.752、known 0.753 / unseen 0.553、FCR 0.007；真实 CLI 侧 200 条 active 规则：known 0.320 / unseen 0.000 / FCR 0.000。另实测 `analyze→learn→approve→correct` 全流程通过。个人记忆精确可靠但覆盖面取决于已确认规则数量，不自动泛化 | 【实际运行已验证】 |
| (5) 上下文辅助判断 | **实测** | 上下文关键词加权（specific +0.06、domain +0.02、上限 0.18）+ 短语黑名单 + 普通英文词语境门控。对比 `hybrid_no_context`：四个模式正例增益 25/17/14/19、损失 0/0/0/0；负例伤害 0/1/0/0；歧义上下文成功 0.50→0.65（known_maps）、0.45→0.50（term_only）、0.50→0.60（alias）、0.50→0.55（personal） | 【实际运行已验证】 |
| (6) ASR 识别阶段热词 | **未实测（离线文本 PoC 无法改解码）** | 原理：在 ASR 解码（如 WFST/CTC prefix beam search/注意力偏置）中注入术语词表或 n-gram 偏置，可在声学解码阶段偏向目标词，理论上从源头减少 OOV/谐音误识；限制：依赖 ASR 后端是否暴露热词接口、热词权重/规模敏感、可能把普通词误偏置为术语、对中英混说和未登录术语发音仍需词典/音素支持、无法纠正已输出文本的同音替换。相关源码与可行接口见 `03-asr-hotword-analysis.md`、`07-asr-native-hotwords.md`（由其他 agent 调研）；本文件不给出实验数字 | 【未验证】（原理为【源码推断】/【建议】） |
| (7) 识别完成后纠错（本 PoC） | **实测** | 即本文件全部指标；在 known_maps 最佳正例 F1 0.930/FCR 0.010，但依赖词典与保护/上下文规则，存在歧义与 unseen 漏纠 | 【实际运行已验证】 |

**结论**：真实有效且可直接落地的是 (2)/(3)/(4)/(5)/(7) 的组合；单独 (1) 误纠代价过高；单独 (4) 无泛化；(6) 需要真实 ASR 接口，当前未验证，不应把文本 PoC 数字冒充为热词效果。

## 6. 只给正确术语能否纠正中文谐音？

### 6.1 聚合数据
222 条测试正例的 corrupted 形式含 CJK 字符（known + unseen，来源为 known_mapping/phoneme_generated）。端到端召回（tuned thresholds）：

| 方法 | term_only | term_alias | known_maps | personal_memory |
|---|---:|---:|---:|---:|
| `exact_cli` | 0.000 | 0.4505 | 0.6036 | 0.1486 |
| `string_ratio` | 0.000 | 0.5495 | 0.6622 | 0.2027 |
| `string_levenshtein` | 0.000 | 0.7027 | 0.7883 | 0.2793 |
| `pinyin_strict` | 0.000 | 0.8919 | 0.8784 | 0.5991 |
| `pinyin_fuzzy` | 0.000 | 0.8784 | 0.9505 | 0.5676 |
| `cross_phoneme` | 0.4144 | 0.9369 | 0.9550 | 0.6036 |
| `hybrid_no_context` | 0.4369 | 0.9099 | 0.9459 | 0.6171 |
| `hybrid_context` | **0.4910** | **0.9414** | **0.9640** | **0.6622** |

【实际运行已验证】结论：
- **纯拼音 / 纯字符串在 term_only 下完全无法召回中文谐音**：没有中文形式作为拼音/编辑距离锚点（0.000–0.047）。
- **跨语言音素匹配能从英文术语名直接对齐中文音译**：`cross_phoneme/term_only` 端到端召回 0.4144（Top-1 0.790 / Top-5 0.937），但负例 FCR 0.360；它“能召回”却不可靠。
- **一旦有一个中文别名（term_alias）**，`pinyin_*` 中文谐音召回跃升至 0.8784–0.8919，且负例 FCR 0.003–0.013；跨语言音素 alias 0.9369。**一个别名比任何复杂音素算法都更划算**。

### 6.2 Neovim 专项探针（prompt 示例）
测试集中 Neovim 共 7 条正例（5 条 prompt 示意形式 + `neovim`/`扭维募` 两条 unseen）。`neovim_probe.json` 记录每种形式在 100 个术语中的排名、分数与是否纠正：

| 形式 | `cross_phoneme/term_only` | `hybrid_no_context/term_only` | `hybrid_context/term_only` | `hybrid_context/term_alias` | `hybrid_context/known_maps` |
|---|---|---|---|---|---|
| 牛维姆 | rank 1, 0.6444, 未纠正 | rank 1, 0.6444, 未纠正 | rank 1, 0.6644, **纠正** | rank 1, 1.02, 纠正 | rank 1, 1.02, 纠正 |
| 纽维姆 | rank 1, 0.6444, 未纠正 | rank 1, 0.6444, 未纠正 | rank 1, 0.7044, **纠正** | rank 1, 0.9933, 未纠正 | rank 1, 1.06, 纠正 |
| 尼奥维姆 | rank 1, 0.6444, 未纠正 | rank 1, 0.6444, 未纠正 | rank 1, 0.7044, **纠正** | rank 1, 0.8656, 未纠正 | rank 1, 1.06, 纠正 |
| 牛威姆 | rank 1, 0.6444, 未纠正 | rank 1, 0.6444, 未纠正 | rank 1, 0.6644, **纠正** | rank 1, 0.9533, 纠正 | rank 1, 1.02, 纠正 |
| Neo Vim | rank 1, 0.8214, 纠正 | rank 1, 0.8054, 纠正 | rank 1, 0.8254, 纠正 | rank 1, 0.8254, 纠正 | rank 1, 1.02, 纠正 |
| neovim (unseen) | rank 1, 1.0, 未纠正 | rank 1, 0.9487, 未纠正 | rank 1, 1.0087, **纠正** | rank 1, 1.0087, 纠正 | rank 1, 1.0087, 纠正 |
| 扭维募 (unseen) | rank 1, 0.6444, 未纠正 | rank 1, 0.6444, 未纠正 | rank 1, 0.7044, **纠正** | rank 1, 0.9267, 未纠正 | rank 1, 0.9267, 未纠正 |

Neovim 7 条正例端到端召回：`exact_cli` term_only 0 / alias 0.1429 / known_maps 0.7143；`pinyin_fuzzy` 0 / 0.5714 / 0.7143；`cross_phoneme` 0.1429 / 0.7143 / 0.8571；`hybrid_context` **1.000** / 0.5714 / 0.8571（term_only/alias/known_maps）。
【实际运行已验证】解读：
- **核心回答**：只给正确术语 `Neovim`，`cross_phoneme` 对 牛维姆/纽维姆/尼奥维姆/牛威姆 都把 Neovim 排在第 1（分数 0.6444），说明音素信号确实存在；但验证集调出的阈值/分差为 `(0.65, 0.08)`，这些分数略低于阈值而被放弃，且小写 `neovim` 在非上下文模式下因“大小写仅差异默认不改写”规则被跳过，因此纯 `cross_phoneme/term_only` 端到端只纠正 `Neo Vim` 1/7。`hybrid_context/term_only` 将分数为 0.6444–0.7044 的候选与上下文关键词加分（+0.02–0.06）结合，并把阈值调至 `(0.65, 0.03)`，使 7/7 Neovim 正例被纠正（包括 `牛威姆`→Neovim、小写 `neovim` 在编辑器上下文支持下的改写）。
- **但不能据此断言 term_only 通用可行**：7/7 是单个高区分度术语的特例；全量 `term_only` 中文谐音仅 0.4910，正例 F1 0.637，负例 FCR 0.143。若没有上下文/别名，降低阈值会让普通中文词与英文术语发生大量误匹配。
- **一个中文别名（`term_alias`）对 Neovim 召回为 0.5714（4/7）**，失败集中在 `纽维姆`、`尼奥威姆`、`扭维募`：这些形式都包含子串 `维姆`，而 Vim 的词典形式（alias 维姆）让 `维姆→Vim` 以更高归一化分获胜，导致输出被截断为 `纽Vim`/`尼奥Vim`/`扭Vim`（见 `failures.jsonl` 中 hybrid_context/term_alias 样例）；这也暴露了中文无空格场景下子串匹配与整词选择的核心难点。提供多条已知错误映射（`known_maps`）后 Neovim 召回 0.8571（6/7），仅 `扭维募` 仍被截断为 `扭Vim`。**建议实际产品同时支持别名学习、多错误映射与纠错后的个人规则沉淀（模式 4），并对中文 span 选择加入更强的整词/长度一致性约束**。

## 7. §6.2 跨语言音素匹配：设计与消融

### 7.1 组成与覆盖
`lexicon.jsonl` 记录的 CMUdict 覆盖（`manifest.json`）：50 个术语直接命中 CMUdict（50 个术语、163 条正例），13 个为 cmudict+回退/字母名混合（35 条正例），37 个完全依赖回退规则/字母名（102 条正例；其中 manifest 细分 30 fallback + 7 letter_names）。主要回退示例（实际输出）：
- `Neovim` → fallback phones `['n','e','o','v','i','m']`（规则未把 `eo` 读成 /i oʊ/，不完美）
- `Codex` → `['k','o','d','e','k','s']`（未读 /oʊ/ 与 /ɛ/ 弱化）
- `tmux` → `['t','m','u','k','s']`（字母 u 直接读 /u/，未读 /ʌ/）
- `Kubernetes` → `['k','u','b','er','n','e','t','e','s']`
- `PostgreSQL` → `Postgre` 回退 + `SQL` 字母名 (`s,k,y,u,e,l`)，混合来源

**缩写处理**：全大写 2–5 字母 token（VS/SQL/DB/JS/GPT/AI/OS）、纯辅音 token（npm、pnpm、fzf、jq、zsh、MCP）按字母名读法；`AI` 等不会误用 CMUdict 单词读音。混合术语按 CamelCase/标点拆词后逐部分解析（GitHub→Git+Hub、TypeScript→Type+Script、Node.js→Node+js、VS Code→VS+Code）。

### 7.2 多读法与多音字
- 英文：CMUdict 同一词多读音（如 Jenkins 有 /JH EH NG K AH N Z/ 与 /JH EH NG K IH N Z/）被纳入候选音素序列（最多保留 4 个交替）。
- 中文：pypinyin 使用短语感知默认读音（`lazy_pinyin`），**没有枚举多音字所有读音**；对别名/音译词通常单读音无影响，但对含多音字的普通词（如“行/重/长”）可能选错读音。**建议**：若未来扩展到普通中文词匹配，应增加多音字变体或发音词典【建议】。
- 声调忽略：`Style.NORMAL` 不保留声调；`pinyin_tone_ablation.json` 在 222 条 CJK 正例、alias-only 词典上对比：无声调 Top-1 0.9775、目标平均相似度 0.9742；保留声调（`Style.TONE3`）Top-1 0.9640、平均相似度 0.9366。说明本数据上忽略声调更好，但差异不大（构造数据的同音变体常为同调或近调）【实际运行已验证】。

### 7.3 消融（按 CMUdict 覆盖 / 脚本 / known-unseen）

| 配置 | Direct CMUdict | Mixed | Fallback/letters | CJK 形式 | Latin 形式 | Unseen |
|---|---:|---:|---:|---:|---:|---:|
| `cross_phoneme/term_only` | 0.5337 | 0.2000 | 0.4118 | 0.4144 | 0.5641 | 0.4733 |
| `cross_phoneme/term_alias` | 0.7791 | 0.6571 | 0.8824 | 0.9369 | 0.4103 | 0.7000 |
| `cross_phoneme/known_maps` | 0.7791 | 0.7143 | 0.8431 | 0.9550 | 0.3333 | 0.5867 |
| `hybrid_context/term_only` | 0.6196 | 0.3143 | 0.5392 | 0.4910 | 0.7436 | 0.6133 |
| `hybrid_context/known_maps` | 0.8773 | 0.8571 | 0.9020 | 0.9640 | 0.6538 | 0.7667 |

（数据来自 `phoneme_ablation.json`；测试集正例按术语发音桶/错误形式脚本分组。）

**结论**【实际运行已验证】：
- **term_only 下 CMUdict 直接命中的术语明显更好**：`cross_phoneme` direct 0.5337 vs fallback 0.4118 vs mixed 0.2000；`hybrid_context` direct 0.6196 vs fallback 0.5392 vs mixed 0.3143。未知术语的回退 G2P/字母名（尤其混合缩写如 PostgreSQL/MySQL/Node.js）显著拉低召回，**需要自定义发音词典**（至少补充未收录的高频技术术语，尤其是缩写读法与非标准读音）【建议】。
- **中文→英文方向靠拼音音素对齐有效**：一旦有中文别名（CJK 形式），`cross_phoneme/alias` CJK 召回 0.9369，`known_maps` 0.9550；英文术语名对中文音译（term_only）CJK 0.4144/0.4910，说明音素对比有信号但区分度不足（短词/音译长度差异/声调丢失）。
- **拉丁拼写错误不是音素匹配强项**：`cross_phoneme/known_maps` Latin unseen 仅 0.3333（alias 0.4103）；音素相同或相近的拼写变体无法靠发音区分，应该交给字符串模糊/编辑距离/键盘邻键规则。混合方法 `hybrid_context/known_maps` Latin unseen 0.6538 明显改善。
- **多读法/多音字与 G2P 精度是主要误差源**：如 Neovim/Codex/tmux fallback 音素不精确仍可凭首尾音素召回部分，但混合/缩写术语（MySQL、SQLite、Node.js、PostgreSQL、macOS、ChatGPT、OpenAI、PyTorch、DuckDB 等）在 term_only 下召回偏低。
- **自定义技术术语发音词典**：建议作为可配置层（用户/社区维护 JSON），收录 CMUdict 缺失术语与缩写读法；本 PoC 已通过 `lexicon.jsonl` 提供机器可读的 `pronunciations` 便于 F2/后续实现直接复用【建议】。

## 8. 上下文辅助实验（§6.1 方式 5）

设计（`matchers.py` / `context_experiment.json`）：
- 术语元数据中人工定义 `context_keywords_specific`（术语专属，如 Neovim: 插件/配置/lua/init.lua；Claude: 提示词/模型/AI/Anthropic；Cloudflare: DNS/加速/CDN/网站）与 `context_keywords_domain`（领域共享词）。
- 候选打分时：specific 命中每个 +0.06，domain 每个 +0.02，单候选上限 0.18；同一关键词只计一次；纯 ASCII 关键词按词边界匹配（避免 “AI” 命中 “mountain/air”）。
- 普通英文词（cloud/go/rust/swift/react/fish/bash/bun 等）改写到术语需要该术语的上下文关键词命中（除非是词典显式形式）。
- 短语黑名单（Google Cloud/Cloud Native/cloud computing/cloud provider/cloud storage/the cloud/go to/let's go）防止 cloud→Claude 等；以 `Google Cloud` 的 `Google` 子 span 不再改写；扩展多词候选不以英文功能词开头/结尾。

实测（`hybrid_no_context` → `hybrid_context`，同一数据划分，阈值各自在验证集重调）【实际运行已验证】：

| 模式 | 正例上下文增益 | 正例损失 | 负例守卫(no→ctx) | 负例伤害 | 歧义中性修复 | 歧义中性伤害 | 歧义上下文修复 | 歧义上下文破坏 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| term_only | 25 | 0 | 0 | 0 | 1 | 0 | 1 | 0 |
| term_alias | 17 | 0 | 0 | 1 | 0 | 0 | 3 | 1 |
| known_maps | 14 | 0 | 0 | 0 | 0 | 0 | 3 | 0 |
| personal_memory | 19 | 0 | 0 | 0 | 0 | 1 | 1 | 0 |

- 正例召回：term_only 0.473→0.557；term_alias 0.803→0.860；known_maps 0.837→0.883；personal_memory 0.590→0.653。
- 负例 FCR：term_alias 0.037→0.040（伤害 1 条）；term_only 0.143→0.143；known_maps/personal 0.010→0.010 / 0.007→0.007。
- 歧义中性 abstain 率：term_only 0.380→0.320（修复 1 条，少量下降）；known_maps 0.360→0.360；上下文成功率 known_maps 0.50→0.65。
- 例：`我给尼奥威姆...` 在 term_only 下因 Neovim 上下文关键词（插件/配置/lua）加分通过阈值；`Google Cloud` 中的 `cloud` 因短语黑名单与词边界关键词不再误改为 Claude。
- 注意：上下文对比中阈值也在验证集上分别重调，因此收益是“上下文打分 + 重调阈值”的联合效果，不应全部归因于关键词本身【源码推断】。

## 9. 失败与反例

完整的 113 条失败样例见 `results/poc/failures.jsonl` / `failures.md`，分类统计与原因分析见 `13-accuracy-and-failure-cases.md`。典型失败模式：
- **未见形式漏纠**：ASCII 删字/替换/换位（如 `Crsor`→Cursor、`intelli idea`→IntelliJ IDEA）在 `hybrid_context/known_maps` 未通过阈值/候选评分；`尾模`/`扭维募` 等近音字替换因分数未过阈值或被子串候选截断（详见 13 文档）。
- **中文歧义/部分替换**：`吉特特`→`Git特`（exact/alias 子串匹配）；`扭维募`→`扭Vim`（短子串高置信抢走 long span）；`加瓦特`→`Java特`；`克劳德弗`→`Claude弗`。
- **普通词/硬负例误纠**：`A cloud passed...`（纯基线及早期 hybrid 因 “AI” 命中 “mountain/air”；加入词边界与短语/上下文门控后 `hybrid_context/known_maps` 英文混淆负例 FCR 降到 0.000，但仍有中文 hard negative 误纠：该模式 hard_negative 70 条中 2 条，例如 `多科`→Docker）。
- **保护缺口**：当前 Rust `exact_cli` 在行内 `$` 提示符与多行代码围栏漏保护（`TEST-PROT-049/050`）；Python PoC 扩展检测后 `hybrid_*` 为 0。
- **歧义取舍**：neutral 歧义仍被 43.3% 误改（known_maps hybrid_context），主要是近似形式与词典别名/子串碰撞；上下文可判定 65% 成功。

## 10. ASR 模型差异（未验证）

- 本机离线 PoC 只处理**已识别文本**，没有运行真实 ASR 模型或解码器；不同 ASR（中文/英文/中英混合模型、是否支持热词、领域适配、口音）会产生不同的错误分布，因此本文件的指标不能代表任何真实 ASR 后的准确率【未验证】。
- 数据集中的中文音译错误是人工构造（Confused_Chinese 同音/近音替换）而非某模型真实输出；不同 ASR 对中文音译的倾向可能差异很大（例如偏向意译、字母缩写或英文原词）。
- 可复现的后续验证建议【建议】：在固定硬件上用 2–3 个真实 ASR（如 FunASR Paraformer/SenseVoice、Whisper 本地模型、CapsWriter 等，见 `03-asr-hotword-analysis.md`、`07-asr-native-hotwords.md`）对合成中文/中英混合语音或公开测试音进行转写，收集真实 before/after 对照，按本 PoC 的同一协议评测；同时区分“有热词 vs 无热词”和不同模型版本，单独记录。【未验证】

## 11. 结论与建议

1. **精确规则是基线而非答案**：当前 s2t-memory exact 在已知映射上 Precision 高、可解释、保护可靠（除行内 `$` 与多行代码围栏缺口），但 unseen 泛化几乎为零；应保留精确规则作为高置信层【实际运行已验证】。
2. **别名与个人确认映射是最便宜的准确率来源**：1 个中文别名把中文谐音召回从 0 提升到约 0.88–0.94（拼音/跨语言），且负例 FCR 低至 0.003–0.013；建议产品把用户纠正沉淀为别名/known error maps，并保持 active/learn 流程【实际运行已验证】。
3. **跨语言音素可作候选召回层，不宜单独决策**：`cross_phoneme/term_only` Top-3 0.913 但 FCR 0.360；应与中文拼音、字符串模糊、保护、阈值/分差、上下文组合成 hybrid；并补充技术术语自定义发音词典（CMUdict 未覆盖 37% 术语/混合缩写）【实际运行已验证/建议】。
4. **保护、短词/停用词/短语守卫是降低误纠正的关键**：无保护的纯基线在 50 条保护场景违规 7–50；hybrid 0 违规且 FCR 0.007–0.143；现有 Rust 保护应补上行内 `$` 提示符与多行代码围栏检测【实际运行已验证/建议】。
5. **上下文辅助有效但非万能**：四模式正例增益 14–25、损失 0、歧义上下文成功率最高 0.65；歧义 neutral 仍误纠 43%，需继续改进 margin/拒绝策略与中文分词/词边界【实际运行已验证】。
6. **ASR 解码热词（模式 6）无法由本 PoC 验证**：不要将文本纠错指标当作热词指标；建议后续接入真实 ASR 热词接口做 A/B（并记录模型版本/热词权重/解码参数）【未验证/建议】。

## 12. 复现与环境

```bash
bash research/asr-correction/reproduce.sh
# 或分步：
cd /Users/pittcat/Dev/lua/s2t-memory
cargo build --locked -p memory-cli --bin s2t-memory
uv venv /tmp/s2t-research/venvs/poc --python 3.12
uv pip install --python /tmp/s2t-research/venvs/poc/bin/python -r research/asr-correction/python/requirements.txt
cd research/asr-correction/python
PYTHONPATH=. /tmp/s2t-research/venvs/poc/bin/python -m s2t_poc.evaluate
PYTHONPATH=. /tmp/s2t-research/venvs/poc/bin/python scripts/analyze_phonemes.py
PYTHONPATH=. /tmp/s2t-research/venvs/poc/bin/python scripts/analyze_pinyin_tone.py
PYTHONPATH=. /tmp/s2t-research/venvs/poc/bin/python scripts/make_reports.py
```

- 环境：Apple M1 Pro / macOS 15.7.3 / Python 3.12.13 / pypinyin 0.55.0 / rapidfuzz 4.0.1 / Rust 1.100.1 / s2t-memory 0.1.0 (protocol 1, schema 2)。
- 完整评测耗时约 158 秒（含真实 CLI 4 模式 700 条调用与阈值敏感性）；`results/poc/environment.json` 记录。
- 所有结果文件由脚本生成；数据集校验和见 `datasets/manifest.json`。若设置 `S2T_POC_REBUILD_DATASETS=1`，需要本地 Confused_Chinese 数据。

## 13. 局限

- 合成/构造数据集与真实 ASR 错误分布存在差距；不能外推绝对准确率【未验证】。
- 声调忽略、多音字主读音、CMUdict 回退规则、音素级联 top-10 排序均为近似；拼音/音素相似度阈值在不同术语集上需要重新在验证集调参。
- 中文模型（跨语言音素）在 term_only 下的普通中文短词误匹配仍存在（负例 FCR 0.143）；保护规则依赖启发式，行内 `$` 与 fenced code 等边界需在产品中补强。
- 歧义场景的 neutral 误改率较高（最佳 43.3%），上下文成功 65%；真实场景需要更可靠的候选边界/分词与用户确认机制。
- 没有真实 ASR 模型、真实语音、真实用户文本与热词解码实验；ASR 模型差异、热词收益、跨领域迁移均未验证。
