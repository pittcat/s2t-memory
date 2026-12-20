# 04 · Veery 源码级分析

- 分析日期：2026-12-20
- 仓库：`https://github.com/andyhcwang/veery`
- 固定提交：`0d6b900b1e09d62e34d44cebf33acf4a447fcfb4`（`Harden repetition-hallucination guard: punctuation-blind tokens, CJK, phrase loops`，2026-07-20，浅克隆仅 1 个可见提交）
- 许可证：MIT（`LICENSE`，Copyright (c) 2026 Andy Wang；`pyproject.toml` 声明 `license = "MIT"`；源码文件本身没有逐文件 SPDX/MIT 头）【源码已验证】
- 代码规模：`src/veery/*.py` 共 13 个模块、7,629 行；`tests/*.py` 16 个文件、6,741 行；另有 `jargon/` 6 个 YAML 词典、`benchmark/`、`design/`、`scripts/`【源码已验证】
- 产物：原始用例输出 `research/asr-correction/results/veery-personal/veery_cases.json`、`veery_probes.json`、`veery_pytest.log`、`veery_latency.json`；运行脚本 `research/asr-correction/python/veery_extract/run_veery_cases.py`、`probe_veery_details.py`【源码已验证】
- 证据等级说明：【源码已验证】读源码得到；【实际运行已验证】本次在隔离 venv 实际运行得到；【官方文档声明】README/注释/文档声明（未独立证实）；【源码推断】由代码逻辑推断；【未验证】未做实验；【建议】给 s2t-memory 的建议。

## 1. 结论摘要（先说真伪）

| 宣称 / 关注点 | 结论 | 证据 |
|---|---|---|
| 三层纠错：Exact → Fuzzy → Phonetic | **真实存在**，但顺序是“每个滑动窗口先精确、再模糊、最后仅对单 token 且长度 ≥5 做 consonant-skeleton 兜底”；不是全局三层索引 | 【源码已验证】`src/veery/jargon.py:181-274` |
| Exact matching 大小写不敏感 | 真实；变体在加载时 `.lower()`，canonical 本身不会自动进入索引，必须也写进 variants | 【源码已验证】`src/veery/jargon.py:97-120` |
| Fuzzy 用 RapidFuzz | 真实：`rapidfuzz.process.extractOne(..., scorer=fuzz.ratio)`；只与“同词数（按空格 split）”变体比较，默认 cutoff 82 | 【源码已验证】`src/veery/jargon.py:122-143`、`src/veery/config.py:122-123` |
| Phonetic matching 是“发音匹配” | **名不副实**：实现只是去掉 ASCII 元音 `aeiou` + 折叠连续重复字符（`Sharpe`/`sharp`→`shrp`），仅单英文词且长度 ≥5 才建索引；没有音素、没有拼音、没有声调、没有中文发音编码 | 【源码已验证】`src/veery/jargon.py:26-38,72-77,145-159` |
| README：“`pytorche` 仍能匹配 `PyTorch`” | **用仓内默认词典实际运行：不匹配**（输出原样）。原因：`PyTorch` 的变体只有 `pie torch` / `py torch`，canonical 未入索引；fuzzy 只比较同词数候选，单词候选里没有任何 PyTorch 变体 | 【实际运行已验证】`veery_cases.json`、`veery_probes.json`、`tests/test_corrector.py` 未覆盖该断言 |
| README：“`NumPi` 和 `NumPy` 共享骨架 `nmp`” | **错误**：实际 `NumPy`→`nmpy`（`y` 不算元音），`NumPi`→`nmp`；且默认词典下 `NumPi` 不被纠正（ratio 80 < 82，phonetic 也不命中） | 【实际运行已验证】`veery_probes.json` |
| 自动学习：改一次听写或重说一次就学会 | **部分真实**：有 re-dictation（30 秒窗口、整句相似度 ≥50）和手动编辑监听（45 秒窗口、按键重建、相似度 ≥55）两条路径；但相同映射要累计 `promotion_threshold=3` 次才写入 `learned.yaml`，且 `.split()` 按空格切词，无空格中文基本无法命中 | 【源码已验证】`src/veery/app.py:400-402,938-1002,1835-1875`、`src/veery/learner.py:62-135`；【实际运行已验证】 |
| 中文支持 | 有简繁归一（依赖 `zhconv`，缺失时安全回退原文）、中文口水词清理、社区词包中的中文音译条目；但词典匹配完全按空白 token，没有中文分词/边界保护，模糊匹配会吞掉相邻汉字 | 【源码已验证】`src/veery/corrector.py:43-62`、`tests/test_jargon.py:226-235`；【实际运行已验证】 |
| 依赖 macOS 特有 API，不能整体跨平台 | 应用外壳是 macOS-only（`rumps`、`pynput`、`pyobjc`、Quartz `CGEvent`、`NSPasteboard`、AVFoundation、`mlx-whisper`）；但 `jargon.py` / `corrector.py` / `learner.py` / `miner.py` 只依赖 stdlib + PyYAML + RapidFuzz（+ 可选 zhconv），**纠错核心可以独立抽离** | 【源码已验证】`pyproject.toml:16-46`、`src/veery/output.py`、`src/veery/overlay.py`、`src/veery/app.py` 导入 |
| 误纠正保护 | 很弱：只有标点保留、fixture 级 false-positive 测试、冲突 first-loaded-wins、文件不可读时不覆盖；没有路径/URL/代码保护，没有人工审核，没有撤回/暂停，没有中文边界 | 【源码已验证】`src/veery/jargon.py:53-65,108-116,254-255`、`src/veery/learner.py:137-190` |
| 性能 `<1ms` | 本机隔离 venv 实测：默认 138 个变体、69 字符混合句，`JargonCorrector.correct()` 2000 次均值 **0.127 ms**（不含 STT/填充词，RapidFuzz 4.0.1） | 【实际运行已验证】`veery_latency.json` |

