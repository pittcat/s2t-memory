# 07 ASR 原生热词与 TTS→ASR 混淆集调研

> 调研日期：2026-12-20  
> 范围：CapsWriter-Offline、FunASR（原生热词/Contextual Biasing/serving 接口/模型许可证）、TTS→ASR 自动构建混淆集（路线 F）与实验 E。  
> 本机环境：Apple M1 Pro / 16 GB / macOS 15.7.3（Darwin 24.6.0，arm64），无 GPU；`say`、ffmpeg、Python 3.12（uv venv）、HuggingFace / ModelScope / PyPI 可访问。  
> 证据等级：**【源码已验证】**直接阅读对应 commit 源码；**【实际运行已验证】**本机真实运行并保存原始输出；**【官方文档声明】**仓库文档/模型卡声明；**【源码推断】**由源码逻辑推断但未单独运行；**【未验证】**未核实；**【建议】**给 s2t-memory 的建议。  
> 源码证据与原始数据：`research/asr-correction/results/funasr/`；实验脚本：`research/asr-correction/scripts/`。

---

## 1. 项目元数据表

| 项目 | CapsWriter-Offline | FunASR |
|---|---|---|
| URL | https://github.com/HaujetZhao/CapsWriter-Offline | https://github.com/modelscope/FunASR |
| 浅克隆 SHA | `84912d5218ee5e51e216c54dc15a1cb0f466eb76` | `dcaf47aef68d58aeb5496e8a072955b4bbf907e7` |
| commit 日期 | 2026-09-14 22:24:56 +0800 | 2026-12-16 21:50:01 +0800 |
| 版本 | `pyproject.toml` `2.5.0a0`；`config_client.py`/`config_server.py` `__version__ = '2.6'`；CHANGELOG 顶部 `v2.6`（仓库内不一致，按源码记录）【源码已验证】 | `funasr/version.txt` = `1.4.29`；PyPI 最新 `1.4.29`（2026-12-20 查询）【源码已验证】 |
| 许可证 | MIT（根目录 `LICENSE`，`Copyright (c) 2026 Haujet Zhao`）【源码已验证】 | 工具包 MIT（`LICENSE`，`Copyright (c) 2025 FunASR`）；模型权重单独授权（`MODEL_LICENSE` v1.1，模型卡另有声明）【源码已验证/官方文档声明】 |
| 活跃度（GitHub API，2026-12-20 查询） | 7,269 stars / 689 forks / 227 open issues；pushed_at 2026-09-14 | 21,346 stars / 2,183 forks / 88 open issues；pushed_at 2026-12-16 |
| 核心目录 | `core/client/hotword/`（客户端热词）、`core/server/engines/`（ASR 引擎）、`core/server/worker/` | `funasr/models/`（`seaco_paraformer`、`contextual_paraformer`、`fun_asr_nano`、`paraformer`、`sense_voice`）、`funasr/utils/postprocess_hotwords.py`、`funasr/bin/`（CLI/HTTP/WS）、`runtime/`、`examples/`、`docs/` |
| 核心函数/类 | `PhonemeCorrector`（`hot_phoneme.py`）、`FastRAG`（`rag_fast_batch.py`）、`fuzzy_substring_search_constrained`（`algo_calc.py`）、`get_phoneme_info`（`algo_phoneme.py`）、`RuleCorrector`（`hot_rule.py`）、`HotwordManager`（`manager.py`）、`HotwordRadar`（SenseVoice/Fun-ASR-Nano 服务端）、`PromptBuilder` | `SeacoParaformer.generate_hotwords_list` / `_seaco_decode_with_ASF`、`ContextualParaformer.generate_hotwords_list`、`FunASRNano.get_prompt`、`PostprocessHotwordMatcher`（`postprocess_hotwords.py`）、`AutoModel.generate`、`realtime_ws.py` 的 `HOTWORDS:` 命令 |
| 关键数据结构 | `Phoneme(value, lang, is_word_start, is_word_end, char_start, char_end)`；热词表 `{target: [[Phoneme...], ...]}` + `blacklists: {target: set[str]}`；`CorrectionResult`；`EngineCapabilities`；`EngineCapabilities.HOTWORDS` | `hotword_list: List[List[int]]`（SeACo，含 `[self.sos]` 哨兵）；`hotwords: List[str]`（Fun-ASR-Nano）；`HotwordMatch(original, replacement, score, start, end)`（后处理） |
| 算法流程 | 客户端：ASR 结果 → `get_phoneme_info` → FastRAG（rapidfuzz partial_ratio 粗筛 + OSA/DP 精筛）→ 阈值/黑名单/重叠冲突处理 → 文本替换 → `hot-rule.txt` 正则 → 可选 LLM 润色（相似热词作上下文）→ 上屏。服务端（部分引擎）：`hot-server.txt` 启动加载 → SenseVoice CTC Top-K Trie 雷达强制替换 / Fun-ASR-Nano CTC Top-K 雷达 + 音素 RAG → 热词写入 LLM Decoder prompt | SeACo：`hotword` 字符串/文件 → `seg_tokenize`（seg_dict）→ `tokens2ids` → 追加 `<s>` → `_hotword_representation`（LSTM bias encoder）→ ASF 过滤（`nfilter=50`）→ 后验概率融合解码。Fun-ASR-Nano：`hotwords` 列表 → `", ".join` 写入 LLM prompt `热词列表：[...]` → LLM 解码。SenseVoice/Paraformer：无识别期热词；可用 `postprocess_hotwords`（默认阈值 0.85 的拼音模糊匹配，解码后） |
| 实测结果（本次） | 仅隔离运行客户端 `PhonemeCorrector`（未在 macOS 运行完整 Windows 应用）：对 FunASR 输出做后处理，`threshold=0.85`，SenseVoice 4→8、SeACo 11→13、Paraformer 11→13（hit_ci /40）；黑名单样例实测生效（`weather` 阻止 `cloud`→`Claude`） | 真实运行 4 个 FunASR 模型 + 3 个 faster-whisper 模型（共 40 条 TTS 音频）：见第 4 节；复现结果已保存原始 JSON 与统计表 |
| 对比结论（一句话） | 客户端音素 RAG 是“识别后纠错”，独立实现（未复用 asr-hotword）；服务端热词按引擎而异、无统一接口、服务端不热重载 | 原生识别期热词分三类：CTC 词表受限偏置（SeACo）、LLM prompt 提示（Fun-ASR-Nano）、不支持（SenseVoice/Paraformer）；识别后全模型可选 `postprocess_hotwords` |
| 可复用程度 | 高（MIT）：音素相似集、双阈值、别名/黑名单、正则规则、客户端防抖重载等设计可直接借鉴；代码为 Python 且依赖 pypinyin/rapidfuzz，直接引入需评估 Rust 重写/FFI | 中-高（MIT 工具包）：接口设计、prompt 热词格式、`postprocess_hotwords` 逻辑可借鉴；模型权重许可证需逐卡核对（见 3.6）；Python 运行时较重，不适合直接嵌入 s2t-memory CLI |
| 引入方式 | 仅作为设计参考（s2t-memory 为 Rust CLI，无 Python 运行时/无 daemon）；可借鉴其音素匹配阈值、黑名单窗口、文件格式与重载策略【建议】 | 外部 ASR 适配器可选：FunASR Python SDK / WebSocket `HOTWORDS:` / vLLM 原生 HTTP `hotwords`；s2t-memory 侧建议仅提供只读热词导出（待新增协议命令）并在识别后仍以 `correct` 为确定性纠错层【建议】 |

---

## 2. CapsWriter-Offline

### 2.1 热词机制总览（三层）【源码已验证】

