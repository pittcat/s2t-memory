# asr-hotword 源码级研究与实跑验证

> 调研日期：2026-12-20  
> 研究对象：<https://github.com/HaujetZhao/asr-hotword>  
> 固定 Commit：`7e282137e780ac4096cac537bef360235d2efe43`  
> 本地浅克隆：`/tmp/s2t-research/repos/asr-hotword`  
> 证据目录：`research/asr-correction/results/asr-hotword/`  
> 脚本：`research/asr-correction/python/asr_hotword_probe.py`、`research/asr-correction/python/asr_hotword_bench.py`

本文所有关键结论标注证据等级：【源码已验证】【实际运行已验证】【官方文档声明】【源码推断】【未验证】【建议】。所有源码引用同时给出 Commit 固定 permalink 与本地路径行号。测试词表和输入均为**示意/人工构造**（不是真实 ASR 统计）。

---

## 1. 结论摘要

1. **仅配置英文术语 `Neovim`（不配置任何中文别名）时，不能识别或纠正 `牛维姆`、`纽维姆`、`尼奥维姆`、`牛威姆` 等中文写法。** 实测 `PhonemeCorrector(threshold=0.85)` 对 `Neovim` 返回 `matches=[]`、`similars=[]`，文本保持不变。【实际运行已验证】原因在源码中明确：中文被转为 `pypinyin` 的 `[声母, 韵母, 声调]` 且 `lang='zh'`；英文被按**字母**逐个拆成 `Phoneme(c, lang='en')`；不同 `lang` 的音素匹配代价恒为 `1.0`，没有任何中英文跨语言音素映射或英文→拼音转写。【源码已验证】
2. **它支持“中英文混合文本”的后处理，但不支持“跨语言音素匹配”。** 同一句话里的中文片段和英文片段分别匹配各自配置的中文热词/英文热词；中文热词不会因为英文发音或拼音相似度自动匹配英文术语，反之亦然。要从 `牛维姆` 得到 `Neovim`，必须在热词行里显式写 `Neovim | 牛维姆`（或把目标写成中文别名映射）。【源码已验证】【实际运行已验证】
3. **英文“音素”实际上是 ASCII 字母序列，不是英文音素。** 默认入口 `get_phoneme_info()` 把英文单词拆成单个小写字母，`is_word_start` 只标在首字母、`is_word_end` 只标在末字母；没有 CMUdict/ARPAbet/音标转换。英文相似度因此退化为字母级编辑距离/OSA，大小写不敏感，空格与标点被忽略，`Neo Vim` 与 `Neovim` 的音素编码完全一致并得到 `1.0` 分。【源码已验证】【实际运行已验证】
4. **核心方案是“两层检索 + 音素编辑距离 + 词边界约束 + 别名 + 邻域黑名单”。** 默认管线实际只使用 `rag_fast_batch.FastRAG`（rapidfuzz `process.extract` 全局粗筛）和 `algo_calc.fuzzy_substring_search_constrained`（带相似音素权重的局部 DP 精筛）；`rag_fast.py`、`rag_fast_rf.py`、`rag_accu.py` 是不在主纠错链路中的替代/实验实现。【源码已验证】
5. **项目体积小、无模型、无网络、纯 Python + `pypinyin` + `rapidfuzz`，MIT 许可证。** 设计思想（音素归一化、别名、边界约束、阈值分层、上下文黑名单）很值得在 Rust 中**参考重写**；但直接照搬代码进入 `s2t-memory` v1 不建议：一方面实现存在若干明显缺陷（见 §10），另一方面 `AGENTS.md` 明确 v1 不做 pinyin/分词扩展，且默认实现依赖 Python 生态和 `pypinyin` 词典。【源码已验证】【建议】
6. **性能：** 本机 M1 Pro 实测默认 `PhonemeCorrector(threshold=0.85)`：5234 个上游 `hot.txt` 热词、26 字短句 median `8.94 ms`；但 10,000 条合成中文热词、100 字（299 音素）长句 median `267.6 ms`、200 字长句 median `649.8 ms`。README 宣称的“5000 条热词处理一条句子仅需 20ms”只在短句/简单语料上成立。【官方文档声明】【实际运行已验证】

---

## 2. 元数据

| 项目 | 内容 | 证据等级 |
|---|---|---|
| 仓库 URL | <https://github.com/HaujetZhao/asr-hotword> | 【官方文档声明】 |
| 固定 Commit | `7e282137e780ac4096cac537bef360235d2efe43`（2026-06-10 12:22:55 +0800，`加入黑名单功能`） | 【源码已验证】 |
| 浅克隆状态 | 本地仅 1 个 commit；无 tag；默认分支 `main` | 【源码已验证】 |
| 调研日期 | 2026-12-20 | — |
| 版本信息 | 仓库无 `pyproject.toml`/版本号/tag；`requirements.txt` 仅列 `pypinyin`、`rapidfuzz`（未锁版本） | 【源码已验证】 |
| 实际运行依赖 | Python 3.12.13，`pypinyin==0.55.0`，`rapidfuzz==4.0.1`（`uv venv /tmp/s2t-research/venvs/asr-hotword`） | 【实际运行已验证】 |
| 许可证 | MIT License，Copyright (c) 2026 HaujetZhao | 【源码已验证】 |
| 活跃度 | GitHub API（2026-12-20 查询）：created 2026-06-01，last push 2026-06-10，86 stars，11 forks，4 open issues，未归档；本地浅克隆只有 1 个 commit | 【官方文档声明】 |
| 语言/形态 | Python 库；从 CapsWriter-Offline 抽离的独立组件；无模型、无网络、无后台服务 | 【源码已验证】 |
| 核心目录 | `hotword/`（库代码与数据）；根目录 `demo.py`、`hot.txt`、`test_cases.txt` | 【源码已验证】 |
| 核心数据结构 | `Phoneme`（带语言/边界/字符位置）、`CorrectionResult`、`MatchResult`、`FastRAG.hotwords`（`(hotword, codes) -> codes`）、`PhonemeIndex.index`（未默认启用） | 【源码已验证】 |
| 核心函数 | `get_phoneme_info`、`normalize_text`、`fuzzy_substring_search_constrained`、`FastRAG.search`、`PhonemeCorrector.update_hotwords`/`correct`、`_find_matches`、`_is_blacklisted`、`_resolve_and_replace` | 【源码已验证】 |
| 默认算法流程 | 文本规范化/音素化 → `rag_fast_batch` 全局 partial_ratio 粗筛 + alignment/OSA 精确定位 → `_find_matches` 局部窗口加权编辑距离 → 阈值分类 → 黑名单/区间冲突 → 右到左替换 | 【源码已验证】 |
| 结论 | 思路可参考；跨语言音素匹配不存在；直接移植价值有限，v1 不建议引入 | 【建议】 |

核心引用位置：

- README：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/README.md#L1-L193>（本地 `/tmp/s2t-research/repos/asr-hotword/README.md:1-193`）
- LICENSE：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/LICENSE#L1-L21>（本地 `/tmp/s2t-research/repos/asr-hotword/LICENSE:1-21`）
- requirements：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/requirements.txt#L1-L2>（本地 `/tmp/s2t-research/repos/asr-hotword/requirements.txt:1-2`）

---

## 3. 仓库结构与模块职责