## 2. 项目定位与架构

- Veery 是 macOS 语音听写应用：音频采集（sounddevice + Silero VAD）→ STT（SenseVoice-Small 或 Whisper `mlx-whisper`）→ `TextCorrector` → 输出（短文本 CGEvent 逐字输入，长文本剪贴板粘贴）。【源码已验证】`src/veery/app.py`、`src/veery/corrector.py:74-113`、`README.md:31-42`、`src/veery/output.py`
- 依赖全在 `pyproject.toml`：`sounddevice`、`numpy`、`onnxruntime`、`torch`、`torchaudio`、`funasr`、`mlx-whisper`、`rapidfuzz`、`pyyaml`、`rumps`、`pynput`、`pyobjc-framework-{AVFoundation,Cocoa,Quartz}`、`zhconv`；要求 Python ≥3.13。`uv.lock` 锁定 `rapidfuzz==3.14.3`。【源码已验证】`pyproject.toml`、`uv.lock:1468-1470`
- 仓库活跃度：浅克隆只有 1 个可见提交（2026-07-20），无法从本地判断提交频率、Issue/PR 活跃度或维护状态；版本号 `0.1.0`（Beta 分类）。【源码已验证 / 无法判断】
- 许可证：MIT；仓库未单列第三方代码/数据声明（README Credits 列了 SenseVoice、mlx-whisper、Silero VAD、rapidfuzz、rumps 等依赖项目；本调研未做第三方代码片段相似度比对）；`jargon/community/*.yaml` 为社区词表，仓库未逐条标注作者，随仓库按 MIT 分发。【源码已验证】

## 3. 纠错流水线

`TextCorrector.correct` 的真实顺序【源码已验证】`src/veery/corrector.py:85-113`：

1. **Han 脚本归一**（Stage 0）：`normalize_han(raw_text, chinese_variant)`，默认 `"simplified"`，使用 `zhconv.convert`；`off` 原样；`zhconv` 导入或转换失败时记录异常并返回原文（fail-open）。【源码已验证】`src/veery/corrector.py:40-54`、`src/veery/config.py:147-148`
2. **Jargon 纠错**（Stage 1）：`JargonCorrector.correct`，异常时退回归一后的原文。【源码已验证】`src/veery/corrector.py:96-102`
3. **口水词清理**（Stage 2）：`remove_fillers`，先 `(?:那个\s*){2,}` → `那个`，再删除英文 `\bum\b|\buh\b|\bumm\b|\buhh\b` 和中文 `嗯`、`呃`、不邻接汉字的 `额`，压缩连续空格并 trim；不会删除 `啊`、`就是说`、`basically` 等有歧义词。【源码已验证】`src/veery/corrector.py:17-35,57-62`

`JargonCorrector.correct` 内部顺序【源码已验证】`src/veery/jargon.py:181-274`：

1. `\S+` 按空白切 token，保留空白 `parts`；token 去掉首尾标点（`^([^\w]*)(.+?)([^\w]*)$`，Unicode 下汉字属于 `\w`）。
2. 从左到右，尝试 `min(max_phrase_words=3, 剩余词数)` 到 1 的窗口；窗口内不能含已消费 token。
3. 对每个窗口：`exact_lookup(phrase)`（lower）→ 若失败 `fuzzy_lookup(phrase, cutoff=fuzzy_threshold)` → 若仍失败且窗口为 1 个词且 `len(phrase) >= 5` 才 `phonetic_lookup(phrase)`。
4. 命中后标记窗口内全部词已消费，替换文本用窗口首 token 的前导标点 + canonical + 尾 token 的尾随标点，并清空中间 `parts`（多词短语的中间空白被折叠）。
5. 单遍扫描；不递归匹配已生成文本。