1. **客户端音素 RAG 热词 `hot.txt`**：识别结果返回客户端后、上屏前，按音素相似度强制替换（`core/client/hotword/hot_phoneme.py` + `rag_fast_batch.py` + `algo_phoneme.py` + `algo_calc.py`）。
2. **客户端正则规则 `hot-rule.txt`**：音素替换之后执行 `re.sub` 精确替换（`core/client/hotword/hot_rule.py`）。
3. **服务端热词 `hot-server.txt`**：仅支持 `HOTWORDS` 能力的引擎（SenseVoice、Fun-ASR-Nano）在 ASR 解码阶段使用；启动时加载一次（`core/server/worker/model_loader.py:62-66`）。

配置：`config_client.py:56-59` 默认 `hot=True`、`hot_thresh=0.85`、`hot_similar=0.6`、`hot_rule=True`；`config_client.py:46` 另有 `context=''` 供 Fun-ASR-Nano 辅助识别（通过 `core/server/worker/pipeline.py:86` 传入 `decode_stream(..., context=task.context)`）。

### 2.2 客户端纠错流程【源码已验证】

- 入口：`core/client/output/result_processor.py:213` `correction_result = self.hotword.get_phoneme_corrector().correct(text, k=10)`（受 `Config.hot` 控制）；`:221` `text = self.hotword.get_rule_corrector().substitute(text)`；`:241-242` 取 `matches`/`similars`；`:277` 将 `similars`（潜在热词）传给 LLM 润色上下文。文件转录路径同样在 `core/client/transcribe/file_transcriber.py:208-236` 应用。
- 匹配步骤（`hot_phoneme.py`）：
  1. `get_phoneme_info(text)` 把输入变成音素序列（带语言、词边界、字符 span）；
  2. `FastRAG.search()` 粗筛（`rag_fast_batch.py:57` `rapidfuzz.process.extract(..., scorer=fuzz.partial_ratio)`，`:77-88` `partial_ratio_alignment` + `OSA.distance`，支持掩码剥离多位置召回）；
  3. 在预测近似结束位置附近开窗（窗口 = 热词音素数 + 10，`hot_phoneme.py:124-134`），用 `fuzzy_substring_search_constrained` DP 精筛（`algo_calc.py:154`）；
  4. 分数 ≥ `self.threshold`（0.85）记为 `matches`，≥ `self.similar_threshold`（0.6）记为 `similars`（`hot_phoneme.py:149-154`）；
  5. `_resolve_and_replace`（`:214-256`）：按 `(score, span length)` 降序；黑名单命中跳过（`:233-235`）；与已占用区间重叠跳过（`:238-246`）；从后往前替换（`:251-255`）。
- **黑名单**：`hot.txt` 行内 `~~~` 之后，用 `|` 分隔（`hot_phoneme.py:72-86`）；`_is_blacklisted` 将上下文按 CJK/英文单词/数字切成 token，匹配区间左右各扩 `blacklist_window=5` 个 token（`correct` 默认参数，`:258`），对上下文 `lower()` 后做子串判断（`:207-210`）。只对达到替换阈值 `matches` 生效，`similars` 不做黑名单检查。
- **别名**：热词侧 `|` 分隔多个写法，全部映射为 `parts[0]` 替换目标（`:75-81`）；因此也能做“自定义短语”（`hot.txt` 示例 `18200006666 | 我的手机号 | input my phone`）。
- **动态重载**：客户端 `HotwordManager` 用 watchdog 监视 `hot.txt` 与 `hot-rule.txt` 所在目录，3 秒防抖后重载（`manager.py:147-240`，`:177` `_debounce_delay = 3`）。

### 2.3 音素匹配实现细节与是否复用 asr-hotword【源码已验证】

- **结论：没有复用 `asr-hotword`**。全仓库 `grep -rn "asr-hotword\|asr_hotword"` 无命中；依赖为 `pypinyin`、`rapidfuzz`（`requirements-client.txt`、`pyproject.toml`）。CapsWriter 的客户端音素 RAG 是自带实现（`core/client/hotword/`，`README` 致谢中也仅提到 Sherpa-ONNX、FunASR 等）。
- 音素化（`algo_phoneme.py`）：
  - `normalize_text`（`:59`）做驼峰拆分（`CapsWriter`→`caps writer`）、字母数字边界拆分、小写、非字母数字转空格；
  - `_process_zh`（`:226-261`）用 `pypinyin` 的 `INITIALS` / `FINALS` / `TONE3` 拆成 `[声母, 韵母, 声调]`，带 `is_word_start`/`is_word_end` 与字符 span；
  - `_process_en_num`（`:264-...`）默认 `ascii_split_char=True`，英文单词按**字符**拆成 `Phoneme(lang='en')`，支持驼峰/数字边界；
  - 标点/空白跳过，非中文非 ASCII 字母保留为 `other`。
- 相似度（`algo_calc.py`）：
  - `SIMILAR_PHONEMES`（`:11-37`）覆盖前后鼻音、平翘舌、`l/n`、`f/h`、`ai/ei`、`o/uo`、`e/ie`、`p/t/b`、`t/d`、`k/g`；中文相似音素匹配代价 `0.5`，英文按 LCS 归一化代价（`:72-90`、`:208-215`）；
  - DP 要求匹配起点/终点为词边界，允许长度伸缩，带剪枝（`:154-266`）。
- 与 asr-hotword 对比不在本次源码范围内；从 CapsWriter 源码只能确认“独立实现、未引用 asr-hotword”。【源码推断】其思路（声母/韵母/声调 + 模糊音 + 子串 DP）与常见开源中文音素热词方案相近，但细节（rapidfuzz 粗筛、英文按字符 LCS、`hot_thresh=0.85`/`hot_similar=0.6` 双阈值、`~~~` 黑名单）为 CapsWriter 自有设计。

### 2.4 不同 ASR 模型的接入差异【源码已验证】

| 引擎（`config_server.py:17` `model_type` 默认 `qwen_asr`） | 能力声明 | 服务端热词方式 | 备注 |
|---|---|---|---|
| `paraformer`（`core/server/engines/paraformer_onnx/`） | `ASR, TIMESTAMPS`；注释“不支持 PUNC, HOTWORDS” | `update_hotwords` 空实现；`ParaformerStream` 构造虽接受 `hotwords` 参数，但服务端 `pipeline.py:84-86` 调用 `create_stream()`/`decode_stream()` 未传 `hotwords`，且 `ModelLoader` 只对 `HOTWORDS` 能力引擎加载 `hot-server.txt` | 需要外挂标点模型 |
| `sensevoice`（`sensevoice_onnx/`） | `ASR, PUNC, HOTWORDS, TIMESTAMPS` | CTC 解码取 Top-K（`SenseVoiceArgs.top_k=8`，`config_server.py:112`）；`HotwordRadar` 在 Top-K 概率空间按字符 Trie DFS 匹配（`radar.py:51-119`，`max_lookahead=15`），`ResultIntegrator` 强制整合进 greedy 结果（`engine.py:129-134`） | `hot-server.txt` 注释提示“不建议添加长度太短的英文热词，否则容易误换” |
| `fun_asr_nano`（`fun_asr_gguf/`） | `ASR, PUNC, HOTWORDS, TIMESTAMPS`（`asr_engine.py:42-49`） | CTC Decoder 中：`PhonemeCorrector(threshold=1.0, similar_threshold=0.6)` + `HotwordRadar` scan（`ctc_decoder.py:68,124-128,173-188`）；最多 `max_hotwords=20`（`config_server.py:135`）进入 LLM prompt（`prompt_builder.py:31-40`：`热词列表：[a, b, ...]`） | 文档说明热词进入 LLM Decoder 上下文，只具建议性；`prompt_builder.py` 还支持客户端 `context` |
| `qwen_asr`（`qwen_asr_gguf/`） | `ASR, PUNC` | `update_hotwords` 空实现（“Qwen 暂不支持热词动态更新”，`asr_engine.py:89-91`） | 文档称 Qwen3-ASR 本身很强，不需 LLM 润色 |

