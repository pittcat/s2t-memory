# 06 外部词典架构与输入法词库生态（VocaMac 研究）

## 元数据

| 项目 | 内容 |
|---|---|
| 文档编号 | `06-external-dictionaries.md` |
| 对应任务 | T04（VocaMac / 外部词典架构 / 输入法词库生态） |
| 负责 | Agent C |
| 调研日期 | 2026-12-20 |
| 状态 | 完成（研究结论；未修改产品代码） |
| 产品基线 | s2t-memory `protocol 1`, `schema 2`（`0001_init.sql`、`0002_learning.sql`、`repository.rs`、`docs/protocol-v1.md`） |
| 主产物 | 本文件 |
| 证据目录 | `research/asr-correction/results/vocamac/` |
| 研究脚本 | `research/asr-correction/scripts/vocamac_scan.py`、`research/asr-correction/scripts/lexicon_stats.py` |

### 第三方源码基线（全部只读；未执行第三方代码）

| 仓库 | Commit SHA | 提交日期 | URL | 许可证（仓库根） |
|---|---|---|---|---|
| VocaMac | `9c57d22a3b89569781e993558f440a37829d95b9` | 2026-12-17 | https://github.com/VocaHQ/vocamac | AGPL-3.0（`LICENSE` 为 AGPLv3 文本，README 标注 AGPL-3.0） |
| rime-ice（雾凇拼音） | `a324536f15d62f0f46315c4ee93f58d01d294342` | 2026-12-14 | https://github.com/iDvel/rime-ice | GPL-3.0（README §许可证 “GPL-3.0 (only)”） |
| rime-luna-pinyin | `f37b542c8cc41e79682e5e3040154ce6e3f17ff8` | 2026-12-16 | https://github.com/rime/rime-luna-pinyin | LGPL-3.0 |
| fcitx5-chinese-addons | `b3f3e7710f4a7f76361399833075c3a8f185590d` | 2026-12-03 | https://github.com/fcitx/fcitx5-chinese-addons | LGPL-2.1+（README、`COPYING`） |
| libime | `edca63e62210e2f3153b4a13999610428e0e5b4c` | 2026-12-15 | https://github.com/fcitx/libime | LGPL-2.1-or-later（`LICENSES/`、`REUSE.toml`） |
| pinyin-data | `5294a278fbb187bd8fe966b7e83151e0416f22b3` | 2026-12-13 | https://github.com/mozillazg/pinyin-data | MIT |
| python-pinyin | `aab5e696eac5c3a92575a18521db28547c1476bb` | 2026-11-01 | https://github.com/mozillazg/python-pinyin | MIT |
| Confused_Chinese | `1c41da19d228b0d6014682ffb651469f1ca76fa0` | 2023-01-20 | https://github.com/Macielyoung/Confused_Chinese | Apache-2.0 |
| THUOCL | `a30ce79d895d01ab5132a5c74c29703ff7efb4cc` | 2018-11-21 | https://github.com/thunlp/THUOCL | MIT |
| msp-dict | `650b8ac2146c58aab8baf5eae0253920fdc78793` | 2026-12-18 | https://github.com/arbaleast/msp-dict | 工具代码 MIT；上游词库内容许可证各不相同 |
| rime-ice-ziranma-zhengma-huma | `5d38d8789ecc2ef081a7cac04d8cf7e4723486bf` | 2024-10-24 | https://github.com/impishian/rime-ice-ziranma-zhengma-huma | GPL-3.0；内含搜狗细胞词库派生词表，内容授权不明确 |
| CapsWriter-Offline（只读 `hot.txt`） | `84912d5218ee5e51e216c54dc15a1cb0f466eb76` | 2026-09-14 | https://github.com/HaujetZhao/CapsWriter-Offline | MIT |
| asr-hotword | `7e282137e780ac4096cac537bef360235d2efe43` | 2026-06-10 | https://github.com/HaujetZhao/asr-hotword | MIT |

### 证据等级约定

- 【源码已验证】直接阅读指定 commit 的源码或仓库文档得到；关键结论附固定 commit 的 GitHub permalink。
- 【实际运行已验证】本次调研实际运行脚本、解析数据文件或命令得到（未运行第三方项目自身代码）。
- 【官方文档声明】仓库/项目文档或 README 的声明（不等于本调研独立验证）。
- 【源码推断】由源码结构推断出的行为或风险，尚未实跑。
- 【未验证】未检查或无法检查的事项。
- 【建议】面向 s2t-memory 的设计建议，不是现状事实。

### 产物与证据文件

| 路径 | 说明 |
|---|---|
| `docs/research/asr-correction/06-external-dictionaries.md` | 本文件 |
| `research/asr-correction/scripts/vocamac_scan.py` | VocaMac 静态扫描脚本（只读源码作为数据） |
| `research/asr-correction/scripts/lexicon_stats.py` | 输入法/拼音词库统计脚本（只读数据文件） |
| `research/asr-correction/results/vocamac/vocamac_evidence.json` | VocaMac 文件、符号行号、import、UserDefaults key 证据 |
| `research/asr-correction/results/vocamac/lexicon_stats.json` | 12 个仓库/词库的 commit、许可证、规模与格式统计 |
| `research/asr-correction/results/vocamac/search_log.txt` | 检索命令、输出摘要与样本说明 |
| `research/asr-correction/results/vocamac/samples/` | 合成格式样例（VocaMac CSV/JSON/TXT、VoiceInk、Rime、CapsWriter、mschxudp 笔记） |

---

## 0. 结论摘要

1. 【源码已验证】VocaMac 的“个人词典”是**两层无数据库的 UserDefaults 配置**：`Vocabulary`（规范拼写词表，既作 ASR 提示也做规范化拼写替换）与 `WordReplacement`（一个或多个 spoken form → 精确文本），另有自动观察到的 `CorrectionSuggestion`、个人 filler 与 lower-case 习惯；没有来源/优先级/版本/scope/拒绝态的数据模型，也没有独立词典数据库。它用 `NSSpellChecker`、`NLTagger`、Accessibility、AVFoundation、SwiftUI 等 macOS 专有 API。
2. 【源码已验证】VocaMac 的导入导出真实实现了 CSV（`type,heard,text`，含 RFC 4180 引号、Tab/逗号嗅探）、JSON（`{"version":1,"words":[...],"replacements":[...]}`，并兼容 VoiceInk 的 `voiceink.dictionary` 与设置备份）、纯文本（一行一词、`->`/`→`/`=>` 替换、`#` 注释）。导入先出 plan（新增/重复/跳过），不修改已有词条；没有 IANA 之外的标准、没有词典包/版本/许可证概念。证据见 §1.4。
3. 【源码已验证】VocaMac **确实存在通过真实语音构建误识别映射的实现**：`WordTeaching` / `WordTeachingSession` 让用户对着麦克风说词（最多 3 次、每次 4 秒），用不带 hints 的引擎解码，把听错形式归一化后作为 `WordReplacement.heard` 写入。但它不是音素对齐/声学混淆模型；另一路径是 `CorrectionLearner` 从用户对已注入文本的编辑推断修正。见 §1.6。
4. 【源码已验证】VocaMac 用 `TermUsage` 统计每个词出现过的听写次数与最近使用时间，超过 60 天未出现且未被“首次列出时间”保护则列为 unused 建议删除（不自动删除）；提示词列表按最近使用排序保留尾部（`ordered`），以适配 Whisper 96 token / Apple Speech 100 / Parakeet 100 / Qwen3-ASR 20 的截断策略。见 §1.7。
5. 【源码已验证】VocaMac 许可证是 AGPL-3.0（README 与 LICENSE，无 “or later” 文本）。s2t-memory 为 MIT；**禁止直接复制 VocaMac 源码或测试夹具**，可以独立重写其可观察行为与数据格式；法律解释需法务复核。见 §1.10。
6. 【源码已验证 + 建议】VocaMac 适合借鉴的是“导入预览/重复与冲突提示/多 spoken form/持久 dismissed 决策/维护流程”，不适合直接搬的是 macOS API 依赖、自动写入词条、`NSSpellChecker`/`NLTagger` 语义、无来源/无版本的数据模型，以及依赖真实语音与系统可访问性上下文的“教词”流程。
7. 【源码已验证 + 建议】s2t-memory 的外部词典必须与个人 `rules` **分表存储、运行时合并**：外部词条不写入 `rules`、不产生 `evidence`/`observations`/`daily_stats`/`competitions`，不参与 `learn` 票数或 `policy auto` 晋升；个人 active/rejected/disabled/paused 决定永远优先于外部词典；外部只能显式“提升为个人规则”后进入原状态机。见 §2.1–§2.8。
8. 【建议】推荐源格式为 `pack.json`（元数据/许可证/来源/哈希）+ `entries.jsonl`（逐行 JSON，便于流式校验、行号报错与稳定 diff）；运行时格式为新 schema 的 SQLite 表（不可变 pack version 快照 + 归一化 entries + decisions + effective 解析视图/缓存），第三方格式（VocaMac CSV/JSON/TXT、VoiceInk、Rime `.dict.yaml`、CapsWriter `hot.txt`、THUOCL TSV）通过离线转换器进入同一中间模型。见 §2.3–§2.4。
9. 【建议】运行模式建议：`disabled`（不加载）、`shadow`（只做 dry-run 统计/预览，不写任何个人统计）、`suggest`（只把匹配作为建议展示，不自动应用，不写票数）、`active`（通过 pack 级审批且无歧义冲突后进入 `correct`）。它们与 S2T.nvim 的 `memory.mode`（off/observe/active）和 `memory policy`（legacy/shadow/auto）正交：只有插件 active 且 pack active 才实际替换；外部词典绝不参与个人学习策略。见 §2.6。
10. 【实际运行已验证】输入法词库生态检查结果：rime-ice 约 191.99 万中文行（190.30 万去重词，含腾讯词向量派生 98.15 万行）与 2.40 万英文行，GPL-3.0-only；msp-dict 工具代码 MIT、生成 `.dat` 不在 git（文档快照 Lite 19.96 万 / Standard 79.18 万 / Full 223.64 万），上游数据混合多种许可证；rime-luna-pinyin 7.07 万行、6.21 万去重词、全部带拼音，LGPL-3.0；THUOCL 11 类 15.72 万词（MIT，无拼音）；pinyin-data 44,440 字/55,994 读音（MIT）；python-pinyin 41,923 字/47,111 短语（MIT）。见 §3。
11. 【建议】输入法词库只能作为**术语表/评分/发音索引**来源，不能直接当作 ASR 错误映射：输入法候选（拼音→词）与“ASR 实际听错→用户目标拼写”不是同一关系；拼音索引只能离线生成候选（shadow/suggest），不得自动 active，也不得伪造个人学习票数。见 §3.3。

---

## 1. VocaMac 源码研究

### 1.1 项目定位与词典位置

