# 02 · 开源全景综述

- 调研日期：2026-12-20
- 调研范围：任务指定的 18 个仓库 + 主动发现的仓库（`dsh-voice-personal`、`rime-ice`、`msp-dict`、`THUOCL`、`Handy`、`VoiceInk` 等）。
- 证据等级：【源码已验证】【实际运行已验证】【官方文档声明】【源码推断】【未验证】【建议】。
- 机器可读元数据：`research/asr-correction/results/landscape/repos-meta.json`；克隆 SHA：`research/asr-correction/results/clones.txt`。各重点项目的逐项分析见 `03`–`07`、`09`、`10` 号文档，本文只做横向综合。

## 1. 结论先行

1. **没有单一开源项目完整解决 s2t-memory 的需求。** 现有项目分别覆盖三块能力：① 基于音素/模糊的后处理热词（`asr-hotword`、`CapsWriter-Offline`、`FunASR`）；② 从用户修改中学习个人词表/风格（`dsh-voice-memory`、`dsh-voice-personal`、`Veery`、`Yap`、`ByeType`）；③ 词典数据与导入导出（`VocaMac`、输入法词库、`cmudict`、`pinyin-data`）。
2. **与 s2t-memory 定位最接近的是 `dsh-voice-memory` 与 `dsh-voice-personal`**：它们同样从最终文本/修改历史学习个人术语，但都没有 `s2t-memory` 的无损双向重建、事务证据/`revision`、`pending/active/paused/rejected/disabled` 状态机、`applied` 回退暂停、fail-open 协议与 S2T.nvim 集成；`dsh-voice-memory` 在实测中还暴露了润色阶段误归因、单字全局替换破坏中文词、无保护跨度等问题（`05-personal-memory-analysis.md`）。
3. **"只提供正确英文术语就能纠正中文谐音"在现有开源实现中不成立。** `asr-hotword`/CapsWriter 的中文按拼音声母/韵母/声调拆音素、英文按字母拆音素，不同语言（`zh` vs `en`）匹配代价恒为 1.0，没有跨语言发音匹配；必须显式配置中文别名（`Neovim | 牛维姆`）才有效（`03-asr-hotword-analysis.md` §10）。`Veery` 的 "phonetic matching" 只是英文去元音骨架，不含中文发音（`04-veery-analysis.md`）。唯一在源码中实现"中文误听→拉丁术语"的是 `dsh-voice-personal`：≥3 音节、整段拼音完全匹配、人工词库驱动，且作者因同音碰撞（160,454 个两字组合）明确删除了中文同音改写（`05-personal-memory-analysis.md` §6）。
4. **ASR 原生热词是另一条路线且因模型而异**：`FunASR` 的 SeACo-Paraformer 支持 CTC 词表偏置（`hotword_list` token 级）、`Fun-ASR-Nano` 把热词写入 LLM prompt、SenseVoice/Paraformer 不支持识别期热词；`CapsWriter-Offline` 的 `hot-server.txt` 走 SenseVoice/Fun-ASR-Nano 的 CTC Top-K 雷达，客户端则有音素 RAG + 正则 + 黑名单。原生热词不改变"现存 ASR 错误"的识别后纠错需求，但"由 s2t-memory 导出只读热词列表"是可行的桥接方向（`07-asr-native-hotwords.md`）。
5. **许可证上可直接复用的核心资源有限但够用**：`cmudict`（CMU 许可、约 13.5 万条 ARPAbet）、`pinyin-data`/`python-pinyin`（MIT，注意上游来源分层）、`THUOCL_IT`（MIT，约 1.6 万条中文 IT 词，需清洗）、`RapidFuzz`/`rapidfuzz-rs`（MIT/宽松双许可）。`VocaMac`（AGPL-3.0）、`espeak-ng`/`phonemizer`（GPL-3.0）、`rime-ice`（GPL-3.0）与 `MyVoiceTyping-Dataset`（无明确授权且 LFS 数据不可得）只能参考设计或不采用（`10-dataset-and-license.md`）。

## 2. 指定仓库元数据总表