- 加载与重载：`model_loader.py:62-66` 只在启动时读取 `hot-server.txt`（`config_server.py:23`）；服务端无 watchdog/动态重载（grep 服务端仅无 `watchdog`；`docs/热词功能如何使用.md` 明示“服务端暂无热重载”）。客户端 `hot.txt` 有 3 秒防抖重载。

### 2.5 热词文件格式【源码已验证】

- `hot.txt`（客户端）：每行一个规则；`#` 注释；`目标 | 别名1 | 别名2 ~~~ 黑名单1 | 黑名单2`；`|` 与 `~~~` 两侧空格可省略（解析时 strip）。示例：`Claude | 克劳德 | 克劳得 | cloud ~~~ weather | sky`。
- `hot-rule.txt`（客户端正则）：每行 `查找模式 = 替换式`（必须以 `' = '` 分隔，`hot_rule.py:51`），`#` 注释，替换侧 `\s` 表示空格（`:47`），支持 Python `re` 捕获组。
- `hot-server.txt`（服务端）：每行一个词，`#` 注释（`model_loader.py:64` 过滤空行与 `#`）；不含别名/黑名单语法；只对声明 `HOTWORDS` 的引擎生效。
- 命令行/托盘：托盘“热词”菜单打开 `hot.txt`（CHANGELOG v2.6）；无独立 CLI。

### 2.6 客户端热词算法隔离实跑【实际运行已验证】

说明：CapsWriter-Offline 完整应用声明仅支持 Windows，本次**未运行**其 GUI/服务端；但客户端热词子包（`PhonemeCorrector`）为纯 Python，可在隔离 venv（`/tmp/s2t-research/venvs/capswriter`，pypinyin 0.55.0、rapidfuzz 4.0.1 等）中直接加载运行。脚本：`research/asr-correction/scripts/asr_capswriter_hotword_eval.py`，结果：`research/asr-correction/results/funasr/capswriter_phoneme_eval.json`。

- 使用 12 术语热词表（`threshold=0.85`、`similar_threshold=0.6`）对本次 FunASR 输出做后处理（200 条记录：SenseVoice/SeACo/Paraformer 各 40，Fun-ASR-Nano baseline+hotwords 共 80）：
  - 触发修改 37/200 条；hit_ci 总数 77→85；
  - SenseVoice 4→8/40、SeACo 11→13/40、Paraformer 11→13/40、Fun-ASR-Nano 51→51/80；使用仓库默认 `hot.txt` 时总 hit 77→84。
  - 典型修正：`Kubernets`→`Kubernetes`(0.90)、`Open Vla`→`OpenVela`(0.875)、`jekins`/`jeenkins`→`Jenkins`(0.857)、`junkins`→`Jenkins`(0.857)、`type script`→`TypeScript`(1.0)、`git hub`→`GitHub`(1.0)、`codex`→`Codex`(1.0)。
  - 未修正：`new vim`→`Neovim`、`cuba needs`→`Kubernetes`、`postgar SQL`→`PostgreSQL`、`open valela`→`OpenVela` 等在 0.85 阈值下未命中（英文按字符 LCS + 严格阈值）。
- 黑名单实测（仓库 `hot.txt` 的 `Claude | ... ~~~ weather | sky`）：
  - `用 cloud 打开这个项目` → `用 Claude 打开这个项目`（score 1.0）；
  - `今天 weather 真不错，cloud 也好` → 不替换（`weather` 在 5 个语义 token 窗口内）；
  - `云是 cloud` → `云是 Claude`（score 1.0）。

### 2.7 许可证与可借鉴程度

- 许可证 MIT（`LICENSE` 第 1-3 行），可商用/修改/再分发，需保留版权与许可声明；模型权重来自第三方，需另查各自许可证。
- 可借鉴设计（【建议】）：
  - 音素相似集与“声母/韵母/声调 + 词边界 DP”思路；
  - 双阈值（强制替换 vs 仅作上下文提示）；
  - 别名与 `~~~` 黑名单窗口；
  - `hot-rule.txt` 的极简 `pattern = replacement` 规则格式；
  - 客户端文件防抖重载；
  - 明确区分客户端强制替换与服务端建议性热词。
- 不建议直接嵌入：CapsWriter 为 Python/Windows 应用，依赖 `pypinyin`/`rapidfuzz`/`watchdog` 等，且服务端热词按模型不同为专用实现；s2t-memory 应参考算法而非移植代码。

---

## 3. FunASR

### 3.1 原生 Hotword / Contextual Biasing 能力差异【源码已验证】

| 模型/路径 | 识别期热词 | 参数与格式 | 原理 | 证据 |
|---|---|---|---|---|
| **SeACo-Paraformer**（`SeacoParaformer`，`iic/speech_seaco_paraformer_large_asr_nat-zh-cn-16k-common-vocab8404-pytorch`） | 支持（Contextual Biasing） | 单数 `hotword`：空白分隔字符串、本地 `.txt`（每行一个热词）、URL；按 `seg_dict` 分词并追加 `[sos]` | bias encoder + bias decoder + 后验概率融合；`nfilter=50` 过滤后参与 ASF | `funasr/models/seaco_paraformer/model.py:270-381,421-475,588-699` |
| **ContextualParaformer**（上一代 CLAS 方案） | 支持 | 同上（`generate_hotwords_list` 同样解析） | `bias_embed` / hotword embedding 上下文偏置 | `funasr/models/contextual_paraformer/model.py:537-666` |
| **Paraformer**（普通，`iic/speech_paraformer-large_asr_nat-zh-cn-16k-common-vocab8404-pytorch`） | 不支持 | 无 `hotword` 代码 | 无 | `funasr/models/paraformer/model.py`（仅 docstring 第 39 行提及） |
| **SenseVoiceSmall**（`iic/SenseVoiceSmall`） | 不支持 | 无 `hotword` 代码 | CTC encoder/decoder，多语言 ASR + 情感/事件；文档明确不消费 generic decoder hotwords | `funasr/models/sense_voice/model.py` 无 `hotword`；`docs/python_api.md:232` |
| **Fun-ASR-Nano**（`FunAudioLLM/Fun-ASR-Nano-2512`） | 支持（LLM prompt 热词） | 复数 `hotwords: list[str]`；`", ".join` 写入 prompt `热词列表：[...]` | LLM-ASR（SenseVoice encoder + Qwen3-0.6B decoder），热词作为文本提示，具建议性 | `funasr/models/fun_asr_nano/model.py:732-752,797-800`；`inference_vllm.py:465-489` |
| **所有模型（可选）** | 识别后纠错（非识别期热词） | `postprocess_hotwords`（str/list/dict）或 `postprocess_hotword_file`；显式 `wrong=>right` 或 fuzzy target | 解码后文本级 pinyin（无声调）+ rapidfuzz 匹配，默认阈值 0.85，不改声学解码/不重对齐时间戳 | `funasr/utils/postprocess_hotwords.py:1-21,111-145,182-228`；`funasr/auto/auto_model.py:871-877,907,913` |
| **Qwen3-ASR 适配器**（`funasr/models/qwen3_asr/model.py`） | `context` 提示而非 `hotword` | `context=""` | 文档说明 | `docs/python_api.md:234`（未在本实验运行） |
| **ONNX runtime**（`runtime/`，独立于 Python AutoModel） | 支持（Paraformer 热词版） | 空格分隔字符串；`max_hotword_len = 10` 截断；OOV 跳过 | CLAS/hotword embedding；文档建议长度 ≤10、个数 ≤1k、权重 1~100 | `runtime/onnxruntime/src/paraformer.cpp:565,589-600`；`runtime/python/onnxruntime/funasr_onnx/paraformer_bin.py:401-404`；`runtime/docs/SDK_advanced_guide_offline_zh.md:80` |

### 3.2 热词数量限制、长度、编码、格式（源码中实际常量与校验）【源码已验证】