| 文件 | 行数 | 职责 | 是否在默认纠错链路 |
|---|---:|---|---|
| `hotword/__init__.py` | 20 | 导出 `PhonemeCorrector`、`CorrectionResult`，定义 logger | 是（导出） |
| `hotword/algo_phoneme.py` | 323 | 文本规范化、混合 token 切分、文本→`Phoneme` 序列 | 是 |
| `hotword/algo_calc.py` | 266 | 相似音素集合、LCS、音素编辑距离、边界约束局部 DP | 是（`fuzzy_substring_search_constrained`、`SIMILAR_PHONEMES`） |
| `hotword/rag_fast.py` | 285 | `PhonemeEncoder`、倒排索引 `PhonemeIndex`、纯 Python `FastRAG` | 否（仅编码器被 batch 复用） |
| `hotword/rag_fast_rf.py` | 171 | 基于 `PhonemeIndex` + rapidfuzz 的 `FastRAG` | 否 |
| `hotword/rag_fast_batch.py` | 163 | rapidfuzz 全局批量 `FastRAG`（无倒排索引，掩码多位置） | **是**（`hot_phoneme.py` 默认导入） |
| `hotword/rag_accu.py` | 182 | `AccuRAG`，全量加权编辑距离精筛 | 否 |
| `hotword/hot_phoneme.py` | 454 | `PhonemeCorrector` 总编排：更新热词、粗筛、精筛、黑名单、冲突替换 | **是** |
| `hotword/benchmark.py` | 87 | 对比 `rag_fast_rf` 与 `rag_fast_batch` | 诊断脚本 |
| `hotword/gen_test_data.py` | 57 | 生成 10000 条合成热词与 2 条 100 字测试句 | 诊断脚本 |
| `demo.py` | 77 | 使用根目录 `hot.txt` + `test_cases.txt` 演示 | 诊断脚本 |
| `hot.txt` / `test_cases.txt` | 5266 / 14 | 上游自带示例热词与 14 条用例 | 演示数据 |
| `hotword/hot.txt` / `test_case.txt` / `500字.txt` | 10000 / 2 / 1 | 上游基准用随机生成数据 | 基准数据 |

引用：`hotword/__init__.py#L14-L19`（本地 `hotword/__init__.py:14-19`）；模块职责也可对照 `CLAUDE.md#L10-L30`（本地 `CLAUDE.md:10-30`）。

`hotword/hot_phoneme.py` 顶部实际导入的是：

```python
from .algo_phoneme import get_phoneme_info, Phoneme
from .rag_fast_batch import FastRAG
from .algo_calc import fuzzy_substring_search_constrained
```

来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/hot_phoneme.py#L16-L18>（本地 `/tmp/s2t-research/repos/asr-hotword/hotword/hot_phoneme.py:16-18`）。因此 `rag_fast.py`/`rag_fast_rf.py`/`rag_accu.py` 的类和 `find_best_match`、`get_phoneme_cost` 并不在 `PhonemeCorrector` 实际执行链路中（`get_phoneme_cost` 仅被 `find_best_match` 使用）。【源码已验证】

---

## 4. 音素表示与文本规范化

### 4.1 `Phoneme` 数据模型

```python
@dataclass(frozen=True)
class Phoneme:
    value: str
    lang: Literal['zh', 'en', 'num', 'other']
    is_word_start: bool = False
    is_word_end: bool = False
    char_start: int = 0
    char_end: int = 0
```

来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/algo_phoneme.py#L16-L34>（本地 `hotword/algo_phoneme.py:16-34`）。`is_tone` 通过 `value.isdigit()` 判断（L36-L39）；`info` 返回七元组 `(value, lang, is_word_start, is_word_end, is_tone, char_start, char_end)`（L46-L49）。【源码已验证】

注意：`is_tone` 只检查字符串是否为数字，意味着英文/数字 token 若按非拆字符模式存为纯数字字符串也可能被判定为 tone；默认 `get_phoneme_info` 下数字 token 拆成单字符，中文声调是 `'1'..'5'`。【源码推断】

### 4.2 规范化 `normalize_text`

- 只保留 `isalnum()` 或 `\u4e00-\u9fff` 字符，其余字符转为一个空格分隔符；
- 小写化；
- 在“小写字母→大写字母”处插入空格（驼峰拆分）；
- 在字母↔数字边界插入空格。

来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/algo_phoneme.py#L59-L90>（本地 `hotword/algo_phoneme.py:59-90`）。实际运行：`CapsWriter-Offline → caps writer offline`、`iPhone 15 Pro → i phone 15 pro`、`GitHub → git hub`、`Neo Vim → neo vim`。【实际运行已验证】

### 4.3 中文拼音转换：声母、韵母、声调

主路径 `get_phoneme_info()` 按连续中文片段调用 `_process_zh()`，使用 `pypinyin` 三次查询：

- `Style.INITIALS, strict=False, errors='ignore'` → 声母；
- `Style.FINALS, strict=False, errors='ignore'` → 韵母；
- `Style.TONE3, neutral_tone_with_five=True, errors='ignore'` → 取末尾数字作为声调（缺省 `'0'`）。

来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/algo_phoneme.py#L226-L261>（本地 `hotword/algo_phoneme.py:226-261`；声母/韵母/声调构造在 L241-L255）。每个汉字生成 2~3 个 `Phoneme`：

- 有声母：`[声母(is_word_start=True), 韵母, 声调(is_word_end=True)]`；
- 零声母：`[韵母(is_word_start=True), 声调(is_word_end=True)]`；
- `char_start/char_end` 指向原文本字符区间（UTF-16/Unicode 码点字符索引，不是字节偏移）。

实际运行序列（来自 `probe_results.json`）：

| 文本 | 音素（值:语言） |
|---|---|
| `牛维姆` | `n:zh, iu:zh, 2:zh, w:zh, ei:zh, 2:zh, m:zh, u:zh, 3:zh` |
| `尼奥维姆` | `n:zh, i:zh, 2:zh, ao:zh, 4:zh, w:zh, ei:zh, 2:zh, m:zh, u:zh, 3:zh` |
| `克劳德` | `k:zh, e:zh, 4:zh, l:zh, ao:zh, 2:zh, d:zh, e:zh, 2:zh` |
| `听马克思` | `t:zh, ing:zh, 1:zh, m:zh, a:zh, 3:zh, k:zh, e:zh, 4:zh, s:zh, i:zh, 1:zh` |
| `女` / `绿` | `n:zh, v:zh, 3:zh` / `l:zh, v:zh, 4:zh`（`strict=False` 下 ü 写作 `v`） |
| `银行` / `行走` | `y:zh, in:zh, 2:zh, h:zh, ang:zh, 2:zh` / `x:zh, ing:zh, 2:zh, z:zh, ou:zh, 3:zh`（按连续中文片段交给 pypinyin，具备词组级多音字消歧） |
| `西安` / `先` | `x:zh, i:zh, 1:zh, an:zh, 1:zh` / `x:zh, ian:zh, 1:zh`（能区分零声母与声韵结构，词边界标记不同） |

来源：`hotword/algo_phoneme.py:236-255` permalink 同上；本地 `research/asr-correction/results/asr-hotword/probe_results.json` 的 `phoneme_inspection` 字段。【实际运行已验证】

补充：

- 相似音素集合 `SIMILAR_PHONEMES` 硬编码 16 组：前后鼻音 `an/ang, en/eng, in/ing, ian/iang, uan/uang`；平翘舌 `z/zh, c/ch, s/sh`；鼻边音 `l/n`；唇齿/声门 `f/h`；易混韵母 `ai/ei, o/uo, e/ie`；送气/不送气 `p/t, p/b, t/d, k/g`。相似音素替换代价 `0.5`，完全相同 `0.0`，其他 `1.0`。来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/algo_calc.py#L10-L41>（本地 `hotword/algo_calc.py:10-41`）；代价函数 `get_phoneme_cost` 在 L72-L92。【源码已验证】
- 声调不参与 `SIMILAR_PHONEMES`，但在 `fuzzy_substring_search_constrained()` 的 zh 分支里，若热词音素 `is_tone` 为真且值不同，代价为 `0.5`（L206-L212）；即声调不同按半错处理，而不是严格否决。【源码已验证】
- `_process_zh()` 异常时降级为每个汉字一个独立 `Phoneme(char, 'zh')`（L256-L259）。【源码已验证】