> 注：`fuzzy_lookup` 函数默认参数是 `score_cutoff=85`，但 `JargonCorrector.correct` 显式传入 `self._config.fuzzy_threshold`（默认 82）；单测里测试自定义 85 阈值。若写“默认 82”，这是 `JargonConfig` 的真实默认。【源码已验证】`src/veery/jargon.py:122,244`、`src/veery/config.py:122`

## 4. Exact / Fuzzy / Phonetic 细节与实跑

### 4.1 Exact Matching

- 反向索引 `_reverse_index: dict[variant.lower(), canonical]`；同一 variant 多个 canonical 时首个加载者胜出并打 warning。加载顺序：`dict_paths`（Tier 1 人工维护）按顺序，然后 `learned_path`（Tier 2 自动学习），因此人工词典优先于 learned。canonical 文本本身不会自动注册为 variant，除非 YAML 把它也列入 variants（如 `numpy`、`github`）。【源码已验证】`src/veery/jargon.py:41-116`
- 匹配大小写不敏感：`exact_lookup` 用 `phrase.lower()`；因此原句里的 `SHARP RATIO` 会被改成词典 canonical 的大小写 `Sharpe ratio`（实跑确认）。【源码已验证】`src/veery/jargon.py:118-120`；【实际运行已验证】`veery_cases.json`

### 4.2 Fuzzy Matching（RapidFuzz 实际用法）

- 变体按“空格分词后的词数”分组（`_variants_by_word_count`）；查询时按查询词数取同桶候选。【源码已验证】`src/veery/jargon.py:67-70,131-134`
- 调用 `rapidfuzz.process.extractOne(phrase.lower(), candidates, scorer=fuzz.ratio, score_cutoff=score_cutoff)`；返回首个最高分 canonical，不检查第二候选 margin，不限制最小字符长度（只有窗口词数限制和 cutoff），不区分中文/英文、不做边界保护。【源码已验证】`src/veery/jargon.py:138-143`
- `fuzz.ratio` 是标准化编辑相似度（`skratio`/Indel 风格，0–100），不是 token 级相似度；对中文整段无空格 token，与短术语的 ratio 可能 ≥82 并导致整 token 被替换。【源码已验证】`src/veery/jargon.py:138`；【实际运行已验证】
- 实跑对比：
  - `"sharp ratio"` → `"Sharpe ratio"`；`"Sharp Ratio"` → `"Sharpe ratio"`；`"sharp issue"` → `"Sharpe ratio"`；`"sharpe raito"` → `"Sharpe ratio"`【实际运行已验证】
  - `"pytorche"` → 原样（`pytorche`），组合比例 `fuzz.ratio("pytorche","pytorch")=93.33`，但词典没有单 token `pytorch` 变体，所以算法“有能力但数据没覆盖”，与 README 断言不符【实际运行已验证】`veery_probes.json`
  - `"NumPi"` → 原样；`fuzz.ratio("numpi","numpy")=80 < 82`【实际运行已验证】
  - 常见英文 `the red is bright` / `pass` / `ape` / `nap` / `the quick brown fox` 未被改动【实际运行已验证】

### 4.3 “Phonetic Matching”

- `_consonant_skeleton(word)`：`word.lower()`，删除字符集合 `"aeiou"` 中的字符，再折叠连续重复字符。docstring 示例 `'NumPy' -> 'nmp'`，但实际 `y` 不在 `"aeiou"`，实跑为 `nmpy`，注释与实现矛盾。【源码已验证】`src/veery/jargon.py:26-38`；【实际运行已验证】`veery_probes.json`
- 索引只收：variant 不含空格且 `len(variant) >= 5`；key 是 skeleton，value 是 variant 列表。查询 `phonetic_lookup(word)`：`" " in word or len(word) < 5` 直接 None；命中多个时用 `fuzz.ratio` cutoff 70 消歧；无命中返回 None。【源码已验证】`src/veery/jargon.py:72-77,145-159`
- 对中文：汉字都不是 `"aeiou"` 字符，skeleton 等价于“原字符 + 折叠连续相同汉字”；没有拼音/声母韵母/音素/声调信息。因此中文根本谈不上发音匹配，只是空操作式的字符骨架。文档中所称 “consonant-skeleton matching catches sounds right spelling wrong” 只对少量英文元音拼写差异近似成立（`Shrpe` 能匹配自定义词典里的 `sharpe`，但默认词典不含单字 `sharpe`，实跑为 None）。【源码已验证】；【实际运行已验证】
- 设计缺陷：没有真实音系编码、没有多语言处理、没有中文拼音、没有同音字/近音字表、没有阈值校准脚本或评测集；测试只用手写小词典验证 `Sharpe/Shrpe`、`NumPy`骨架不是 `nmp` 而测试自身写断言 `nmpy`，测试与 README 自相矛盾（`tests/test_jargon_phonetic.py:20-23` 断言 `NumPy -> nmpy`，README:157 却写 `nmp`）。【源码已验证】`tests/test_jargon_phonetic.py:20-23`、`README.md:157`