- **SeACo-Paraformer**
  - 格式：`hotword` 字符串按空白（`.strip().split()`）拆成多个热词（`model.py:688`）；`hotword='达摩院 魔搭'` 即两个热词。`.txt` 每行一个热词，行内空白可分出多个词（`model.py:633-653`）；`http` URL 下载 txt 后同理解析（`:655-682`）；所有解析最后追加 `[self.sos]` 哨兵（`:647,676,694`）。
  - 编码：UTF-8（`encoding="utf-8"`，`model.py:637,666`）；`seg_tokenize` 先 `lower()`（`:607`）。
  - 长度/词表校验：`seg_tokenize`（`:597-619`）把每个空白词在 `seg_dict` 中查表展开为子词；不在 `seg_dict` 时，仅 `^[\u4E00-\u9FA50-9]+$` 的中文/数字逐字符查表（缺字为 `<unk>`），其余（含英文）直接输出 `<unk>`（`:611-618`）。因此**英文热词是否有效高度依赖模型 `seg_dict` 与 vocab**。
  - 数量/长度常量：decode 时 `nfilter=50`（`model.py:277`），当 `num_hot_word > nfilter` 时只保留 top 50 个热词 embedding 再加哨兵（`:323-331`）；Python 解析层**没有**显式个数/长度上限常量。
  - 模型词表：本实验模型 `tokens.json` 共 8,404 项（字符级，含小写字母单字符，不含大写字母），`config.yaml:147` `tokenizer: CharTokenizer`。本实验 12 个术语中 `claude, codex, github, gerrit, jenkins, typescript` 在模型 `seg_dict` 中；`neovim, tmux, kubernetes, postgresql, openvela, nuttx` 不在（本地模型文件检查，2026-12-20）。
- **Fun-ASR-Nano**
  - 格式：`hotwords: list[str]`（不是字符串或文件路径）；源码将列表 `", ".join(hotwords)` 拼成 `热词列表：[...]\n`（`fun_asr_nano/model.py:740-743`）；`inference_vllm.py:476-481` 同样。
  - 限制/校验：Python 源码无显式数量/长度常量校验；热词是 prompt 文本，受 LLM 上下文窗口限制（vLLM server `funasr/bin/_server_app.py:318` `max_model_len=4096`；CapsWriter GGUF 的 `n_ctx` 为其自身配置）。训练数据构造有 `max_hotwords_num=-1`（不限）与 `max_neg_hotwords_num=900`（`funasr/datasets/fun_asr_datasets/multicontext_prompt.py:69,288`），非推理校验。
- **ONNX runtime（独立 runtime）**
  - C++ `int max_hotword_len = 10;`（`runtime/onnxruntime/src/paraformer.cpp:565`），超长截断 `std::min(max_hotword_len, (int)chars.size())`（`:589-590`），OOV 跳过（`:592-600`）；
  - Python wrapper `max_hotword_len = 10`，`[hotword[:max_hotword_len] for hotword in hotwords.split()]`（`runtime/python/onnxruntime/funasr_onnx/paraformer_bin.py:401-404`）；
  - runtime SDK 文档（`runtime/docs/SDK_advanced_guide_offline_zh.md:80`，【官方文档声明】）：每行 `热词 权重`，建议长度不超过 10、个数不超过 1k、权重 1~100。
- **后处理 hotwords**（`funasr/utils/postprocess_hotwords.py`）
  - 输入：`str`/`list`/`dict` 或 `postprocess_hotword_file`；显式映射分隔符 `=>`、`->`、`→`（`:20`），每行 `wrong=>right`；无分隔符的整行作为 fuzzy target（`:111-145`）。
  - 阈值：`postprocess_hotword_threshold` 默认 `0.85`（`:185,220`），构造时校验 `0.0 <= threshold <= 1.0`（`:225-228`）；`postprocess_hotword_fuzzy` 默认 `True`；fuzzy 依赖 `pypinyin`（`Style.NORMAL`，不带声调）与 `rapidfuzz`，按 target 长度分桶滑窗（窗口长度 `len-1..len+1`），做拉丁词/数字边界检查并避免将已正确拼写的 target 再替换。
  - 无显式数量/长度上限；复杂度随文本长度 × 窗口数 × 同长度 target 数增长（【源码推断】）。
- **服务/CLI 格式（详见 3.5）**：CLI `--hotwords` 逗号分隔，按模型别名转发（`paraformer` alias 用空格拼接的 `hotword`，其余用 `hotwords` 列表，`funasr/cli.py:645,702-709`）；打包 HTTP `/asr` 用逗号分隔表单字段 `hotwords`（`_server_app.py:548-554`）；WebSocket 用 `HOTWORDS:a,b` 逗号分隔命令（`realtime_ws.py:1494-1500`）。

### 3.3 中文和英文专业术语支持情况（实测 + 源码）【实际运行已验证】

- **中文术语**：
  - SeACo-Paraformer 模型自带样例 `asr_example_hotword.wav`：baseline 输出“国务院发展研究中心市场经济研究所副所长邓玉松认为”；传入 `hotword="邓雨松"` 后输出“……邓雨松认为”（热词生效）；传入 `hotword="东方财富"`/`"开放时间"` 等不相关词输出不变；说明中文热词在词表内可影响解码输出。
  - Fun-ASR-Nano 的热词列表以自然语言 prompt 形式提供，对中文/中英混合同样适用（本实验中文载体句命中提升见第 4 节）；但 prompt 也可能引入改写（本实验 12 个英文词中出现 `PostgreSQL`→`PostGoSQL`）。
- **英文术语**：
  - SeACo-Paraformer：12 个术语中 6 个不在 `seg_dict` → 被 `seg_tokenize` 输出 `<unk>`，无法参与有效偏置；在 6 个可词表化的术语中，本实验只有 `gerrit`、`jenkins`、`typescript` 3 个 miss→hit（`gerrt`→`gerrit`, `junkins`→`jenkins`, `typscript`→`typescript`），`claude, codex, github` 无实质改善或仅空格合并。输出为小写、汉字间带空格（`用 new vim 打 开 这 个 项 目`），`hit_exact_case=0/40`。
  - Fun-ASR-Nano：英文术语在 LLM prompt 中不受 `seg_dict` 限制，本实验 `Neovim`、`Claude`、`GitHub`、`OpenVela`、`Gerrit` 等得到修复（hit_ci 22→29/40，exact_case 18→27/40）；但长词/罕见词出现回归（`PostgreSQL` 全部 4 条从命中变 `PostGoSQL`/`PostGo SQL` 未命中；`tmux`→`Tux`、`NuttX`→`NoteX`/`NUTX` 仍错）。
  - SenseVoiceSmall / Paraformer-large：无识别期热词；SenseVoice 对英文术语截断严重（`clo`/`cla`/`mox`/`postg SQL`/`typepescript`），只能靠后处理（CapsWriter 客户端音素 RAG 实测 SenseVoice hit 4→8/40）。
  - faster-whisper（对照，不属于 FunASR）：`hotwords` 参数是 prompt 条件化；small 17→39/40，但出现跨术语串扰（`Claude`→`Club` 等）。
- 结论（【源码推断】+【实际运行已验证】）：FunASR 体系内，**英文专业术语的识别期热词效果从好到差：Fun-ASR-Nano（LLM prompt，但需防过拟合）> SeACo-Paraformer（受 seg_dict/vocab 限制，中文强于英文）> SenseVoice/Paraformer（不支持）**；中文术语在 SeACo-Paraformer 和 Fun-ASR-Nano 上均可用。

### 3.4 识别阶段热词 vs 识别后纠错（区别）【源码已验证 + 实际运行已验证】