### 4.4 英文/数字音素表示

- `get_phoneme_info(text)` 默认 `ascii_split_char=True`；`_process_en_num()` 扫描连续 ASCII 字母/数字，遇到驼峰（小写→大写）或字母↔数字边界断开；每个 token 小写后**按字符**拆成 `Phoneme(c, lang='num' if token.isdigit() else 'en', is_word_start=(i==0), is_word_end=(i==len-1))`。
- 非 ASCII、非 CJK 的字母（Unicode category `L*`）保留为单字符 `lang='other'`；标点/空白/符号跳过。

来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/algo_phoneme.py#L195-L292>（本地 `hotword/algo_phoneme.py:195-292`；英文拆分在 L264-L292）。实际运行：`Neovim → n,e,o,v,i,m` 全为 `lang=en`；`Neo Vim → n,e,o,v,i,m`（空格跳过，两个 token 的边界标志在 `o`/`v` 处断开）；`GitHub → g,i,t,h,u,b`；`CapsWriter-Offline → c,a,p,s,w,r,i,t,e,r,o,f,f,l,i,n,e`。【实际运行已验证】

因此：

- **没有英文发音词典/音标**；英文相似度只是大小写归一后的字母级编辑/OSA 操作（LCS 形式在 `get_phoneme_cost` 中用于非拆字符的整词 token，而默认热词与输入都走拆字符模式，此时每个 `Phoneme.value` 是单字母，`lcs_length` 退化为 0/1 相等判断）。【源码已验证】
- 代码保留了 `get_phoneme_seq(text, ascii_split_char=False)` 以及 `_zh_char_to_phonemes`（单字注入、未用于主路径），`rag_fast.py` 自测和 `AccuRAG` 自测使用 `get_phoneme_seq`；默认 `PhonemeCorrector` 使用 `get_phoneme_info`。【源码已验证】

---

## 5. 核心算法与流程（默认管线）

### 5.1 输入与热词预处理

`PhonemeCorrector.update_hotwords(hotword_text)`（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/hot_phoneme.py#L62-L101>，本地 `hot_phoneme.py:62-101`）：

1. 去空白行，忽略 `#` 开头整行注释（无行内注释）。
2. 若含 `~~~`，拆成左侧热词部分和右侧黑名单部分（只拆一次）。
3. 左侧按 `|` 拆分，`parts[0]` 为替换目标 `target`；**注意 `parts` 包含 `target` 本身**，因此目标词自身的音素序列也会作为匹配模板（L82-L86）。
4. 每个 part 调用 `get_phoneme_info(part)` 得到音素序列；`new_hotwords[target] = List[List[Phoneme]]`（一个目标对应多条别名音素序列）。
5. 黑名单按 `|` 拆分存入 `new_blacklists[target]` 的 `set`（L88-L92）。
6. 重建 `FastRAG(threshold=min(threshold, similar_threshold) - 0.1)` 并调用 `add_hotwords`（L94-L98）。重复 `target` 行后者覆盖前者。

构造参数（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/hot_phoneme.py#L50-L60>，本地 `hot_phoneme.py:50-60`）：

- `threshold=0.85`：实际替换阈值；
- `similar_threshold=threshold-0.2=0.65`：相似候选阈值；
- `fast_rag threshold = min(threshold, similar_threshold)-0.1 = 0.55`：粗筛/精筛软阈值；
- `correct(text, k=10, blacklist_window=5)`：k 控制返回的 `similars` 数量；`blacklist_window` 为黑名单邻域语义词数。

### 5.2 `correct()` 总流程

来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/hot_phoneme.py#L258-L297>（本地 `hot_phoneme.py:258-297`）。

1. 空文本或无热词直接返回。
2. `input_phonemes = get_phoneme_info(text)`：整句转为带字符位置的音素序列（不做句子切分/分词）。
3. 持锁调用 `fast_rag.search(input_phonemes, top_k=0)` 粗筛。
4. `_find_matches(text, fast_results, input_processed)` 精筛，得到 `matches`（score >= threshold）和 `similars`。
5. `_resolve_and_replace(text, matches, window)`：排序、阈值复核、黑名单、区间冲突、原地排除、右到左替换。
6. 返回 `CorrectionResult(text, matches, similars[:k])`。`similars` 也会包含已命中的匹配项。

### 5.3 第一层：FastRAG 粗筛（默认 `rag_fast_batch.py`）

<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/rag_fast_batch.py#L42-L120>（本地 `hotword/rag_fast_batch.py:42-120`）

- 数据结构：`self.hotwords: Dict[Tuple[str, Tuple[int,...]], List[int]] = {(热词, 音素编码元组): 音素编码列表}`，其中 `PhonemeEncoder` 按 `value` 字符串分配整数编码（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/rag_fast.py#L20-L49>，本地 `rag_fast.py:20-49`）。**编码不区分 `lang`**，因此英文 `m` 和中文声母 `m` 共享同一个整数 code；但最终精筛会按 `lang` 否决跨语言匹配。
- 粗筛：`rapidfuzz.process.extract(input_list, self.hotwords, scorer=fuzz.partial_ratio, score_cutoff=self.threshold*100, limit=None)` 一次对**全部热词模板**做 C++ 层滑窗 partial_ratio；没有倒排索引/前缀过滤，每次查询线性扫描所有热词条目（L54-L60）。
- 第二步：对每个过粗筛的条目反复调用 `fuzz.partial_ratio_alignment()` 找最佳对齐；用 `OSA.distance(aligned, hw_list, score_cutoff=osa_cutoff)` 计算带交换的编辑距离，阈值 `osa_cutoff = int(hw_len*(1-threshold))`（默认 threshold=0.55，即允许约 45% 音素长度距离）；`score = 1 - dist/hw_len`，`end_pos = src_start + hw_len`（L66-L99）。
- 多位置召回：对匹配上的输入区间写入 `-1` 掩码后再次 alignment，循环查找同一热词的其他出现位置；若新对齐区间与已掩码区重叠则 `break`（L72-L99）。
- 去重：按 `(hw, end_pos)` 保留最高分，按分数降序返回（L101-L120）。

其他实现（默认不用）：

- `rag_fast.py`：`PhonemeIndex` 倒排索引以每个热词/别名音素序列的前 2 个音素编码为 key（中文约等于首字声母+韵母，英文前两个字母），并把输入中相似音素的 code 位置也计入召回；查询时按 anchor 在 `anchor-2 .. anchor+hw_len+3` 开窗做纯 Python 编辑距离。（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/rag_fast.py#L56-L238>，本地 `rag_fast.py:56-238`）
- `rag_fast_rf.py`：复用 `PhonemeIndex`，打分换 `partial_ratio_alignment` + OSA。（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/rag_fast_rf.py#L23-L127>，本地 `rag_fast_rf.py:23-127`）
- `rag_accu.py`：无粗筛，遍历全部热词的 `find_best_match` 加权 DP。（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/rag_accu.py#L23-L120>，本地 `rag_accu.py:23-120`）

### 5.4 第二层：`_find_matches()` 局部精筛

来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/hot_phoneme.py#L103-L169>（本地 `hot_phoneme.py:103-169`）。

1. 将粗筛结果按 `(hotword, approx_end_idx)` 聚合；同一热词若两个 approx_end 距离 `< 5` 个音素索引，视为同一处只保留一个（L108-L115）。
2. 对每个目标热词的每个出现位置、每条别名音素序列：
   - 构造局部窗口：`window_start = max(0, approx_end - (len(hw)+10))`，`window_end = min(len(input), approx_end + 5)`（即热词长度 + 左 10 + 右 5 个音素缓冲），L123-L131；
   - 调用 `fuzzy_substring_search_constrained(hw_compare, local_input, threshold=min(threshold, similar_threshold)-0.1)`，默认 `0.55`（L117-L134）。