### 4.4 §6.1 与中文场景实跑

隔离环境：`/tmp/s2t-research/venvs/veery`（Python 3.12.13；`rapidfuzz 4.0.1`、`pyyaml 6.0.5`、`pytest 9.2.0`）。`zhconv` 在该环境构建失败（setuptools/pkgutil 兼容错误），故 Han 归一实测走失败回退分支；这是实验环境局限，不代表正常 `uv sync` 安装环境。【实际运行已验证】

| 输入 | 默认词典 + 流水线输出 | 说明 |
|---|---|---|
| `用牛维姆。` | `用牛维姆。`（不变） | 默认词典无此词条 |
| `克劳德扣和牛维姆` | 不变 | 默认词典无中文变体 |
| `用牛维姆跑十次` | 不变 | 同上 |
| `用Claude Code打开Neovim` | 不变 | 已是 canonical，没被改坏 |
| `neo vim` | 不变 | 默认词典无 Neovim 词条 |
| `github` | `GitHub` | 大小写归一候选 |
| `这个 sharp ratio 很好` | `这个 Sharpe ratio 很好` | 空白分隔，正常 |
| `这个sharp ratio很好` | **`Sharpe ratio`** | 整个 token 被替换，前后中文 `这个`/`很好` 丢失；仓内测试注释明确承认 “surrounding CJK context is lost”【源码已验证】`tests/test_jargon.py:226-235` |
| `深度求索` / `酷伯内特斯` / `泰普斯克里普特` | 默认不变；加入 community 三个包后分别 → `DeepSeek` / `Kubernetes` / `TypeScript` | 中文音译条目存在但未默认加载 |
| `嗯这个API 额 有问题` | `这个API 有问题` | 填充词清理 |

自定义词典（`Neovim: [牛维姆, neo vim]`、`Claude Code: [克劳德扣]`）实跑：

- `用牛维姆。` → **`Neovim。`**（前面的“用”被 fuzzy 匹配吞掉：`fuzz.ratio("用牛维姆","牛维姆")=85.71 ≥ 82`，整 token 替换）。【实际运行已验证】
- `用牛维姆打开` → 不变（`fuzz.ratio("用牛维姆打开","牛维姆")=66.67 < 82`）。
- `用 牛维姆 打开` → `用 Neovim 打开`（空格分词正确）。
- `克劳德扣和牛维姆` → 不变（整段无空格是一个 token，ratio 不足）。
- `用克劳德扣打开牛维姆，跑十次` → 不变。
- 结论：无空格中文只有在恰好与词条长度/字符高度相似时才会被“模糊命中”，命中时还会连坐旁边的汉字；这是一种不可控的部分替换，不是可用的中文术语纠正。【实际运行已验证 / 源码已验证】

## 5. 术语词典管理与挖掘

- 词表格式：YAML 根 `terms: {Canonical: [variant1, variant2, ...]}`；示例见 `jargon/tech.yaml`、`jargon/quant_finance.yaml`、`jargon/claude_code.yaml`（Claude Code 斜杠命令如 `/clear` ↔ `slash clear`）以及三个 `jargon/community/*.yaml`（AI/ML、DevOps/Cloud、Frontend，含中文音译如 `深度求索`→? 实际 `DeepSeek` 的 variants 含 `深度求索`）。【源码已验证】`jargon/` 全部文件
- 默认 `JargonConfig.dict_paths`：`quant_finance.yaml`、`tech.yaml`、`claude_code.yaml`、`mined.yaml`、`mined_commands.yaml`；`learned_path="jargon/learned.yaml"`；`fuzzy_threshold=82`；`max_phrase_words=3`。不存在的文件仅 debug 日志跳过。`config.yaml` 将 community packs 注释展示，需要用户自行取消注释并加到 `dict_paths`。【源码已验证】`src/veery/config.py:113-131`、`config.yaml`
- 冲突处理：variant 已映射到不同 canonical 时保留先加载者并 warning；人工词表先于 `learned.yaml`，故人工优先。【源码已验证】`src/veery/jargon.py:53-65,107-115`
- 词表挖掘 `miner.py`：确定性生成变体：
  1. CamelCase 拆分（`SvelteKit -> svelte kit`、`DuckDB -> Duck DB`）
  2. 全小写扁平化
  3. 全大写缩写 ≤5 字符逐字母空格（`TWAP -> t w a p`）
  4. 内置 `_PHONETIC_SUBS` 片段替换（约 30 项：`py→pie`、`db→dee bee`、`js→j s`、`sql→s q l/sequel`、`api→a p i`、`k8s→k 8 s/kubernetes` 等），笛卡尔积上限 8
  - 另有扫描代码库标识符/import/常量以及 Claude Code 自定义命令，生成 `jargon/mined.yaml` 与 `mined_commands.yaml`；属于一次性人工运行（`--mine ~/code`），不在听写热路径。【源码已验证】`src/veery/miner.py:26-140`、`src/veery/app.py` 启动参数处理、`README.md:52,190-198`