| 维度 | 识别阶段热词（`hotword`/`hotwords`） | 识别后纠错（`postprocess_hotwords` / CapsWriter 客户端 RAG / s2t-memory `correct`） |
|---|---|---|
| 作用位置 | 声学/解码阶段（SeACo bias decoder 后验融合；Fun-ASR-Nano LLM prompt；CapsWriter SenseVoice CTC Top-K 强制替换） | 解码文本之后（FunASR `postprocess_hotwords.py`；CapsWriter `result_processor.py:213-221`；s2t-memory `correct`） |
| 是否改变声学结果 | 是；可能影响相邻词/语言模型选择 | 否；只按规则改文本 |
| 能否“救回”完全没听出的词 | 部分可以（偏置/提示可能让模型输出热词；但本实验 Fun-ASR-Nano 也会把 `PostgreSQL` 改成 `PostGoSQL`） | 只能匹配已经出现在 ASR 文本中的错误片段；无法恢复完全缺失的词（如省略的 `GitHub`） |
| 可控制性/确定性 | 低-中：SeACo 依赖 vocab/seg_dict；LLM prompt 只具建议性；输出大小写/空格不可控 | 高：阈值/边界/黑名单/冲突规则明确；s2t-memory 的 `correct` 是确定性 exact-rule 匹配 |
| 失败模式 | 跨词串扰、过度改写（prompt）、短词误换（SenseVoice 短英文热词）、OOV 无效（SeACo） | 阈值过高漏纠（`new vim` 未命中）、阈值过低误纠、无法补全缺失词 |
| 本实验证据 | SeACo 11→14/40；Fun-ASR-Nano 22→29/40；faster-whisper small 17→39/40（均 hit_ci） | CapsWriter 对 FunASR 输出：SenseVoice 4→8、SeACo 11→13、Paraformer 11→13；FunASR `postprocess_hotwords` 未在本实验跑，但源码/文档明确其独立于模型热词且不重对齐时间戳 |

- FunASR `postprocess_hotwords.py` 模块 docstring（第 5-11 行）明确“intentionally separate from model-level `hotword`/`hotwords` prompting”，且只更新 top-level `text` 与 sentence 的 `text`/`sentence`，保留原时间戳（`:290-292` 注释与赋值，【源码已验证】）。
- 【建议】s2t-memory 的定位应保持在“识别后确定性纠错 + 个性化学习”，与 ASR 原生热词互补；不要把 LLM prompt 热词的输出直接视为可信，必须经 `correct`/人工确认。

### 3.5 s2t-memory 向 ASR 提供动态热词列表：协议/接口评估【源码已验证 + 源码推断】

现状（s2t-memory）：协议 v1 是单次同步 CLI（stdin/stdout JSON），无 daemon、无网络调用；管理命令含 `export`（规则/版本导出，非热词列表格式）。【源码已验证/AGENTS.md】

FunASR 侧接口：

| 接口 | 是否可传入/动态更新热词 | 证据 |
|---|---|---|
| Python SDK `AutoModel.generate(..., hotword=...)` / `hotwords=...` | 可（每次调用传参；SeACo 支持 `.txt` 路径或空白字符串；Fun-ASR-Nano 为 list） | `docs/python_api.md:230-241`；`seaco_paraformer/model.py:472,588-699`；`fun_asr_nano/model.py:797-800`【源码已验证】 |
| CLI `funasr ... --hotwords "a,b"` | 可（逗号分隔，按别名转发） | `funasr/cli.py:645,702-709`；`docs/cli.md:161-177`【源码已验证】 |
| 打包 HTTP `funasr-server` `/asr` | 可：`hotwords` 表单字段，逗号分隔 | `funasr/bin/_server_app.py:544-567`【源码已验证】 |
| 打包 HTTP `funasr-server` `/v1/audio/transcriptions`（OpenAI 兼容） | **不可**：字段仅 `file/model/language/response_format/spk` | `funasr/bin/_server_app.py:490-542`【源码已验证】 |
| 示例 `examples/openai_api/server.py` | **不可**：仅 `file/model/language/response_format` | `examples/openai_api/server.py:108-140`；`examples/openai_api/README.md:20`【源码已验证】 |
| vLLM 原生 OpenAI `/v1/audio/transcriptions` | 可：文档记录支持 `-F 'hotwords=开放时间,...'` | `docs/vllm_official_native_validation_zh.md:172,182`【官方文档声明】 |
| WebSocket `funasr/bin/realtime_ws.py` | 可：会话命令 `HOTWORDS:term1,term2` 动态设置 `session.asr_kwargs["hotwords"]`；启动可 `--hotword-file` | `realtime_ws.py:1494-1500,1363-1371,1691`；`client_python.py:224-225`【源码已验证】 |
| `examples/industrial_data_pretraining/fun_asr_nano/serve_vllm.py` | 可：HTTP `/asr` 表单 `hotwords` + WebSocket `HOTWORDS:` | `serve_vllm.py:240-252,296-330`【源码已验证】 |
| MCP server 示例 `examples/mcp_server/funasr_mcp.py` | **不可**：仅 `audio_path`、`language`；默认模型 `iic/SenseVoiceSmall` 也不支持识别期热词 | `funasr_mcp.py:95-98,136-180`；`docs/agent_integration.md` MCP 段【源码已验证】 |
| 旧 Flask/WebSocket 示例 `runtime/python/websocket/funASR-Service.py` | 不可：硬编码 `hotword=''` | `funASR-Service.py:120-123`【源码已验证】 |
| CapsWriter-Offline 客户端 `hot.txt` | 文件级热重载（3 秒防抖）；服务端 `hot-server.txt` 仅启动加载 | `core/client/hotword/manager.py:147-240`；`core/server/worker/model_loader.py:62-66`【源码已验证】 |

评估与建议：
- **不能做的事**：s2t-memory 目前没有常驻进程或网络接口，不能主动向 ASR 进程“推送”热词；也没有 OpenAI 兼容服务可被 ASR 调用（协议是同步 CLI JSON）。任何“动态热词下发”都需要 S2T.nvim 适配器或外部服务承担（例如读取 s2t-memory 新增的只读热词导出文件/命令，然后调用 FunASR SDK/`/asr`/WebSocket `HOTWORDS:`）。
- **可行路径（按侵入性排序）**：
  1. **识别后纠错（现状，最稳）**：ASR 产出文本 → S2T.nvim 适配器调用 `s2t-memory correct`；无需改 ASR 接口，且保持 s2t-memory 的 fail-open/确定性/隐私约束。
  2. **外部适配器读取导出热词 + FunASR SDK / `/asr` / WebSocket `HOTWORDS:`**：若必须利用识别期偏置，由适配器承担“读取 s2t-memory 导出规则 → 组装热词列表 → 传入 ASR”的职责；注意 FunASR `paraformer-zh` 的 ModelScope alias 对应 SeACo 实现（`docs/python_api.md:230`），而普通 Paraformer 不支持热词；SeACo 词表/`seg_dict` 限制、`nfilter=50`、Fun-ASR-Nano prompt 长度与过拟合风险（本实验 12 个热词已出现 `PostgreSQL`→`PostGoSQL`）。
  3. **OpenAI 兼容端点**：打包 `funasr-server` 的 `/v1/audio/transcriptions`、示例 OpenAI API、MCP 示例都不接受热词字段；只有 vLLM 原生接口（文档记录）可以。因此不能仅通过 OpenAI API 协议把 s2t-memory 热词透明传给 FunASR；需要定制服务端或改走 `/asr`。
  4. **常驻桥接服务**【源码推断/建议】：若未来需要动态更新，可参考 `realtime_ws.py` 的会话级 `HOTWORDS:` 机制在适配器侧维护会话词表；不符合 s2t-memory v1 “无 daemon/无网络”范围，不应放进 s2t-memory 主二进制。
- **隐私/一致性**：热词列表来自用户个人规则，传给外部 ASR 服务属于用户数据外流，需要用户显式授权；s2t-memory 导出应只包含目标词（不含证据/上下文/ID），与既有 `export` 隐私原则一致。

### 3.6 模型权重许可证核实（2026-12-20）【官方文档声明】