3. 把局部音素起止索引换算成全局音素索引，再通过 `char_start/char_end` 换算回原文字符区间 `MatchResult(start, end, score, hw)`（L136-L146）。
4. `score >= threshold` 放入 `matches`；`score >= similar_threshold` 放入 `similars`（L148-L154）。
5. `similars` 按 `(score, len(hotword))` 降序去重（每个热词只保留最高分一条）（L156-L168）。

`fuzzy_substring_search_constrained()`（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/algo_calc.py#L154-L266>，本地 `hotword/algo_calc.py:154-266`）是真正的“音素加权编辑距离 + 边界约束”：

- 状态：`dp[i][j]` 表示热词前 i 个音素与输入前 j 个音素的加权编辑距离；`path[i][j]` 记录回溯起点位置（元组 path 表的空间为 `O(n*m)`）。
- 起点约束：`dp[0][j]=0` 仅当 `j==0` 或输入音素 `input_starts[j]` 为 `is_word_start`（L190-L194）；终点只接受 `input_info[j-1][3]`（`is_word_end`）为真的位置（L244-L258）。
- 代价（L202-L217）：
  - `lang` 不同 → `1.0`（**跨语言完全不可匹配**）；
  - 值相同 → `0.0`；
  - `lang=='zh'`：若热词音素是 tone（`h_p`）→ `0.5`（声调不同半错）；否则相似音素集内 → `0.5`；否则 `1.0`；
  - `lang=='en'`：`1.0 - lcs_length(h_v,i_v)/max(len)`；默认单字符字母退化为不同字母 `1.0`；
  - 其他语言 → `1.0`。
- 允许插入/删除各 `1.0`，替换按上述代价；归一化分数 `score = 1 - dist / n`，其中 `n = len(hotword_phonemes)`（L250-L253）。
- 剪枝/过滤：逐行 `row_min > n*(1-threshold)+2` 提前退出（L241-L242）；硬过滤 `dist >= n*0.8` 直接跳过（L250）；同结束位置保留最高分（L260-L266）。

### 5.5 长句中的候选片段切分

项目**没有**先做候选片段切分或中文分词：`get_phoneme_info()` 把整句按中文连续段/英文 token 顺序转为带 `is_word_start/is_word_end` 的扁平音素流（标点被丢弃）；粗筛在整个输入音素序列上做 `partial_ratio`；精筛依靠粗筛给出的 `approx_end_idx` 截取局部音素窗口，并用起止边界的 `is_word_start/is_word_end` 约束对齐起止。替换区间通过音素携带的 `char_start/char_end` 回映到原文字符索引。【源码已验证】

### 5.6 冲突处理与替换

`_resolve_and_replace()`（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/hot_phoneme.py#L214-L256>，本地 `hot_phoneme.py:214-256`）：

- 所有候选按 `(score, end-start)` 降序排序（分数优先，其次原文字符跨度长度）；同分同长按输入顺序稳定排序。
- 依次处理：低于 `threshold` 跳过（L231）；黑名单命中跳过（L232-L236）；与已占用区间重叠跳过（L238-L242）；若原文片段与 `hotword` 完全相同则不产生替换但**仍占用该区间**（L244-L248）。
- 按 `start` 降序（从右向左）在原字符列表上切片替换，避免前面替换改变后面偏移（L250-L254）。
- 按区间去重后返回 `matches`；`all_matched_info`（仅记录 `(hotword, score)` 去重）在 `correct()` 中未被使用。【源码已验证】

### 5.7 别名机制

- 语法：每行 `目标 | 别名1 | 别名2 ...`；第一个词是替换目标，后续词是触发模板；目标本身也作为触发模板。注释 `#` 为整行注释。来源：<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/README.md#L170-L193>（本地 `README.md:170-193`）与 `hot_phoneme.py:62-101`。
- 别名是**显式音素模板**：每个别名独立调用 `get_phoneme_info()`，匹配成功即替换为第一个词；不会自动从英文术语生成中文语音别名。
- 别名可用于“自定义短语”：`目标长文本 | 触发短语1 | 触发短语2`（README L20-L28；本地 `README.md:20-28`）。上游 `hot.txt` 中 `我的手机号`、`我的邮箱` 等即此用法。
- 重复目标行以最后出现者为准（字典赋值覆盖）。【源码已验证】

### 5.8 上下文黑名单

- 语法：`目标 | 别名... ~~~ 黑名单1 | 黑名单2 ...`，按目标热词存储黑名单集合（`blacklists[target]`）。来源：`hot_phoneme.py:72-92`、README L18 与 L186-L193。
- 检测 `_is_blacklisted()`（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/hotword/hot_phoneme.py#L171-L212>，本地 `hot_phoneme.py:171-212`）：
  1. 用正则 `[\u4e00-\u9fa5]|[a-zA-Z]+|[0-9]+` 在原句切“语义词”（每个中文汉字、连续英文、连续数字各算 1 个 token；注意范围是 `\u4e00-\u9fa5`，小于音素阶段使用的 `\u4e00-\u9fff`）；
  2. 找到与替换区间 `[m.start,m.end)` 重叠的 token 索引范围；
  3. 向左右各扩展 `blacklist_window` 个 token，截取上下文字符串并 `lower()`；
  4. 对该目标的每个黑名单词做大小写不敏感的**原始子串包含**判断 `b_word.lower() in context_lower`（不是词边界匹配，不走音素/拼音相似）。
- 若没有重叠 token，退化为字符窗口 `±window`。黑名单只阻断替换，不阻止相似候选记录（`similars` 仍包含）。【源码已验证】

---

## 6. 阈值、冲突与匹配细节

| 参数/常量 | 默认值 | 含义与位置 |
|---|---:|---|
| `threshold` | `0.85` | 实际替换阈值；`PhonemeCorrector.__init__`，`hot_phoneme.py:50-55` |
| `similar_threshold` | `threshold - 0.2 = 0.65` | 记录到 `similars` 的阈值；`hot_phoneme.py:55` |
| `fast_rag` threshold | `min(threshold, similar_threshold) - 0.1 = 0.55` | 粗筛 `partial_ratio` cutoff 与精筛 `fuzzy_substring_search_constrained` 的 `threshold` 参数；`hot_phoneme.py:59,97,117` |
| 粗筛 OSA cutoff | `int(hw_len * (1 - fast_rag_threshold))`（hw_len=9 时约 4） | `rag_fast_batch.py:70` |
| 精筛硬过滤 | `dist >= n * 0.8` 跳过（只接受 `dist < 0.8*n`，即 score > 0.2 的候选） | `algo_calc.py:250` |
| 提前终止 | `row_min > n*(1-threshold)+2` | `algo_calc.py:241-242` |
| 相似音素代价 | `0.5` | `algo_calc.py:206-212`、`84-85` |
| 声调不同代价 | `0.5` | `algo_calc.py:206-208` |
| `lang` 不同代价 | `1.0` | `algo_calc.py:202-203`、`78-79` |
| 候选位置去重 | approx_end 距离 `< 5` 音素 | `hot_phoneme.py:114` |
| 黑名单窗口 | `blacklist_window=5` 个语义词 | `hot_phoneme.py:258,188-204` |
| `similars` 返回数量 | `k=10` | `hot_phoneme.py:258,297` |
| 冲突优先级 | `(score, 字符跨度长度)` 降序，先占位者赢 | `hot_phoneme.py:217-248` |