- 词频统计 `JargonUsageTracker`：`usage_stats.yaml` 记录 `term -> {count, last_used}`，flush_every=5，按 count 降序、last_used 降序、原顺序稳定排序；用于构造 Whisper 初始 prompt（默认最多 32 词、250 字符，`whisper_use_jargon_prompt=True`），Sonnet/本地 SenseVoice 是否有 prompt 取决于 backend。【源码已验证】`src/veery/jargon.py:277-359`、`src/veery/app.py:704-742`、`src/veery/config.py:50-53`

## 6. 用户修改学习机制与触发条件

### 6.1 两条学习路径

1. **重说（re-dictation）自动学习**：每次得到新的最终文本时调用 `_try_auto_learn(final_text)`；条件：
   - 存在上次粘贴文本 `_last_pasted_text`；
   - 距上次粘贴 ≤ `_correction_window_sec = 30.0` 秒；
   - 与上次文本（strip lower）不完全相同；
   - 整句 `fuzz.ratio(original.lower(), new.lower()) >= 50`（源码注释称真实数据：纠正重说 55，无关相邻句 42）。
   - 通过后：若开启 history，调用 `history.log_correction(original, new)` 给最近匹配记录附上 `corrected_text`；然后 `learner.log_correction(self._last_pasted_text, new_text)`；若返回 promoted canonical，立即 `_reload_corrector_after_learning()` 并显示 “Learned!” 通知。【源码已验证】`src/veery/app.py:1835-1875`、`src/veery/app.py:400`
2. **粘贴后手动编辑监听**：每次成功粘贴后 `_begin_manual_edit_monitor(original_text)`（`_manual_edit_window_sec=45.0`，`_manual_edit_idle_sec=1.5`）；
   - 通过全局 pynput 键盘监听重建编辑缓冲区：普通字符/空格插入、方向键/Home/End、Backspace/Delete（含 Cmd/Alt 按行/按词变体），Enter 触发 finalize，Tab 丢弃，Cmd+其他未知键丢弃会话（无法可靠重建）。
   - finalize 时：跳过空或大小写等价；跳过“在原文后继续输入新内容”（`edited.rstrip().startswith(original.rstrip())`）；跳过 IME 残留（新增小写字母-汉字交界模式）；要求整句 `fuzz.ratio >= 55`；记录 history；`_extract_manual_correction_candidate` 用 `difflib.SequenceMatcher` 对 `split()` 词做词级 diff，取第一个非 equal 的 opcode，前后各带 1 个词、候选 ≤6 词；若没有则整句 ≤6 词时用整句；然后调用 `learner.log_correction(original, candidate)`。【源码已验证】`src/veery/app.py:90-115,400-402,877-1027`
   - 配置中的 `learning.correction_hotkey = "cmd+shift+r"` 未被 `src/veery/app.py` 引用（grep 只有 config.py 定义）；实际是自动监听，不需要热键。【源码已验证】`src/veery/config.py:131`、`src/veery/app.py` 全文 grep

### 6.2 Learner 的最小词对提取与晋升

- `CorrectionLearner.log_correction(original_full, correction_phrase)`：把 `original_full` 按空白 `split()`，对 correction 的词数 `w` 尝试窗口 `w-1, w, w+1`，用 `fuzz.ratio(candidate.lower(), correction_clean.lower())` 取全局最高分，低于 50 视为没找到；相等（忽略大小写）不学习；记录 `pending[(variant=best_match.lower(), canonical=correction_clean)]`，`count += 1`；达到 `promotion_threshold=3` 时 `_promote` 把 variant 加到 `learned.yaml` 的 `terms[canonical]` 并移除 pending；成功后立即重载词典生效。文件写入失败保持 pending、不谎报成功；YAML 根非 dict 或被写坏时拒绝覆盖以避免丢数据。【源码已验证】`src/veery/learner.py:62-236`、`src/veery/config.py:126-132`
- 实跑（隔离临时目录）：
  - `("the sharp ratio is good", "Sharpe ratio")` 第 1、2 次返回 `None`，第 3 次晋升 `Sharpe ratio`，`learned.yaml` 为 `terms: {Sharpe ratio: [sharp ratio], John: [jon]}`（另测 `"send the file to jon" -> "John"` 同样 3 次晋升）。【实际运行已验证】`veery_probes.json`
  - `("用牛维姆跑十次", "Neovim")` 连续 3 次均返回 `None`、未写入 pending：无空格中文 `split()` 只有 1 个词，窗口候选整句与 `"Neovim"` 的 ratio 远低于 50。【实际运行已验证】`veery_cases.json`
  - 学习按 `(variant.lower(), canonical)` 精确计数，没有时间衰减、没有遗忘/拒绝 API、没有证据表；`learned.yaml` 中人工词典优先（同一 variant 冲突时加载顺序先到先得）。【源码已验证】