| 模型 | 声明许可证 | 核实来源 | 备注 |
|---|---|---|---|
| FunASR 工具包代码 | MIT | 仓库 `LICENSE` 全文 | 与权重分开 |
| FunASR 模型权重通用协议 | `MODEL_LICENSE` v1.1（Alibaba Group；允许使用/复制/修改/分享；要求注明出处并保留模型名称；含社区行为条款与自动终止条款） | 仓库 `MODEL_LICENSE` 全文；`README.md:404-407` | 非 OSI 标准许可证；发布前需法务复核 |
| `iic/SenseVoiceSmall` | HF model card：`license: other`, `license_name: model-license`, `license_link` → `MODEL_LICENSE`；ModelScope API：`License: "Apache License 2.0"` | HF API/README + ModelScope API（2026-12-20） | **两处声明不一致**，未做法律判断；上线前需核实 |
| `iic/speech_seaco_paraformer_large_asr_nat-zh-cn-16k-common-vocab8404-pytorch` | Apache License 2.0 | ModelScope API + 模型卡 README frontmatter | 2026-12-20 查询 |
| `iic/speech_paraformer-large_asr_nat-zh-cn-16k-common-vocab8404-pytorch` / HF `funasr/paraformer-zh` | Apache License 2.0 / Apache-2.0 | ModelScope API + HF API | 2026-12-20 查询 |
| `FunAudioLLM/Fun-ASR-Nano-2512` | apache-2.0（HF model card YAML）；ModelScope API `License` 为空 | HF API/README + ModelScope API | 以 HF 模型卡为准；ModelScope 元数据未填 |
| `Qwen/Qwen3-ASR-1.7B` | apache-2.0 | HF API | 未在本实验运行 |
| `Systran/faster-whisper-tiny/base/small` | mit（HF API）；上游 `openai/whisper-*` 为 apache-2.0 | HF API | 对照实验用 |

> 以上均为第三方声明，不构成法律意见；`research/asr-correction/results/funasr/models_and_versions.json` 记录了 URL、SHA256、本地路径与查询日期。

---

## 4. TTS→ASR 自动构建混淆集（路线 F）与实验 E

### 4.1 方法学与风险评估（先评估，后实验）

- **方法思路**：用 TTS（本机 `say`）批量合成包含目标术语的语句 → 用本地离线 ASR 模型转写 → 对比“期望文本 vs ASR 输出”得到错误对/混淆集 → 作为热词/纠错候选（路线 F）。优点是离线、低成本、可重复；缺点是只能模拟“模型对标准发音的错误”，不能代表真实用户。
- **合成语音与真实用户语音分布差异**：
  - `say` 的音色、语速、韵律、麦克风/房间噪声、口音与真实用户不同；中文声音读英文术语（`Tingting`/`Eddy`）会带中文口音，可能导致比真实中英混说更严重的截断/音译（例如 SenseVoice `clo`/`new`）。
  - 孤立词短音频（本实验 `direct_*` 4 条）触发 Whisper/Fun-ASR-Nano 的静音/低语音幻觉（`Neither of them.`、`None of them.`），真实长句语音未必如此。
  - TTS 对缩写、大小写、数字的读法由系统决定（`tmux`、`NuttX`、`PostgreSQL`、`OpenVela` 的合成发音可能与用户实际读法不同）；因此合成错误对不能直接当作真实用户数据。
- **不能把合成数据视为真实用户证据**：合成混淆集可做离线候选生成/回归测试/模型对比，但不得写入用户个人学习数据、不得作为 `learn` 的 `stage=asr` 人工编辑证据、不得自动提升为 active 规则。任何自动生成的候选仍应人工确认（与 s2t-memory 现有 `pending` 人工审核模型一致）。
- **成本与可复现性**：
  - 本实验 40 条音频生成数秒；CPU 推理：faster-whisper tiny/base 0.2–0.4 s/条、small 1.2 s/条；FunASR SenseVoice/SeACo/Paraformer 0.3–0.4 s/条；Fun-ASR-Nano 1.7 s/条（Apple M1 Pro CPU，16GB）。
  - 模型下载一次性成本约 5.4 GB（faster-whisper tiny/base/small 约 679 MB + FunASR 四个模型约 4.7 GB 含 seg_dict/词表）；全部在 `/tmp/s2t-research/models`，不进产品仓库。
  - 可复现性风险：`say` 声音名依赖 macOS 版本；ModelScope 使用 `master` 快照而非固定 commit；已在 `models_and_versions.json` 记录 `model.pt` SHA256 与 faster-whisper 快照 commit，后续应固定 revision。
- **合同/许可证风险**：见 3.6；若把模型/数据随产品分发，需先解决 SenseVoiceSmall 的 HF 与 ModelScope 许可证声明不一致。

### 4.2 实验设置【实际运行已验证】

- **语料**（`tts_manifest.json`，40 条，总时长 77.18 s，16 kHz mono PCM WAV）：
  - 12 个术语：`Neovim, Claude, Codex, tmux, GitHub, Kubernetes, PostgreSQL, OpenVela, NuttX, Gerrit, Jenkins, TypeScript`；
  - zh_CN `Tingting`（rate 180）：`用 {term} 打开这个项目。`（12 条）；
  - zh_CN `Eddy (中文（中国大陆）)`（rate 150）：`请把 {term} 配置好。`（12 条）；
  - en_US `Samantha`（rate 180）：`Use {term} to open this project.`（12 条）；
  - en_US `Samantha`（rate 180）直接读术语：`Neovim, Kubernetes, PostgreSQL, TypeScript`（4 条）。
- **ASR 模型与设置**（详见 `models_and_versions.json`）：
  - faster-whisper 1.2.1 / CTranslate2 4.9.4，CPU int8，tiny/base/small；`language` 按语料设为 `zh`/`en`，beam_size=5，`condition_on_previous_text=False`，`vad_filter=False`；条件：`baseline` vs `hotwords_prompt`（`hotwords` 参数传 12 个术语逗号串；这是 prompt 条件化，非声学偏置）。
  - FunASR 1.4.29 + torch 2.6.0 + torchaudio 2.6.0 + numpy 1.26.4，Python 3.12，CPU：
    - `SenseVoiceSmall`（`iic/SenseVoiceSmall`，baseline，按语料传 `language=zh/en`、`use_itn=True`）；
    - `SeACo-Paraformer`（`iic/speech_seaco_paraformer_large_asr_nat-zh-cn-16k-common-vocab8404-pytorch`，baseline vs `hotword=" ".join(TERMS)`）；
    - `Paraformer-large`（`iic/speech_paraformer-large_asr_nat-zh-cn-16k-common-vocab8404-pytorch`，baseline）；
    - `Fun-ASR-Nano-2512`（`FunAudioLLM/Fun-ASR-Nano-2512`，baseline vs `hotwords=TERMS`，`language=中文/英文`，`itn=True`）。
- **环境/排障记录**：
  - 隔离 venv：`/tmp/s2t-research/venvs/{faster-whisper,funasr,capswriter}`（Python 3.12.13），未修改全局环境；主机 `PYTHONPATH` 指向 Python 3.9 site-packages，运行/安装时用 `env -u PYTHONPATH` 隔离。
  - 主机代理为 `ALL_PROXY=socks5://127.0.0.1:7890`，HF 客户端需 `socksio` + `httpx[socks]`。
  - `faster-whisper 1.2.1` 与 `av 19.1.0` 存在 `av.open(..., metadata_errors=...)` 不兼容；脚本改为用 stdlib `wave` + numpy 读取 16k mono WAV 并传数组给 `model.transcribe`。
  - 默认 `uv pip install funasr==1.4.29` 解析到 `torch 2.16.0`，其 `torch.jit` 无 `script` 属性（FunASR 模型注册失败）；`torch 2.5.1` 又被 `transformers 5.27.1` 拒绝（要求 `torch>=2.6`）；最终 `torch==2.6.0` + `torchaudio==2.6.0` 可运行。