**多候选冲突处理**：同一区间多个热词/别名高分的候选只保留排序最前的；被黑名单拦截的候选不占用区间（后续较低分候选仍可能替换）；若候选文本已等于目标词则不输出 `matches` 但占位防止重叠候选绕过；替换从右到左执行。实测重复出现（如 `听马克思和听马克思`、`get hub 和 get hub`）都能同时替换（见 `probe_stdout.txt` 之外的手工补充验证记录；默认单目标多次匹配由 `seen_targets` + 最终区间列表支持）。【源码已验证】

---

## 7. 复杂度分析

设：`H` = 热词/别名音素模板数，`W` = 平均热词音素长度，`L` = 输入音素长度，`C` = 粗筛候选数，`O` = 候选出现次数，`N` = 输入字符数。

| 阶段 | 时间复杂度 | 空间复杂度 | 来源 |
|---|---|---|---|
| `normalize_text` / `get_phoneme_info` | `O(N)`（中文片段一次 pypinyin 调用，英文逐字符） | `O(L)` | `algo_phoneme.py:59-292` |
| `update_hotwords` / `add_hotwords` | `O(N_hot)` 转换 + `O(total_codes)` 编码；同步重建 `FastRAG` | `O(H·W)` 持久热词编码表 | `hot_phoneme.py:62-101`、`rag_fast_batch.py:32-40` |
| `rag_fast_batch.search` 粗筛 | `O(H·L·W)` 最坏（rapidfuzz C++ `process.extract` 全量扫描，无索引；partial_ratio 约 `O(L·W)`/模板，位并行可降低常数）；粗筛后 OSA 定位 `O(C·L·W)` | 热词表 `O(H·W)` + 查询临时 `O(L)` | `rag_fast_batch.py:42-120` |
| `_find_matches` 精筛 | 每个候选位置/别名 `O(n·m)`，窗口 `m ≤ n+15`（`n=W`），即 `O(C·O·W²)` 最坏；DP 回溯表 `path` 为 `O(n·m)` 元组对象 | `O(W²)` 临时/候选 | `hot_phoneme.py:103-169`、`algo_calc.py:154-266` |
| `_is_blacklisted` | 每个候选 `O(T + B·K)`（`T` 语义词数、`B` 黑名单词数、`K` 上下文长度，子串搜索） | `O(T)` | `hot_phoneme.py:171-256` |
| `_resolve_and_replace` | 排序 `O(M log M)` + 区间扫描 `O(M²)` 最坏 | `O(M)` | `hot_phoneme.py:214-256` |
| 整体 `correct()` | 默认由 `O(H·L·W)` 全量粗筛主导；长文本还叠加 `O(C·W²)` 精筛 | `O(H·W)` 常驻 + 查询临时 | 综合 |

未默认启用的 `rag_fast.py` 倒排索引：索引仅按前 2 个音素 code 分桶（`O(H)` 内存），查询取候选与 anchor 窗口 `O(P + candidates·n·window)`，但召回依赖前两个音素命中（或相似音素位置），对首音素误识别/别名覆盖敏感；`PhonemeIndex` 不会因 `H` 大而自动缓解候选附近的 DP 成本。【源码已验证】【源码推断】

---

## 8. 大规模词典性能实测

环境：Apple M1 Pro / 16 GB / macOS arm64；Python 3.12.13；pypinyin 0.55.0；rapidfuzz 4.0.1；单线程；`PhonemeCorrector(threshold=0.85)`；上游 `hotword/hot.txt` 的 10,000 条随机 2-4 字合成中文词（`500/1000/5000/10000`）与上游 `hot.txt`（5234 目标 / 5265 别名序列，含中英混合/长短语/黑名单）。输入：`short` = 26 字含中英文短句（39 音素）；`long100` = 100 个随机常用汉字（299 音素）；`long200` = 200 汉字（597 音素）。全部数据来自 `benchmark_results.json` / `benchmark_stdout.txt`。【实际运行已验证】

| 热词规模 | 构建 median（无 tracemalloc） | tracemalloc 常驻/峰值 | short median / p95 | long100 median / p95 | long200 median / p95 |
|---|---:|---:|---:|---:|---:|
| 500 合成 | 38.85 ms | 0.99 / 1.00 MiB | 1.13 / 2.03 ms | 23.09 / 29.19 ms | 45.91 / 56.90 ms |
| 1,000 合成 | 120.63 ms | 1.98 / 1.99 MiB | 1.79 / 2.00 ms | 35.32 / 50.06 ms | 71.30 / 86.47 ms |
| 5,000 合成 | 334.63 ms | 9.92 / 9.96 MiB | 9.26 / 10.39 ms | 143.32 / 151.62 ms | 297.45 / 307.91 ms |
| 10,000 合成 | 737.94 ms | 19.91 / 19.99 MiB | 18.50 / 23.72 ms | 267.57 / 283.50 ms | 649.84 / 804.32 ms |
| 上游 `hot.txt` 5,234 | 428.19 ms | 12.19 / 12.24 MiB | 8.94 / 12.63 ms | 53.57 / 56.27 ms | 95.16 / 118.94 ms |

10,000 合成热词的阶段拆分（同一输入，median）：

| 输入 | `get_phoneme_info` | `fast_rag.search` | 完整 `correct()` |
|---|---:|---:|---:|
| short（39 音素） | 0.16 ms | 13.40 ms | 18.50 ms |
| long100（299 音素） | 1.73 ms | 57.78 ms | 267.57 ms |
| long200（597 音素） | 3.57 ms | 125.01 ms | 649.84 ms |

观察：

- `short` 下 10,000 词仍约 `18.5 ms`，说明短句场景性能可用；但输入长度从 39 → 299 → 597 音素时，粗筛约线性增长（13 → 58 → 125 ms），完整 `correct` 因精筛候选与窗口 DP 增长更快（18 → 268 → 650 ms）。【实际运行已验证】
- 上游 `hot.txt` 的长句延迟低于同规模合成中文热词（5,234 词 long100 为 53.6 ms），与热词形态/候选命中数量分布有关，不能用单一数字外推。【实际运行已验证】
- README 宣称“5000条热词处理一条句子也仅需20ms”（<https://github.com/HaujetZhao/asr-hotword/blob/7e282137e780ac4096cac537bef360235d2efe43/README.md#L3>，本地 `/tmp/s2t-research/repos/asr-hotword/README.md:3`）：在 26 字短句上实测 5,000 条约 9.3 ms 成立；但 100 字中文长句实测 143 ms，且随输入长度线性/超线性增长，不能视为长句承诺。【官方文档声明】【实际运行已验证】
- 上游自带 `benchmark.py` 实跑（`raw_benchmark_py_stdout.txt`）：10,000 条合成热词、2 条 100 字句子，`rag_fast_rf`（倒排索引 + rapidfuzz）平均 265.41 ms/句，`rag_fast_batch` 平均 35.78 ms/句；两种实现 top-10 结果 2/2 句不一致（说明默认批量版与索引版不是等价实现）。【实际运行已验证】
- 上游 `demo.py` 实跑（`raw_demo_py_stdout.txt`）：5234 个热词、14 条短用例中多数耗时约 6.6–12.3 ms；README 中的部分示例输出与实际 `hot.txt` 版本有差异（如 `你可以用 Cloud 改一下` 在默认 `hot.txt` 下不变化，因为该文件 `Claude` 行未含 `cloud` 别名）。【实际运行已验证】

---

## 9. 逐项回答“必须覆盖的问题”