### 6.3 历史归档（隐私相关）

- `HistoryConfig` 默认 `enabled=False`，但仓库自带 `config.yaml` 设置了 `history: enabled: true`；开启后每次听写保存 WAV 音频 + `records.jsonl`（`id,wav,raw_text,final_text,ts,corrected_text`），目录默认 `history/`，最多 500 条，超出删最旧 WAV；`log_correction` 在 manual/re-dictation 路径把修正写进最近匹配记录的 `corrected_text`。用于 `veery --eval` 的混合错误率（MER）评估（CJK 逐字、Latin 按词小写）。【源码已验证】`src/veery/history.py:1-151`、`src/veery/config.py:100-110`、`config.yaml`、`src/veery/evaluate.py:1-60`
- 隐私对比：默认保留原始音频与转写全文；与 s2t-memory 只存最小规则/证据元数据的设计不同；若借鉴评估方法必须去掉音频/全文持久化或改为显式 opt-in。【源码已验证】

## 7. 持久化数据结构

| 文件 | 结构 | 用途 | 证据 |
|---|---|---|---|
| `jargon/*.yaml` | `terms:\n  Canonical:\n    - variant` | 人工/社区词表 | 【源码已验证】`src/veery/jargon.py:81-116` |
| `jargon/learned.yaml` | `terms: {Canonical: [variant]}` + `pending: [{variant, canonical, count, first_seen}]` | 学习晋升结果与候选计数 | 【源码已验证】`src/veery/learner.py:32-60,137-233`；【实际运行已验证】`veery_probes.json` |
| `usage_stats.yaml` | `terms: {term: {count, last_used}}` | 词频/最近使用排序，喂 Whisper prompt | 【源码已验证】`src/veery/jargon.py:277-359` |
| `history/records.jsonl` + `*.wav` | JSONL 记录 + WAV | 可选语音/文本归档与 MER 评测 | 【源码已验证】`src/veery/history.py` |
| `config.yaml` | 应用配置（stt/audio/vad/hotkey/jargon/output/learning/history/streaming） | 用户配置 | 【源码已验证】`src/veery/config.py:1-477` |

持久化没有数据库、没有事务、没有 schema 版本、没有 revision/状态机；文件读失败时 learned 写入会跳过（防覆盖），但无原子 rename/备份（除写失败保护）。【源码已验证】

## 8. 误纠正保护与已知缺陷

有保护的部分【源码已验证】：

- 口水词只删明确无歧义集合，`额` 需不邻接汉字，`那个那个` 折叠为单 `那个`；`tests/test_corrector.py` 覆盖 `啊`/`就是说`/`you know`/`basically` 不被删。
- 标点保留（前导/尾随标点重新附着），多词替换折叠中间空白（可能改变原有多个空格）。
- 词典冲突 first-loaded-wins；YAML 结构异常跳过；learned 文件读失败时不写入空内容覆盖。
- `TextCorrector` 对 jargon 异常 fail-open 到原文。
- 词典 writer 无 `NamedTemporaryFile+rename`，理论上写入中断可能留下半文件（下次读取 warning 并跳过）。

缺失的保护【源码已验证】：

- 没有路径、URL、命令、参数、密钥、数字、否定词保护；后处理发生在整段文本上，任何位置都可被替换。
- 没有词边界：英文 `fuzz` 无长度/边界下限，短词模糊误伤；中文按空白 token，长中文串可被短词 fuzzy 吞并（实测 `用牛维姆。`→`Neovim。`、`这个sharp ratio很好`→`Sharpe ratio`）。
- 没有人工确认/审核：learner 晋升后立即在下次听写全局生效；没有 reject/disable/delete 第一类操作，没有暂停/回退检测（用户改回原词可能被当作新反向词条学习，因为 pending key 是 `(variant, canonical)`，反向映射可独立累计），没有冲突的 target 仲裁（first loaded wins）。
- 没有“仅一次、不递归”之外的保护；多个规则替换顺序由窗口/分割顺序决定，可能改变语义。
- 没有上限：learned.yaml 无条数上限；使用统计无剔除；history 仅记录上限 500。

## 9. 中英文支持评估