- **原始输出与脚本**：
  - 脚本：`research/asr-correction/scripts/tts_generate.py`、`asr_faster_whisper.py`、`asr_funasr.py`、`asr_capswriter_hotword_eval.py`、`tts_asr_analyze.py`、`tts_asr_e2e.py`。
  - 结果：`research/asr-correction/results/funasr/`（`asr_faster_whisper_raw.json`、`asr_funasr_raw.json`、`asr_outputs_text.tsv`、`term_matrix.csv`、`per_term_hits.csv`、`stats.json`、`stats.csv`、`summary_table.md`、`capswriter_phoneme_eval.json`、`error_analysis.md`、`source_evidence_*.md`、`models_and_versions.json`、`tts_manifest.json`）。
  - 音频：`/tmp/s2t-research/audio/tts_asr_20261220/wav/`；模型：`/tmp/s2t-research/models/`。

### 4.3 实测结果【实际运行已验证】

判定口径（详见 `error_analysis.md` 与 `summary_table.md`）：`hit_ci` = 输出仅保留字母/数字/汉字并小写后包含归一化术语（容忍大小写/空格，不容忍错字/增删字符）；`hit_exact_case` = 保留大小写匹配。所有数字来自 40 条合成语音、每个条件单次推理，仅用于机制验证。

| 模型/设置 | hit_ci | exact_case | zh (24) | en_carrier (12) | en_direct (4) | 平均耗时(s/条) |
|---|---:|---:|---:|---:|---:|---:|
| faster-whisper tiny baseline | 10/40 (25.0%) | 8/40 (20.0%) | 2 | 6 | 2 | 0.268 |
| faster-whisper tiny hotwords_prompt | 35/40 (87.5%) | 35/40 (87.5%) | 21 | 11 | 3 | 0.213 |
| faster-whisper base baseline | 11/40 (27.5%) | 8/40 (20.0%) | 5 | 5 | 1 | 0.386 |
| faster-whisper base hotwords_prompt | 36/40 (90.0%) | 34/40 (85.0%) | 21 | 12 | 3 | 0.406 |
| faster-whisper small baseline | 17/40 (42.5%) | 13/40 (32.5%) | 12 | 4 | 1 | 1.235 |
| faster-whisper small hotwords_prompt | 39/40 (97.5%) | 38/40 (95.0%) | 23 | 12 | 4 | 1.219 |
| FunASR SenseVoiceSmall baseline | 4/40 (10.0%) | 3/40 (7.5%) | 0 | 3 | 1 | 0.376 |
| FunASR SeACo-Paraformer baseline | 11/40 (27.5%) | 0/40 (0.0%) | 9 | 1 | 1 | 0.340 |
| FunASR SeACo-Paraformer hotword | 14/40 (35.0%) | 0/40 (0.0%) | 10 | 3 | 1 | 0.380 |
| FunASR Paraformer-large baseline | 11/40 (27.5%) | 0/40 (0.0%) | 9 | 1 | 1 | 0.296 |
| FunASR Fun-ASR-Nano baseline | 22/40 (55.0%) | 18/40 (45.0%) | 11 | 8 | 3 | 1.724 |
| FunASR Fun-ASR-Nano hotwords | 29/40 (72.5%) | 27/40 (67.5%) | 17 | 9 | 3 | 1.687 |

主要观察：
1. **faster-whisper prompt 热词效果显著但会引起串扰**：small baseline 17→hotwords 39/40；tiny 10→35/40。错误例：tiny `Codex`→`Claudex`、`NuttX`→`Neovim`；small `Claude`→`Club`（仍 miss）；说明 12 个热词全部放入 prompt 可能覆盖错误词，且 prompt 不是声学偏置。
2. **FunASR SeACo 原生热词只部分有效**：baseline→hotwords 仅 9 条输出变化，3 条 miss→hit（`gerrt`→`gerrit`、`junkins`→`jenkins`、`typscript`→`typescript`）；其余为空格合并（`git hub`→`github`、`type script`→`typescript`、`code x`→`codex`，这些在 hit_ci 宽容口径下原本已算命中）。原因与 `seg_tokenize`/`seg_dict` OOV 及字符级 vocab 一致。
3. **FunASR Paraformer-large = SeACo baseline**（11/40 hit_ci，0/40 exact_case，输出小写且汉字间带空格）；SenseVoiceSmall 最弱（4/40，截断明显：`clo`/`cla`/`mox`/`postg SQL`/`typepescript`）。
4. **Fun-ASR-Nano 基线最强，热词有增益也有回归**：22→29/40 hit_ci（18→27 exact_case）；修复 `Neovim`、`Claude`（zh_eddy）、`GitHub`、`OpenVela`、`Gerrit`；但 `PostgreSQL` 从基线的 `PostgresQL` 被改写成 `PostGoSQL`/`PostGo SQL`（4 条全部 miss），`tmux`→`Tux`、`NuttX`→`NoteX`/`NUTX` 仍错。
5. **大小写/分词**：SeACo/Paraformer 输出恒为小写+空格，`hit_exact_case=0`；CapsWriter 客户端 `PhonemeCorrector` 后处理可修正部分：SenseVoice 4→8、SeACo 11→13、Paraformer 11→13（`Kubernets`→`Kubernetes`、`jekins`→`Jenkins`、`type script`→`TypeScript` 等），黑名单样例实测生效。
6. **中文热词机制验证**：SeACo 自带样例 `asr_example_hotword.wav` 在 `hotword="邓雨松"` 时从“邓玉松”变为“邓雨松”（【实际运行已验证】），证明中文热词在词表内有效。

### 4.4 结论【实际运行已验证 + 建议】

- 路线 F（TTS→ASR 自动构建混淆集）在本机能跑通，可稳定生成并发现真实 ASR 模型的错误形态（截断、近音替换、分词/大小写、prompt 串扰/回归），适合作为**离线实验/回归测试/候选混淆对生成**工具；但合成 TTS 不是真实用户语音，不能作为个人化学习证据，也不能直接评估真实用户的 `correct` 收益。
- 就 s2t-memory 的定位：
  - 不建议把 ASR 原生热词作为核心依赖；不同模型能力差异大（SenseVoice/Paraformer 不支持，SeACo 英文受词表限制，Fun-ASR-Nano prompt 有回归风险）。
  - 若要增强“识别阶段”，优先由外部 ASR 适配器传递少量高置信热词（Fun-ASR-Nano list / SeACo 词表内词 / faster-whisper prompt），并保留 s2t-memory 识别后 `correct` 作为确定性校验/纠错层。
  - 路线 F 产出的混淆对应进入独立的离线评测/人工审核候选池，标注 synthetic 来源，不进用户数据库、不作为 `learn` 证据；同时关注模型权重许可证（尤其 SenseVoiceSmall 的 HF/ModelScope 声明不一致）。

---

## 5. 产物与复现

### 5.1 产物

- 主文档：`docs/research/asr-correction/07-asr-native-hotwords.md`（本文件）
- 原始证据与结果（`research/asr-correction/results/funasr/`）：
  - `source_evidence_capswriter.md`、`source_evidence_funasr.md`：逐条源码证据（含行号与 commit permalink 前缀）
  - `models_and_versions.json`：主机/venv/模型版本、SHA256、许可证来源
  - `tts_manifest.json`：40 条 TTS 清单（文本、声音、语速、WAV 路径、SHA256）
  - `asr_faster_whisper_raw.json`：faster-whisper 3 模型 × 2 条件 × 40 条原始输出（含 segments、耗时）
  - `asr_funasr_raw.json`：FunASR 4 模型（SeACo/Nano 各 2 条件）× 40 条原始输出
  - `asr_outputs_text.tsv`、`term_matrix.csv`、`per_term_hits.csv`、`stats.json`、`stats.csv`、`summary_table.md`
  - `capswriter_phoneme_eval.json`：CapsWriter 客户端 `PhonemeCorrector` 隔离实测结果
  - `error_analysis.md`：错误分类、真实样例、方法学风险