| 问题 | 结论 | 证据等级 / 位置 |
|---|---|---|
| 音素表示方法 | `Phoneme(value, lang, is_word_start, is_word_end, char_start, char_end)`；中文 `[声母,韵母,声调]`，英文逐字母，数字逐位；`lang` 为 `zh/en/num/other` | 【源码已验证】`algo_phoneme.py:16-55,195-292` |
| 中文拼音转换 | `pypinyin` 的 `INITIALS`、`FINALS`、`TONE3` 三种 style；`strict=False, errors='ignore'`；连续中文片段整体送入 pypinyin，具备词组级多音字消歧 | 【源码已验证】`algo_phoneme.py:226-261`；【实际运行已验证】银行/行走/西安/先/女/绿 |
| 声母、韵母、声调处理 | 声母 `is_word_start`；零声母时韵母 `is_word_start`；声调取 TONE3 末位数字并 `is_word_end`；声调不同代价 0.5；无轻声特殊规则（`neutral_tone_with_five=True`） | 【源码已验证】`algo_phoneme.py:236-255`、`algo_calc.py:202-212` |
| 英文发音或字母匹配机制 | **字母匹配，不是英文发音**；默认按字符拆成 `lang='en'` 单字母，大小写归一、空格/标点忽略；LCS/编辑距离在字母层面 | 【源码已验证】`algo_phoneme.py:264-292`、`algo_calc.py:213-215`；【实际运行已验证】`Neo Vim == Neovim` 音素序列 |
| 编辑距离与相似度计算 | 粗筛 `rapidfuzz partial_ratio` + OSA；精筛自定义加权半全局 DP：精确 0、中文相似音素/声调差异 0.5、语言不同/其他 1.0；`score = 1 - dist / hotword_phoneme_len` | 【源码已验证】`rag_fast_batch.py:54-115`、`algo_calc.py:154-266` |
| 候选召回算法 | 默认全量 `process.extract(partial_ratio)` 粗筛，cutoff 0.55；候选再 alignment + OSA（cutoff 0.45·hw_len）得到近似结束位置；精筛在窗口内做边界约束 DP；每热词多位置去重 | 【源码已验证】`rag_fast_batch.py:42-120`、`hot_phoneme.py:103-169` |
| 热词索引结构 | 默认无倒排索引：`Dict[(target, tuple(codes)), codes]`；备选 `PhonemeIndex` 按前 2 音素 code 分桶 + 相似音素扩展，但未被默认管线采用 | 【源码已验证】`rag_fast_batch.py:25-40`、`rag_fast.py:56-120`、`hot_phoneme.py:17` |
| 长句中的候选片段切分 | 无预先分段/分词；整句音素流 + `is_word_start/is_word_end` 边界；粗筛滑窗定位，精筛以 approx_end 开固定窗口回溯字符区间 | 【源码已验证】`algo_phoneme.py:195-223`、`hot_phoneme.py:123-146` |
| 别名机制 | `目标 \| 别名1 \| 别名2 ...`；目标本身也作为模板；每条别名独立音素序列；不做语言间自动转写；重复目标行覆盖 | 【源码已验证】`hot_phoneme.py:62-101`；【实际运行已验证】配置 2/3 |
| 上下文黑名单 | `~~~ 黑名单词 \| ...`；按目标存储；`blacklist_window` 个语义词邻域内做大小写不敏感原始子串包含；中文逐字、英文词、数字串为语义词；可阻断替换但仍记录 similars | 【源码已验证】`hot_phoneme.py:171-212`；【实际运行已验证】window 5/2/0 变体 |
| 匹配阈值 | 默认替换 0.85；similar 0.65；粗筛/精筛软阈值 0.55；精筛硬过滤 `dist >= 0.8n`；粗筛 OSA cutoff 约 0.45·hw_len | 【源码已验证】`hot_phoneme.py:50-59,117`、`algo_calc.py:241-250` |
| 多候选冲突处理 | 按 `(score, 原文字符跨度)` 降序贪心占用区间；重叠跳过；同文本不输出 match 但占位；同分按输入顺序；黑名单命中不占位 | 【源码已验证】`hot_phoneme.py:214-256` |
| 时间复杂度与空间复杂度 | 默认 `O(H·L·W)` 粗筛主导（无索引全量扫描），精筛 `O(C·W²)`；常驻 `O(H·W)`；详见 §7 | 【源码已验证】【源码推断】 |
| 大规模词典性能 | 10,000 词短句 18.5 ms、100 字 267.6 ms；5,234 上游短句 8.9 ms、100 字 53.6 ms；无倒排索引开销随 H 线性增长 | 【实际运行已验证】§8 |
| 是否真正支持中英文跨语言发音匹配 | **不支持**。语言不同代价固定 1.0；`牛维姆` 与 `Neovim` 直接 DP 无任何有效对齐；必须显式配置中文别名。支持“中英文混合文本”不等于支持“跨语言音素匹配” | 【源码已验证】`algo_calc.py:78-79,202-203,207-212`；【实际运行已验证】§10 |
| 是否存在可替代实现的 Rust crate（列出即可） | 候选：`pinyin`（拼音转换）、`rapidfuzz`（Rust bindings，rapidfuzz-rs）、`strsim`（Levenshtein/Jaro 等）、`triple_accel`（快速字符串/编辑距离算法）、`unicode-normalization`、`aho-corasick`（黑名单多模式匹配，可选）。具体 API/许可证/维护度由 Agent E 的 `09-rust-ecosystem.md` 核查；未在本次实跑验证 | 【建议】【未验证】（细节待 Agent E） |
| 是否值得移植到 Rust | 算法思想值得**参考重写**，不建议整仓库直译；v1 不建议直接引入（见 §11） | 【建议】 |

---

## 10. 特别验证：`Neovim` / `牛维姆` 与 4 种配置实测

### 10.1 仅配置 `Neovim`（无中文别名）

热词文本仅一行 `Neovim`，`threshold=0.85`：

| 输入 | 输出 | matches | similars | 说明 |
|---|---|---|---|---|
| `牛维姆` | `牛维姆` | `[]` | `[]` | 无匹配、连相似候选都没有 |
| `用牛维姆写代码` | `用牛维姆写代码` | `[]` | `[]` | 长句同样无匹配 |
| `纽维姆` | `纽维姆` | `[]` | `[]` | 无 |
| `尼奥维姆` | `尼奥维姆` | `[]` | `[]` | 无 |
| `牛威姆` | `牛威姆` | `[]` | `[]` | 无 |
| `Neo Vim` | `Neovim` | `[('Neo Vim','Neovim',1.0)]` | 同左 | 空格被忽略，字母序列完全一致 |
| `neovim` | `Neovim` | `[('neovim','Neovim',1.0)]` | 同左 | 大小写归一后完全一致 |
| `用Neo Vim写代码` | `用Neovim写代码` | `[('Neo Vim','Neovim',1.0)]` | 同左 | 中英混合文本可替换英文片段 |
| `用Neovim写代码` | `用Neovim写代码` | `[]` | `[('Neovim','Neovim',1.0)]` | 原文已等于目标，不产生 change |

结构级证据（源码）：`Neovim` 转为 6 个 `lang='en'` 字母音素 `n,e,o,v,i,m`；`牛维姆` 转为 9 个 `lang='zh'` 音素 `n,iu,2,w,ei,2,m,u,3`。`get_phoneme_cost` 对两者任意音素对都返回 `1.0`（`probe_results.json` 中 `cross_language_check.all_costs_are_1 = true`）；直接调用 `fuzzy_substring_search_constrained(threshold=0.0)` 两个方向均返回 `[]`（此外还有 `dist >= 0.8n` 硬过滤）。【实际运行已验证】【源码已验证】

对照实验：