- **英文**：Exact 可用（常见术语/变体表）；Fuzzy 仅同词数、无边界/margin，长词尚可，短词和普通词无保障；Phonetic 是元音剔除骨架，仅对少量拼写元音差异有效，且仅单个 ≥5 字符词；对缩写/带空格术语需在词典里显式写变体（miner 可帮助生成）。
- **中文**：
  - 默认词表几乎没有中文变体，只有 community pack 提供少量音译词（`深度求索→DeepSeek` 等），需手动启用。
  - `remove_fillers` 的中文规则较保守且正确；Han 简繁归一改善一致性（依赖可选 `zhconv`，失败回退）。
  - 术语纠错基本不可用于无空格中文：切词按空白；模糊可误吞上下文；没有拼音/同音/分词/边界能力；学习路径的 `.split()` 同样导致中文纠正候选无法命中。
  - 没有中文词频/同音字数据，也不做中英混合边界规范化（除空格切分外的替换不处理空格）。

## 10. macOS 依赖与独立抽离可行性

- macOS 专属：`rumps`（菜单栏）、`pynput`（全局热键/键盘监听与编辑重建，本身跨平台但权限基于 macOS Input Monitoring/Accessibility）、`pyobjc` AVFoundation/Cocoa/Quartz、`Quartz.CGEvent` 模拟键入、`AppKit.NSPasteboard` 剪贴板、`mlx-whisper`（Apple Silicon）、overlay 的 NSPanel/ctypes Objective-C。macOS 权限流程与打包脚本也在 `app.py`/`install.sh`/`setup.py`。【源码已验证】`src/veery/output.py:1-111`、`src/veery/overlay.py`、`src/veery/app.py:19,406,792-830`、`pyproject.toml`
- 可抽离核心：`src/veery/jargon.py`（依赖 stdlib、PyYAML、RapidFuzz、`veery.config.JargonConfig`）、`src/veery/corrector.py`（stdlib + `jargon` + 延迟导入 `zhconv`）、`src/veery/learner.py`（stdlib + PyYAML + RapidFuzz）、`src/veery/miner.py`（stdlib + PyYAML，扫描源码的 ast/正则）。`config.py` 顶部只导入 `yaml` 与 dataclass；`PROJECT_ROOT` 基于文件位置，导入三个核心模块无需触发 macOS 依赖。【源码已验证】
- 抽离方式（本次未复制代码，而是直接导入原模块）：`research/asr-correction/python/veery_extract/run_veery_cases.py` 与 `probe_veery_details.py` 将固定 checkout 的 `src/` 加入 `sys.path`，只构造 `JargonConfig` / `LearningConfig` 并调用 `TextCorrector` / `CorrectionLearner`。行为差异记录：
  1. venv 为 Python 3.12（仓库声明 >=3.13）；因源码使用 `from __future__ import annotations`，实测导入与运行正常；未验证 3.13 专属语义。
  2. 隔离环境未安装 `zhconv`（构建失败），因此 Han 归一测试 5 项失败、流水线走异常回退原文（正常安装会执行简繁转换）。
  3. 隔离环境 RapidFuzz 4.0.1，仓库 `uv.lock` 为 3.14.3；`fuzz.ratio` 同值行为按常规兼容，但分数结果以本机记录为准。
  4. 只运行匹配/学习/清理纯模块；`app.py` 的 pynput 手动编辑重建、Whisper prompt 注入、history WAV 归档未实跑（macOS GUI 依赖），只做源码分析。
- 结论：纠错模块可以独立移植到任意 Python 环境；但移植价值有限，因为核心算法本身缺少中文/边界/安全设计，且 README 对 fuzzy/phonetic 的宣称与默认数据不一致。【源码推断 / 实际运行已验证】

## 11. 测试与实跑记录

- 在隔离 venv 以 `PYTHONPATH=src pytest tests/test_jargon.py tests/test_jargon_phonetic.py tests/test_learner.py tests/test_corrector.py` 运行：**111 passed, 5 failed**；5 个失败全部是 `tests/test_corrector.py::TestHanNormalization`（缺失 `zhconv` 导致 `normalize_han` 回退原文），与纠错模块本身无关。原始日志：`research/asr-correction/results/veery-personal/veery_pytest.log`。【实际运行已验证】
- 仓内测试覆盖：exact/fuzzy/phonetic 基本用例、标点保留、常见词假阳性、YAML 异常、中文混排（其中一条明确承认无空格丢失上下文）、learner 阈值/持久化/损坏 YAML 保护、fillers/Han 归一；没有端到端与 STT 的真实评测，没有边界/URL/路径保护测试，没有 `pytorche` 或 `NumPi` README 示例测试。【源码已验证】`tests/`
- 本次用例原始输出：`research/asr-correction/results/veery-personal/veery_cases.json`（默认/社区/自定义词典、§6.1 示例、learner 3 次、fillers、skeleton）与 `veery_probes.json`（fuzzy/phonetic 直接 probe、成对 ratio、3 次晋升）。