- 脚本（`research/asr-correction/scripts/`）：
  - `tts_generate.py`、`asr_faster_whisper.py`、`asr_funasr.py`、`asr_capswriter_hotword_eval.py`、`tts_asr_analyze.py`、`tts_asr_e2e.py`
- 音频与模型（不进产品仓库）：
  - `/tmp/s2t-research/audio/tts_asr_20261220/wav/`（40 条 WAV）
  - `/tmp/s2t-research/models/faster-whisper/`、`/tmp/s2t-research/models/modelscope/`

### 5.2 复现命令

```bash
# 1) 生成 TTS 语料（约 77 秒音频）
python3 research/asr-correction/scripts/tts_generate.py \
  --out-dir /tmp/s2t-research/audio/tts_asr_20261220 \
  --manifest-out research/asr-correction/results/funasr/tts_manifest.json

# 2) faster-whisper（隔离 venv；PYTHONPATH 清空）
env -u PYTHONPATH /tmp/s2t-research/venvs/faster-whisper/bin/python \
  research/asr-correction/scripts/asr_faster_whisper.py \
  --manifest /tmp/s2t-research/audio/tts_asr_20261220/tts_manifest.json \
  --models tiny,base,small \
  --out research/asr-correction/results/funasr/asr_faster_whisper_raw.json

# 3) FunASR（隔离 venv；MODELSCOPE_CACHE 指向 /tmp）
MODELSCOPE_CACHE=/tmp/s2t-research/models/modelscope env -u PYTHONPATH \
  /tmp/s2t-research/venvs/funasr/bin/python \
  research/asr-correction/scripts/asr_funasr.py \
  --manifest /tmp/s2t-research/audio/tts_asr_20261220/tts_manifest.json \
  --engines sensevoice,seaco,paraformer,fun_asr_nano \
  --out research/asr-correction/results/funasr/asr_funasr_raw.json

# 4) CapsWriter 客户端 PhonemeCorrector 隔离实测
env -u PYTHONPATH /tmp/s2t-research/venvs/capswriter/bin/python \
  research/asr-correction/scripts/asr_capswriter_hotword_eval.py \
  --repo /tmp/s2t-research/repos/CapsWriter-Offline \
  --results-dir research/asr-correction/results/funasr

# 5) 统计表 / 一键重跑（--skip-generation --skip-asr 只重算统计）
python3 research/asr-correction/scripts/tts_asr_analyze.py \
  --results-dir research/asr-correction/results/funasr
python3 research/asr-correction/scripts/tts_asr_e2e.py --help
```

### 5.3 未验证/限制

- CapsWriter-Offline 完整客户端/服务端未在 macOS 运行（其 README 声明仅保证 Windows 10/11；macOS 因 `keyboard` 库不支持）；仅隔离运行了其客户端 `PhonemeCorrector` 模块，未验证其服务端 SenseVoice/Fun-ASR-Nano 引擎实跑。
- FunASR 的 HTTP 服务（`/asr`、`/v1/audio/transcriptions`）、vLLM 原生接口、WebSocket `realtime_ws.py`、MCP 示例未在本机启动实测；相关结论来自源码阅读与官方文档/验证记录，已标注证据等级。
- FunASR `postprocess_hotwords` 未单独运行实验，仅源码/文档验证。
- 模型许可证为第三方声明摘录，不是法律意见；SenseVoiceSmall 的 HF/ModelScope 声明不一致需发布前核实。
- 实验只使用合成 TTS 音频（每条件 1 次推理、40 条），结果不代表真实用户分布；未做多种子/多种声音/噪声/口音鲁棒性测试；未测 GPU/其他平台。
- ModelScope 模型为 `master` 快照（非固定 revision），已记录 `model.pt` SHA256 以便后续比对。

---

## 6. 关键源码永久链接（固定到调研 commit）

### CapsWriter-Offline（`84912d5218ee5e51e216c54dc15a1cb0f466eb76`）

- `hot.txt` 解析、`~~~` 黑名单、别名、阈值与替换：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/hot_phoneme.py#L62-L100 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/hot_phoneme.py#L180-L256
- 客户端音素化（pypinyin 声母/韵母/声调、英文按字符）：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/algo_phoneme.py#L59-L110 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/algo_phoneme.py#L195-L285
- 相似音素表与边界约束 DP：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/algo_calc.py#L11-L37 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/algo_calc.py#L154-L266
- RapidFuzz 粗筛 + OSA 精筛：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/rag_fast_batch.py#L42-L110
- 正则规则 `pattern = replacement`：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/hot_rule.py#L35-L85
- 客户端调用链（音素热词 → 规则 → LLM 上下文）：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/output/result_processor.py#L213-L221 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/output/result_processor.py#L241-L278
- 客户端 3 秒防抖热重载：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/client/hotword/manager.py#L147-L240
- 服务端 `hot-server.txt` 启动加载：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/server/worker/model_loader.py#L62-L66
- 引擎能力枚举与各引擎差异：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/server/engines/base.py#L9-L16 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/server/engines/paraformer_onnx/asr_engine.py#L145-L182 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/server/engines/qwen_asr_gguf/asr_engine.py#L30-L91
- SenseVoice CTC Top-K 热词雷达：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/server/engines/sensevoice_onnx/inference/radar.py#L51-L119 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/server/engines/sensevoice_onnx/inference/engine.py#L107-L151
- Fun-ASR-Nano CTC 解码/音素纠错/prompt：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/server/engines/fun_asr_gguf/inference/ctc_decoder.py#L124-L188 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/core/server/engines/fun_asr_gguf/inference/prompt_builder.py#L31-L40
- 配置常量：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/config_client.py#L46-L59 、 https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/config_server.py#L23-L135
- 许可证：https://github.com/HaujetZhao/CapsWriter-Offline/blob/84912d5218ee5e51e216c54dc15a1cb0f466eb76/LICENSE

### FunASR（`dcaf47aef68d58aeb5496e8a072955b4bbf907e7`）

- SeACo-Paraformer 解码热词融合与 `nfilter=50`：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/models/seaco_paraformer/model.py#L270-L381
- SeACo-Paraformer `generate_hotwords_list` / `seg_tokenize` / `<s>`：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/models/seaco_paraformer/model.py#L588-L699
- ContextualParaformer 热词解析：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/models/contextual_paraformer/model.py#L537-L666
- Fun-ASR-Nano `get_prompt`（`hotwords` 列表拼 prompt）：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/models/fun_asr_nano/model.py#L732-L752 、 https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/models/fun_asr_nano/inference_vllm.py#L465-L489
- 识别后热词纠错（默认阈值 0.85、显式 `=>` 映射、拼音 fuzzy）：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/utils/postprocess_hotwords.py#L1-L21 、 https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/utils/postprocess_hotwords.py#L111-L228
- HTTP 服务 `/v1/audio/transcriptions`（无 hotwords）与 `/asr`（有 hotwords）：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/bin/_server_app.py#L490-L567
- WebSocket 会话 `HOTWORDS:` 命令与 `--hotword-file`：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/bin/realtime_ws.py#L1363-L1371 、 https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/funasr/bin/realtime_ws.py#L1494-L1512
- MCP 示例（仅 `audio_path`/`language`）：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/examples/mcp_server/funasr_mcp.py#L95-L180
- ONNX runtime `max_hotword_len = 10`：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/runtime/onnxruntime/src/paraformer.cpp#L565-L600
- 官方接口说明文档：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/docs/python_api.md#L230-L241
- 工具包 MIT 许可证与模型权重协议：https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/LICENSE 、 https://github.com/modelscope/FunASR/blob/dcaf47aef68d58aeb5496e8a072955b4bbf907e7/MODEL_LICENSE