数据来源：GitHub API（2026-12-20 查询）+ 本地浅克隆 `git rev-parse HEAD` + 仓库 LICENSE/元数据文件。Stars 仅作活跃度量级参考。

| 仓库 | Commit SHA（前 12 位） | 语言 | 许可证（代码） | Stars | 最近推送 | 角色 |
|---|---|---|---|---:|---|---|
| [HaujetZhao/asr-hotword](https://github.com/HaujetZhao/asr-hotword) | `7e282137e780` | Python | MIT | 86 | 2026-06-10 | 中文音素热词后处理库 |
| [HaujetZhao/CapsWriter-Offline](https://github.com/HaujetZhao/CapsWriter-Offline) | `84912d5218ee` | Python | MIT | 7,269 | 2026-09-14 | 离线语音输入客户端/服务端，内置热词三层 |
| [andyhcwang/veery](https://github.com/andyhcwang/veery) | `0d6b900b1e09` | Python | MIT | 6 | 2026-07-20 | macOS 听写应用（术语/学习/润色） |
| [woxiangjieyan/dsh-voice-memory](https://github.com/woxiangjieyan/dsh-voice-memory) | `4c887262e0a4` | JavaScript | MIT | 0 | 2026-11-27 | 从最终文本 Diff 学习个人纠错记忆 |
| [VocaHQ/vocamac](https://github.com/VocaHQ/vocamac) | `9c57d22a3b89` | Swift | AGPL-3.0 | 175 | 2026-12-20 | macOS 离线听写，用户词典导入导出 |
| [modelscope/FunASR](https://github.com/modelscope/FunASR) | `dcaf47aef68d` | Python | MIT（权重另有许可） | 21,346 | 2026-12-16 | ASR 工具包，原生热词/Contextual Biasing |
| [AkuchiS/yap](https://github.com/AkuchiS/yap) | `4b1626915de3` | Python | MIT | 81 | 2026-12-15 | 离线听写，clipboard diff 学习词表 |
| [devonmochi/byetype](https://github.com/devonmochi/byetype) | `0f725cf36a31` | TypeScript/Rust | MIT | 321 | 2026-12-16 | LLM 驱动的听写/Markdown 词典学习 |
| [botaruibo/MyVoiceTyping-Dataset](https://github.com/botaruibo/MyVoiceTyping-Dataset) | `7db5fa5dc996` | 数据 | NOASSERTION | 1 | 2026-07-16 | 语音输入修正数据集（授权不明） |
| [shibing624/pycorrector](https://github.com/shibing624/pycorrector) | `fc8aa56c3362` | Python | Apache-2.0 | 6,547 | 2026-07-25 | 中文文本纠错工具（音/形混淆集、模型） |
| [Macielyoung/Confused_Chinese](https://github.com/Macielyoung/Confused_Chinese) | `1c41da19d228` | Python/数据 | Apache-2.0（数据来源存疑） | 22 | 2023-01-20 | 同音/近音/形近字混淆集 |
| [mozillazg/pinyin-data](https://github.com/mozillazg/pinyin-data) | `5294a278fbb1` | 数据 | MIT | 1,540 | 2026-12-13 | 汉字拼音数据（44,440 字/55,994 读音） |
| [mozillazg/python-pinyin](https://github.com/mozillazg/python-pinyin) | `aab5e696eac5` | Python | MIT | 5,405 | 2026-12-19 | 汉字转拼音库 |
| [RapidFuzz/RapidFuzz](https://github.com/RapidFuzz/RapidFuzz) | `5ebf9ee0ee47` | Python/C++ | MIT | 4,254 | 2026-12-19 | 模糊字符串匹配（Levenshtein/Jaro 等） |
| [RapidFuzz/rapidfuzz-rs](https://github.com/RapidFuzz/rapidfuzz-rs) | `91189212eaa5` | Rust | MIT OR Apache-2.0（元数据不一致，见 10） | 77 | 2026-12-12 | Rust 模糊匹配 |
| [cmusphinx/cmudict](https://github.com/cmusphinx/cmudict) | `74790861f652` | 数据 | CMU BSD 风格许可 | 845 | 2025-10-24 | 英语 ARPAbet 发音词典（135,166 条） |
| [espeak-ng/espeak-ng](https://github.com/espeak-ng/espeak-ng) | `fe4ad0aa63a9` | C | GPL-3.0 | 7,121 | 2026-12-20 | 多语言 TTS/音素化（100+ 语言） |
| [bootphon/phonemizer](https://github.com/bootphon/phonemizer) | `7fcf1b4631fa` | Python | GPL-3.0 | 1,581 | 2026-11-02 | 文本→音素（封装 espeak 等） |

## 3. 主动发现的项目

| 仓库 | SHA（前 12 位） | 许可证 | 价值与处理 |
|---|---|---|---|
| [y16689540962-cloud/dsh-voice-personal](https://github.com/y16689540962-cloud/dsh-voice-personal) | `ebadceb7e3f7` | MIT | **高价值**：跨语种中文→拉丁术语匹配、保护跨度统一 mask、词形卫生检查、幂等 fuzz、同音碰撞实证；已纳入 `05` 专门章节 |
| [iDvel/rime-ice](https://github.com/iDvel/rime-ice) | 见 `results/vocamac/lexicon_stats.json` | GPL-3.0-only | 雾凇拼音词库（中文 190 万去重词）；GPL 且以输入法候选为主，不作产品分发 |
| [arbaleast/msp-dict](https://github.com/arbaleast/msp-dict) | 同上 | 工具 MIT；上游数据混合 | 微软拼音增强词库；含 GPL/来源不明上游，仅参考转换流程 |
| [THUOCL](https://github.com/thuocl/thuocl)（清华开放中文词库） | 见 `06`/`10` | MIT | `THUOCL_IT` 约 1.6 万条中文 IT 词，无拼音；可清洗后作为 Vocabulary 基础 |
| [cjpais/Handy](https://github.com/cjpais/Handy) | — | MIT | 43k stars 离线听写应用，有 CustomWords（源码含 `CustomWords.tsx`/`text.rs`）；仅作为周边生态参照，未深入源码审计 |
| [Beingpax/VoiceInk](https://github.com/Beingpax/VoiceInk) | — | NOASSERTION | macOS 听写，VocaMac 兼容其词典 JSON；许可证不明确，不采用 |
| [NagaYu/mondegreen](https://github.com/NagaYu/mondegreen) | — | NOASSERTION | 日语本地 ASR 后处理，"术语表编译为硬音韵约束"；仅记录，许可证不明 |
| [k2-fsa/sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) / [ggml-org/whisper.cpp](https://github.com/ggml-org/whisper.cpp) | — | Apache-2.0 / MIT | 本次真实 ASR 实验的推理引擎候选（faster-whisper/CTranslate2 实际使用）；热词偏置能力未作为重点研究 |

## 4. 横向能力对照

| 能力 | asr-hotword / CapsWriter | FunASR | Veery | dsh-voice-memory | dsh-voice-personal | Yap | ByeType | VocaMac | **s2t-memory（现状）** |
|---|---|---|---|---|---|---|---|---|---|
| 中文拼音热词匹配 | ✅ 声韵调+模糊音 | 后处理辅助 | ❌ | ❌ | 仅跨语种整段拼音 | ❌ | ❌ | ❌ | 仅实验特征，无匹配 |
| 英文发音/音素匹配 | 仅字母级 LCS | ❌ | 元音骨架 | ❌ | 拉丁精确+可选模糊 | ❌ | ❌ | 近形替换 | ❌ |
| 中文谐音→英文术语 | ❌ 需显式别名 | ❌ | ❌ | ❌ | ✅ ≥3 音节整段（人工词库） | ❌ | 依赖 LLM | ❌ | ❌（仅分类 `term_like`） |
| 多别名/黑名单/正则 | ✅ | 热词列表 | 变体/无黑名单 | ❌ | heard 列表/保护跨度 | ❌ | Markdown | spoken forms | ❌（仅 exact 规则） |
| 从用户修改学习 | ❌ | ❌ | ✅（3 次晋升） | ✅（自动） | 离线会话挖掘+手工词库 | ✅ clipboard diff | LLM 生成+人工确认 | ✅ 编辑学习 | ✅ 仅 `stage=asr` 人工编辑 |
| 审核/状态机/撤销 | ❌ | ❌ | ❌（可删 learned） | ❌ | ❌ | ❌ | 三栏确认 | 部分 | ✅ `pending/active/paused/rejected/disabled` + revision |
| 回退检测暂停 | ❌ | ❌ | ❌ | 保留正反两条规则 | ❌ | ❌ | ❌ | Undo | ✅ 精确改回暂停当前 revision |
| 保护跨度 | ✅ 黑名单窗口 | ❌ | ❌ | ❌ | ✅ mask URL/路径/版本/参数/代码 | 仅 `\w` | 提示词 | 部分 | ✅ analyze/correct 检查（但发现 `latin_normalization` 分组绕过，见 05/17） |
| Shadow 评估/自动晋升 | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ✅ schema 2（默认 legacy，需显式启用） |
| 词典导入导出格式 | `hot.txt` 文本 | 热词文件 | YAML 词表 | JSON | `terms.json` | JSON | Markdown | CSV/JSON/TXT | 仅规则 JSON（无词表/发音/保护词典） |
| 离线/无 LLM | ✅ | ✅/权重本地 | ✅ 本地模型 | ✅ | ✅ | ✅ | ❌ 云端 LLM | ✅ | ✅ |
| 许可证 | MIT | MIT（权重另算） | MIT | MIT | MIT | MIT | MIT | AGPL-3.0 | MIT |

> 说明：表中"✅"仅表示该能力在该项目源码中存在且本次已验证/审阅；不同项目的边界与安全程度差异很大，详见对应编号文档。

## 5. 各项目关键事实（源码/实跑核验）

### 5.1 音素/热词后处理
- **asr-hotword**（`03`）：中文 `[声母, 韵母, 声调]`（pypinyin，`lang=zh`）；英文按字母（`lang=en`，字符级 LCS）；相似音素 `0.5` 代价（前后鼻音、平翘舌、l/n、f/h、ai/ei、o/uo、e/ie、p/t/b、t/d、k/g）；FastRAG（rapidfuzz `partial_ratio` 全量粗筛）→ 边界约束局部 DP → 阈值 0.85/0.6 → 黑名单窗口（默认 5 token）→ 右到左替换。5234 条热词短句 median 8.94 ms，10k 合成热词 100 字长句 median 267.6 ms。**无跨语言音素匹配**，仅靠别名。
- **CapsWriter-Offline**（`07`）：客户端音素 RAG（自带实现，未复用 asr-hotword）+ `hot-rule.txt` 正则 + 服务端 `hot-server.txt`（仅 SenseVoice / Fun-ASR-Nano 走 CTC Top-K 雷达，Paraformer/Qwen-ASR 不支持）；客户端 3 秒防抖热重载，服务端无热重载。`hot.txt` 语法 `目标 | 别名... ~~~ 黑名单...`。
- **FunASR**（`07`）：SeACo-Paraformer（`hotword` → seg tokenize → LSTM bias encoder → ASF 融合解码）；Fun-ASR-Nano（热词写入 LLM prompt）；SenseVoice/Paraformer 无识别期热词，仅解码后 `postprocess_hotwords`（拼音模糊匹配，默认阈值 0.85）；`realtime_ws` 支持 `HOTWORDS:` 命令。模型权重许可需逐模型核对（代码 MIT，权重 `MODEL_LICENSE` v1.1 措辞含糊 / 部分模型卡 Apache-2.0）。

### 5.2 个人记忆学习
- **dsh-voice-memory**（`05`）：token 级 LCS diff + 全串正则替换；headline 示例 `deep sick→DeepSeek`、`迪普西克→DeepSeek` 在短句因相似度门槛 `null` 不学习；发现 polish 阶段误归因为我方实测（raw `用牛维姆打开` → polish `用Neovim打开` → 用户 `用Neovim编辑` 被判成 ASR 纠错 `打开→编辑`）；单字 ≥2 次后无中文边界替换（`在→再` 破坏 `现在在吃饭`）；无保护跨度、无审核/证据/revision/回退暂停；examples 落盘全文。
- **dsh-voice-personal**（`05`）：明确不再做中文同音替换（实测/文档称 12 组两音节词条碰撞 160,454 个两字组合；`collision.mjs` 因缺少真实会话语料未独立复现）；保留跨语种 ≥3 音节整段拼音匹配（`哈里斯→Harness`、`迪普西克→DeepSeek`）；统一保护跨度 mask（URL/路径/邮箱/版本/CLI 参数/行内代码/扩展名）；`checkTerms` 词形卫生（规范词冲突、重复 heard、自增长、同拼音键冲突、前缀警告）；幂等 + 4,000 fuzz；实测 `npm test` 的 correct/user-terms/audit2/learn-filter/style 用例全部通过。其 README 的 `Claude --heard cloud` 拒绝示例仅在已存在 `Cloud` 词条时成立（空词库下实测写入成功并会把 `the cloud is down` 改写）。
- **Veery**（`04`）：Exact + RapidFuzz `fuzz.ratio`（同词数变体，默认 cutoff 82）+ "phonetic"（去元音骨架，仅单英文词 ≥5）；README 宣称 `pytorche→PyTorch` 在默认词典下不匹配、`NumPy` 骨架实为 `nmpy` 非 `nmp`；自动学习 re-dictation（30s，相似度 ≥50）/手动编辑（45s，≥55）需 3 次才写入 `learned.yaml`，空格分词导致中文学习失效；核心模块可抽离（stdlib+PyYAML+RapidFuzz），应用外壳依赖 macOS API。
- **Yap**（`05`）：用户主动触发 clipboard diff（1:1 词、≤6 词短语，大小写入 vocabulary）；中文因空白分词会整句误学且 `(?<!\w)` 在中文中基本不生效；自动词表只学拉丁缩写/Camel/句中大写，`min_count=3`，仅用作 Whisper prompt bias；支持 forget。
- **ByeType**（`05`）：多模态 LLM 直读音频 + 人工触发的 LLM 学习（剪贴板/展示文本 → `{related,remove,add}`），必须带 `词汇：`/`规则：` 前缀并人工三栏确认后追加 Markdown；非确定性、依赖云端 LLM。

### 5.3 词典、数据与算法资源
- **VocaMac**（`06`）：两层 UserDefaults 模型（`Vocabulary` + `WordReplacement`，多 spoken form → 精确文本）；CSV(`type,heard,text`)/JSON(`version:1`，兼容 VoiceInk)/纯文本导入导出，导入先出 plan、不覆盖已有词条、单条 2000 字符/单次 5000 条上限；`WordTeaching` 真实语音教词（最多 3 次×4 秒，无 hints 解码）写入 `heard`；`TermUsage` 60 天未使用提示删除（不自动删）；无来源/版本/scope/拒绝态模型；AGPL-3.0。
- **输入法词库**（`06`）：rim-ice 190 万去重词（GPL-3.0-only，含来源不明的腾讯词库）、msp-dict（工具 MIT、上游混合）、rime-ice-ziranma（GPL，约 223 万行）、rime-luna-pinyin（LGPL，7 万行带拼音）、THUOCL（MIT，11 类 15.72 万词，无拼音）。输入法词库是候选词频资源，**不是** ASR 错误映射，不能直接生成 active Correction 或伪造个人学习票数。
- **pinyin-data / python-pinyin**（`06`/`10`）：MIT，44,440 字 / 55,994 读音，41,923 字 / 47,111 短语；上游混合 Unihan、zdic（来源未明）、CC-CEDICT（CC BY-SA 4.0），再分发需分层处理。
- **cmudict**（`10`）：CMU BSD 风格许可，135,166 条 ARPAbet 词条；可离线打包用于英文发音/近音。
- **Confused_Chinese**（`06`/`10`）：Apache-2.0，3,751 字及同音/近音/近形链接；数据来源链不完整（zdic、无 license 的字体项目），谨慎使用。
- **pycorrector**（`10`）：Apache-2.0 代码；自带数据文件无逐文件来源/许可；其神经模型路线不符合离线轻量约束。
- **espeak-ng / phonemizer**（`10`）：GPL-3.0，音素化能力强（espeak-ng Rust 纯移植 crate 另有许可，见 `09`），但 GPL 不适宜直接链接进 MIT 产品；可作为离线构建期外部工具（用户自装）或仅参考设计。
- **RapidFuzz / rapidfuzz-rs**（`09`/`10`）：成熟模糊匹配库，可直接作为 Python 构建工具依赖或 Rust 依赖候选。
- **MyVoiceTyping-Dataset**（`10`）：宣称 144,084 条但 5 个 LFS 对象全部 404，仅 17,257 条可分析；以书面 CSC 为主（shibing624 两源占 full 98.13%），ASR 源仅 1.62%；DATA_LICENSE 限研究/评估，GitHub 无 LICENSE，ModelScope 标 apache-2.0 互相冲突，上游来源链接与 docs/SOURCES 全部 TODO。**不采用**。

## 6. 判断：哪些不用自己造轮子

| 类别 | 直接复用 | 参考重写 | 不采用 |
|---|---|---|---|
| Rust 文本/模糊/索引基础 | `serde`、`similar`、`unicode-segmentation`、`rapidfuzz`/`strsim`、`aho-corasick`、`fst`/`trie-rs`、`pinyin`/`pinyin-data` 数据（视许可）、`cmudict` 数据 | SymSpell 思路、BK-tree（仅度量距离）、n-gram 倒排 | 向量检索/神经网络模型（超出范围与体积预算） |
| 音素/拼音匹配 | pypinyin 数据（构建期）、cmudict | asr-hotword 的相似音素集/双阈值/黑名单窗口；dsh-voice-personal 的跨语种整段拼音 + mask 架构；CapsWriter 的双阈值 | Veery 的元音骨架、asr-hotword 的英文按字母匹配作为"跨语言"方案 |
| 个人记忆/学习 | — | dsh-voice-personal 的保护跨度 mask、词形卫生、幂等 fuzz；Yap 的用户触发模式；dsh-voice-memory 的原子写/损坏降级 | 无审核自动生效、全文 examples 持久化、LLM 学习/润色路径 |
| 外部词典 | VocaMac 的 CSV/JSON/TXT 语义（按行为重写，不复制 AGPL 源码）；THUOCL（清洗）；cmudict | CapsWriter `hot.txt` 语法（别名+黑名单）作为兼容导入格式 | rime-ice/msp-dict 直接打包（GPL/来源风险）；VocaMac 源码复制 |
| ASR 热词 | FunASR `postprocess_hotwords` 思路、SeACo/Fun-ASR-Nano 热词格式 | CapsWriter 服务端 CTC 雷达思路 | 把 s2t-memory 做成 ASR 服务或内置模型 |

## 7. 现有项目共同的空白（即是 s2t-memory 的机会）

1. 没有一个项目把"精确个人规则状态机 + 外部词典（词表/纠错/发音/保护）+ 受控模糊/音素候选 + shadow 评估"整合在离线单二进制 CLI 里。
2. 跨语言音素匹配在开源中几乎不存在成熟实现；唯一实证是 `dsh-voice-personal` 的窄子集（≥3 音节、整段拼音、人工词库），其精确率依赖词库卫生而非算法本身。
3. 误纠正防护普遍薄弱：统一前置 mask、上下文黑白名单、分差阈值、短词保护、低置信度放弃、保护词典与用户拒绝持久化，只有 s2t-memory 有状态机基础，其余项目大多缺失。
4. 词典生态碎片化：CSV/JSON/TXT/YAML/hot.txt/Rime dict 各写各的，缺少带来源/版本/许可证/优先级的外部词典包格式与用户决定保留机制。
5. 真实语音评测数据稀缺：公开数据集授权不清或分布偏书面纠错；几乎所有项目的准确率声明都缺少可复现的 held-out 评测。

以上空白对应的具体实验证据与设计建议见 `11`、`13`、`14`、`15` 号文档。