- 【源码已验证】VocaMac 是原生 macOS 菜单栏听写应用（Swift/SwiftUI，macOS 14+，Apple Silicon），支持 Whisper、Parakeet、Apple Speech、sherpa-onnx（Qwen3-ASR 等）和自定义远端端点。个人词典在输出管线第 8 阶段应用：`PauseParagraphs → DictationOutputPipeline` 内先做规则清理、个人 fillers、self-correction、`DictionaryCorrector`，再 Snippets/Emoji/Numbers；在转写前，词典也作为各引擎的 recognition hints。见 [ARCHITECTURE.md](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/docs/ARCHITECTURE.md) 及 `DictationOutputPipeline` 调用方。
- 【源码已验证】`DictionaryCorrector` 面向**所有引擎**在转写后运行；Whisper/Apple Speech/Parakeet/Qwen3-ASR 还会在转写前接收 vocabulary/hints，但其余 ONNX 模型没有 hints，仍依赖后处理。见 [DictionaryCorrector.swift L1-L20](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L1-L20)、[RecognitionHints.swift](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/RecognitionHints.swift)。
- 【源码已验证】CLI（`--transcribe-file`）**不读取** app 的 Dictionary；只接受 `--vocabulary` 的文件/逗号列表，且 `--pieces` 等也同样传入。见 [docs/CLI.md L10-L60](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/docs/CLI.md#L10-L60) 与 [CLI.md Recognition hints](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/docs/CLI.md)。
- 【源码已验证】词典没有数据库/SQLite：`wordReplacements`、`dictionarySuggestions`、`dismissedDictionarySuggestions`、`learnCorrectionsMode`、`personalFillers`、`dictionaryTermUsage`、`dictionaryTermFirstSeen` 等全部存于 `UserDefaults`（JSON 编码的 Data / 数组 / 字典）。见 [TranscriptionEngine.swift L83-L99](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/TranscriptionEngine.swift#L83-L99) 与 [AppState+Dictionary.swift L666](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L666)。

### 1.2 用户词典数据模型

【源码已验证】数据模型集中在 [PersonalDictionary.swift](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/PersonalDictionary.swift)：

| 实体 | 字段 | 语义 | 存储位置 |
|---|---|---|---|
| Vocabulary | `customVocabulary: String`（换行/逗号分隔）；`vocabularyTerms: [String]` 分解去重（忽略大小写保留第一个） | 规范术语表。既作为各引擎识别 hints，也被 `DictionaryCorrector` 用规范化字母 key 匹配并修正大小写/连接/近形（不仅是“只提示”） | UserDefaults `vocamac.customVocabulary`（`AppState.swift L459` 的 `@UserDefault`；`setVocabularyTerms` 写回） |
| `WordReplacement` | `id: UUID`, `heard: String`（逗号分隔多个 spoken form）, `replacement: String` | “听到的文本 → 要输入的目标文本”；匹配整词、忽略大小写；可多对一（同 target 多个 heard） | UserDefaults `vocamac.dictionary.replacements`（`[WordReplacement]` JSON） |
| `CorrectionSuggestion` | `heard`, `corrected`, `occurrences`, `lastSeen`, `language?`, `source?`（`.screen` / `.frequent`） | 观察到的待确认修正建议；`id = "\(heard.lowercased())→\(corrected)"` | UserDefaults `vocamac.dictionary.suggestions`（上限 50） |
| dismissed keys | `Set<String>` | 用户 Dismiss 或自动学习 Undo 后永久不再提示的 suggestion key | UserDefaults `vocamac.dictionary.dismissedSuggestions` |
| `LearnCorrectionsMode` | `.off` / `.suggest` / `.automatic` | 编辑学习模式；默认 `.automatic`（老用户若已用 Dictionary 则保留 `.suggest`） | `vocamac.dictionary.learnMode` |
| `DictionaryContext` | `vocabulary`, `replacements`, `contextTerms`, `isKnownWord`, `removedWords`, `lowConfidenceWords`, `pauses` | 单次听写输出管线所需的运行时上下文（纯数据 + 闭包） | 内存 |
| `TermUsage` | `count`, `lastUsed`（存储为 `[count, epochSeconds]`） | 词条在听写最终文本中出现的次数与最近时间 | `vocamac.dictionary.termUsage` |
| firstSeen | `[String: Date]` | 首次看到词条被列出的日期，用于 unused 判断 | `vocamac.dictionary.termFirstSeen` |
| `PersonalFillers` | 学习到的 filler 列表与计数 | 从用户删除行为学习到的口头禅，非词典映射 | `vocamac.dictionary.personalFillers` 等 |
| `WordReplacement.overlaps` | 两个替换共享任一 spoken form（忽略大小写）即冲突 | 冲突判定最小实现 | 纯函数 [L131](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/PersonalDictionary.swift#L131) |

- 【源码已验证】`WordReplacement.heardForms` 按逗号切分、去空白、丢空项；`isValid` 要求至少一个 heard 且 replacement 非空白（[L26-L36](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/PersonalDictionary.swift#L26-L36)）。
- 【源码已验证】数据模型没有 `scope`、来源词典、许可证、版本/revision、`pending/active/rejected/disabled` 状态、优先级、保护规则、别名与发音的结构化分离。`CorrectionSuggestion` 只是建议列表，接受后才进入 vocabulary/replacement；拒绝只记录 dismissed key。
- 【源码已验证】“标准术语与错误映射”的关系不是对称的：Vocabulary 是 canonical term；Replacement 是 `heard → replacement`。`acceptDictionarySuggestion` / `learn` 先 `addVocabularyTerm(corrected)`；若 `normalized(heard) != normalized(corrected)` 且 `heard` 不是普通单词，再 `addWordReplacement(heard, corrected)`。若只是大小写/空格差异，不建 replacement，只加 vocabulary（[AppState+Dictionary.swift L271-L296](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L271-L296)）。
- 【源码已验证】`DictionaryTransferReplacement` 是导出/导入用的扁平结构（`heard: String` 逗号分隔 + `replacement: String`），无 ID/元数据（[DictionaryTransfer.swift L12-L17](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L12-L17)）。
- 【源码已验证】`WordReplacement` 的合并规则：`addWordReplacement` 若已存在相同 `replacement` 的目标，则把新的 heard 追加到其逗号列表（大小写去重）；否则新增一条（[L220-L234](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L220-L234)）。同 target 多 heard 不是冲突；同 heard 多 target 是冲突。

### 1.3 应用语义（`DictionaryCorrector`）

【源码已验证】`DictionaryCorrector.correct` 的顺序固定（[L43-L66](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L43-L66)）：

1. `applyReplacements`：把所有有效 `WordReplacement` 展开为 `(heard, replacement)`，按 heard 长度降序；组成一个大小写不敏感正则；heard 首/尾是否为 word char 决定 `\b` / 非空白边界；整词替换。匹配后从后往前替换；replacement 若 `needsProtection` 则加入 `protectedTerms` 供后续格式阶段不要改大小写/标点。见 [L68-L108](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L68-L108)。
2. `applyTerms`：把 `contextTerms`（屏幕读取词）与 `vocabulary` 都构建为 normalized key（仅字母数字、小写）；**用户 vocabulary 覆盖同 key 的屏幕词**。对文本分词（`[\p{L}\p{N}]+(?:['’][\p{L}]+)*`），token 窗口最多 `maximumWindow = 4`，且窗口之间只能是空格或 `-`（逗号/句号会截断窗口）。同起点按最长窗口优先。若窗口多 token、来源是屏幕词、且 term 是 identifier 形状（camelCase/snake_case/kebab/dot/数字），仅在 `allowIdentifierJoins`（Code/Terminal 类 app）中允许合并；单 token 屏幕标识符对普通已知词也跳过。匹配后按 `casedLike` 恢复大小写，并可能通过 `keepsOrdinaryWord` 保留普通词原样。见 [L112-L210](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L112-L210)。
3. 近形/同音模糊（仅 vocabulary 中 normalized 长度 ≥5 的 term；窗口最多 3 tokens；若窗口全是普通已知词则跳过）：`editBudget = 1`（term 长度 <9）或 `2`（≥9）；若 Double Metaphone 或 Soundex 判定 soundsAlike，则预算 +1，长度 ≥8 时至少 3；要求 firstSound 相同（c/k/q、s/z、ph/f 归一）、长度差 ≤ limit、Levenshtein 距离 ≤ limit；选距离最小。证据 [L211-L273](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L211-L273)。
4. `soundAlikeJoin`：2–3 个普通词拼成 1 个长 term（如 “cooper netties” → Kubernetes），要求窗口内有非已知词或引擎低置信度词（`lowConfidenceWords` 来自 Whisper/Parakeet 的概率，阈值 0.6；引擎不支持时 nil 则绝不触发）；Double Metaphone primary 完全相等、term 长度 ≥6 且非已知词、长度差 ≤ max(2, target.count/3)、firstSound 相同。见 [L274-L320](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L274-L320)、[RecognitionConfidence.swift L12-L44](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/RecognitionConfidence.swift#L12-L44)。
5. 一次性构造输出，不递归匹配；返回 `protectedTerms`、`changes`。没有跨词上下文保护（除 `keepsOrdinaryWord` 对冠词/指示词 + 非名词的英文普通词保护），没有路径/URL/命令/密钥保护概念。

【源码已验证】关键防御规则：
- `keepsOrdinaryWord`：一个首字母大写、其余小写的词（如 “Cursor” 在词典中），如果 spoken 是小写普通已知词，且前面是 `the/a/an/my/...` 等限定词、中间仅空格，则根据 `NLTagger` 英文 lexicalClass 判断下一个词不是名词时保留小写；否则写为词条形式（[L343-L370](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L343-L370)）。
- `casedLike`：对全小写 term 且仅字母/空格/撇号，若 spoken 是首字母大写的普通形态则把 term 对应词首字母大写；多词一一对应；避免把用户输入的小写词条强制成句子大写（[L442-L473](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L442-L473)）。
- `needsProtection`：小写开头、内部有非首字母大写、或含字母以外除空格/撇号的字符，就加入保护列表，防止后续句子大小写/标点改写（[L461-L473](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift#L461-L473)）。
- `isIdentifierShaped` / `firstSound` / `soundex` / `levenshtein` 均为纯 Swift；Double Metaphone 明确注释 “Ported from the Apache Commons Codec version”，属于 Apache-2.0 来源（[DoubleMetaphone.swift L1-L14](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DoubleMetaphone.swift#L1-L14)）。

### 1.4 CSV / JSON / 纯文本导入导出（实际解析代码）

【源码已验证】解析与导出全部在 [DictionaryTransfer.swift](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift)（纯 Swift，无 AppState 依赖，`UniformTypeIdentifiers` 只用于 file panel 类型与扩展名映射）。

**格式选择**：`DictionaryTransferFormat.forFile` 按扩展名判定：`csv`/`tsv` → `.csv`；`json` → `.json`；其他一切（含无扩展名、`.txt`）→ `.plainText`（[L61-L77](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L61-L77)）。

**导出**：
- CSV：`type,heard,text` 表头；word 行 `word,,term`；replacement 行 `replacement,heard,text`；`csvField` 在含逗号/双引号/换行或首尾空白时加双引号并把 `"` 写成 `""`；行尾 `\n`（[L120-L125](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L120-L125)、[L322-L329](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L322-L329)）。合成样例见 `results/vocamac/samples/vocamac-export.csv`。
- JSON：`{"version":1,"words":[...],"replacements":[{"heard":"...","replacement":"..."}]}`；`JSONEncoder` 使用 `.prettyPrinted, .sortedKeys, .withoutEscapingSlashes` 并在末尾加 `\n`；`heard` 仍是逗号分隔字符串（[L128-L140](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L128-L140)）。样例见 `vocamac-export.json`。
- 纯文本：`parsePlainText` 支持一行一词；含 `→`/`->`/`=>` 则拆成 replacement；`#` 开头整行跳过（[L432-L448](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L432-L448)）。样例见 `vocamac-plain.txt`。

**导入**：`parse(_:format:)` 调对应解析器后统一 `sanitized`，空结果抛 `.nothingFound`（[L153-L166](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L153-L166)）：
- CSV：`csvSeparator` 只看第一个非空/非注释行（引号外）：发现 Tab 用 Tab，否则逗号；`csvRows` 实现 RFC 4180（引号内可含分隔符、`""` 转义、换行），支持 `\n`/`\r\n`/`\r`。表头判定：首行每格为空或全在 `headerCells` 白名单（type/kind/heard/text/word/terms/replacement/...）；有 `type`/`kind` 列时按 `word|replacement` 解析；否则 2 列非空行视为 `heard,text`；再否则首非空格为 word（[L219-L254](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L219-L254)、[L256-L330](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L256-L330)）。TSV 的单元格可含逗号（如多个 spoken forms），且带引号的 Tab 不会误判为 TSV（测试 `DictionaryTransferTests`）。
- JSON：先识别 VoiceInk；否则支持顶层数组（字符串元素作为 word；对象元素按 `heard/from/original/spoken/find` 与 `replacement/to/text/written/replace/with` 取 heard/written，缺失时按 `word/term` 取 word）；或对象含 `words|vocabulary|terms` 和/或 `replacements|corrections` 数组（[L331-L370](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L331-L370)）。
- 纯文本：见上。
- 清洗 `sanitized`：word 先按 `RecognitionHints.vocabularyTerms`（换行或逗号）拆分，去空白、换行替换为空格；replacement 的 heard 归一化换行、replacement 只 trim 首尾（允许正文含换行）；单条长度上限 `maxEntryLength = 2_000`；总条数上限 `maxEntries = 5_000`（word 优先配额，剩余给 replacement）；文件内重复（word 忽略大小写；replacement 用 `heard.lowercased() + \u{1F} + written` 全等）静默去重；超长/超量计入 `skippedCount`（[L111-L116](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L111-L116)、[L454-L500](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L454-L500)）。
- 导入计划 `plan(importing:existingWords:existingReplacements:)`：word 已存在（忽略大小写）计 duplicate；replacement 逐个 spoken form 看是否已被现有 replacement 占用，未占用的 form 才进入 `newReplacements`（若一个条目的全部 form 已被占用，整条计 duplicate）；已有映射不被覆盖。UI 弹出 `CalmDialog("Import into your dictionary?", description: pending.summary)` 确认后 `applyDictionaryImport` 只追加新内容（[L172-L210](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L172-L210)、[CalmDictionaryPage.swift L80-L160](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Views/Calm/Pages/CalmDictionaryPage.swift#L80-L160)、[AppState+CalmDictionary.swift L304-L335](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+CalmDictionary.swift#L304-L335)）。
- UI 文件面板：`NSOpenPanel` 允许 `commaSeparatedText, tabSeparatedText, json, plainText`，导出 `NSSavePanel` 默认文件名 `vocamac-dictionary.csv|json`；读文件失败提示 “Could not read that file.”（不泄露正文）（[CalmDictionaryPage.swift L124-L160](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Views/Calm/Pages/CalmDictionaryPage.swift#L124-L160)）。

### 1.5 第三方词典兼容

- 【源码已验证】唯一显式支持的第三方 app 是 **VoiceInk**（`github.com/Beingpax/VoiceInk`，注释称从其源码得到 schema）：
  1. `DictionaryArchive`（schema 1）：`{"format":"voiceink.dictionary","schemaVersion":1,"vocabulary":[{"term"}...],"replacements":[{"sources":[...],"replacement":"..."}]}`；`sources` 数组不能含逗号；导入时 joined 成 `", "`。`voiceInkContents` 在通用 JSON 解析之前识别，避免把 replacement 的文本误当 word。
  2. 设置备份 `BackupFile`：`"vocabularyWords": [{"word"}]` 与 `"wordReplacements": {"spoken, forms": "replacement"}`；按 key 排序遍历以稳定导入。
  见 [DictionaryTransfer.swift L372-L430](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift#L372-L430) 及 [DictionaryTeachingTests.swift L15-L120](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Tests/VocaMacTests/DictionaryTeachingTests.swift#L15-L120)。合成样例见 `samples/vocamac-voiceink-dictionary.json`、`samples/vocamac-voiceink-backup.json`。
- 【源码已验证】没有 Rime、fcitx、CapsWriter `hot.txt`、搜狗细胞词库、TSV 词典等兼容；`.tsv` 只是被当作 CSV 解析（Tab 分隔的 2/3 列），不识别 Rime front matter、pinyin/weight 列或黑名单语法。
- 【源码推断】兼容策略是“通用启发式 + 特例 VoiceInk”：没有 schema 版本校验/未知字段拒绝、没有来源 license 记录；任意 CSV/JSON 都可能被宽松读取（适合迁移，但不适合作为可信词典包格式）。

### 1.6 通过真实语音构建误识别映射（是否有源码实现）

【源码已验证】**有**。存在独立、可测试的“Say it / Teach a word by voice”流程：

- `WordTeachingSession`：一次会话最多 `maximumTakes = 3` 次录音，每次最长 `takeSeconds = 4` 秒；结束录音后 `finishTeachingTake` 解码；把每次 transcript 追加到 `transcripts`，新出现的可学习形式默认选中，用户可勾选后 `save()`。见 [WordTeachingSession.swift](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/WordTeachingSession.swift) 与 [WordTeaching.swift L18-L34](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/WordTeaching.swift#L18-L34)。
- 录音与解码：`startTeachingTake` 打开麦克风（`AVAudioEngine`），`finishTeachingTake` 停止采样（少于 4000 个 16kHz 样本视为 click 返回空），然后调用 `transcriber.transcribe(..., vocabulary: "")`——**显式不带 vocabulary hints**，目的是得到引擎“自然听错”的文本；模型不可用时返回 nil（[AppState+Dictionary.swift L23-L86](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L23-L86)）。
- 形式归一化 `WordTeaching.spokenForm`：小写，保留字母数字/撇号/连字符，其余替换为空格，压缩空白，去首尾 `-`/撇号（[L54-L66](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/WordTeaching.swift#L54-L66)）。
- `WordTeaching.review` / `verdict`：按首次听到顺序去重计数；判定 `matches`（归一化字母等于 term，无需学习）、`alreadyLearned`（已是该 term 的 spoken form）、`taken(by:)`（已是别的 replacement 的 form，冲突）、`ordinaryWord`（单个普通词，不能自动成为全局 replacement，避免 “cloud” 被改成 “Claude”）、`unlikely`（形式词数 > max(3, termWords*2+1)）、否则 `learnable`（[L70-L114](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/WordTeaching.swift#L70-L114)）。
- 保存 `teachWord(term, heardForms)`：确保 term 在 vocabulary 中（忽略大小写去重），对每个选中的 form 调 `addWordReplacement(form, term)`，即真实语音听错文本成为 replacement 的 heard 来源（[L88-L98](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L88-L98)）。
- 【源码推断】这并不是音素级/声学混淆模型：它只是把“隔离说出的词”交给 ASR，再把误识别文本保存为别名字符串；没有记录音频、音素或置信度，也不做多音字拼音对齐。其有效性依赖所用引擎、语言和用户发音，可能把同音普通词误当映射（`ordinaryWord` 规则部分缓解）。

其他误识别/修正来源（【源码已验证】）：
- **编辑学习**：`CorrectionObserver` 在文本注入后 0.8 秒读取焦点字段作为 baseline，在下一次听写开始或 20 秒后第二次读取（只读两次，不轮询）；用 `CorrectionLearner.corrections` 对比整数区域并扩到整词，只保留“拼写修正/大小写/合并”而非改写的差异：最多 12 个 edited words，old block 1–3 词、new block 1–2 词；相同归一化字母的大小写/连接修复可接受（普通词的纯首字母大写除外）；ordinary word 到 ordinary word 的交换拒绝；要求 firstSound 相同且 Levenshtein 比例 ≤0.4。最多返回前 3 条修正。见 [CorrectionObserver.swift L40-L120](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/CorrectionObserver.swift#L40-L120)、[CorrectionLearner.swift L27-L150](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/CorrectionLearner.swift#L27-L150)。
- **屏幕上下文**：`ScreenContextTerms.extract` 从可访问性读到的当前字段文本中提取 camelCase/snake_case/kebab-case/内部大写词与不在句首的 Capitalized 词（普通词过滤），最多 300 个，按出现次数、离中点距离排序；仅用于本句词典纠正，不保存。见 [ScreenContextTerms.swift](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/ScreenContextTerms.swift)。
- **历史高频词建议**：`TermSuggestionFinder.capitalizedCandidates` 扫描最近 500 条 History，至少出现在 3 条听写中的 capitalization 词/双词对，经 spell checker 过滤（需所有词未知）后由 `receiveCorrections` 走 suggest/automatic 流程，最多 10 个候选；每日最多扫描一次（[TermSuggestionFinder.swift L62-L125](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/TermSuggestionFinder.swift#L62-L125)、[AppState+Dictionary.swift L420-L449](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L420-L449)）。
- **屏幕重拼建议**：`screenRespellings` 在两次听写中出现屏幕词替换原词（或大小写/空格变化）达到 `screenRespellingsBeforeSuggesting = 2` 后建议加入词典（[L397-L418](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L397-L418)）。
- **声学 vocabulary boost**：Parakeet 使用独立 ~98 MB CTC 模型（FluidAudio `Ctc110m`）做 word spotting + constrained rescoring，最多替换词数 `max(1, wordCount/8)`；只用于 Parakeet hints，不是通用错误映射（[ParakeetVocabularyBoost.swift L1-L40](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/ParakeetVocabularyBoost.swift#L1-L40)）。
- 注意：中文同音（s2t-memory 中 `cjk_homophone`）在 VocaMac 中没有专门的拼音算法；VocaMac 的模糊/同音逻辑是英文-oriented（Double Metaphone/Soundex/Levenshtein），中文主要靠用户语音教词或编辑学习。

### 1.7 词条使用频率统计与过期词条管理

【源码已验证】[TermUsage.swift](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/TermUsage.swift)：
- 每词 key 为 `term.lowercased()`，记录 `count`（出现的听写数）与 `lastUsed`；存储 `[count, epochSeconds]`；`decode` 忽略无效记录（count <1 或非有限）。
- `recording`：对 `vocabulary + replacementTargets`，同一次听写内一个词只计 1 次（`seen` set），用 whole-word、忽略大小写的 `contains` 判断；`maximumEntries = 500`，超限时只从“当前未列出”的旧记录里按 `lastUsed` 最旧删除（仍列出的词条记录不丢）。见 [L56-L97](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/TermUsage.swift#L56-L97)。
- `ordered`：从未使用的词保持列出顺序在前，使用过的按 `lastUsed` 从旧到新在后；因为各引擎从提示列表头部裁剪，保证最近说的词在尾部不被丢。见 [L159-L171](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/TermUsage.swift#L159-L171)。
- `unusedAfterDays = 60`：`unused` 取 `max(lastUsed, firstSeen)`，若 ≤ now-60d 则列为未使用；`noting` 对首次列出的 term 记录当天为 firstSeen（因此不会过早判旧），移除再添加的词从重新添加计算。见 [L99-L154](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/TermUsage.swift#L99-L154)、[AppState+Dictionary.swift L650-L661](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L650-L661)。
- 过期管理不是自动删除：UI 显示 “N entries you haven’t dictated in 60 days”，提供弹窗批量删除，删除有 single Undo（恢复原位置；若当前已存在冲突 replacement 则不恢复该条）；`removeDictionaryItems` 保存 previousTerms/previousReplacements 并过滤冲突。见 [CalmDictionaryTeachDialogs.swift L167-L230](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Views/Calm/Pages/CalmDictionaryTeachDialogs.swift#L167-L230)、[AppState+CalmDictionary.swift L239-L300](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+CalmDictionary.swift#L239-L300)。
- 其他容量限制：suggestions 最多 50 条（`receiveCorrections` 截断，[L329](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L329)）；屏幕重拼计数最多 200 超限保留前 150；dismissed keys 无上限但每 key 小字符串；`dictionaryTermUsage` 最多 500。

### 1.8 词典维护流程、冲突检测与审核交互

【源码已验证】维护流程与交互：
- Dictionary 页面（`CalmDictionaryPage`）提供 All/Words/Replacements tab、搜索（对 word/heard/replacement 忽略大小写子串）、Menus：Import… / Export as CSV… / Export as JSON…、Learn mode 菜单、Suggested words 弹窗、Unused 弹窗、Teach word 弹窗；编辑器 `CalmDictionaryEditor` 分 Word 与 Replacement 两种表单，添加/编辑/删除（删除带 Undo 或危险确认）。见 [CalmDictionaryPage.swift](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Views/Calm/Pages/CalmDictionaryPage.swift)、[CalmDictionaryDialogs.swift L32-L169](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Views/Calm/Pages/CalmDictionaryDialogs.swift#L32-L169)。
- 校验 `DictionaryEditing.checkWord`：按逗号/换行拆词，任一已存在（忽略大小写）则报 “x is already in your dictionary.”；`checkReplacement`：同一 spoken form 已被其他 replacement 占用则报 “x already becomes y.”（即使 replacement 与 heard 相同也允许，用于修大小写）；`checkSnippet` 另有 snippet trigger 冲突。见 [AppState+CalmDictionary.swift L91-L150](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+CalmDictionary.swift#L91-L150)。
- 冲突检测只有两种：word 忽略大小写重复；replacement 共享任一 spoken form（忽略大小写）。`addWordReplacement` 对同 target 合并 heard，不视为冲突；`DictionaryTransfer.plan` 对导入中已被占用的 form 跳过，保留现有输出。没有跨词典/多来源/优先级概念。
- 用户审核：
  - `LearnCorrectionsMode`：`.off` 不观察编辑；`.suggest` 把修正放到 Suggested Words（最多 50 条，显示 occurrences ×N）；`.automatic` 对**用户自己编辑**（`source == nil`）且“像名字/术语”的修正自动加入（`learnsWithoutAsking`: corrected 含大写或含 spell checker 不认识的词），自动加入有 screen overlay Undo，且 Undo 会把 key 加进 dismissed；屏幕/历史建议始终走 suggest（[AppState+Dictionary.swift L299-L392](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L299-L392)、[AppState+EditLearning.swift L41-L46](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+EditLearning.swift#L41-L46)）。
  - `acceptDictionarySuggestion` / `dismissDictionarySuggestion`：接受调用 `learn` 后移除建议；Dismiss 记录 key 持久抑制同 key 再出现（[L257-L268](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L257-L268)）。
  - `PersonalFillers`：只从闭集（`basically/actually/...` 与 `so/like/well/...`）学习，用户删除 3 次才加入；可 Undo/移除并拒绝再次学习。见 [AppState+EditLearning.swift L67-L130](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+EditLearning.swift#L67-L130)、[DictationEditLearning.swift L127-L245](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictationEditLearning.swift#L127-L245)。
  - 密码字段保护：`AccessibilityTextReader` 检查 `AXSecureTextField`/subrole，跳过安全字段（[AccessibilityTextReader.swift L161, L287, L329](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/AccessibilityTextReader.swift#L161)）。
- 词条使用 `usage` 还决定 hints 裁剪顺序：`AppState.recognitionVocabulary` 把 replacement targets 与用户 vocabulary 合并后按 `TermUsage.ordered` 排序；屏幕词放前面但用户词在尾部；整串字符预算 `recognitionPromptCharacterBudget = 2_000`、最多 100 个 context terms（[AppState+Dictionary.swift L590-L630](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L590-L630)、[L663-L664](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift#L663-L664)）。
- 引擎侧上限（【源码已验证】，与词典裁剪有关）：Whisper `maximumPromptTokens = 96`（约 40 词，from front drop，[WhisperService.swift L1134-L1160](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/WhisperService.swift#L1134-L1160)）；Apple Speech / Parakeet 各 100 词（Parakeet boost 还要求长度 ≥4、去 stopwords，[RecognitionHints.swift L18-L67](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/RecognitionHints.swift#L18-L67)）；Qwen3-ASR 20 词 / 200 字符（[SherpaService.swift L374-L391](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/SherpaService.swift#L374-L391)）；Custom Endpoint 600 字符（[CustomEndpointService.swift L251-L266](https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/CustomEndpointService.swift#L251-L266)）。

### 1.9 macOS 特有 API 依赖

| API / 框架 | 使用位置（VocaMac） | 作用 | 可移植性 |
|---|---|---|---|
| SwiftUI / AppKit / Combine | Views、`AppState`、`CorrectionObserver`（`import AppKit`） | 设置页、菜单、焦点应用 `NSWorkspace` | 不可移植（CLI/Neovim 用 JSON 协议） |
| Foundation `NSRegularExpression` / `JSONSerialization` / `JSONEncoder` / `UserDefaults` | `DictionaryCorrector`、`DictionaryTransfer`、`AppState+Dictionary` | 文本匹配、导入导出、持久化 | 逻辑可重写为 Rust（regex 依赖需评估），UserDefaults 改为 SQLite |
| `UniformTypeIdentifiers` (`UTType`) | `DictionaryTransferFormat.contentType`、文件面板 | 文件类型与面板过滤 | 不可移植，格式检测改扩展名/内容嗅探 |
| `NaturalLanguage` (`NLTagger` lexicalClass) | `DictionaryCorrector.keepsOrdinaryWord` | 判断冠词后普通词是否应保持小写 | 不可移植；CLI 无 NLP/模型，需以词性/普通词表替代或放弃该启发式 |
| `NSSpellChecker` (`SpellingOracle`) | `AccessibilityTextReader.swift L575-L610` | 判断单词是否普通词（用于单普通词替换保护、自动学习判断、fuzzy 跳过、屏幕词过滤） | 不可移植；可用构建期/静态 common-word 列表近似，但多语言质量下降 |
| Accessibility (`AXUIElement`, `AXSecureTextField`) | `AccessibilityTextReader`、`ScreenContextTerms`、`CorrectionObserver`、`TextInjector` | 读焦点字段/屏幕词、监听编辑、注入文本、跳过密码字段 | 不可移植；s2t-memory 以 stdin 文本/Neovim 确认窗为输入边界，屏幕上下文不应进入 v1 |
| `AVFoundation` (`AVAudioEngine`) | `AppState+Dictionary.startTeachingTake/finishTeachingTake` | 语音教词录音 | 不可移植到 CLI；若未来做，应由外部工具/客户端采集后传文本 |
| AppKit 面板 `NSOpenPanel`/`NSSavePanel` | `CalmDictionaryPage` | 导入/导出文件选择 | 不可移植；CLI 用路径参数与权限检查 |
| FluidAudio (`CtcModelVariant.ctc110m`) | `ParakeetVocabularyBoost` | 声学 vocabulary boost（~98 MB 模型） | 不可移植且属模型推理，超出 v1 范围 |
| 纯 Swift 算法 `DoubleMetaphone` / `Soundex` / `Levenshtein` | `DictionaryCorrector`、`CorrectionLearner` | 英文近音/拼写距离 | 算法可独立参考；DoubleMetaphone 注明移植自 Apache Commons Codec（Apache-2.0），复制前需保留许可/或自行实现 |

### 1.10 AGPL-3.0 对借鉴/移植的影响

- 【源码已验证】VocaMac 根 `LICENSE` 是 GNU Affero General Public License v3（`GNU AFFERO GENERAL PUBLIC LICENSE Version 3, 19 November 2007`），README 标注 “[AGPL-3.0](LICENSE)”。仓库文本未写 “or any later version”；保守按 **AGPL-3.0-only** 处理。s2t-memory workspace 许可证为 `MIT`（`Cargo.toml`）。
- 【源码推断，非法律意见】**直接复制源码**（哪怕是一个 `DictionaryTransfer` 解析器或 `PersonalDictionary` 结构体）进 s2t-memory，属于制作衍生作品；分发时必须按 AGPL-3.0 兼容条款提供完整对应源码并保留版权/许可声明，不能只以 MIT 发布整体。AGPL §13 的“通过网络交互”条款对纯本地 CLI 是否触发取决于部署形态（无网络服务时通常不是触发点），但分发/拷贝本身已触发 AGPL 义务。
- 【源码推断】测试夹具/样本/文案也受版权保护；不要复制 `Tests/` 中的断言或文档大段文字。VocaMac 内注明 “Ported from Apache Commons Codec” 的 DoubleMetaphone 仍应按 Apache-2.0 保留声明（若复制），但该文件不是 VocaMac 原创。
- 【建议】**只借鉴行为、格式、边界与产品流程，重新实现**。可独立实现的内容包括：VocaMac CSV/JSON/纯文本导入导出格式（事实性接口/互操作格式通常不受版权保护，但不应逐行照抄解析代码）、导入预览/重复/冲突规则、多 spoken form、dismissed 抑制、60 天未使用提示、WordTeaching 的“用户说词→record 误听”工作流（在需要时重新设计）。不得复制 Swift 源码、测试夹具、图片/文案或 VoiceInk 测试 fixture。任何“移植”入库前建议由法务复核。
- 【建议】s2t-memory 已有“仅本地离线、MIT、无网络/无 daemon”的约束；若未来考虑引用 VocaMac 代码，应改为独立 crate/独立二进制并明确许可，否则不引入。

### 1.11 哪些能力适合移植到 CLI + Neovim（s2t-memory），哪些不适合

| VocaMac 能力 | 适合性 | 说明 / s2t-memory 适配方式 |
|---|---|---|
| Vocabulary 与 Replacement 分离 | 适合（需改造） | s2t-memory 四类数据（Vocabulary/Correction/Pronunciation/Protection）分开建模；但 v1 只做**精确、区分大小写**匹配，不能照搬 VocaMac 的大小写不敏感和 normalized key 替换语义 |
| 多 spoken form（同 target 多 heard） | 适合 | 作为 Correction 的 aliases/多个 source 行，保留稳定 entry key 与来源；仍按 v1 精确匹配 |
| 导入预览（new/duplicate/skipped/plan） | 适合 | 与 s2t-memory `memory import` 预览重复/冲突思路一致；外部词典还需展示冲突/个人规则遮蔽/许可证/版本 diff |
| CSV/JSON/纯文本导入导出 | 适合（作为兼容适配器） | 支持作为**导入适配器**；推荐统一转成 `pack.json` + `entries.jsonl` 规范格式；导出规则保持现有 `memory export` JSON 不变 |
| 冲突检测（shared spoken form） | 部分适合 | VocaMac 只查 exact shared form 且忽略大小写；外部词典需跨词典、文件内、与个人规则、保护上下文、别名展开等多层冲突检测 |
| 持久 dismissed / Undo | 适合 | 映射为 `dictionary_decisions`（suppress/pin）与个人规则 undo 语义；注意 `rejected` 与 `disabled` 已有持久抑制，外部决策不能丢失 |
| 使用频率 `TermUsage` 与 hint 裁剪排序 | 部分适合 | s2t-memory 不向 ASR 传 hints；`correct` 是只读且每次基于规则，不能因统计写库。只能作为管理/诊断信息或由显式事件记录；不要为统计污染个人学习数据 |
| 60 天未使用提示 | 部分适合 | 个人规则有 30 天 cleanup（pending/paused/evidence）；外部词典不应因没说话被自动删；可作为 `dictionary list --unused` 建议（需独立使用统计源，默认关闭） |
| 语音教词（真实录音→误听文本） | 不适合放入核心 CLI | 需要音频采集/ASR 模型；s2t-memory 只处理文本。若要复用该思想，应由 S2T.nvim 或外部工具生成 `source→target` 候选并走普通导入/审核 |
| 屏幕上下文词 | 不适合 v1 | 依赖 Accessibility/桌面应用；违反 s2t-memory 的隐私边界与离线协议；Neovim 上下文若要进入，需单独的显式协议与隐私设计 |
| `NSSpellChecker` / `NLTagger` | 不适合 | macOS 专有、跨平台不可用且引入 NLP/系统依赖风险；可在构建期用静态 common-word 列表做风险过滤 |
| 英文 Double Metaphone / Soundex 模糊匹配 | 不适合 v1 | s2t-memory v1 坚持 exact case-sensitive；模糊同音属于后续研究项（本研究其他文档另行评估），不应由 VocaMac 直接引入 |
| 自动学习（`.automatic` 无确认写入、Undo） | 不适合照搬 | s2t-memory 要求待审 `pending` 人工批准；外部词典也不能自动变 active。可借鉴 Undo/撤销体验到 `memory review`，但状态机保持 pending/active/paused/rejected/disabled |
| 数据模型（无 scope/来源/版本/拒绝态） | 不适合 | 需要 §2 的 pack/version/entries/decisions 独立模型并与 `rules` 对齐 |
| AGPL Swift 源码 | 禁止直接复制 | 见 §1.10；只按行为重写 |

---

## 2. 外部词典架构设计

### 2.1 与 s2t-memory 现有状态机的对齐事实

在给方案前，先列出当前产品代码里不能破坏的事实（【源码已验证】，文件均在 `/Users/pittcat/Dev/lua/s2t-memory`）：

| 事实 | 位置 | 对外部词典设计的约束 |
|---|---|---|
| 协议 `v=1`，schema 2；`memory init` 返回 `schema_version=2`、`policy_version=dynamic-v1`；旧客户端只接受 `schema_version <= 1`，schema 2 已需兼容处理 | `crates/memory-cli/src/commands.rs`、`docs/protocol-v1.md` | 若新增词典表使 schema 变成 3，必须按仓库规范更新 `VERSION_STRING`、协议/运维文档与 S2T.nvim 兼容校验；旧响应字段含义不能变 |
| `rules` 仅 `scope='personal'`，`state ∈ pending/active/paused/rejected/disabled`，`origin ∈ learned/manual/imported`，`revision >= 1`，`CHECK(source <> target)`，`UNIQUE(scope, source, target)`，部分唯一索引 `rules_active_source ON rules(scope, source) WHERE state='active'` | `crates/memory-storage/migrations/0001_init.sql` | 每个 source 同时最多一条 active 个人规则；不能把外部词典直接塞进 `rules` 当作普通 active 规则，否则会与个人规则互斥/抢占唯一索引 |
| `evidence` 仅 `kind ∈ correction/reverted/paused/manual/imported`，引用 `rules(id)` 与 `commits(utterance_id)`；`rule_meta` 有 `confirmed_revision`、`auto_*`；`observations` 按 `(scope, source, target, utterance_id)` 去重并带 category；`competitions` 记录源竞争 | `0001_init.sql`、`0002_learning.sql` | 外部词典不应写 `evidence`/`observations`/`daily_stats`/`competitions`，否则会伪造个人学习票数、污染 `policy shadow/auto` 评估与统计 |
| `learn`：核对 `db_generation`、24h 接受窗口、`event_id`/`utterance_id` 去重；仅 `asr` 阶段生成候选；`rejected_suppressed`、`disabled_suppressed`（新观察模式另有 `paused_suppressed`）；完整精确改回 active `applied` 引用才暂停（匹配 `rule_id` + `revision`），返回 `paused`；清理 30 天过期 pending/paused/evidence/observations/competitions/commits | `crates/memory-storage/src/repository.rs` `learn` / `learn_experiment` / `cleanup_in_tx`、`docs/protocol-v1.md` | 外部词典不能借 `learn` 自动写入，也不能把外部匹配当成 `applied` 后走个人 `paused` 暂停（除非扩展语义单独记录外部决策） |
| `correct`：用只读连接在一个读事务中读取 `db_generation` 与 `SELECT id, revision, source, target FROM rules WHERE state='active' ORDER BY id ASC`；核心跳过 ≤1 字素、ASCII 边界检查、路径/URL/命令/参数/密钥保护；排序 `start asc, end desc, rule_id asc, revision asc`，交叉冲突跳过，一次构造输出不递归 | `crates/memory-storage/src/repository.rs` `ReadOnlyStore::active_snapshot`、`crates/memory-core/src/matching.rs` | 外部 active 规则必须在同一只读快照中与个人 active 合并后再交给核心；核心保护对两种来源**无条件生效**；需要稳定的合成 `rule_id`/revision 排序与附加 provenance 字段 |
| 缺失/损坏/新 schema/只读打开失败时 `correct` fail-open：原文、`applied:[]`、`db_generation:null`、`not_ready:true`、exit 0 | `docs/protocol-v1.md`、`crates/memory-cli/src/commands.rs` | 词典表读取失败不能导致部分替换或崩溃；应沿用 fail-open 或明确降级（建议任何词典读取失败也整体 fail-open） |
| `memory import` 仅接受 `kind=s2t-memory-export`、`v=1`；先整体校验，预览 duplicates/conflicts，`--apply` 时新规则统一 `pending` + `origin=imported`，不覆盖已有规则；`memory export` 只含规则与版本字段，不含证据/ID | `repository.rs` `import_document`/`export_document`、`docs/protocol-v1.md` | 外部词典应作为**独立导入通道**（如 `memory dictionary ...`），不要复用 `s2t-memory-export` 文档格式；规则导出不应突然包含外部词典内容（除非显式选项） |
| `memory clear --yes` 删除全部规则/证据/去重/观察/统计/竞争/元数据，重置策略并更换 `db_generation`；`memory cleanup` 删除 >30 天 pending/paused 及关联 evidence（active 保留） | `repository.rs` `clear` / `cleanup_in_tx` | 外部词典表不能被 `cleanup` 当 pending 删除；`clear --yes` 是否连带卸掉词典需要显式产品决定（建议默认不卸载，另设 `memory dictionary clear`） |
| `policy` 三模式 `legacy/shadow/auto` 是**个人学习策略**；`target_confirmed` 只认 `scope=personal`、`state=active` 且 `confirmed_revision == revision` 的规则；`auto` 只晋升 `origin=learned` 且带 `experiment_policy_version` 的 pending | `crates/memory-storage/src/experiment.rs`、`docs/protocol-v1.md` | 外部词典不得计入 `target_confirmed`、不得写入 `observations` 或 `experiment_policy_version`；`dictionary` 的 shadow/suggest/active 模式与 `policy` 正交 |

> 结论：【建议】外部词典使用**独立表 + 运行时 effective resolver**，只在 `correct` 读取时合并到一份 `ActiveRule` 列表；个人 `rules` 表仍是个人决定的唯一真相源（source of truth），外部条目只通过显式“提升为个人规则”进入 `rules`。

### 2.2 四类数据模型

【建议】将外部词典内容抽象为四类（`kind`），避免 VocaMac 那种 vocabulary 同时承担提示/匹配/模糊替换的混合语义：

| 类型 | 语义 | 字段（规范模型） | 在 s2t-memory 的行为 | 典型来源 / 例子 |
|---|---|---|---|---|
| **Vocabulary** | 规范术语/专有名词白名单；不对应替换目标（除非同时有 Correction） | `term`（规范拼写）、`language?`、`tags?`、`weight?`、`source_note?` | MVP：存储、用于 `dictionary list/explain` 与风险过滤（如阻止将术语改写成其他形式、term 保护/未来 hints 导出），**不自行替换文本**。若要类似 VocaMac“voca mac → VocaMac”的 Respelling，应由显式 Correction 或单独的 `normalization` 规则表达，避免隐式改动 | THUOCL 词表、rime-ice 词条、项目术语表；`Kubernetes`, `PostgreSQL`, `Neovim` |
| **Correction** | 源文本 → 目标文本的精确映射（v1 语义：大小写敏感、UTF-8 字节区间、边界/保护由核心控制） | `source`（一个触发形式；多别名拆成多条或 `aliases` 展开）、`target`、`case_sensitive`（MVP 固定 true）、`priority?`、`tags?`、`note?` | 通过 resolver 成为 effective active 候选；经核心 `correct` 匹配/边界/保护后应用；`applied` 带来源 provenance；用户精确改回会写入外部抑制决策而非个人规则 | VocaMac replacement、CapsWriter `target | alias`、人工整理的 `牛维姆 → Neovim`、VoiceInk replacements |
| **Pronunciation** | 一个术语有多个发音/多音译/多别名（**声明式的 spoken forms**，不等同于完整 ASR 错误映射） | `term`、`readings/spoken_forms: [string]`、`language?`、`provenance?`（如 pinyin-data、人工） | MVP：存储并参与 `dictionary explain` / 生成候选建议（`suggest`/`shadow`），可以展开为“alias → term”的**建议** Correction，但不得自动进入 active；或作为 `Protection`/term 的别名元数据。绝不能把输入法候选当成 active 错误映射 | 用户给 Claude 录入 `克劳德/克劳得/cloud`；rime/pinyin 数据生成的多读音；CapsWriter aliases |
| **Protection** | 禁止替换、上下文保护、拒绝映射/黑名单 | 子类型：`protect_term`（该 term/触发形式永不替换）、`context_block`（命中附近出现这些词则不替换）、`deny_mapping`（明确拒绝某 source→target，等价于外部抑制） | 在 effective resolver 与核心匹配前作为**硬否决**：命中受保护 term/上下文/deny 时跳过替换；外部 Protection 只能**增加**保护，不能关闭内置的路径/URL/命令/参数/密钥/单字素保护 | CapsWriter `~~~ weather | sky` 黑名单、项目禁改词表、个人拒绝的外部词条 |

关键区分：
- 【建议】Vocabulary 与 Correction 是不同 kind：同一字符串可同时存在（Vocabulary 保护规范拼写 + Correction 将某个误听形式改为它），但 Vocabulary 自身不会替换句子；这样可避免 VocaMac 式的隐式大写/连接修正带来的不可预测性。
- 【建议】Pronunciation 的“多音译/多别名”是**词条作者显式声明**的字符串集合，不是运行时自动用拼音猜。若要从 pinyin 数据自动生成，必须离线在 build 阶段生成并标记 `derivation`，只进入 `suggest/shadow`，不能自动 active。
- 【建议】Protection 分为“保护性条目”与“上下文黑名单”，并始终叠加内置保护；外部 `deny_mapping` 永远优先于任何外部/个人 Correction？需要细化：个人 active 规则与外部 deny 冲突时，**个人 active 仍优先**（外部不能覆盖个人决定），但外部 deny 可阻止外部词典自身条目；内置保护始终最高。见 §2.7 优先级表。

### 2.3 格式对比

| 格式 | 结构与注释 | 多别名 / 元数据 | 解析与依赖 | 可读/可 diff | 安全与风险 | 结论 / 角色 |
|---|---|---|---|---|---|---|
| **TXT**（VocaMac plain；一行一词/`->` 替换，`#` 注释） | 极简，无字段 schema；依赖约定 | 不支持多字段；`heard -> text` 只能表达简单映射；无版本/来源 | 自写行解析；无依赖 | 高；但歧义（含 `->` 的词） | 易与普通文本混淆；无法表达保护/别名/发音/许可证 | 仅作为**轻量导入适配器**（兼容 VocaMac/现有用户词表），非规范格式 |
| **TSV**（THUOCL、Rime 正文、libime text：`word\tpinyin[\tweight]`） | 列由表头/上下文约定；Rime 用 YAML front matter；通常无内联注释（Rime 用 `#`） | 可放多列（别名/权重/来源）；需转义 Tab/换行/引号 | 简单 split；注意单元格内换行/转义与表头识别 | 高（适合 Excel/表格）；列顺序易错 | 无 schema 校验时容易列错；Tab 与多音译的逗号/引号规则要明确 | 适合批量词表/导入；Rime `.dict.yaml` 作为专门格式单独处理；**可作为源文件的可选输入**，但规范源建议 JSONL |
| **CSV**（VocaMac `type,heard,text`；RFC 4180） | 表头 + 引号转义，支持换行；逗号分隔 | 可用列表达 type/heard/text；多别名在单 cell 用逗号 | 需 RFC 4180 解析（自写或 csv crate；注意依赖策略）；VocaMac 按首行嗅探 Tab/逗号 | 高；Excel 友好；diff 列易读 | 宽松启发式可能误读；多别名逗号与 CSV 分隔符冲突需引号 | **导入/导出互操作适配器**（VocaMac 兼容），不建议作为规范 pack 源 |
| **JSON**（VocaMac export、VoiceInk、manifest） | 对象/数组，无注释（JSONC 非标准）；可嵌套 | 版本字段、对象字段可表达元数据；VocaMac `version:1` | `serde_json` 已在依赖中；大文件需整体加载 | 可读但大文件 diff 噪声 | 宽松解析（VocaMac 多 key 别名）可能接受歧义；无 schema 约束 | **manifest 与交换格式**；单个 JSON 大数组不利于流式与行级错误定位 |
| **JSONL**（每行一个 JSON 对象） | 每行独立对象；标准 JSONL 无注释（可用 `#` 自定义但非标准） | 每行可带 kind/source/target/tags/note；行号即位置；可流式 | 逐行 `serde_json` 解析；坏行可精确定位 | diff 友好、追加/删除稳定 | 无顶层 schema 时需 manifest 校验；恶意超大行需限长 | **推荐规范源格式（entries.jsonl）**，配合 `pack.json` manifest |
| **TOML** | 表/数组 + 注释；适合小配置 | 元数据/少量条目清晰；大量条目数十万行冗长 | 需 `toml` crate（当前依赖未含，需按 `docs/dependencies.md` 评估） | 高（注释好）；大列表可读性下降 | 解析器成熟；仍应限长度/深度 | 适合 **manifest 备选**（若不想 JSON）；不建议作为百万级 entries 主格式 |
| **YAML** | 缩进/锚点/多文档；Rime 用 YAML front matter + TSV 正文 | Rime 表达 name/version/sort/import_tables/columns | 完整 YAML parser 复杂、易受 alias/大文件影响；Rime 实际是“YAML 头 + 行 TSV”而非纯 YAML | 人写友好；缩进易错；大文件 diff 噪音 | YAML 解析安全/实现成本高；锚点展开可造成 DoS | **仅支持 Rime `.dict.yaml` 专用导入器**（解析受限 front matter + TSV），不作为通用格式 |
| **SQLite**（s2t-memory 运行时） | 事务、索引、外键、二进制；schema 版本化 | 任意元数据/多表关联/来源追踪；版本/决策表 | `rusqlite` bundled 已有；读写事务熟悉 | 不适合人直接编辑；需 CLI/只读 sqlite3 查询 | 需权限 `0600`、迁移/备份、事务；损坏需 fail-open | **推荐运行时格式**（独立词典表/快照，非源文件） |
| **Rime Dictionary**（`.dict.yaml`） | front matter（`name`,`version`,`sort`,`columns`,`import_tables`）+ 正文 `text\tpinyin\tweight`（列可缺省；`tencent` 只有 `text\tweight`；搜狗源只有 `text`） | 权重/pinyin/多音（同一词多行多读音）；无 license/来源元数据字段（靠注释） | 自写受限解析器（front matter + tab split）；十万~百万行需注意内存 | 用户/输入法生态熟悉；体积大（rime-ice 单 `tencent` 17MB，`base` 16MB） | 可能缺 pinyin、含区域/网络噪声；GPL/上游许可证复杂；`import_tables` 可指向其他文件（导入器需展开并防路径遍历） | **导入适配器**（词表/候选读音）；不得默认把 Rime 数据打包进 MIT 产品（见 §3） |
| **CapsWriter `hot.txt`**（`target | alias1 | alias2 ~~~ blacklist1 | blacklist2`；`#` 注释） | 极简行语法；目标/别名/黑名单一体 | 天然表达“一术语多别名”与“上下文黑名单”；无版本/来源/权重/词性/许可证字段 | 自写行解析（split `|`、`~~~`）；CapsWriter-Offline/asr-hotword 用音素匹配，但格式可独立复用 | 对人类很紧凑；但 `|`/`~~~` 转义规则未定义 | 无声明式多行/多字段；`|` 出现在目标中会歧义；黑名单语义需明确窗口 | **导入适配器**（Correction + Protection 参考语法）；不直接作为运行时格式 |
| **libime text / mschxudp**（补充） | libime：`word\tpinyin\tweight` 文本与二进制互转（`libime_pinyindict`）；mschxudp：Windows 微软拼音二进制（magic `mschxudp`，64-byte header，UTF-16LE records，pinyin `a-z` + `'`，word ≤64 UTF-16 单元，position 1..9） | mschxudp 无音调/无来源/无 license；libime 文本无元数据 | 二进制需专用解析器；libime text 是 TSV 变体 | 二进制不可读；文本可读 | 输入法专有格式，无音调/多音译；不适合直接作为 s2t 运行时 | 生态参考/第三方转换目标；不推荐 s2t 运行时采用 |

【实际运行已验证】格式规模证据见 `research/asr-correction/results/vocamac/lexicon_stats.json`；样本见 `results/vocamac/samples/`。关键观察：
- rime-ice `cn_dicts/base.dict.yaml` 为 front matter + `text\tpinyin\tweight`（`base` 543,433 行）；`tencent.dict.yaml` 明确 `columns: text, weight`，**无拼音列**（981,545 行）；`en.dict.yaml` 第二列是英文词形/别名而非拼音（21,357 行）。
- rime-ice-ziranma 的搜狗派生三文件 `columns: text`（260,863 + 64,436 + 1,858 行），**没有拼音**，说明“搜狗词表转 Rime”通常依赖 Rime 自动注音（G2P），不能直接当发音索引。
- `fcitx5-chinese-addons/tools/scel2org5.cpp` 实现 Sogou `.scel` 二进制解析（固定 header/section offsets、UTF-16LE 元数据、pinyin index、entries/phrases、DEL table），转出的文本是 `word\tpinyin\t0`；`libime` 的 `libime_pinyindict` 负责 libime text ↔ binary。
- CapsWriter 与 asr-hotword 的 `hot.txt` 语法支持 `target | alias ... ~~~ blacklist ...`；asr-hotword 5,234 条、31 个别名、2 行黑名单（本次统计）。其匹配是音素 RAG，不是 s2t 的 exact 规则，但**数据结构**值得参考。
- msp-dict 生成的是 Windows 微软拼音 `.dat`（mschxudp 二进制），不是 s2t 可读的文本；其 docs 说明 pinyin 来自上游、不做 G2P；上游许可证表（Rime-Frost/Rime-Ice GPL-3.0、mw2fcitx MIT、fcitx5-pinyin-zhwiki Unlicense、搜狗 scel 按来源条款）见 [download.md L162-L174](https://github.com/arbaleast/msp-dict/blob/650b8ac2146c58aab8baf5eae0253920fdc78793/docs/content/docs/dev/download.md#L162-L174)。

### 2.4 推荐源格式、运行时格式与转换机制

【建议】**源文件格式：pack 目录 = `pack.json`（manifest）+ `entries.jsonl`（规范条目）**。

`pack.json` 最小 schema 示例：

```json
{
  "format_version": 1,
  "id": "tech-terms-zh",
  "name": "中文技术术语表",
  "version": "2026.12.20",
  "license": {
    "spdx": "MIT",
    "url": "https://example.invalid/license",
    "attribution": "Synthetic example; no real text"
  },
  "source": {
    "url": "https://example.invalid/pack",
    "commit": "0000000000000000000000000000000000000000",
    "notes": "synthetic sample"
  },
  "converter": { "name": "manual", "version": "1" },
  "entries": "entries.jsonl",
  "entries_sha256": "<hex>",
  "counts": { "vocabulary": 1, "correction": 2, "pronunciation": 1, "protection": 1 },
  "min_protocol": 1
}
```

`entries.jsonl` 每行一个 JSON 对象（UTF-8 NFC 推荐但不强制；v1 匹配保留原字符串，不静默归一化），核心字段：

```jsonl
{"kind":"vocabulary","term":"Kubernetes"}
{"kind":"correction","source":"牛维姆","target":"Neovim","tags":["term"]}
{"kind":"correction","source":"get hub","target":"GitHub","aliases":["git hub"]}
{"kind":"pronunciation","term":"Claude","readings":["克劳德","克劳得","cloud"],"language":"zh"}
{"kind":"protection","protect_term":"weather"}
{"kind":"protection","context_block":["weather","sky"],"applies_to":"Claude"}
{"kind":"protection","deny_mapping":{"source":"claude","target":"Claude"}}
```

设计要点：
- 条目 key 规范：`kind + canonical fields`；别名在 build 时展开为多个 `correction` 触发行（保留同一 `entry_group`/provenance），避免运行时对逗号/数组做歧义解析；`source == target`、空串、超长、非法 UTF-8/控制字符在 build 时拒绝。
- 源格式人写便利性与机器可校验性平衡：JSONL 可以按行报错（`entries.jsonl:42`），大文件可流式校验；`pack.json` 承载版本、许可证、来源、哈希等生命周期必需元数据。TOML 可选作 manifest（小配置可读性更好），但需引入 `toml` crate 并遵循依赖政策；JSON 已用 `serde_json`，作为默认实现最省依赖。
- 兼容输入适配器（都输出同一规范中间模型）：VocaMac CSV/JSON/TXT、VoiceInk JSON、CapsWriter/asr-hotword `hot.txt`、THUOCL TSV、Rime `.dict.yaml`（仅前端/TSV 子集）、可选 Sogou `.scel`（外部脚本或独立 build tool，需 source license 声明；不进入核心 runtime）。
- 源格式校验：manifest 必填 id/name/version/license.spdx/source/entries_sha256；`entries_sha256` 对规范化的 entries 文件字节计算；安装前重新计算校验；许可证为 `NOASSERTION`/未声明时禁止进入 `active`（可 `disabled`/`shadow` 做本地分析）；记录 `trust` 级别（`builtin`/`curated`/`local`/`untrusted`，MVP 可只区分 `local`/`untrusted`）。

**运行时格式**：在 `memory.sqlite3` 内新增 schema 3 表（或经评估的独立只读 SQLite 快照 + 原子指针；推荐同库以保证 `correct` 单一读事务一致性）：

```sql
-- 概念 schema，非已实现迁移
dictionary_packs(
  id TEXT PRIMARY KEY,            -- pack id
  name TEXT NOT NULL,
  mode TEXT NOT NULL CHECK (mode IN ('disabled','shadow','suggest','active')),
  active_version INTEGER,         -- -> dictionary_versions.id
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
dictionary_versions(
  id INTEGER PRIMARY KEY,
  pack_id TEXT NOT NULL REFERENCES dictionary_packs(id) ON DELETE CASCADE,
  version TEXT NOT NULL,
  digest TEXT NOT NULL,           -- sha256(canonical entries + manifest)
  manifest_json TEXT NOT NULL,
  license_spdx TEXT NOT NULL,
  source_url TEXT, source_commit TEXT,
  installed_at TEXT NOT NULL,
  UNIQUE(pack_id, digest)
);
dictionary_entries(
  id INTEGER PRIMARY KEY,
  version_id INTEGER NOT NULL REFERENCES dictionary_versions(id) ON DELETE CASCADE,
  entry_key TEXT NOT NULL,        -- stable semantic key/hash
  kind TEXT NOT NULL CHECK (kind IN ('vocabulary','correction','pronunciation','protection')),
  source TEXT, target TEXT, term TEXT, readings_json TEXT,
  protection_json TEXT,
  line_no INTEGER,
  UNIQUE(version_id, entry_key)
);
dictionary_decisions(
  pack_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  source TEXT NOT NULL, target TEXT,  -- 语义 key，跨版本保留
  decision TEXT NOT NULL CHECK (decision IN ('suppress','pin','ignore','promote')),
  reason TEXT, decided_at TEXT NOT NULL,
  PRIMARY KEY(pack_id, kind, source, COALESCE(target,''))
);
```

- `correct` 运行时读取：在同一读事务中读取 `db_generation`、个人 active rules、active packs 的 effective corrections/protections；`correct` 完成后不写库。effective 规则可每次由 SQL/内存解析，或在 pack/decision 变更时原子重建 `dictionary_effective` 表（推荐，避免每次 `correct` 处理百万条）。effective 表的 `rule_id` 用稳定合成 ID，例如 `dict:<pack_id>:<entry_key>`（同源冲突合并时用固定主 pack/entry；多来源放 `provenance` JSON/独立表）。
- **转换机制**：`source file → format adapter → CanonicalPack（manifest + entries）→ validator（schema/limits/unicode/intra-conflict）→ dedupe + risk lint → staging version（不可变 digest）→ preview diff → user chooses mode → resolver/effective rebuild → correct`。所有第三方格式先转到 `CanonicalPack`，避免每种格式各自定义匹配语义；转换器不得联网，不执行源文件中的代码/正则/脚本。转换日志只输出行号/错误码/计数，不回显私密正文。
- 运行时条目规模控制：active 模式下建议只加载“通过校验且无跨 pack 冲突”的条目；大词表（百万级）应保留为 `vocabulary`/`suggest` 或按需筛选，不应整包 active 进入每次 `correct` 的规则集合（性能目标见 AGENTS.md：1000 active rules P95 ≤50ms；本研究性能数据由其他 Agent 测量）。

---

### 2.5 词典包管理全生命周期

【建议】定义 pack 状态机：`staged → installed(disabled) → shadow/suggest/active → superseded(旧版本回滚点) → uninstalled`。所有破坏性/写入操作必须由显式 CLI 命令触发并检查权限；`install/import` 默认 `disabled` 或 `suggest`，不自动 active。

| 阶段 | 输入 / 动作 | 写入与原子性 | 校验/输出 | 与现有 s2t 语义对齐 |
|---|---|---|---|---|
| **安装 install** | 本地 pack 目录/文件路径（无网络）；解析 manifest + entries；校验 sha256、schema、limits、license/source 字段 | 单事务写入 `dictionary_versions` + `dictionary_entries`，pack 默认 `disabled`；若已存在同 id+digest 则幂等 | 返回 pack id/version/digest/entry 计数/校验错误行号；不修改个人 `rules` | 不发 `db_generation` 轮换；`correct` 无影响（disabled） |
| **导入 import** | 第三方格式（VocaMac CSV/JSON/TXT、VoiceInk、CapsWriter hot.txt、Rime dict、THUOCL TSV 等）→ 先转换为 CanonicalPack | 默认只生成 staging/preview，不写 active；显式 `--install` 才写不可变快照 | 报告转换映射、丢弃行、冲突、许可证/来源缺失 | 不混用 `memory import`（个人规则导出格式） |
| **导出 export** | 个人规则导出保持现有 `memory export` 行为；词典包导出 `dictionary export --pack ID` 输出 manifest+entries（可选包含 decisions 作为独立文件，避免泄漏私人决定） | 只读，写出文件 `0600`（如导出个人数据） | 输出 canonical JSONL + manifest + sha256 | 个人规则导出格式不变；不包含外部词典内容 |
| **构建 build** | 可选离线 build（规范化、去重、排序、哈希、可含受限 G2P 生成 pronunciation index） | 不直接改 DB；产生可安装 staging snapshot | 确定性输出（字节级可复现）；转换工具/版本写入 manifest | 构建期 G2P 可使用 MIT 数据；运行时不做 G2P |
| **校验 validate** | schema/UTF-8/控制字符/长度/条目上限/source≠target/无效 skind/`aliases` 展开/文件内冲突/路径合法性/NFC 警告/许可证/风险规则 | 只读；失败不落盘 | 报告 `errors[]`（行号/字段/稳定错误码）与 `warnings[]`；硬错误阻止 install/update，警告需确认或进入 review | 对齐现有“先整体校验再写入”的 import 语义 |
| **预览 preview** | 比较新版本与当前 active version/个人规则/其他 packs：new/changed/removed/duplicates/conflicts/shadowed-by-personal/decisions-carried/policy-withheld | 只读（不切换版本） | 输出计数 + 样本列表（限制条数，输出不写 stderr 正文）；显示将保留/需要重新确认的用户决定 | 类似 `memory import --preview` 的 `duplicates`/`conflicts` 报告 |
| **去重 dedupe** | 文件内/跨 pack 按 `(kind, canonical trigger, target)` 去重；同 target 多个 alias 合并；同 source 多 target 不合并 | 在 build/effective 重建阶段完成；保留 provenance 多对多 | 报告 duplicate rows/来源包；不静默丢不同 target | 对应 VocaMac 同 target 合并 heard、重复计 duplicate 的可借鉴规则 |
| **冲突检测 conflict** | 文件内同 source 不同 target（硬错误）；跨 pack 同 source 不同 target（active 下 withhold）；与个人 active/rejected/disabled/paused 冲突（个人胜出/遮蔽）；与内置保护/外部保护冲突（保护胜出）；别名展开后冲突 | 只读分析；结果写入 effective 状态/explain，不静默改个人 rules | 稳定报告：`intra_file_conflict`、`cross_pack_conflict`、`personal_conflict`、`protected_source`、`ambiguous_alias`；带 entry_key/行号/pack id | 不改动现有 `rules` 冲突确认机制（`--confirm-conflict` 仅用于个人规则） |
| **启用/停用 enable/disable** | 设置 pack mode（disabled/shadow/suggest/active）；active 需要显式 `--approve`/`--confirm-active`（可带 `--force` 仅在有风险警告时，但不覆盖硬错误） | 单事务更新 mode + 重建 effective；不写个人 evidence/observations | 返回生效条目数/被屏蔽冲突数/风险警告 | 仅当 S2T.nvim `memory.mode=active` 且 pack active 时生效；personal active 始终优先 |
| **更新 update** | 安装新 version（旧版本保留为 `superseded`/已安装版本）→ 预览 diff → 原子切换 `active_version` | 一个事务切换指针并重建 effective；失败保持旧版本 active；旧版本不删除（可回滚） | 决定迁移报告：相同语义 key 的 suppress/pin 保留；target 变更的旧决定不自动套用，标记需复核；新增冲突列出 | 不修改个人 `rules`；不轮换 `db_generation`；若需要单独代次，加 `dictionary_generation`（见 §2.9） |
| **卸载 uninstall** | 删除 pack 的 versions/entries/effective 与其未提升条目；可保留 decisions 归档（可选 `--purge-decisions`） | 事务删除 pack 数据；个人 `rules`/`evidence`/`commits`/`observations` 完全不动；不轮换 `db_generation` | 返回移除条目数；若存在从该 pack 显式“提升为个人规则”的规则，保留并标记原来源已卸载 | 满足“卸载词典保留个人学习记忆”；与 `memory clear` 独立 |
| **回滚 rollback** | 切回先前安装的 version（按版本列表/`--to VERSION`），重建 effective；可由 update/升级触发 | 事务切换指针；旧版本数据保留；不写个人 rules | 决定按语义 key 重新附着；输出与目标版本的 diff 摘要 | 回滚只需词典表；不影响个人学习/策略；若 schema 升级回滚仍需按现有备份流程 |
| **版本管理** | pack version 字符串 + digest 唯一；版本列表/活跃指针/旧版本保留策略（按 max N 或用户清理）；manifest `format_version` 与 schema 兼容 | 元数据存入 `dictionary_versions`；不修改已安装版本内容（immutable） | 列出 `(version, digest, installed_at, active, source, license, counts)` | 不用个人 `rules.revision` 表达词典版本；不混用 `db_generation` |
| **来源追踪 source** | manifest 记录 source URL/commit/生成时间/转换链；每条 entry 带 `line_no`/entry hash；effective 输出 provenance（pack id/version/entry） | 只读元数据 + effective provenance 表/JSON | `dictionary explain --source X` 列出所有提供该 source 的 pack/version/entry 与当前决策 | 对齐 `memory explain --source` 的诊断风格，但独立数据 |
| **许可证追踪 license** | manifest 必填 SPDX/URL/attribution；pack 可标记 `redistributable`/`license_risk`；安装不强制 license 合法但 active 可要求非 `NOASSERTION`；导出附带 NOTICE | 元数据存 DB；不自动联网拉取 license | `dictionary list/show` 显示许可证与来源；审计报告可导出；GPL/未知许可证默认建议不打包分发 | 与 MIT 产品分发策略对齐；参考 msp-dict 的 upstream license 表做法 |

额外说明：
- 【建议】`install/update` 写入事务必须像 `memory init`/`learn` 一样单事务、失败回滚；迁移使用新的 `0003_dictionaries.sql`（追加，不修改已发布迁移）；迁移前按现有规则生成 `memory.sqlite3.bak.v2`（`0600`）。
- 【建议】pack 的 entries 不参与现有 `cleanup_in_tx` 的 30 天删除；个人 rules 的 cleanup 保持现状；`memory clear --yes` 是否清外部词典默认否（或提供 `--all` 显式选项），避免用户“清空记忆”误删已安装的公开词典；若产品希望一键清空需在 docs/protocol 明确并加确认。
- 【建议】“提升为个人规则（promote）”是唯一把外部条目写进 `rules` 的操作：用户显式执行 `memory dictionary promote --pack P --source S --target T [--state active|pending]`，写入 `scope=personal`、`origin=manual`（或 `imported`，建议 `manual` 表示用户确认）、正常 revision/过期清理/导出语义；此后卸载词典不影响该个人规则。外部自动 active 不应复制成个人规则，否则卸载会留下“幽灵规则”并污染个人学习。

### 2.6 运行模式评估（disabled / shadow / suggest / active）

| 模式 | 行为 | 是否改变 `correct` 输出 | 是否写个人表 | 适用场景 | 与现有模式关系 |
|---|---|---|---|---|---|
| **disabled** | 不加载/不解析包（或已安装但 resolver 忽略）；保留元数据/版本供以后启用或卸载 | 否 | 否 | 刚安装、license 待确认、调试、临时停用 | 与 S2T.nvim `memory.mode=off` 类似但作用域是单个 pack；插件 off 时整个 CLI 不调用 |
| **shadow** | 只读评估：对显式输入文本/本地语料（不落库）计算“若启用会命中哪些 entries、与个人规则冲突多少、覆盖样本数”；不产生 applied、不写统计/票数 | 否（`correct` 正常路径不应用 shadow 条目） | 否（不写 `observations`/`daily_stats`/`suggestions`） | 大词典启用前风险评估、比较 pack 版本、估计误替换率；离线 `dictionary shadow --text-file`/`dictionary explain` | 与 `memory policy=shadow` **无关**：后者是个人学习策略模拟，写 `daily_stats`；词典 shadow 不得写 `daily_stats`/`observations` |
| **suggest** | 只展示建议：在 `correct` 返回可选 `suggestions`（additive v1 字段，或独立 `memory dictionary suggest --text`）中列出匹配的 external entry + provenance/冲突信息；不修改展示文本、不自动写入个人 pending | 否（展示文本不变；需客户端校验新增字段） | 否（不写 rules/evidence/observations；只有用户显式接受/提升才写个人规则/决策） | 社区/未验证词包、输入法拼音生成的候选、个人想先看到建议再决定 | 与插件 `observe` 类似都是“只读观察”；但建议源独立，不改变 `observe:true` 返回原文/空 applied 的既有语义 |
| **active** | 进入 effective resolver：与个人 active rules 合并，经冲突/保护规则后由核心 `correct` 应用；`applied` 带 provenance；用户精确改回时写外部 suppression 决策 | 是（仅当 S2T.nvim 传给 `correct` 的调用方为 active 模式并实际启用；`observe=true` 仍返回原文） | 仅写词典表 `dictionary_decisions`（不在个人表）；不写 evidence/observations/daily_stats | 经过 pack 级审批的 curated/本地可信词包；个人规则最多作为优先覆盖 | 需要 **插件 `memory.mode=active` 且 pack active 且 resolver 无歧义** 三者同时成立；`memory policy`（legacy/shadow/auto）完全独立，不因外部 active 改变 |

- 【建议】模式组合优先级：`disabled` 永远不生效；即使 pack active，若 S2T.nvim `memory.mode=observe/off` 或 `correct` 请求 `observe=true`，输出仍不应用文本替换（保持现有 fail-open/observe 语义）。若 `memory.mode=active` 且 pack `shadow/suggest/disabled`，个人 active 规则仍正常应用，但外部条目不应用。
- 【建议】`suggest` 的协议实现应谨慎：`correct` 现有调用方对响应做严格校验（只接受已知字段/必须核对 range）。新增 `suggestions` 必须是 additive、可选、且客户端升级后使用；更稳妥的 MVP 是先提供只读 `memory dictionary suggest --text`（或 `explain`）而不改 `correct` 响应，待客户端验证后再加 additive 字段。
- 【建议】shadow 的运行不依赖每次听写；避免在 `correct` 中逐次写统计（`correct` 是只读路径，不能破坏一致性/性能）。可用 `dictionary shadow --pack P --file synthetic.txt` 或 `--limit N` 样本做 dry-run。

### 2.7 冲突与优先级决策（resolver）

【建议】effective resolver 的判定顺序（从高到低）：

1. **内置保护（不可关闭）**：`memory-core` 现有 `grapheme_count(source) <= 1` 跳过；完整 ASCII 边界；路径/URL/命令/参数/密钥上下文保护（`matching.rs`）。对**所有来源**（个人/外部）一视同仁，外部词典不能 override。
2. **个人决定（`rules` 中 scope=personal）**：
   - 个人 `active` 规则：按现有匹配/排序应用；对同一 source 的外部 correction 一律 shadowed（若 target 相同则个人来源优先，外部不重复应用；若 target 不同则个人 active 胜出，外部记 `personal_conflict`）。
   - 个人 `rejected`：同 `(source, target)` 的外部 correction 永久抑制（不可自动复活）；同 source 的其他 target 也标记冲突并默认 withhold（需显式决策），避免绕过用户拒绝。
   - 个人 `disabled`：与 rejected 同样抑制/冲突（现有 `disabled_suppressed` 语义对齐）。
   - 个人 `paused`：同 pair 外部抑制；同 source 其他 target 默认 withhold（用户曾改回），显示冲突。
   - 个人 `pending`：不是终态决定；不阻止外部 active（但 `explain` 列出 pending 候选与外部冲突）；若用户之后 approve 个人 pending，个人 active 立即胜出，外部转为 shadowed。
3. **外部 Protection**：`deny_mapping` 拒绝指定 source→target；`protect_term` 阻止该 term 的替换；`context_block` 在命中附近（窗口由实现定义，建议同句/行或固定词距）出现黑名单词时阻止。外部 protection 仅增加限制，不能删除内置保护或其他 pack 的 protection（pack 间 protection 并集）。
4. **外部 packs 之间的 correction 决议**：
   - 同 `(source, target)` 多个 pack：合并为一个 effective rule，provenance 列出全部来源；不冲突。
   - 同 `source` 不同 `target`：标为 `cross_pack_conflict`，默认 **withhold**（active 下不应用任何冲突项），在 `dictionary list/explain` 展示所有候选；用户可通过显式决策 `pin` 某 pack/target（或设置 pack 优先级）解除；没有“高优先级静默胜出”的默认规则。若一个 pack 声明该 source 为 `protect_term`/`deny_mapping`，保护优先使该 source 不替换并报告冲突。
   - 文件内同 source 不同 target：**硬错误**，整个 version 拒绝安装/更新（见 Q8），不进入上述跨 pack 决议。
5. **歧义/风险**：如果 source 只有 1 个 grapheme、或命中多种窗口/alias 组合、或 target 为空/恒等/超长、或 alias 展开冲突，则标记 `ambiguous`/`invalid` 并 withhold；`correct` 核心仍会按精确匹配规则再过滤一次（防御纵深）。

个人 `rules` 与外部状态交互表（针对同一 source 或同 pair）：

| 个人 `rules` 状态（同 source/pair） | 外部 correction 同 pair | 外部 correction 同 source 不同 target | 说明 |
|---|---|---|---|
| 无 | 可进 active（若 pack active 且无其他冲突） | 可进 active（同上） | 外部内部优先级/冲突按第 4 步 |
| `active` | 个人胜出；外部重复 shadowed | 个人胜出；外部 `personal_conflict` withheld | 不修改外部条目/决定；`explain` 可见 |
| `pending` | 不阻止外部；显示 conflict 信息 | 不阻止外部；显示 conflict 信息 | approve 后立即变 active 优先；不自动写外部决定 |
| `paused` | 外部同 pair 抑制（不复活） | 默认 withhold，需显式 pin/approve | 用户精确改回表示不接受该替换；避免外部绕过 |
| `rejected` | 永久抑制（跨 pack reimport 仍生效） | 默认 withhold，需显式解除 | 对齐 `rejected_suppressed`；外部决策持久 |
| `disabled` | 与 rejected 同抑制 | 默认 withhold | 对齐 `disabled_suppressed` |
| `deleted`/无记录 | 可进 active（除非外部 decision suppress） | 可进 active | `memory delete` 删个人规则后，外部词典仍可生效；若用户希望阻止需写外部 suppress；不要静默复活曾被拒绝的外部 decision |

- 【建议】外部 `correct` 实际应用后，如果用户在下一次 `learn` 中完整精确改回（现有 `analyze` `reverted` 语义），`learn` 需识别 synthetic `rule_id` 属于词典来源：在 `dictionary_decisions` 写 `suppress`（key 为 pack+kind+source+target，附 `reason='reverted'`, `decided_at`），**不创建反向个人规则、不写 evidence/observations、不增加个人 vote**。`LearnOutcome.paused` 保持个人语义（或仅在 additive 字段报告 `dictionary_suppressed`，需协议评估）；随后 `correct` 不再应用该外部条目（除非显式 unsuppress）。个人 `active` 规则的精确改回仍走现有 `paused` 状态机，不变。
- 【建议】若某 pack 被外部 revert 抑制，更新/回滚时该 decision 按语义 key 保留；如果新版本 target 变化，旧 `suppress` 不自动套用到新 target（进入 `needs_review`），避免“静默接受新目标”。

---

### 2.8 必须解决的 10 个问题（逐条回答）

以下回答均与 §2.1 的现有状态机对齐；每条给出结论、机制与边界。

#### (1) 多个词典包含相同词条

- 【建议】**按语义 key 去重合并，保留全部 provenance**。key 定义为 `(kind, source, target)`（Correction）或 `(kind, term)`（Vocabulary/Protection）；同 key 的多个 pack 条目在 effective 层只有一条规则，`provenance` 记录 `[pack_id, version, entry_key]` 列表。
- 多个相同 Correction 不会重复应用（核心只匹配一次；避免同起点 `rule_id` 排序产生不必要竞争）；相同 Vocabulary 只展示一次并列出所有来源；相同 Pronunciation 合并 readings 并在 explain 标记来源。
- 停用/卸载其中一个 pack 时只移除它的 provenance；若仍有其他 pack 提供同 key，effective 规则保持；全部来源移除才失效。更新时按 key 重算，不改变用户 decision（见 Q4）。
- 对齐现有 `UNIQUE(scope, source, target)`：外部 effective 表也对 `(kind, source, target)` 唯一（或每 source 仅一条 effective correction，冲突规则见 Q2），不会出现两条重复 active。

#### (2) 多个词典冲突映射

- 【建议】同一 Correction `source` 在不同 pack 映射到不同 `target` 时，标为 `cross_pack_conflict`，**默认在 `active` 下全部 withhold**，不采用“最后安装胜出/字典序胜出/高优先级静默覆盖”。
- 用户可通过显式命令解决：`dictionary pin --source S --target T --pack P`（写 `dictionary_decisions`，decision=`pin`），或为 pack 设置显式顺序后重新 preview；`suggest`/`shadow` 模式仍可展示所有候选供用户判断；`explain --source S` 必须显示冲突双方、各自来源、是否被 personal 遮蔽。
- 若冲突中的一方是 Protection 的 `deny_mapping`/`protect_term`，Protection 优先（该 source 不替换）；若一方是个人 active/rejected 等，按 §2.7 个人决定优先并记录 `personal_conflict`。
- 同一 pack 文件内部冲突属于构建/安装硬错误（见 Q8），不进入 resolver 的跨 pack 冲突集合。

#### (3) 个人记忆与外部词典冲突

- 【建议】**个人 `rules` 永远优先，外部词典不能覆盖个人决定；外部词典绝不写个人票数/证据**。
- 个人 active：同 source 外部 correction 一律 shadowed；同 target 时个人规则唯一生效并在 explain 标明 external 冗余；不同 target 时个人胜出，外部冲突可见但 withheld。
- 个人 rejected/disabled：同 `(source,target)` 外部条目永久抑制；同 source 其他 target 默认 withhold（需显式解除），防止外部词典把用户拒绝过的词悄悄换成另一个目标。
- 个人 paused：同 pair 外部抑制；同 source 其他 target 默认 withhold；原因是用户精确改回过该替换。
- 个人 pending：不是终态决定，不阻止外部 active，但 display/explain 标冲突；用户 approve pending 后立即 personal active 优先，外部被 shadowed（不自动删除外部条目，保留供以后查看/回滚）。
- 外部词典不会修改 `rules`、`evidence`、`observations`、`commits`、`competitions`、`daily_stats`，也不会让 `policy auto` 的 `target_confirmed` 变真（`experiment.rs` 只读 personal confirmed active）。外部匹配不产生个人学习票数；用户若想“把这个外部映射变我的规则”，使用显式 promote（写 `origin=manual`），而非伪造票数/imported 证据。
- 若用户通过 `learn` 精确改回外部应用的替换，只写 `dictionary_decisions(suppress)`（见 §2.7），不生成反向个人规则、不写 `evidence`。

#### (4) 词典更新后保留用户决定

- 【建议】安装新 version 为独立不可变快照，`dictionary_decisions` 使用**语义 key** `(pack_id, kind, source, target)`（不是行号/entry 行位置）作为主键；更新时按 key 迁移：
  - 完全相同的 entry（kind/source/target 不变）：保留 `suppress`/`pin`/`ignore`；
  - 旧 entry 删除：decision 归档保留（若以后回滚/重现可重新附着）；
  - 新 entry（新增 source/target）：无旧决定，按解析规则处理；若其 source 曾被同 pack 的旧 decision 以“同 source 不同 target”拒绝/抑制，则新 target 进入 `needs_review`（默认 withhold，不自动 active），在 update preview 中列出；
  - target 改变的同一 source：旧 `(source, old_target)` 的 suppress 不自动套用到 `(source, new_target)`；需用户确认；避免升级绕过用户曾拒绝的行为。
- 更新 preview 显示：保留的 decisions 数、需要复核的新映射、与个人规则新增冲突、移除条目；用户确认后才原子切换 `active_version`；更新失败保持旧版本，旧版本保留供 rollback（旧 version 的 decisions 仍按同一语义 key 查找）。
- 与个人 `rules` 的交互：更新不能修改/覆盖个人规则；若新版本引入与个人 active/rejected/disabled/paused 冲突的条目，按 §2.7 自动 shadowed/withheld，并在 update 报告中计数。

#### (5) 卸载词典保留个人学习记忆

- 【建议】外部词典与个人记忆**物理分表**：`dictionary_*` 表与 `rules`/`evidence`/`commits`/`observations`/`daily_stats`/`competitions` 完全分离；卸载时只删除该 pack 的 versions/entries/effective/provenance（以及按选项的 decisions），绝不删除或修改个人表。
- `uninstall` 不轮换 `db_generation`（该值语义与 personal clear 绑定）；正在进行的 `learn` 事件仍使用当前个人代次正常提交，不会因卸载词典被 `stale_generation` 拒绝；`correct` 下次读事务自然只看到剩余个人 active 与其它 active packs。
- 若某外部条目曾通过显式 `promote` 成为个人 `rules`（`origin=manual`），卸载后该规则保留（它已是个人资产）；`memory export` 仍只导出个人 rules（用户自己导出），不因卸载丢失；`explain` 可标明原 pack 已卸载。
- `memory cleanup` 的 30 天规则只针对个人 pending/paused 及 evidence；不得删除 dictionary entries；`memory clear --yes` 保持个人清理语义（建议不自动卸载 packs，单独命令管理，见 §2.5）。

#### (6) 同一词条来自多个词典

- 【建议】与 Q1 同一机制：effective 层去重、provenance 多来源；`dictionary explain --source S` 列出每个提供者 `(pack_id, version, kind, target, entry_key, line_no)` 及当前状态（active/shadowed/conflict/personal_suppressed/decision_suppressed）。
- 同 `(source,target)` 多来源只应用一次；`applied` 只报一个确定性 `rule_id`（建议以 lexicographically 最小 pack_id/entry_key 为主来源，附 `provenance` 数组或以 explain 查询），不重复输出同范围替换。
- 用户对某个 source 的 `suppress` 决策建议按 effective `(kind,source,target)` 全局生效（避免用户在一个 pack 禁用后另一个重复来源又复活）；若需仅屏蔽单个来源，可提供 `--pack` 维度的 decision（schema 支持 pack_id + optional scope）；`dictionary explain` 必须清楚展示当前 decision 的影响范围。
- 停用其中一个 pack 不影响另一个来源；若两个包同一 target 但一个被卸载，剩余仍生效。

#### (7) 已拒绝规则不因重新导入复活

- 【建议】三层持久抑制：
  1. 个人 `rules` 中 `rejected`/`disabled` 状态保留；resolver 在每次 effective 构建/读取时都检查个人规则所有状态（§2.7），因此重新安装/更新/导入相同外部条目仍被 `personal_conflict/suppressed`；现有 `learn` 的 `rejected_suppressed`/`disabled_suppressed` 逻辑保持不变。
  2. 外部 `dictionary_decisions` 中 `suppress` 永久保留（跨版本、跨重装相同 pack id / 相同语义 key；可归档但不因 reimport 删除）；只有显式 `dictionary unsuppress` 才清除。
  3. `memory import`（个人规则导出导入）继续遵守现有语义：已有 `(scope,source,target)` 返回 duplicate/`already_exists`，不覆盖 `rejected`；不会把 rejected 改回 pending。外部词典 `install/update` 默认不 active；同 id+digest 重装幂等，新 digest 也必须过 §2.7 与 decisions 检查。
- `memory delete <personal rule>` 按现有约定清除该规则/观察/竞争（之后可重新学习）；但它**不应清除外部 `dictionary_decisions`**；若用户删除个人规则后外部条目会重新成为候选，建议在 `explain`/`dictionary list` 显示，并保持外部 suppress 直到用户显式解除（避免“删除个人规则导致外部拒绝复活”）。
- 已 `disabled` 的外部 pack 不因重新导入/更新自动变 active；必须显式启用并过校验/审批。

#### (8) 同一文件内部不同目标冲突

- 【建议】在 `validate/build` 阶段按 `(kind, expanded_source/alias)` 聚合目标集合：
  - 同一触发形式（含 `aliases` 展开）映射多个不同 target → **硬错误**，报告所有冲突行号/字段，整个 pack version 拒绝安装/更新（MVP 不做“后者覆盖前者”或静默取第一条）；
  - 完全相同 `(source,target)` 重复行：去重并报 warning（重复计数），不计冲突；
  - 同一 target 多个 source/alias：合法；
  - Protection 与 Correction 同 source：保护优先并报 warning/冲突（若保护是 `deny_mapping` 明确针对该 target 则矫正条目被 block；是否硬错误可配置，MVP 建议 warning + resolver block）；
  - Vocabulary 与同词 Correction 可共存（Vocabulary 是规范词，Correction 可映射别的误听形式到它或从其映射出去；若 Vocabulary 的 `protect_term` 保护该词则阻止替换，需报告）。
- 校验器必须只读整文件、先报全部错误再退出；错误输出带稳定错误码（如 `intra_file_conflict`、`invalid_alias`、`duplicate_entry`），不包含私密正文。

#### (9) 大规模词典避免逐条人工审核

- 【建议】**pack 级审批 + 自动化校验 + 风险分层 + shadow 抽样**，而不是把 10 万条都变成 `pending` 让用户逐条 approve：
  1. 自动校验：schema/长度/空串/恒等/UTF-8/控制字符/文件内冲突/重复/别名展开；
  2. 风险 lint：单字素/1 字母 source（`memory-core` 永不自动应用，但仍标记）、高频普通词作为 source（stopword/common-word 表，或与拼写/词典源交叉）、过短 source（如 1–2 个拉丁字母）映射到长 target、target 含路径/URL/密钥样式、跨 pack 冲突、与个人 rejected/disabled/active 重叠、license 缺失；
  3. 抽样 preview：对风险条目全部列出 + 按确定性随机/分层抽样（如每类 N 条、总上限 M 条）展示 source→target/来源；
  4. `shadow` dry-run：对本地提供的样本/测试文本计算 would-apply 次数、命中样例、与个人规则冲突数、疑似误替换（如高频率词命中）——只返回统计/样本，不持久化正文；
  5. Pack/version 级显式审批后设置 `active`（或先 `suggest`）；高风险条目自动 withhold 到 `suggest`/冲突列表；个人 active/rejected 与后续 revert 决策继续作为逐条纠偏机制；
  6. 大包建议默认 `suggest`/`shadow`，用户可按 tag/来源/语言筛选 build 出小 pack 再 active；如果未来提供批量策略，只允许“pack 范围 + 规则化筛选 + 明确确认”，不把大量 pending 塞进个人 review 队列。
- 性能/交互边界：设置条目/字节上限（与 `memory` 输入上限分离，例如单 pack ≤ 200k 条、单条 source/target ≤ 2 KiB，具体值待性能测试）；`correct` 只使用 effective active 子集（不是百万全量）；列表/解释默认分页/限制输出；避免把整个词表回显到 stderr/stdout 日志。

#### (10) 防止不可信词典绕过现有保护机制

- 【建议】信任边界与硬规则：
  1. **保护在 core 中无条件执行**：`matching.rs` 的单字素跳过、完整边界、路径/URL/命令/参数/密钥上下文检查对个人和外部规则完全相同；外部 Protection 只可增加限制，不能关闭/覆盖内置保护，也不能声明“此规则忽略保护”；
  2. **外部词典纯声明式**：仅允许受限 JSON 字段（字符串/有限数组/枚举），禁止正则表达式、Lua/脚本/插件/hook、模板、表达式求值、网络/命令/文件路径引用；不要支持 YAML 锚点/合并键展开或任意 `import_tables` 路径（Rime 导入器若支持 import_tables，必须限制在 pack 目录内、拒绝 `..`/绝对路径/符号链接逃逸，或 MVP 仅允许单文件）；
  3. **解析资源限制**：最大 pack 字节/条目/行长度/字段长度/嵌套深度/别名数量；严格 UTF-8（拒绝非法字节）；拒绝 NUL/控制字符（除允许的换行/制表符策略）；限制 JSON 递归；对超大文件流式解析；
  4. **文件与权限**：pack 文件读取仅来自用户指定本地路径或数据目录内安装的 immutable 内容（`0600`/目录 `0700`）；安装复制后使用规范快照与 digest；导出临时文件 `0600`；拒绝通过 pack id/文件名路径穿越覆盖其它文件；不自动下载远程 URL（离线原则）；
  5. **信任级别与模式门控**：untrusted/local pack 默认 `disabled` 或 `suggest`；`active` 必须显式确认（可要求 `--confirm-active` 并显示风险/许可证/冲突摘要）；未声明许可证 `NOASSERTION` 禁止进入内置/分发 active 推荐；内置/curated 与第三方分开展示；
  6. **隔离个人状态**：外部词典不能写入/修改个人 `rules`/`evidence`/`observations`/`policy_state`/`db_generation`；`correct` 只读不写；`learn` 对外部 revert 只写 `dictionary_decisions`；不把外部内容拼入 prompt（s2t-memory 无 LLM），不把正文写 stderr；
  7. **冲突与降级**：任何跨 pack 冲突/ambiguity 默认 withhold；外部条目不能覆盖个人 rejected/disabled/paused/active；如果解析/读取失败，`correct` 按现有 fail-open 返回原文 + `not_ready:true`（不让部分外部规则生效造成不可预测的半替换）；
  8. **防误伤策略**：高频普通词/短词/单字素风险 lint；默认只允许 ≥2 graphemes（core 已跳过单字素，但应前置警告）；单次 `correct` 不需限制外部规则总数之外再加“最大替换次数”保护？【开放问题】可在后续实验评估但会改变现有核心行为，MVP 不建议改变 core 语义，先通过 pack 风险门控。
- 【源码推断】现有 s2t-memory 已有边界/保护测试与 fail-open 测试；外部规则接入后必须新增针对“外部词典尝试映射路径/URL/密钥/单字素/覆盖个人 rejected/跨 pack 冲突”的回归测试，确保保护不因来源字段旁路。

---

### 2.9 推荐数据流与最小可行范围（MVP）

```text
[源词典 pack 目录 / 第三方词表]
  pack.json（元数据: id/version/license/source/digest/trust）
  entries.jsonl（kind=vocabulary|correction|pronunciation|protection）
        │  离线：格式适配器（VocaMac CSV/JSON/TXT、VoiceInk、CapsWriter hot.txt、
        │        Rime .dict.yaml、THUOCL TSV、可选外部 .scel 转换产物）
        ▼
  CanonicalPack（规范化条目 + manifest）
        │  校验 validate：schema/长度/UTF-8/别名展开/文件内冲突/许可证/风险 lint
        │  去重 dedupe：文件内与跨 pack (kind,source,target) 合并 provenance
        ▼
  immutable dictionary_version（digest 唯一；staging）
        │  preview：diff/冲突/受个人规则遮蔽/可迁移 decisions
        ▼
  用户选择模式（disabled / shadow / suggest / active）+ 可选 pack 审批
        │  事务写 dictionary_packs/versions/entries/decisions/effective
        ▼
  effective resolver（单读事务快照）
     personal active rules  ─┐
     personal rejected/disabled/paused 决定 ─┤→ 冲突/保护合并 → effective active rules
     active packs corrections/protections ─┘
        │
        ▼
  correct（只读；stdin JSON → memory_core::correct（core 内置边界/保护）→ applied refs + provenance）
        │  输出 applied（rule_id/revision/from/to/source_bytes/display_bytes + 可选 origin/dictionary）
        ▼
  learn（个人 rules/evidence/observations 流程不变；外部 revert 仅写 dictionary_decisions）
```

**最小可行范围（MVP，建议）**：
1. **Schema/迁移**：追加 `0003_dictionaries.sql` 创建 `dictionary_packs`、`dictionary_versions`、`dictionary_entries`、`dictionary_decisions`（以及可选 `dictionary_effective`/provenance 表）；增加 schema 版本 3 的握手/文档/备份（`memory.sqlite3.bak.v2`）与旧客户端兼容校验；`memory init` 保持重复调用幂等。**或者**若产品暂不想升主 schema，可先实现为独立 `dictionaries.sqlite3` 但需明确 `correct` 读两个存储的一致性与 generation 方案（复杂度更高，故首选同库 schema 3）。
2. **模型**：完整存储 4 类 kind；运行时 MVP 只应用 `correction` + `protection`（`protect_term`/`context_block`/`deny_mapping`）；`vocabulary` 用于展示/风险过滤/protect 语义；`pronunciation` 存储并在 `suggest` 生成候选，不自动 active。
3. **格式**：规范 `pack.json` + `entries.jsonl`；适配器优先做 VocaMac CSV/JSON/TXT、CapsWriter `hot.txt`、Rime `.dict.yaml`（受限 front matter）、THUOCL TSV；不做运行时 Rime/微软 DAT/Sogou scel 解析（如需可离线独立转换脚本）。
4. **模式**：实现 `disabled`、`suggest`、`active`；`shadow` 作为离线 `dictionary shadow --pack P --file ...`/preview dry-run 统计（不要求每次听写落统计）；`active` 需显式批准且默认 withhold 所有跨包冲突/个人冲突/风险项。
5. **命令（建议命名）**：只读（不建库/不改库）：`memory dictionary list`、`show <id>`、`preview <path>`、`explain --source <word>`、`validate <path>`、`shadow --pack <id> --file <path>`、`suggest --text <text>`（或 stdin JSON，遵守隐私）；写（需要已初始化库，事务/`--yes`）：`install <path> [--mode disabled|suggest]`、`update <path> [--pack ID]`、`enable/disable <id>`、`pin`/`suppress`/`unsuppress`、`promote`、`rollback`、`remove --yes`、`export`。所有管理响应带 `v:1, ok:true`，错误码稳定、不 echo 正文。
6. **`correct` 协议扩展**：保持现有字段/语义；`applied[]` 可选 additions（如 `origin: "personal"|"dictionary"`, `dictionary: {id, version, entry}`）需协议文档、客户端校验与版本字符串更新；若暂不改响应，可先只对内部 effective 规则透传现有 `rule_id` 前缀 `dict:` 并在 `memory explain` 解释，但客户端可能假设 `rule_id` 为个人规则 ID，需先评估/测试。
7. **测试与回归**：核心 roundtrip/diff 不变；新增 storage/CLI 测试覆盖：外部包安装/更新/回滚/卸载不改个人表；个人 active/rejected/disabled/paused 优先；跨包冲突 withhold；文件内冲突拒绝；license/来源追踪；`correct` fail-open；外部规则尝试绕过路径/URL/密钥/单字素保护；`memory import/export/clear/cleanup` 与词典表隔离；大包解析上限。
8. **MVP 明确不做**：网络下载/自动更新、后台守护、Rime 运行时、输入法词库整包 active、拼音 G2P/分词/拼音模糊匹配、AI 分类、向量检索、Sogou scel 运行时解析、外部词典写入个人票数/自动晋升、UI 逐条审核海量词条。

---

## 3. 输入法词库生态

### 3.1 实际检查的资源（规模与格式以本次实测为准）

【实际运行已验证】统计脚本 `research/asr-correction/scripts/lexicon_stats.py` 输出见 `research/asr-correction/results/vocamac/lexicon_stats.json`；以下行数/条数为脚本对克隆内容解析结果（Rime 正文行含无拼音/重复行；去重词数为文本唯一数；英文/搜狗派生表无拼音列）。

| 资源 | URL / Commit | 许可证 | 实际规模（本次测量） | 格式 | 可用于 s2t 的什么 | 许可/质量风险 |
|---|---|---|---|---|---|---|
| **rime-ice（雾凇拼音）** | https://github.com/iDvel/rime-ice `a324536f...` | GPL-3.0-only（README §许可证） | 中文 6 个 dict 合计 **1,919,880 行**，去重词 **1,903,017**；英文 2 个 dict **23,987 行**。明细：`base` 543,433 行（全部带 pinyin）、`ext` 339,221、`tencent` 981,545（columns `text,weight`，**无拼音**）、`41448` 46,019、`8105` 8,757、`others` 905（633 行有拼音）；`en.dict` 21,357、`en_ext` 2,630 | Rime `.dict.yaml`：front matter + TSV；`base/ext/8105/41448` 有 pinyin；`tencent` 无 pinyin；`modern` 来源注释列出华宇野风/THUOCL/现代汉语常用词表/腾讯词向量等 | 大词表/术语发现；有拼音子集可作 **发音索引候选**；权重可用于排序；可转 vocabulary / pronunciation 候选 | GPL-3.0-only 数据不宜嵌入 MIT 产品分发；含腾讯词向量派生内容（上游条款需核实）；1.9M 规模远超 s2t active 目标；大量通用词/网络词噪声；无 ASR 错误映射 |
| **rime-ice-ziranma-zhengma-huma** | https://github.com/impishian/rime-ice-ziranma-zhengma-huma `5d38d878...` | GPL-3.0（内含搜狗派生词表，内容授权不明确） | 中文合计 **2,234,183 行**：base 536,025、ext 332,980、tencent 983,008（无拼音）、**搜狗派生** `sogou_biaozhun` 260,863 + `sogou_chengyu_poem_people_shenzhen` 64,436 + `sogou_network_pop_new_words` 1,858（`columns: text` 无拼音）；英文 21,775 行 | 同 Rime；搜狗派生条目只有 `text` 列，依赖 Rime 自动注音 | 仅作为“转换链/来源标注”研究案例；不可直接拿搜狗派生数据打包；可参考其词表融合方式 | GPL-3.0 + 搜狗细胞词库再分发条款不明；规模过大；无拼音列需 G2P；不适合 s2t 嵌入 |
| **msp-dict（微软拼音增强词库）** | https://github.com/arbaleast/msp-dict `650b8ac2...` | 工具代码 MIT；**上游词库数据各自协议**（见 docs/dev/download.md §3.6） | git 仓库不跟踪生成 `.dat`（`.gitignore` `*.dat`）；docs 快照：Lite 199,580（~9MB）、Standard 791,797（~40MB）、Full 2,236,386（~117MB）；仓库 78 个 Go 文件，134 tracked files | Go 构建流水线 + Sogou `.scel` 解析器 + Windows `mschxudp` 二进制输出；源为 Rime-Ice/Rime-Frost（GPL-3.0）、mw2fcitx（MIT）、fcitx5-pinyin-zhwiki（Unlicense）、可选用户放置 `.scel` | 参考**词源下载/合并/许可证清单/多档配额/二进制格式/可复现构建**；可借鉴 TSV 规范与 source catalog；不直接提供可嵌入 s2t 的开放数据 | 数据不在 git；上游 GPL-3.0 与搜狗 scel 授权混合；mschxudp 用于 Windows 输入法而非 ASR；公告明确不做 G2P；不能把 MIT 工具许可误认为数据许可 |
| **rime-luna-pinyin（明月拼音）** | https://github.com/rime/rime-luna-pinyin `f37b542c...` | LGPL-3.0 | `luna_pinyin.dict.yaml` **70,743 行**，去重词 **62,077**，全部带 pinyin；文件 890KB | Rime `.dict.yaml`：front matter + TSV `text\tpinyin`；来源注释含 CC-CEDICT、Android PinyinIME、Chewing、OpenCC 等 | 较小、干净的 Rime 词表 + 拼音；适合验证 Rime 导入器/发音索引；可用于词表与读音（注意 LGPL） | LGPL-3.0 数据再分发需遵守；词表偏通用/繁体混合；无 ASR 错误映射；不含技术术语专表 |
| **fcitx5-chinese-addons / libime** | https://github.com/fcitx/fcitx5-chinese-addons `b3f3e771...`；https://github.com/fcitx/libime `edca63e6...` | LGPL-2.1+（README、COPYING、LICENSES、REUSE） | 仓库不含大规模词库：`im/pinyin/chaizi.txt` 181K、symbols 97K；libime 提供 pinyin dict 文本↔二进制工具；`scel2org5.cpp` 完整 Sogou `.scel` 解析（header/UTF-16LE metadata/pinyin index/phrases/del table） | libime pinyin text 格式（`word\tpinyin\tweight`）+ binary；`scel2org5` 输出 `word\tpinyin\t0`；C++/CMake | 参考**Sogou scel 解析、pinyin dict 文本格式、二进制转换工具**；可学习其 header/offset 校验；不直接提供可打包的开源词表 | LGPL 代码不要复制（独立重写解析）；scel 内容版权归搜狗/来源；libime 数据包需另取且遵循其许可 |
| **THUOCL** | https://github.com/thunlp/THUOCL `a30ce79d...` | MIT | 11 个领域文件 **157,172 行**：IT 16,000、医疗 18,749、地名 44,804、历史名人 13,658、诗词 13,703、法律 9,896、食品 8,974、成语 8,519、财经 3,830、汽车 1,752、动物 17,287 | TSV：`词\tDF`（Document Frequency），无拼音/无词性 | **最合适的专业术语 Vocabulary 来源之一**（尤其 `THUOCL_IT` 16k），MIT 许可；DF 可作词汇优先级/风险权重；可与其他来源构建 tech pack | 2018 年数据较旧；含通用词（如“发展”“部门”在财经），需技术术语筛选/去噪；无拼音（发音索引需另用 pinyin 数据 G2P）；仅简体 |
| **pinyin-data** | https://github.com/mozillazg/pinyin-data `5294a278...` | MIT | `pinyin.txt` **44,440 字条**，**8,634 个多音字**，共 **55,994 个读音**；文件约 1MB | 文本 `U+XXXX: pinyin1,pinyin2 # 字`；`kMandarin_8105.txt` 8,105 字；来源 Unihan/汉典/现代汉语词典等 | **发音索引（单字）**：构建期生成多音字表；配合 python-pinyin 做词级 G2P；MIT 可再分发（保留版权） | 单字级，不覆盖词/词组多音与语境；带声调需去声调/转数字；无权重/频率；多音字需结合词表消歧 |
| **python-pinyin** | https://github.com/mozillazg/python-pinyin `aab5e696...` | MIT | `pinyin_dict.json` 单字 **41,923**（8,617 多音）；`phrases_dict.json` **47,111 短语**，短语条目为逐字读音数组 | JSON/Python：单字→读音（带声调）；短语→[[音节],...]；也有 legacy 字典 | **构建期 G2P/发音索引**：给 THUOCL/Rime 词表生成无声调拼音候选；不进入 Rust runtime（可在构建脚本/外部工具使用）；MIT 可再分发（保留版权） | 短语覆盖有限，未登录词按单字读音，可能多音误读；带声调需归一化；需固定版本以保证可复现；Python 依赖仅构建期 |
| **Confused_Chinese** | https://github.com/Macielyoung/Confused_Chinese `1c41da19...` | Apache-2.0 | `confused_chinese.json` **3,751 字**；同音链接 **51,690**、近音链接 **27,245**、近形链接 **6,153**；字符表 3,500 常用字；字体图片大量 | JSON：每字 `pronunciations`、`same_pronunciation_chars`（含 `pronuncation` 拼写）、`similar_pronunciation_chars`、`similar_font_chars` | **字符级同音/近音候选扩展**（shadow/suggest 生成候选，不自动 active）；可验证 pinyin-data 读数一致性；近形与 ASR 无关可忽略 | 仅字符级、无词组/上下文；近音映射是规则性的（n/ng、n/l、f/h、r/l、s/sh、c/ch、z/zh、b/p、g/k、d/t），不是声学实测混淆；仅 3,500 常用字；旧（2023）；Apache-2.0 需保留声明 |
| **CapsWriter-Offline / asr-hotword** | CapsWriter `84912d52...`；asr-hotword `7e282137...` | MIT（仓库根；具体词表内容来源需自查） | CapsWriter `hot.txt` 21 条/24 aliases/1 blacklist line；asr-hotword `hot.txt` 5,234 行/31 aliases/2 blacklist lines | `target | alias1 | alias2 ~~~ blacklist1 | blacklist2`；`#` 注释；音素 RAG 匹配实现（pypinyin + RapidFuzz） | **格式与 Protection 语义参考**（多别名、`~~~` 黑名单）；语言学转换思想参考；不是 ASR 错误映射数据集 | 词表内容来源/再分发需逐条确认；音素匹配是输入文本后处理，不是 s2t 的 exact 规则；规模/维护有限；不要直接拷贝词表 |

> 备注：`rime-ice` 的 `base.dict.yaml` 来源注释还包括华宇野风系统词库、THUOCL、现代汉语常用词表、腾讯词向量等，且项目整体 GPL-3.0-only；具体上游条款需在打包前逐项核实（【未验证】华宇野风/腾讯词向量的再分发条款未在法律文本层面确认）。`msp-dict` 的下载文档自己列出了上游许可证边界（[L162-L174](https://github.com/arbaleast/msp-dict/blob/650b8ac2146c58aab8baf5eae0253920fdc78793/docs/content/docs/dev/download.md#L162-L174)），说明“工具 MIT ≠ 数据 MIT”。

### 3.2 输入法词库格式与转换可行性

- 【源码已验证/实际运行已验证】Rime `.dict.yaml` 不是纯 YAML 表：front matter 后由 `...` 分隔，正文为制表符分隔列；列定义来自 `columns` 或约定。rime-ice 中文 `base/ext/8105/41448` 含拼音与权重，`tencent` 只有 `text,weight`；ziranma 搜狗派生只有 `text`。因此**导入 Rime 词典不能假定第二列一定是拼音**，必须按文件 columns/元数据判断，缺拼音时标注为“无读音词表”，仅转 Vocabulary，不可伪造读音。
- 【源码已验证】libime text 格式是 `word\tpinyin\tweight`（`tools/libime_pinyindict.cpp` 支持 text/binary 互转）；fcitx5 `scel2org5.cpp` 把 Sogou `.scel` 转为 `word\tpinyin\t0`，解析器明确处理 header magic/offsets、UTF-16LE metadata、pinyin index（`lue/nue`→`lve/nve`）、entries/phrases 与 DEL table。其代码是 LGPL-2.1+，不可直接复制进 MIT 产品；可作为格式规格重写。
- 【源码已验证】msp-dict 的 `mschxudp` 是 Windows 微软拼音自定义短语二进制：64 字节 header（magic `mschxudp`）、offset table、UTF-16LE records（pinyin 只允许 `a-z`/`'`，word ≤64 UTF-16 单元，position 1..9）；其文档明确“不做 G2P”，pinyin 来自上游；`msp-dict` 生成 `.dat` 不属于开放文本数据。s2t 不需要支持此运行时格式；若未来导入，应由外部转换器先转 JSONL。
- 【实际运行已验证】THUOCL 是 `词\tDF` TSV（无拼音），可用于 Vocabulary + 权重；需 strip 首尾空白（部分文件有尾随空格）。pinyin-data 是 `U+XXXX: 读音1,读音2` 逐行文本，适合构建单字发音表；python-pinyin 提供单字/短语带调拼音 JSON，适合构建期离线转换。
- 【建议】转换机制：所有输入格式先到一个 `CanonicalPack`（§2.4），转换器必须记录 `source_format`、`source_url/commit`、`license`、`converter_name/version`、`generated_at`；转换过程不联网、不执行外部代码；对拼音数据只做确定性的去声调/转小写/音节拆分；转换输出必须可重现（同输入/同版本字节级稳定）。
- 【建议】若要从词库生成“发音索引”，建议单独产物 `pronunciation-index.jsonl`（`term`/`reading`/`source`/`weight`），与 Correction 包分开；运行时只加载与已启用的词典/术语相关的索引，或完全在 `suggest`/`shadow` 阶段离线使用，避免把百万级读音带入 `correct`。

### 3.3 输入法词库 vs ASR 错误映射（关键区别）

| 维度 | 输入法词库（Rime/雾凇/fcitx/搜狗 scel/THUOCL） | ASR 错误映射（s2t-memory / CapsWriter / VocaMac learn） |
|---|---|---|
| 输入/输出 | 键盘编码/拼音 → 候选词（词表 + 读音 + 权重） | ASR 输出文本（错误形式）→ 用户期望文本（目标拼写） |
| 关系本质 | 词典成员关系 + 发音编码；**不是错误** | 经验性的误识别/替换关系；依赖模型、语言、口音、上下文 |
| 多音/别名 | 多音字、多读音（pinyin 列/多行） | 多个误听形式/别名（如 `克劳德`/`cloud` → `Claude`；多词短语 `cooper netties`） |
| 单位 | 字/词（Rime 词条通常 1–8 字；THUOCL 词） | 可以跨词、跨标点、英中混合、长短不一；需要边界/上下文保护 |
| 证据 | 词频/DF/上游语料；输入法权重 | 人工编辑、revert、语音教词、显式审核；需要避免把常见词误改（普通词保护） |
| 失败模式 | 候选排序差、词表噪声、繁简/多音错 | 过度替换普通词、破坏路径/URL/代码、与个人写法冲突、上下文误伤 |
| 许可证 | 分散且常为 GPL/未知（搜狗）；部分是 MIT/Unlicense | 用户个人数据/人工整理，或 MIT 工具；不应包含私有文本 |

【建议】使用边界：
1. 输入法词库可作为 **Vocabulary**（术语表）和 **权重/优先级来源**；THUOCL IT/医疗等 MIT 词表优先。
2. 可用 **Pronunciation** 索引把“同音/近音”变成候选项：例如对 THUOCL 词用 python-pinyin 生成无声调拼音，按同音/近音（pinyin-data + Confused_Chinese 的 n/l、zh/z、ch/c、sh/s、en/eng、in/ing 等规则）生成可能的 ASR 误听候选；但这些是**假设**，只能进入 `shadow`/`suggest`，经人工/证据验证后才可能升为 Correction；不得直接 active，更不得伪造个人学习票数。
3. **不要**把输入法候选顺序/词频当作 ASR 错误概率；不要因为拼音相同就自动替换（同音字数量巨大，且 s2t v1 是 exact 字符串映射）；不要把 `scel` 二进制词库或 Rime 整包直接作为 s2t 运行时规则；不要将“输入法能打出的词”与“用户说出的词被 ASR 听错的形式”混为一谈。
4. 如果未来做拼音/同音匹配研究（本研究其他文档可能评估），应作为**独立匹配/候选生成器**，与 v1 exact 规则引擎分离，并保留保护/边界/人工审核。

### 3.4 输入法词库结论：值得复用、许可证风险与转换建议

- 【建议】**值得复用（代码/数据许可证较清晰）**：
  - **THUOCL（MIT）**：构建专业 Vocabulary 包的首选公开数据源（尤其 IT 16,000、医疗 18,749、法律 9,896）；可保留 `DF` 作为 `weight`/风险参考；需过滤通用词和旧词。
  - **pinyin-data（MIT）+ python-pinyin（MIT）**：离线构建单字/短语 Pronunciation 索引与 G2P，不进入 Rust runtime；固定版本与 commit，生成结果随包记录 attribution。
  - **Confused_Chinese（Apache-2.0，谨慎）**：字符级同音/近音候选扩展（只用于 shadow/suggest 候选生成）；保留 NOTICE；不要用其字体相似度做 ASR 相关推断。
- 【建议】**作为参考/格式，不直接打包数据**：
  - **rime-ice（GPL-3.0-only）**：词库大且维护活跃，但 GPL-3.0-only 数据不适合作为 MIT 产品的内嵌分发；如果用户本地已有 Rime，可提供**导入适配器**让用户自行转换到本地 pack（不随产品分发数据），并在 manifest 记录来源/许可证；不要 bundle Rime 词表。另需注意其 tencent 源/上游词向量条款。
  - **rime-ice-ziranma-zhengma-huma（GPL-3.0 + 搜狗派生）**：含搜狗细胞词库派生数据，内容再分发授权不明确；不要复用数据，仅参考“多词库合并/辅码转换”的工程实践。
  - **rime-luna-pinyin（LGPL-3.0）**：规模适中、全带拼音，适合测试 Rime 导入器或用户自用；分发数据需遵守 LGPL-3.0；不建议内置到 MIT 二进制。
  - **fcitx5-chinese-addons / libime（LGPL-2.1+）**：参考 `scel2org5` 与 pinyin dict 格式实现独立的导入工具；不复制 C++ 代码；Sogou scel 内容按来源条款处理。
  - **msp-dict（工具 MIT，数据混合）**：参考其许可证清单、下载/合并/多档配额、确定性校验与二进制格式文档；不要将 Release `.dat` 作为 s2t 数据源；其上游 Rime-Ice/Rime-Frost 为 GPL-3.0、搜狗可选。
  - **CapsWriter `/ asr-hotword`**：参考 `hot.txt` 的 `target | alias ... ~~~ blacklist` 行格式（已纳入 Correction + Protection 设计）；数据来源逐条确认后可用；它们的音素 RAG 是另一种匹配范式，不是 s2t exact v1。
- 【建议】转换流程：
  1. `THUOCL TSV → vocabulary entries`（保留 DF 为 weight/source_note，过滤高频通用词）；
  2. `THUOCL/Rime word list + python-pinyin/pinyin-data → pronunciation index`（构建期，输出 `term/readings` JSONL；标注 `derivation: pinyin-index`）；
  3. `Confused_Chinese / pinyin rules → candidate correction suggestions`（按同音/近音生成，写入 `suggest.jsonl` 或带 `mode_hint: suggest`，不混入 active pack）；
  4. `Rime .dict.yaml → vocabulary + pronunciation`（解析 front matter/columns；缺 pinyin 时不伪造；记录上游 license/commit）；
  5. `CapsWriter hot.txt → correction + protection`（`|` 拆 target/aliases，`~~~` 拆 context blacklist；保留原 target 大小写；不沿用其音素匹配语义）；
  6. 任何 GPL/LGPL/未知许可证数据只在用户本地/显式导入路径处理，不随 MIT 二进制/默认数据包分发；导出/清单保留 attribution 与 license。

---

## 4. 未验证事项、风险与开放问题

- 【未验证】未编译或运行 VocaMac（Swift/macOS app 依赖 WhisperKit/FluidAudio/LLM.swift 等，且本次禁止执行第三方代码）；VocaMac 行为均来自源码阅读与仓库文档，未做实际 UI/语音运行验证。
- 【未验证】未下载/运行 msp-dict 的 Release `.dat`、未执行 Go 构建或 `scel2org5` 二进制；msp-dict 规模来自其 docs 快照与本次仓库文件统计，格式描述来自源码/文档；`rime-ice`/`rime-luna` 规模来自本次 Python 解析（脚本未运行其代码）。
- 【未验证】Sogou 细胞词库、腾讯词向量、华宇野风词库等上游内容的具体再分发条款未逐份核对；AGPL/LGPL/GPL 与 MIT 产品的组合分发需法务审查（本文非法律意见）。
- 【未验证】未实现任何 schema/协议修改；schema 3、`VERSION_STRING`、旧客户端兼容策略、`memory clear` 是否清词典、是否在 `correct` 响应新增字段等需要产品/主 Agent 在架构方案中拍板。
- 【源码推断】外部词典若直接复制进 `rules`（origin=imported）会污染个人学习/cleanup/export/auto 策略；因此本方案坚持独立表 + explicit promote，但需要验证 `correct`/`learn` 读事务和 synthetic rule_id 的客户端兼容性。
- 【开放问题】`correct` 外部 revert 的协议表示：`AppliedRef.rule_id` 前缀/新增字段、`learn` 如何识别外部来源而不破坏 `analyze` 对 `applied` 坐标/恢复语义的校验；需在设计评审中确定。
- 【开放问题】大规模 active pack 的性能与条目上限：本研究未做 benchmark；建议限制 active 子集并在后续用合成 1k/10k/100k 规则测试 P95（其他 Agent 的性能结论可交叉引用）。
- 【开放问题】拼音/同音匹配是否应进入未来版本：本研究只建议作为离线候选生成（shadow/suggest），不纳入 v1 exact 规则引擎；若产品要支持，需要单独协议/算法/评测与保护规则。

## 5. 复现命令

```bash
# 仅读取第三方仓库为数据；不执行第三方代码
python3 -I research/asr-correction/scripts/vocamac_scan.py \
  --repo /tmp/s2t-research/repos/vocamac \
  --out research/asr-correction/results/vocamac/vocamac_evidence.json

python3 -I research/asr-correction/scripts/lexicon_stats.py \
  --repos-dir /tmp/s2t-research/repos \
  --out research/asr-correction/results/vocamac/lexicon_stats.json

# 关键源码定位（VocaMac 固定 commit 9c57d22a3b89569781e993558f440a37829d95b9）
cd /tmp/s2t-research/repos/vocamac
grep -n "struct WordReplacement\|struct CorrectionSuggestion\|enum LearnCorrectionsMode\|static func overlaps" \
  Sources/VocaMac/Models/PersonalDictionary.swift
grep -n "maxEntryLength\|maxEntries\|static func parse\|static func plan\|voiceInkContents\|parseCSV\|parseJSON\|parsePlainText" \
  Sources/VocaMac/Models/DictionaryTransfer.swift
grep -n "static func correct\|applyReplacements\|applyTerms\|fuzzyMatch\|soundAlikeJoin\|keepsOrdinaryWord\|needsProtection" \
  Sources/VocaMac/Services/DictionaryCorrector.swift
grep -n "unusedAfterDays\|static func recording\|static func unused\|static func ordered" \
  Sources/VocaMac/Services/TermUsage.swift

# 编码与许可证检查（VocaMac 为 AGPL-3.0；第三方词库许可证详见 §3.1）
head -8 /tmp/s2t-research/repos/vocamac/LICENSE
```

### 参考链接（固定 commit permalink）

- VocaMac `PersonalDictionary.swift`: https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/PersonalDictionary.swift
- VocaMac `DictionaryTransfer.swift`: https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/DictionaryTransfer.swift
- VocaMac `DictionaryCorrector.swift`: https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/DictionaryCorrector.swift
- VocaMac `WordTeaching.swift`: https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/WordTeaching.swift
- VocaMac `TermUsage.swift`: https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Services/TermUsage.swift
- VocaMac `AppState+Dictionary.swift`: https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+Dictionary.swift
- VocaMac `AppState+CalmDictionary.swift`: https://github.com/VocaHQ/vocamac/blob/9c57d22a3b89569781e993558f440a37829d95b9/Sources/VocaMac/Models/AppState+CalmDictionary.swift
- rime-ice README（许可证/source）: https://github.com/iDvel/rime-ice/blob/a324536f15d62f0f46315c4ee93f58d01d294342/README.md#L461
- msp-dict download license 表: https://github.com/arbaleast/msp-dict/blob/650b8ac2146c58aab8baf5eae0253920fdc78793/docs/content/docs/dev/download.md#L162-L174
- msp-dict format: https://github.com/arbaleast/msp-dict/blob/650b8ac2146c58aab8baf5eae0253920fdc78793/docs/content/docs/dev/format.md
- fcitx5 `scel2org5.cpp`: https://github.com/fcitx/fcitx5-chinese-addons/blob/b3f3e7710f4a7f76361399833075c3a8f185590d/tools/scel2org5.cpp#L53
- libime `libime_pinyindict.cpp`: https://github.com/fcitx/libime/blob/edca63e62210e2f3153b4a13999610428e0e5b4c/tools/libime_pinyindict.cpp
- rime-ice-ziranma README（搜狗/220 万说明）: https://github.com/impishian/rime-ice-ziranma-zhengma-huma/blob/5d38d8789ecc2ef081a7cac04d8cf7e4723486bf/README.md#L58-L64
- rime-ice `cn_dicts/base.dict.yaml` / `tencent.dict.yaml`（格式与列）: https://github.com/iDvel/rime-ice/blob/a324536f15d62f0f46315c4ee93f58d01d294342/cn_dicts/base.dict.yaml 与 https://github.com/iDvel/rime-ice/blob/a324536f15d62f0f46315c4ee93f58d01d294342/cn_dicts/tencent.dict.yaml
- rime-luna-pinyin `luna_pinyin.dict.yaml`: https://github.com/rime/rime-luna-pinyin/blob/f37b542c8cc41e79682e5e3040154ce6e3f17ff8/luna_pinyin.dict.yaml
- THUOCL（MIT 与 11 类词表）: https://github.com/thunlp/THUOCL/blob/a30ce79d895d01ab5132a5c74c29703ff7efb4cc/LICENSE 与 https://github.com/thunlp/THUOCL/blob/a30ce79d895d01ab5132a5c74c29703ff7efb4cc/data/THUOCL_IT.txt
- pinyin-data（MIT 与 `pinyin.txt`）: https://github.com/mozillazg/pinyin-data/blob/5294a278fbb187bd8fe966b7e83151e0416f22b3/LICENSE 与 https://github.com/mozillazg/pinyin-data/blob/5294a278fbb187bd8fe966b7e83151e0416f22b3/pinyin.txt
- python-pinyin（MIT 与短语/单字词典）: https://github.com/mozillazg/python-pinyin/blob/aab5e696eac5c3a92575a18521db28547c1476bb/LICENSE.txt 与 https://github.com/mozillazg/python-pinyin/blob/aab5e696eac5c3a92575a18521db28547c1476bb/pypinyin/phrases_dict.json
- Confused_Chinese（Apache-2.0 与数据）: https://github.com/Macielyoung/Confused_Chinese/blob/1c41da19d228b0d6014682ffb651469f1ca76fa0/LICENSE 与 https://github.com/Macielyoung/Confused_Chinese/blob/1c41da19d228b0d6014682ffb651469f1ca76fa0/data/confused_chinese.json
- CapsWriter `hot.txt` 格式（只读样例）: https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/hot.txt
- asr-hotword `hot.txt` 与实现说明: https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hot.txt 与 https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/README.md