- `Neovim | 牛维姆`：`牛维姆` → `Neovim` 分数 `1.0`；`纽维姆`/`牛威姆` → `Neovim` 分数 `0.9444`（声调不同每处 0.5 导致）；`用牛维姆写代码` → `用Neovim写代码` 分数 `1.0`。说明显式中文别名即可工作，但这是**查表式别名**，不是跨语言音素泛化。【实际运行已验证】
- `Neovim | 尼奥维姆`：`尼奥维姆` → `Neovim` 分数 `1.0`；但 `牛维姆` 仅在孤立输入时进入 `similars`（`0.727`），在句子 `用牛维姆写代码` 中连 `similars` 都为空。诊断显示粗筛 `FastRAG.search` 对长句返回 `[]`：`partial_ratio_alignment` 在长输入上选到的 11 音素窗口与热词错位，OSA cutoff 过滤掉了真正的近似锚点（`probe_results.json.neovim_only_special` 的 `fast_rag_results` 字段）。这是默认粗筛对“近似中文别名 + 长句上下文”的召回脆弱性实例。【源码已验证】【实际运行已验证】

**明确区分**：

- **支持中英文混合文本**：✅ `get_phoneme_info` 按字符类别分别处理中文、英文、数字，同一句可同时输出英文和中文音素并替换各自命中的热词；实测 `用Neo Vim写代码`、`用 caps riter offline...`、`用Neovim和Claude...` 均可工作。
- **支持跨语言音素匹配**：❌ 不同 `lang` 音素代价固定 `1.0`；没有英文单词→拼音/音素转换，也没有中文拼音→英文拼写转换；`牛维姆` 与 `Neovim` 无法在未配置中文别名时匹配。不能把“混合文本支持”解读为“跨语言发音匹配”。【源码已验证】【实际运行已验证】

### 10.2 4 种配置实测矩阵

固定术语表：`Neovim, Claude, Codex, OpenCode, tmux, GitHub, Kubernetes, PostgreSQL, OpenVela, NuttX, Gerrit, Jenkins`。所有输入为人工构造示意。完整逐项结果见 `research/asr-correction/results/asr-hotword/probe_results.json` 与 `probe_stdout.txt`。

配置定义：

1. **只给正确术语**：12 行纯术语，threshold 0.85。
2. **术语 + 一个中文别名**：每行 `术语 | 中文别名`；别名分别为 `Neovim|尼奥维姆`、`Claude|克劳德`、`Codex|扣得克斯`、`OpenCode|欧盆扣得`、`tmux|听马克思`、`GitHub|吉特哈勃`、`Kubernetes|库伯内特斯`、`PostgreSQL|波斯特格瑞斯`、`OpenVela|欧盆维拉`、`NuttX|纳特克斯`、`Gerrit|格里特`、`Jenkins|杰金斯`。
3. **多个已知错误映射**：`Neovim | 牛维姆 | 纽维姆 | 尼奥维姆 | 牛威姆 | Neo Vim`；`Claude | 克劳德`；`Codex | 扣得克斯`；`OpenCode | 欧盆扣得 | open code`；`tmux | 听马克思 | 提马克斯`；`GitHub | get hub | 吉特哈勃`；`Kubernetes | 库伯内特斯`；`PostgreSQL | 波斯特格瑞斯`；`OpenVela | 欧盆维拉`；`NuttX | 纳特克斯`；`Gerrit | 格里特`；`Jenkins | 杰金斯`。
4. **阈值/上下文变体**：配置 1/3 的 threshold 变体，以及配置 3 下 `tmux` 行增加 `~~~ GitHub` 黑名单、`blacklist_window = 5/2/0`。

任务指定 11 个输入在配置 1/2/3 的原始结果摘要（`→` 后为输出；分数见 JSON）：

| 输入（示意） | 配置 1 只给术语 | 配置 2 术语+一个中文别名 | 配置 3 多个已知错误映射 |
|---|---|---|---|
| `牛维姆` | 不变；无 similars | 不变；similar `Neovim 0.727` | **`Neovim`** `1.0` |
| `纽维姆` | 不变；无 | 不变；similar `Neovim 0.727` | **`Neovim`** `1.0` |
| `尼奥维姆` | 不变；无 | **`Neovim`** `1.0`（别名精确命中） | **`Neovim`** `1.0` |
| `牛威姆` | 不变；无 | 不变；similar `Neovim 0.682` | **`Neovim`** `1.0` |
| `Neo Vim` | **`Neovim`** `1.0` | **`Neovim`** `1.0` | **`Neovim`** `1.0` |
| `克劳德` | 不变；无 | **`Claude`** `1.0` | **`Claude`** `1.0` |
| `扣得克斯` | 不变；无 | **`Codex`** `1.0`（另有 similar `NuttX 0.75`） | **`Codex`** `1.0`（另有 similar `NuttX 0.75`） |
| `听马克思` | 不变；无 | **`tmux`** `1.0` | **`tmux`** `1.0` |
| `get hub` | 不变；similar `GitHub 0.833` | 不变；similar `GitHub 0.833` | **`GitHub`** `1.0`（别名精确命中） |
| `type script` | 不变；无 | 不变；无 | 不变；无（12 术语表未含 `TypeScript`） |
| `杰金斯` | 不变；无 | **`Jenkins`** `1.0` | **`Jenkins`** `1.0` |

补充观察：

- 配置 1 中 `type script`、`牛维姆` 等全部不变；`Neo Vim` 因字母序列与 `Neovim` 完全一致而被替换（`Neo Vim` 的两个英文 token 虽被空格分开，但音素流拼接后无额外符号，且对齐不受中间 token 边界限制）。【实际运行已验证】
- 配置 1 中 `get hub` 得到 `similars=[('get hub','GitHub',0.833)]`，低于 0.85 替换阈值；把 threshold 降到 0.80 即被替换（见下）。【实际运行已验证】
- 配置 1/2 中 `cloud`、`Cloud`、`cluade`、`githbu` 均只有 similar `0.667`；threshold=0.60 时被替换为 `Claude`/`GitHub`。注意 `cluade`（相邻换位）在精筛 DP 中按两次替换算 2/6=0.667，而粗筛 OSA 只给一次换位；两阶段模型不一致。【实际运行已验证】【源码推断】
- 配置 2/3 在 `扣得克斯` 上同时给出 `NuttX 0.75`、`听马克思` 上类似噪声候选；降低阈值会带来误替换风险（如 threshold=0.70 时 `得克斯→tmux 0.625`、`马克思→NuttX 0.625` 等只是 similar，未达 threshold；但若 threshold 继续下调或 `similars` 被用于自动确认就会产生噪声）。【实际运行已验证】
- `type script` 在所有配置均不变；若将 `TypeScript | type script` 加入热词表则可匹配，但不在任务给定的 12 术语表内，故未纳入主配置。本文不把“未配置 TypeScript”等同于实现缺陷。【实际运行已验证】

配置 4 变体结果（全部来自 `probe_results.json.config4_threshold_and_blacklist_variants`）：

| 变体 | 输入 | 输出 / 结果 |
|---|---|---|
| 配置 1，threshold 0.95 | `get hub` | 不变，similar `GitHub 0.833` |
| 配置 1，threshold 0.80 | `get hub` | **`GitHub`** `0.833` |
| 配置 1，threshold 0.60 | `cloud` / `Cloud` / `cluade` / `githbu` | 分别 **`Claude` 0.667**、**`Claude` 0.667**、**`Claude` 0.667**、**`GitHub` 0.667** |
| 配置 3，threshold 0.95 | 全部精确别名输入 | 仍全部命中（1.0） |
| 配置 3，threshold 0.70 | 精确别名输入 | 仍全部命中；similars 增加大量 0.5–0.75 噪声 |
| `tmux ... ~~~ GitHub`，window 5 | `听马克思很好用` | **`tmux很好用`**（附近无 GitHub） |
| 同上 window 5 | `在 GitHub 上使用听马克思` | 不变（GitHub 在左 5 语义词窗口内，拦截） |
| 同上 window 5 | `听马克思和 GitHub` | 不变（GitHub 在右 5 语义词窗口内，拦截） |
| 同上 window 2 | `在 GitHub 上使用听马克思` | **`在 GitHub 上使用tmux`**（GitHub 距匹配 5 个语义词，超出 window 2） |
| 同上 window 0 | `听马克思和 GitHub` | **`tmux和 GitHub`**（窗口仅覆盖匹配自身） |