## 12. 对 s2t-memory 的借鉴结论

值得借鉴（按优先级）：

1. **词频/最近使用排序用于“提示词/检索候选”**：`JargonUsageTracker` 的 count→recency→稳定顺序排序简单、可复现，若未来需要把术语注入 STT prompt 或候选排序，可复用统计思路；注意 s2t-memory 当前无 prompt 注入，且不要持久化用户正文。【建议】【源码已验证】
2. **代码库挖掘生成变体**：CamelCase 拆分、小写扁平化、全大写缩写逐字母空格、少量确定性音译替换表，可作为离线生成 `pending` 候选的辅助（必须人工审核，不能自动 active）；比手写变体省力，且可测试。【建议】【源码已验证】
3. **分层词典优先级（人工 > 学习）与冲突告警**：s2t 已有 `origin` 与 active 唯一约束，可借鉴“同 source 多 target 冲突报告而非静默覆盖”的显式提示（s2t 的 conflict 已做），以及 learned 文件不可读时拒绝覆盖的 fail-safe 写入模式（s2t 用 SQLite 事务已满足）。【建议】【源码已验证】
4. **`pending` 计数晋升 + 立即重载**：s2t 的 shadow 观察票数/规则审批已是更强版本；Veery 的“晋升后立即重建词典并生效”可作为插件侧热更新参考（s2t CLI 每次调用天然新读快照）。【建议】【源码已验证】
5. **保守填充词清理保护规则**：如 `额` 邻接汉字不删、`那个那个` 才折叠——若未来做可选清理，可参考其“歧义词不删”清单与测试；但 s2t v1 范围不含清理，不应引入。【建议】【源码已验证】

不推荐引入：

- 空白切词 + RapidFuzz 同词数模糊 + 元音骨架拼音式“phonetic”：对中英文都无边界/语义保障，实测出现吞字与错误匹配；与 s2t“精确、可解释、字节范围”原则冲突。【建议】【实际运行已验证】
- 无审核自动晋升规则、无反向/回退检测、无路径/命令/URL/代码保护：违反 s2t 的“保护优先/人工批准/暂停回退”不变量。【建议】【源码已验证】
- 音频与全文历史归档（WAV + records.jsonl）：与 s2t 隐私模型冲突；若做评估应只保存脱敏计数或由外部显式评测脚本完成。【建议】【源码已验证】
- macOS 专用输出/菜单/权限代码与全局键盘监听重建编辑：平台绑定且实现复杂，s2t 由 S2T.nvim 适配层负责 UI，不应引入。【建议】【源码已验证】

## 13. 固定 permalink 索引（关键结论对应源码）

固定提交：`0d6b900b1e09d62e34d44cebf33acf4a447fcfb4`。

- 元音骨架“phonetic”实现：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/jargon.py#L26-L38
- 词典加载/反向索引/同词数分桶/音标索引：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/jargon.py#L41-L116
- exact/fuzzy/phonetic lookup：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/jargon.py#L118-L159
- 滑动窗口纠错主循环：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/jargon.py#L170-L274
- 流水线 Han 归一 → jargon → fillers：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/corrector.py#L43-L113
- 学习器最小匹配/阈值/晋升/防覆盖：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/learner.py#L62-L236
- 重说自动学习与通知：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/app.py#L1835-L1875
- 手动编辑监听/候选提取：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/app.py#L938-L1027
- 学习/手动窗口常量 30s/45s/1.5s：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/app.py#L400-L402
- 配置默认值（fuzzy 82、max_phrase 3、learning threshold 3）：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/config.py#L113-L132
- 词频/最近使用排序：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/jargon.py#L277-L359
- 代码库挖掘变体生成：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/miner.py#L26-L140
- 历史 WAV/文本归档与 MER：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/history.py#L1-L151、https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/src/veery/evaluate.py#L1-L60
- README 宣称（pytorche/NumPi/三层自动学习）：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/README.md#L131-L158
- 测试承认无空格中文丢上下文：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/tests/test_jargon.py#L226-L235
- 许可证与依赖声明：https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/LICENSE、https://github.com/andyhcwang/veery/blob/0d6b900b1e09d62e34d44cebf33acf4a447fcfb4/pyproject.toml#L1-L70

## 14. 关联文件

- 原始输出与日志：`research/asr-correction/results/veery-personal/veery_cases.json`、`veery_cases.log`、`veery_probes.json`、`veery_probes.log`、`veery_pytest.log`、`veery_latency.json`
- 运行脚本：`research/asr-correction/python/veery_extract/run_veery_cases.py`、`research/asr-correction/python/veery_extract/probe_veery_details.py`
- 关联对比：`05-personal-memory-analysis.md`（dsh-voice-memory、dsh-voice-personal、Yap、ByeType 与 s2t-memory 对比）