黑名单验证了邻域语义词计数与窗口参数行为，同时说明黑名单是上下文**硬阻断**，不做语义/音素判断；匹配区间本身或邻近词出现在窗口中即拦截。`从右向左替换` 和重复别名实测均正常。

---

## 11. 优缺点、适用范围、可复用程度与推荐引入方式

### 优点【源码已验证】【实际运行已验证】

- 无训练、无模型、纯 CPU、单进程内存计算，依赖少（`pypinyin` + `rapidfuzz`），`hotword/` 核心模块约 1800 行 Python（含各文件内联自测），易读。
- 中文拼音声母/韵母/声调 + 常见混淆音素集，覆盖前后鼻音、平翘舌、n/l、f/h 等 ASR 常见听感混淆。
- 支持显式别名/自定义短语，用户可精确闭环控制误识别；支持 `~~~` 邻域黑名单防误替换。
- 有词边界 `is_word_start/is_word_end` 与字符位置回映，能做中英文混合句片段定位。
- 两层阈值语义（replace 0.85 / similar 0.65）适合人机协作：低置信度作为候选项提示，高置信度才替换（这一点与 `s2t-memory` 的 observe/active 思路相容）。

### 缺点与风险【源码已验证】

- **没有跨语言音素/发音匹配**：英文只是字母，中文只是拼音；`牛维姆→Neovim` 必须逐条别名。
- **英文相似度弱**：只做字母级编辑距离/OSA；`cloud` 到 `Claude` 为 0.667（需降到 0.60 才替换），`cluade`/`githbu` 因换位在精筛得 0.667；没有英文发音归一（例如同音异拼/音标层面）。
- **默认无倒排索引**：每次查询全量扫全部热词（rapidfuzz C++ 快但仍是 `O(H·L·W)`），长句/大词典延迟明显上涨（10k 词 200 字约 650 ms）。
- **粗筛-精筛模型不一致**：粗筛 `partial_ratio`/OSA 与精筛加权编辑距离/Algo 不一致；实测长句中 `Neovim | 尼奥维姆` 因粗筛 alignment 错位导致 `牛维姆` 召回彻底丢失（`fast=[]`）。
- **DP 归一化按热词音素长度 n**：短热词得分尺度不同；`dist >= 0.8n` 硬过滤和提前退出阈值叠加，阈值参数的实际语义需谨慎解释。
- **代码瑕疵**：`_find_matches` 近似位置去重固定 `<5` 音素；`_resolve_and_replace` 中 `all_matched_info` 未被 `correct()` 使用；`PhonemeEncoder` 编码忽略 `lang`（靠精筛挽救跨语言误配）；黑名单用原始子串 `in`，可能命中子串误杀；`similars` 返回包含 matches 需要调用方自行过滤。
- **`pypinyin` 是硬依赖**：没有拼音词典则中文不可用；Rust 端若没有等价拼音数据/多音字策略，移植效果会不同。
- **文档与实现有漂移**：README 的 `cloud` 示例在默认 `hot.txt` 不成立；README 性能数字未说明句子长度；上游 benchmark 两个后端结果不一致。

### 适用范围

适合作为 ASR 后处理热词替换的参考实现：术语校正、人名/品牌/项目名拼音近似纠正、自定义短语、带防误杀黑名单的离线桌面输入法/编辑器场景；**不适合**作为“只说英文术语就能自动纠正中文 ASR 音译词”的跨语言发音匹配组件（除非为每个术语维护中文音译别名表）。【实际运行已验证】【建议】

### 可复用程度

- **思路可复用**：`Phoneme` 归一化模型（lang + 边界 + 字符区间）、别名/黑名单 DSL、阈值分层、局部窗口精筛、右到左冲突替换。
- **代码不宜直接搬**：Python + `pypinyin` + `rapidfuzz` 绑定；默认管线的若干行为缺陷需要在 Rust 版本修正；若只做英文术语/ASCII 规则，原实现字母级机制价值有限。
- **与 `s2t-memory` 约束对照**：`AGENTS.md` 明确 v1 不引入 pinyin/分词/AI/向量搜索；`correct` 需要 fail-open、确定性、低延迟（P95 <= 50 ms @1000 规则）。asr-hotword 思路可作为后续实验期的参考，不应直接加入 v1 运行时依赖或数据库 schema。【建议】

### 推荐引入方式

**参考（Reference），不直接移植；v1 不采用。** 如果后续研究阶段评估启用拼音纠错，建议：

1. 在 Rust 中实现最小 `Phoneme` 结构与边界/字符区间映射（UTF-8 字节范围需重新设计，不能使用 Python 字符索引）；
2. 用 `pinyin` crate 或自带音节表替换 `pypinyin`，明确多音字策略（s2t-memory 现有实验已有保守音节表可复用）；
3. 中文相似音素规则可复用 `SIMILAR_PHONEMES` 思路，但需配置化并避免硬编码 `0.5` 魔法权重；
4. 检索层优先倒排/前缀过滤或 `rapidfuzz`/`strsim` 等 Rust crate，避免全量扫描；
5. 加入别名/黑名单数据模型前需通过 s2t-memory 的 protocol/schema 迁移与隐私审查（别名属于用户数据，不得存整句证据）；
6. 跨语言（英文术语 ↔ 中文音译）若确实需要，应单独作为“显式别名/音译词典”机制，而不是声称支持自动跨语言发音匹配。

---

## 12. 未解决项与限制

- GitHub 元数据（stars/forks/issues）为 2026-12-20 API 查询快照，会随时间变化；本地为浅克隆，历史提交数不可从本地统计。【官方文档声明】
- 性能结果依赖本机 M1 Pro、Python 3.12、pypinyin 0.55、rapidfuzz 4.0.1；不同机器/版本/热词分布会有差异；测试输入为人工构造短句/随机字句子，不代表真实 ASR 错误分布；长句 P95 存在系统抖动（原始 JSON 含 min/max/p95 全部记录）。【实际运行已验证】
- 未测试上游未提供的 Windows 路径（项目有 Windows UTF-8 输出处理但本机为 macOS）；未评估多线程并发 `correct()`（`update_hotwords` 与 `correct()` 的检索阶段共用同一把 `threading.Lock`，实际并发扩展性未测）。【未验证】
- 未对 `rag_fast.py`、`rag_accu.py`、`rag_fast_rf.py` 做逐函数正确性/性能独立基准；仅验证默认 `rag_fast_batch` 管线与上游 `benchmark.py` 记录。【未验证】
- Rust crate 详细评估（许可证、性能、维护活跃度、API 兼容性）由 Agent E 的 `09-rust-ecosystem.md` 负责，本文只列候选。【未验证】
- 未对真实长文本/多音字歧义/中文方言口音做统计评估；本文的准确率观察仅限人工构造输入。【未验证】

---

## 13. 证据文件索引

- 原始运行日志：`research/asr-correction/results/asr-hotword/raw_demo_py_stdout.txt`、`raw_module_hot_phoneme_stdout.txt`、`raw_benchmark_py_stdout.txt`
- 输入/配置：`research/asr-correction/results/asr-hotword/inputs.json`
- 探测输出：`probe_results.json`、`probe_stdout.txt`
- 性能输出：`benchmark_results.json`、`benchmark_stdout.txt`
- 脚本：`research/asr-correction/python/asr_hotword_probe.py`、`research/asr-correction/python/asr_hotword_bench.py`（副本位于结果目录）
- 结果目录说明：`research/asr-correction/results/asr-hotword/README.md`
