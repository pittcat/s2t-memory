# 10 许可证审计与数据集研究（MyVoiceTyping-Dataset 及可复用数据资源）

- 负责：Agent G（许可证审计与数据集研究）
- 研究日期：2026-12-20
- 产品仓库：`/Users/pittcat/Dev/lua/s2t-memory`（调研期间未修改产品业务代码、`Cargo.toml`/`Cargo.lock`、`testdata/`、`scripts/`，未提交 Git commit）
- 被审计仓库：`/tmp/s2t-research/repos/` 下 18 个指定仓库（浅克隆，commit SHA 见 `research/asr-correction/results/clones.txt`）
- 自动产物：`research/asr-correction/results/license/`（`license-audit.json`、`cargo-license.json`、`myvoicetyping-report.json/.md`、`query-log.json/.md`）
- 复现脚本：`research/asr-correction/scripts/license_audit.py`

> 说明：本报告是工程与合规风险调研，**不构成法律意见**。所有“可再分发/可商用”的判断都基于仓库内文件、模型卡/数据集卡和公开 API 元数据的表面文本；正式发布前应由负责人复核并保留复印件/URL/日期。每条结论前的方括号为证据等级：【源码已验证】【实际运行已验证】【官方文档声明】【源码推断】【未验证】【建议】。

## 0. 关键结论摘要

### 0.1 高风险许可证与授权缺失清单

| 仓库/资源 | 许可证现状 | 风险级别 | 关键结论 | 证据 |
|---|---|---|---|---|
| **VocaMac**（VocaHQ/vocamac） | `AGPL-3.0` | **高** | 强 copyleft。仅参考设计；复制源码会要求衍生作品整体按 AGPL-3.0 分发，不能并入 MIT 的 s2t-memory 二进制 | 【源码已验证】LICENSE 全文 |
| **espeak-ng** | `GPL-3.0-or-later` | **高** | 代码与 `dictsource/` 词典数据均在 GPL-3.0+ 仓库下；不能随 MIT 产品分发代码/词典数据 | 【源码已验证】COPYING、`dictsource/en_rules` 头部、README License 段；【官方文档声明】README 写 GPLv3 or later |
| **phonemizer** | `GPL-3.0-or-later` | **高** | Python 封装本身 GPL-3.0+，主要音素能力来自 espeak-ng 等 GPL 后端；仅参考设计 | 【源码已验证】LICENSE、pyproject classifier、README |
| **rime-ice** | `GPL-3.0-only` | **高** | Rime 词库/配置 GPL-3.0-only；不可并入 MIT 产品 | 【源码已验证】README「GPL-3.0 (only) License」、LICENSE |
| **rime-ice-ziranma-zhengma-huma** | GPL-3.0 系（LICENSE 为 GPLv3 标准文本） | **高** | 基于 rime-ice 的双拼/形码词库，仅参考 | 【源码已验证】LICENSE；【未验证】是否 only |
| **MyVoiceTyping-Dataset** | GitHub `NOASSERTION`，仓库无 LICENSE；`DATA_LICENSE.md` 明确研究/评估边界；ModelScope API 标 `apache-2.0` | **高** | 许可声明自相矛盾；上游 5 源中 ASR-EC-Benchmark 无任何许可文件；`docs/SOURCES.md` 全部 `TODO/needs_verification`。不得随产品分发或作为基础词典 | 【源码已验证】`DATA_LICENSE.md`、`docs/SOURCES.md`；【实际运行已验证】GitHub/ModelScope API 查询（见 query-log） |
| **Confused_Chinese 数据** | 仓库 `Apache-2.0`，但 `data/` 上游为 pinyin-data/zdic（汉典网）与 kaienfr/Font（无 license）及中易楷体字体 | **中高** | 代码可参考（Apache-2.0）；数据来源许可链不完整，**未找到明确完整授权**，不建议打包 | 【源码已验证】README、`LICENSE`；【实际运行已验证】GitHub API `kaienfr/Font` license=null |
| **pycorrector 内置数据** | 仓库 `Apache-2.0`，但 `pycorrector/data/*.txt` 无逐文件来源/许可 | **中** | 代码可参考/移植（Apache-2.0，保留声明）；数据文件上游来源未注明，不建议直接打包 | 【源码已验证】data 文件头部、README；【未验证】数据上游 |
| **pinyin-data / python-pinyin 上游数据** | 仓库 `MIT`，但 `zdic.txt` 来源汉典网，`cc_cedict.txt` 来源 CC-CEDICT（CC BY-SA 4.0），Unihan 受 Unicode 数据条款约束 | **中** | MIT 可覆盖代码/整理部分；数据再分发需保留声明并处理 CC-BY-SA 与来源不明部分 | 【源码已验证】README、LICENSE、文件头；【实际运行已验证】cc-cedict.org 页面显示 CC BY-SA 4.0 |
| **FunASR 模型权重** | 代码 MIT；权重另授权。`MODEL_LICENSE` v1.1 含“仅作为参考和学习使用”表述；ModelScope 多个模型卡标 Apache-2.0；HF `FunAudioLLM/SenseVoiceSmall` 标 `other` 并指向 MODEL_LICENSE | **中** | 不可把权重统一当作 Apache-2.0；需逐个模型卡核对。s2t-memory 无需打包权重 | 【源码已验证】`MODEL_LICENSE`、README；【实际运行已验证】HF/ModelScope API（见 query-log） |
| **rapidfuzz-rs** | README/双 LICENSE 文件为 `MIT OR Apache-2.0`；`Cargo.toml` 写 `license = "MIT"`；GitHub API 报 `Apache-2.0` | **低（元数据不一致）** | 宽松双许可任选；记录不一致即可 | 【源码已验证】Cargo.toml、LICENSE-MIT/LICENSE-APACHE、README；【实际运行已验证】GitHub API |
| **cmudict** | GitHub `NOASSERTION`；LICENSE 为自定义 BSD-2-Clause 风格 CMU 许可 | **低** | 可再分发数据，须保留版权声明与免责声明；README 请求致谢 | 【源码已验证】LICENSE、README |
| **输入法词库补充**：rime-luna-pinyin（LGPL-3.0 + 多上游）、libime（LGPL-2.1-or-later）、fcitx5-chinese-addons（LGPL-2.1+/GPL-2.0-or-later）、msp-dict（工具 MIT，词库上游含 GPL/CC 等） | 混合 copyleft/多上游 | **中高** | 不宜直接打包进 MIT 产品；需逐源核对或由用户自备 | 【源码已验证】各 LICENSE/README；【实际运行已验证】部分 GitHub API |

### 0.2 可复用数据资源清单（简要）

| 资源 | 许可 | 规模/格式 | 是否适合随 s2t-memory 离线打包 | 条件与限制 |
|---|---|---|---|---|
| **cmudict** | 自定义 BSD-2 风格 CMU 许可（宽松） | 135,166 条；`headword  ARPAbet...` 文本 | **适合** | 保留 LICENSE 全文/版权声明/免责声明并致谢；ARPAbet 需转音素相似度；英语专名/多发音覆盖有限 |
| **pinyin-data** | 仓库 MIT（上游有 Unihan/zdic/CC-CEDICT） | `pinyin.txt` 44,442 行；`U+XXXX: pinyin,... # 字` | **有条件适合** | 保留 MIT；避免/拆分 CC-BY-SA 4.0 与来源不明（zdic）文件；按需选用 Unihan 派生部分 |
| **python-pinyin** | MIT（数据生成自 pinyin-data + phrase-pinyin-data MIT） | JSON：单字 41,923 条、词组 47,111 条 | **有条件适合**（作为 Python 依赖或参考 JSON） | 保留 MIT；继承 pinyin-data 上游提示；词组短语覆盖需评估 |
| **THUOCL** | MIT | 中文领域词表（`THUOCL_IT.txt` 约 1.6 万条；总计 2.6 MB） | **适合**（中文 IT 领域词） | 保留 MIT；数据来自 2014–2016 网页/输入法词频，需清洗年代/噪声；无英文术语 |
| **RapidFuzz / rapidfuzz-rs** | MIT / MIT OR Apache-2.0 | 模糊匹配算法库，无词典数据 | 可作依赖/参考算法 | 保留许可声明；`rapidfuzz-rs` 当前不在 `Cargo.lock` |
| **FunASR 工具代码** | MIT | Python ASR 工具箱 | 可参考/作为外部工具，不建议打包权重 | 权重按模型卡单独核对；`MODEL_LICENSE` 有含糊表述 |
| **pycorrector 代码** | Apache-2.0 | Python 纠错工具包；data 目录约 10 MB | 代码可参考/移植；**数据不建议打包** | 保留 LICENSE/NOTICE；README 要求附链接与协议；data 来源待核 |
| **MyVoiceTyping-Dataset** | 无统一明确授权（GitHub NOASSERTION；DATA_LICENSE 限研究） | 宣称 144,084 条；实际可下载 valid+test 17,257 条 | **不适合**打包/作为基础词典 | 仅研究方法论/内部研究评估；排除 ASR-EC 与未核实上游前不得再分发 |
| **espeak-ng / phonemizer** | GPL-3.0-or-later | cmn_list 3,898 行等 | **不适合**打包 | 仅参考音素表设计；如需 IPA 建议用户自行安装外部工具（注意 GPL 合规） |
| **Confused_Chinese** | Apache-2.0（数据上游不完整） | 3,751 字；同音对 51,690、近音 27,245、形近 6,153 | **不建议直接打包** | 代码可参考；数据需先澄清 zdic/kaienfr/Font/字体许可，或让用户自备 |
| **Rime / Fcitx 词库** | GPL/LGPL/多上游 | 输入法词典 | **不适合**打包 | 仅参考词表结构/评估输入法数据源；用户自备 |

### 0.3 s2t-memory 自身依赖许可结论

- 【实际运行已验证】`cargo metadata --locked --format-version 1` 解析出 **156 个 package**（153 个 crates.io 依赖 + 3 个 workspace 成员 `memory-core`/`memory-storage`/`memory-cli`，均 `MIT`）。
- 【实际运行已验证】13 种 license 表达，**无 GPL/AGPL-only 依赖、无缺失 license 字段的 package**（`packages_with_unknown_license: []`、`copyleft_only_packages: []`）。
- 需记录的特殊表达式：
  - `MIT OR Apache-2.0`（91）、`MIT`（22）、`Apache-2.0 OR MIT`（12）、`MIT/Apache-2.0`（11）、`Apache-2.0`（7）、`Unlicense OR MIT`（3）、`Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`（2）、`BSD-2-Clause OR Apache-2.0 OR MIT`（2）、`Unlicense/MIT`（2）、`(MIT OR Apache-2.0) AND Unicode-3.0`（1，`unicode-ident`）、`Apache-2.0 / MIT`（1，`fnv`）、`MIT OR Apache-2.0 OR LGPL-2.1-or-later`（1，`r-efi`）、`Zlib`（1，`foldhash`）。
  - `r-efi` 虽含 LGPL 选项，但同时有 MIT/Apache 可选，可按宽松选项履行；`unicode-ident` 需同时遵守 Unicode-3.0 notice。
  - `rusqlite 0.44.0` 为 MIT；其 `bundled` 的 SQLite 为 public domain（libsqlite3-sys README 明文说明，核查 cargo registry 中 `libsqlite3-sys-0.38.2/README.md`）【源码已验证】。
- 结论：**当前 Rust 依赖许可与 MIT 离线分发兼容**；发布时需随包附上第三方许可/NOTICE（尤其 Apache-2.0 的 `similar`、`insta` 以及 MIT/Apache 双许可 crate 的归属声明）。

### 0.4 MyVoiceTyping-Dataset 结论

- 【实际运行已验证】GitHub 仓库无 `LICENSE` 文件，GitHub API `license=NOASSERTION`；`DATA_LICENSE.md` 明确「Until each upstream source is verified, ... treat the dataset as suitable for research, evaluation, and reproducible experimentation only, and do not assume ... redistributed or used commercially under a single permissive license」；`docs/SOURCES.md` 五个来源均 `TODO / needs_verification`。
- 【实际运行已验证】`ModelScope` 数据集 API 返回 `License: apache-2.0`，与 GitHub `DATA_LICENSE.md` 冲突；不能据此认定为可自由再分发。
- 【实际运行已验证】上游许可核查：`shibing624/CSC`（HF apache-2.0）、`shibing624/chinese_text_correction`（HF apache-2.0）、`FCGEC`（仓库 LICENSE Apache-2.0）、`ChineseHP`（仓库 LICENSE Apache-2.0）有明确宽松许可；**`ASR-EC-Benchmark`（WANGWC1996/2025EMNLP-ASR-EC-Benchmark）无 LICENSE 文件、README 无许可声明**（GitHub API `license=null`，raw `LICENSE` 404）。此外 `ChineseHP` metadata 显示语料来自 `wenetspeech` / `aishell-4`，原始语音语料条款本轮未核实。
- 【实际运行已验证】宣称 144,084 条（train 126,827 / valid 14,751 / test 2,506），但克隆中 **5 个 LFS 文件全部 404 不可得**（`final.jsonl`、`final_flat.jsonl`、`splits/final.train.jsonl`、`splits/final_flat.train.jsonl`、`mlx_data/train.jsonl`）；实际可分析仅 valid+test 共 **17,257 条**（占宣称 11.97%）。
- 【实际运行已验证】数据是**纯文本配对数据**，无音频；来源以书面 CSC 为主（full 宣称 98.13% 为 shibing624 两个源；`shibing624_CSC` 80.05%），ASR 源（ASR-EC+ChineseHP）合计仅 1.62%；38.90% 为 `prompt_rule_review_keep` 规则补标点/数字规范化。
- 【实际运行已验证】Diff 可提取纠错对：`pair_selection_report.jsonl` 有 **28,057** 个修正对（同音/近音/中/远音桶均有）；valid+test 中 8,287 行带修正对元数据（行内唯一 `wrong/corrected` 词对 5,761 个）；16,795 个变化行中 2,023 行仅标点/空白变化，14,772 行有文本变化，产生 29,598 个 ≤8 字符的替换 span。适合作为**候选纠错对挖掘与清洗方法参考**，但噪声/非 ASR 分布明显。
- 【建议】s2t-memory **不要**打包或再分发该数据集，也不应将其作为基础词典；可在内部研究/评测中参考其构建与差分提取方法；若后续要使用其中样本，必须先完成逐源授权（并排除 ASR-EC-Benchmark 与未核实的 WeNetSpeech/AISHELL-4 语料）。

## 1. 方法与证据

1. **本地文件检查**：逐个读取 18 个仓库的 LICENSE/COPYING、README、package 元数据（`package.json`、`pyproject.toml`、`setup.py`、`Cargo.toml`），统计 `data/`、`dictsource/`、`jargon/`、`models/`、`splits/` 等目录的文件数与字节数，检查 `.gitmodules` 与 `git lfs ls-files`。
2. **在线元数据核对**（仅查询 API/模型卡，不上传任何数据）：GitHub REST API（`gh api repos/<owner>/<repo>`）、HuggingFace API（模型/数据集 `cardData.license`）、ModelScope API（`License` 字段）、CC-CEDICT 页面。共 58 条记录，含时间戳与来源 URL，见 `research/asr-correction/results/license/query-log.json` 和 `query-log.md`。
3. **产品依赖**：在 `/Users/pittcat/Dev/lua/s2t-memory` 运行 `cargo metadata --locked --format-version 1`（只读，不改 `Cargo.lock`），统计全部 156 个 package 的 `license` 字段与 workspace 直接依赖。
4. **MyVoiceTyping-Dataset 分析**：读取 `splits/final_flat.valid.jsonl`、`splits/final_flat.test.jsonl` 做聚合统计与 `difflib.SequenceMatcher` diff 统计；输出中**只保存字段名、计数与聚合统计，不复制原始样本文本**。用 `URL`/`email`/`phone-like` 正则做聚合隐私模式计数。
5. **分类编号**（任务约定，多选）：
   1. 可以直接作为依赖使用；2. 可以参考设计思想；3. 可以移植源码（注明署名/相同方式共享义务，注意 AGPL/GPL 风险）；4. 可以重新分发词典/数据；5. 存在许可证兼容性风险；6. 未找到明确授权。

## 2. 逐项目许可证审计（18 个仓库）

### 2.1 总表

| 仓库（克隆目录） | commit (短) | 代码 LICENSE (SPDX) | 版权方/说明 | 数据/词典许可 | 模型权重许可 | 兼容性风险 | 分类 |
|---|---|---|---|---|---|---|---:|
| asr-hotword | `7e28213` | MIT | © 2026 HaujetZhao | 仓库热词/测试文件随 MIT；含疑似手机号条目 | 无内置权重 | 低 | 1,2,3,4 |
| veery | `0d6b900` | MIT | © 2026 Andy Wang | `jargon/*.yaml` 随 MIT（无单独声明） | 运行时 SenseVoice / mlx-whisper，权重另核 | 低（代码/数据） | 1,2,3,4 |
| dsh-voice-memory | `4c88726` | MIT | © 2026 dsh-voice-scribe contributors | 无内置词典 | 宿主提供的 SenseVoice ONNX | 低 | 1,2,3 |
| vocamac | `9c57d22` | **AGPL-3.0** | 标准 AGPLv3 文本 | 无内置词典；模型按需下载 | 各模型独立（含 OpenMDW-1.1、MIT 等） | **高** | 2,3,5 |
| CapsWriter-Offline | `84912d5` | MIT | © 2026 Haujet Zhao | `hot*.txt` 随 MIT | 仓库仅下载链接，权重另核 | 低（代码/热词） | 1,2,3,4 |
| FunASR | `dcaf47a` | MIT | © 2025 FunASR | `data/` 仅示例清单，无词典 | 代码 MIT；权重 `MODEL_LICENSE` v1.1 / 模型卡各异 | 代码低、权重**中** | 1,2,3,4,5 |
| yap | `4b16269` | MIT | © 2026 yap contributors | 无内置词典；含 `jfk.wav` 自测音频（来源未声明） | faster-whisper 下载 Whisper 权重（卡片另核） | 低 | 1,2,3 |
| byetype | `0f725cf` | MIT | © 2025 devonmochi | 无内置词典（prompts 随 MIT） | 调用用户外部 LLM API | 低 | 1,2,3 |
| **MyVoiceTyping-Dataset** | `7db5fa5` | **NOASSERTION / 无 LICENSE** | 未声明统一版权方 | **无统一授权**；上游混合，ASR-EC 无许可 | 不涉及（配套模型另议） | **高** | 2,5,6 |
| pycorrector | `fc8aa56` | Apache-2.0 | LICENSE 模板未填版权方；Ming Xu/CITATION | data/*.txt 无逐文件来源/许可 | 不内置权重（外部下载） | 代码低、数据**中** | 1,2,3,5 |
| Confused_Chinese | `1c41da1` | Apache-2.0 | LICENSE 模板未填版权方 | `confused_chinese.json` 等；上游 zdic/kaienfr/Font/字体 | 不涉及 | 代码低、数据**中高** | 2,3,5,6 |
| pinyin-data | `5294a27` | MIT | © 2016 mozillazg | 整体 MIT；含 Unihan、zdic、CC-CEDICT(CC BY-SA 4.0) 等来源 | 不涉及 | **中** | 1,2,3,4,5,6 |
| python-pinyin | `aab5e69` | MIT | © 2016 mozillazg, 闲耘 | JSON 随 MIT；数据来自 pinyin-data/phrase-pinyin-data | 不涉及 | 低-中 | 1,2,3,4 |
| RapidFuzz | `5ebf9ee` | MIT | © 2020-present Max Bachmann; © 2011 Adam Cohen | 无词典数据；extern rapidfuzz-cpp MIT | 不涉及 | 低 | 1,2,3 |
| rapidfuzz-rs | `9118921` | MIT OR Apache-2.0（元数据不一致） | 未列独立版权行 | 无词典数据 | 不涉及 | 低 | 1,2,3 |
| cmudict | `7479086` | NOASSERTION / 自定义 BSD-2 风格 CMU | © 1993-2015 Carnegie Mellon University | 根 LICENSE 覆盖 cmudict.* 数据 | 不涉及 | 低 | 1,2,3,4 |
| espeak-ng | `fe4ad0a` | **GPL-3.0-or-later** | 文件头：J. Duddington、Reece H. Dunn 等 | dictsource/espeak-ng-data 随 GPL-3.0+ | 不涉及 | **高** | 2,3,5 |
| phonemizer | `7fcf1b4` | **GPL-3.0-or-later** | © 2015-2021 Mathieu Bernard 等 | share/ 仅少量 g2p/SCM 文件，随 GPL | 不涉及 | **高** | 2,3,5 |

### 2.2 应用/参考仓库详情

#### asr-hotword（HaujetZhao/asr-hotword）
- 【源码已验证】`LICENSE` 为 MIT，`Copyright (c) 2026 HaujetZhao`；README 未写许可段但仓库根有 LICENSE。核心 Python 包 `hotword/` 依赖 pypinyin、rapidfuzz（均宽松）。
- 【源码已验证】数据：`hot.txt` 5,266 行、`hotword/hot.txt` 10,000 行、`test_cases.txt` 14 行，无单独数据许可文件，随仓库 MIT。`hot.txt` 中存在 1 条疑似手机号格式条目（未复制内容），复用前必须清洗个人信息。
- 【建议】可参考其音素编辑距离/FastRAG+AccuRAG 热词匹配设计，或按 MIT 移植源码（保留版权与许可声明）。分类 1/2/3/4。

#### veery（andyhcwang/veery）
- 【源码已验证】`LICENSE` MIT（© 2026 Andy Wang）；`pyproject.toml` `license = "MIT"`；README 末段 `License MIT`。
- 【源码已验证】`jargon/` 有 6 个 YAML（`quant_finance.yaml`、`tech.yaml`、`claude_code.yaml` 及 community 下 3 个），无单独许可，随仓库 MIT；属于术语提示词/别名数据，规模小。
- 【源码已验证】依赖 `funasr`、`mlx-whisper`、`onnxruntime`、`torch`、`rapidfuzz` 等；运行时模型配置 `iic/SenseVoiceSmall` 与 `mlx-community/whisper-large-v3-turbo`，不随仓库分发权重。
- 【实际运行已验证】`iic/SenseVoiceSmall` ModelScope API 标 `Apache License 2.0`，但 HF `FunAudioLLM/SenseVoiceSmall` 卡标 `license: other` 并指向 FunASR `MODEL_LICENSE`（见 2.2 FunASR）。模型权重许可需单独核对。
- 【建议】MIT 代码与 jargon YAML 可参考/移植/复用；分类 1/2/3/4。

#### dsh-voice-memory（woxiangjieyan/dsh-voice-memory）
- 【源码已验证】`LICENSE` MIT，`Copyright (c) 2026 dsh-voice-scribe contributors`；`package.json` `"license": "MIT"`；README「来源与许可」说明基于 MIT 的 `dsh-voice-scribe`，保留其版权声明；新增 `lib/memory.js`、`agent/pre-step` 等（部分源文件头有 `SPDX-License-Identifier: MIT`）。
- 【源码已验证】`dependencies: sherpa-onnx-node >=1.13.8`；`peerDependencies` 为 `@deepseek-ai/dsh-*`（可选宿主包），仓库未声明其许可。
- 【实际运行已验证】上游 `PensiveFei/dsh-voice-scribe` GitHub API 为 MIT；`k2-fsa/sherpa-onnx` 为 Apache-2.0。SenseVoice 权重由宿主提供（ModelScope 标 Apache-2.0、HF 标 other）。
- 【建议】可参考其「修改记忆 + token 对齐学习」设计或移植（MIT 声明保留）；分类 1/2/3。

#### vocamac（VocaHQ/vocamac）
- 【源码已验证】`LICENSE` 为 **GNU AFFERO GENERAL PUBLIC LICENSE v3** 全文；README 标明 AGPL-3.0；`Package.swift` 声明依赖 argmax-oss-swift、FluidAudio、sherpa-onnx、LLM.swift。
- 【实际运行已验证】依赖许可（GitHub API）：argmax-oss-swift (WhisperKit) MIT、FluidAudio Apache-2.0、sherpa-onnx Apache-2.0、LLM.swift MIT。`docs/MODELS.md` 列出的模型各有许可（如 GigaAM MIT、Nemotron OpenMDW-1.1、Whisper/Parakeet/SenseVoice 等另有条款），仓库不含模型权重。
- 【建议】AGPL-3.0 与 MIT 离线 CLI 不兼容：仅参考设计/交互（分类 2），若移植源码须整体满足 AGPL-3.0（分类 3 且高风险 5），不建议进入 s2t-memory。

#### CapsWriter-Offline（HaujetZhao/CapsWriter-Offline）
- 【源码已验证】`LICENSE` MIT（© 2026 Haujet Zhao）；`hot.txt`、`hot-rule.txt`、`hot-server.txt` 无单独声明，随仓库 MIT。
- 【源码已验证】`models/*/模型下载链接.txt` 只写 GitHub Release `models` tag 下载地址，不含权重；README 说明需另下模型。因此仓库自身 MIT，模型权重需按各自来源核对（Paraformer/SenseVoice/Fun-ASR/Qwen3-ASR/Punct 等）。
- 【源码已验证】第三方依赖：`pyproject.toml` 列出 sherpa-onnx、onnxruntime-directml、pypinyin、rapidfuzz、numba、pywin32 等；仓库未逐项附第三方许可清单，本轮未逐一审计这些依赖的许可证（除 pypinyin/rapidfuzz 已知 MIT 外）【未验证】。
- 【建议】可参考热词语法、音素匹配与客户端/服务端架构，或按 MIT 移植代码/热词格式（保留声明）；分类 1/2/3/4。注意其 Windows-only 声明（README：仅保证 Windows 10/11；macOS 因 keyboard 库暂不支持）。

#### FunASR（modelscope/FunASR）
- 【源码已验证】`LICENSE` MIT（© 2025 FunASR），`setup.py` `license="The MIT License"`；README License 段明确「工具箱源码 MIT；预训练模型权重单独授权，以各模型卡为准；模型卡链接 MODEL_LICENSE 时适用该协议」。
- 【源码已验证】`MODEL_LICENSE` v1.1（© 2023-2028 Alibaba Group）：
  - 2.1 允许使用、复制、修改、分享（遵守协议前提下）；
  - 2.2 要求注明出处/作者、保留模型名称；
  - 3 写「FunASR 软件仅作为参考和学习使用，不对…承担责任」；
  - 4.2 禁止无端诋毁/抹黑，违者视为自动放弃许可；5 违规自动终止；6 协议可自动修订；7 管辖法律处为占位符 `[Country/Region]`。
  - 【源码推断】该协议不是标准 SPDX 许可，且“参考和学习使用”与商业/生产使用存在解释风险；第 4.2 条含行为约束，法律不确定性较高。
- 【实际运行已验证】模型卡许可（2026-12-20 API）：
  - HF：`funasr/paraformer-zh`、`funasr/paraformer-zh-streaming`、`funasr/fsmn-vad`、`funasr/ct-punc` 均 `apache-2.0`；`FunAudioLLM/SenseVoiceSmall` 为 `license: other` / `license_name: model-license` / `license_link` 指向 `https://github.com/modelscope/FunASR/blob/main/MODEL_LICENSE`。
  - ModelScope：`iic/SenseVoiceSmall`、`iic/speech_paraformer-large_asr_nat-zh-cn-16k-common-vocab8404-pytorch`、`iic/speech_paraformer-large-vad-punc_asr_nat-zh-cn-16k-common-vocab8404-pytorch`、`iic/speech_paraformer-large_asr_nat-zh-cn-16k-common-vocab8404-online`、`iic/speech_fsmn_vad_zh-cn-16k-common-pytorch`、`iic/punc_ct-transformer_zh-cn-common-vocab272727-pytorch` 均 `Apache License 2.0`。
- 【源码已验证】`data/` 仅 36 KB 的训练清单示例（`train.jsonl`/`val.jsonl` 等），不是词典语料。仓库含 `integrations/openclaw/LICENSE` 等第三方子许可，其他第三方组件/权重许可未逐项审计【未验证】。
- 【建议】代码可作为参考或外部工具使用（MIT，保留声明）；权重不可笼统视为 Apache-2.0，s2t-memory 不应打包权重；如需调用，由用户自行选择并确认具体模型卡。分类 1/2/3/4（视模型卡）/5。

#### yap（AkuchiS/yap）
- 【源码已验证】`LICENSE` MIT（© 2026 yap contributors）；`pyproject.toml` `license = { text = "MIT" }`；README License 段说明基于 faster-whisper / OpenAI Whisper。
- 【源码已验证】`requirements.txt` 依赖 faster-whisper >=1.0.0 等；`yap/assets/jfk.wav` 为 352,078 字节 WAV 自测音频，仓库未说明该音频独立许可（来源可能是常见的 JFK 公开音频，但本轮未找到仓库内声明）。
- 【实际运行已验证】依赖代码：SYSTRAN/faster-whisper MIT、openai/whisper MIT、snakers4/silero-vad MIT；模型卡：`openai/whisper-large-v3` apache-2.0、`Systran/faster-whisper-large-v3` mit。
- 【建议】MIT 代码可参考/移植；模型权重运行时下载，不随仓库分发；`jfk.wav` 不建议原样再分发（来源未在仓库声明）。分类 1/2/3。

#### byetype（devonmochi/byetype）
- 【源码已验证】`LICENSE` MIT（© 2025 devonmochi）；`package.json` `"license": "MIT"`；`src-tauri/Cargo.toml` `license = "MIT"`；README 有许可证段。
- 【源码已验证】无内置模型或词典数据；`src-tauri/prompts/*.md` 与设计文件随仓库 MIT；运行时调用用户配置的外部多模态 LLM API。
- 【源码已验证】依赖为 React/CodeMirror/Tauri 等；未逐项审计全部 npm/crates 依赖的 license（分类建议前做 SBOM 核查）。
- 【建议】可参考其 prompt/契约设计与源码（MIT 保留声明）；分类 1/2/3。

### 2.3 词典/数据/算法仓库详情

#### cmudict（cmusphinx/cmudict）
- 【源码已验证】根 `LICENSE`（1,754 bytes）为 **自定义 BSD-2-Clause 风格 CMU 许可**：`Copyright (C) 1993-2015 Carnegie Mellon University. All rights reserved.`；允许源码/二进制再分发，要求保留版权声明、条件列表与免责声明；二进制需在文档/材料中复现；声明「The contents of this file are deemed to be source code.」；无标准 3-clause 的 endorsement 条款。GitHub API 因非标准文本报 `NOASSERTION`。
- 【官方文档声明】`README`（仓库原文）：「Use of this dictionary for any research or commercial purpose is completely unrestricted. If you make use of or redistribute this material we request that you acknowledge its origin in your descriptions.」
- 【源码已验证】数据规模/格式：`cmudict.dict` 135,166 行，`cmudict.phones` 39 行，`cmudict.symbols` 84 行，`cmudict.vp` 54 行；格式为 `词  空格分隔的 ARPAbet 音素（含重音数字）/变体`；`make_ps_dict.py` 为工具脚本。
- 【建议】可再分发词典数据（分类 4），随产品附带 LICENSE 全文与致谢即可；可用于英语发音/近音候选，但需自行做 ARPAbet→音素相似度映射；对中文同音/技术专名无直接帮助。

#### pinyin-data（mozillazg/pinyin-data）
- 【源码已验证】`LICENSE` MIT（© 2016 mozillazg）；README 未写统一许可段，但逐文件列出数据来源：
  - Unihan Database（Unicode 18.0.0）：`kTGHZ2013.txt` 8,105 行、`kHanyuPinyin.txt` 34,130 行、`kXHC1983.txt` 11,072 行、`kHanyuPinlu.txt` 3,799 行、`kMandarin.txt` 44,355 行；
  - `zdic.txt` 76,140 行，头部注明「抓取自汉典网(zdic.net)」；
  - `cc_cedict.txt` 6,415 行，README 说明根据 cc-cedict.org 词语拼音生成；
  - `kMandarin_8105.txt` 8,116 行（通用规范汉字表 2013）、`GBK_PUA.txt` 82、`nonCJKUI.txt` 1、`overwrite.txt` 72、`kanji.txt` 32、`pinyin.txt` 合并结果 44,442 行。
- 【实际运行已验证】`https://cc-cedict.org/wiki/` 页面显示 Creative Commons Attribution-ShareAlike 4.0 International（CC BY-SA 4.0）。
- 【未验证】zdic.net 的再分发许可未找到明确声明；Unihan 数据受 Unicode Data Files 条款约束（espeak-ng 仓库随附的 `COPYING.UCD` 为 Unicode Terms of Use 文本，可作为参考格式，但 pinyin-data 仓库自身未附该文件）。
- 【建议】MIT 许可覆盖仓库作者整理/代码部分；若作为产品数据打包，应：
  1. 保留 MIT 版权与许可声明；
  2. 对 `cc_cedict.txt` 派生内容遵守 CC BY-SA 4.0（署名+相同方式共享），或避免打包；
  3. 对 `zdic.txt` 来源单独取得/确认授权，或替换为 Unihan/kMandarin 等来源明确文件；
  4. 对 Unihan 派生文件附 Unicode 条款/归属。
  分类 1/2/3/4/5/6。

#### python-pinyin（mozillazg/python-pinyin）
- 【源码已验证】`LICENSE.txt` MIT（© 2016 mozillazg, 闲耘 `<hotoo.cn@gmail.com>`）；`pypinyin/__init__.py` `__license__ = 'MIT'`；`pyproject.toml` `license = {text = "MIT"}`。
- 【源码已验证】数据：`pypinyin/pinyin_dict.json` 788,780 bytes / **41,923** 条；`pypinyin/phrases_dict.json` 2,545,585 bytes / **47,111** 条。README 说明单字拼音来自 `pinyin-data`、词组拼音来自 `phrase-pinyin-data`；两个子模块目录在浅克隆中为空。
- 【实际运行已验证】`mozillazg/phrase-pinyin-data` GitHub API `license=MIT`，其 LICENSE 为 MIT（© 2017 mozillazg）。
- 【建议】MIT 依赖/数据；继承 pinyin-data 的上游来源提示（Unihan/CC-CEDICT/zdic）。对 s2t-memory 可作为可选本地数据源或 Python 参考，不建议把其全部 JSON 无审计地混入核心数据；分类 1/2/3/4。

#### Confused_Chinese（Macielyoung/Confused_Chinese）
- 【源码已验证】`LICENSE` Apache-2.0 标准文本（未填版权方）；README 未列单独数据许可。
- 【源码已验证】数据规模（`data/confused_chinese.json` 4,009,781 bytes，3,751 个汉字键）：
  - `same_pronunciation_chars`：总计 51,690 条，3,707 个汉字非空，最多 90，中位 14；
  - `similar_pronunciation_chars`：总计 27,245 条，2,728 个非空，最多 51，中位 8；
  - `similar_font_chars`：总计 6,153 条，1,881 个非空，最多 9；
  - `chinese_pronunciation.txt` 27,508 行、`chinese_3500.txt` 11,262 bytes；`fonts/` 为大量中易楷体汉字 PNG。
- 【源码已验证】README 声明拼音来自 pinyin-data 的 `zdic.txt`（源头汉典网）；3500 常用字来自 `kaienfr/Font`；形近字用中易楷体 simkai 生成图片 + `OFA-Sys/chinese-clip-*` 模型；近音替换表（n/ng、n/l、f/h、r/l、s/sh、c/ch、z/zh、b/p、g/k、d/t）。
- 【实际运行已验证】`kaienfr/Font` GitHub API `license=null`（无明确授权）；`OFA-Sys/chinese-clip` 模型许可未核查。
- 【建议】代码/生成脚本可按 Apache-2.0 参考或移植（保留许可与 NOTICE）；**数据**因上游授权链不完整且涉及专有字体，不能认定为可随产品再分发；可用于研究评估或让用户自备数据（分类 2/3/5/6）。

#### pycorrector（shibing624/pycorrector）
- 【源码已验证】`LICENSE` 为标准 Apache-2.0 文本（未填版权方）；`setup.py` `license="Apache 2.0"`；README License 段写明 Apache 2.0、可商用，并要求产品说明中附 pycorrector 链接与授权协议；`CITATION.cff` 作者 Ming Xu。
- 【源码已验证】`pycorrector/data/`（约 10 MB）：
  - `same_pinyin.txt` 3,513 行（格式 `汉字\t同音同调\t同音异调`）；
  - `same_stroke.txt` 831 行；
  - `word_freq.txt` 584,429 行、8,583,143 bytes（词+词频+词性）；
  - `person_name.txt` 13,660 行；`place_name.txt` 44,804 行；`proper_name.txt` 12 行；`stopwords.txt` 1,396 行；`common_char_set.txt` 3,502 行。
  - 没有逐文件来源、作者或许可声明；README 的 Dataset 表列的外部数据（SIGHAN、Wang271K、NLPCC 等）各有自身条款，但未说明内置 `same_pinyin`/`word_freq` 等的具体来源。
- 【源码已验证】`requirements`/代码可从网络下载 KenLM 语言模型（2.8 GB `zh_giga...klm`）与外部模型，条款需另查。
- 【建议】Apache-2.0 代码可作为参考/可选 Python 工具/移植（保留 LICENSE、NOTICE、署名，如分发需附协议与链接）；`data/*.txt` 因来源不明不建议直接打包，最稳妥是仅作为用户自选本地数据源（分类 1/2/3/5）。

#### RapidFuzz（RapidFuzz/RapidFuzz）
- 【源码已验证】`LICENSE` MIT（© 2020-present Max Bachmann；© 2011 Adam Cohen）；`pyproject.toml` `license = "MIT"`；`extern/rapidfuzz-cpp` 子模块。
- 【实际运行已验证】`rapidfuzz/rapidfuzz-cpp` GitHub API 为 MIT。无词典/模型数据。
- 【建议】MIT：可作依赖或参考算法；分类 1/2/3。

#### rapidfuzz-rs（RapidFuzz/rapidfuzz-rs）
- 【源码已验证】`Cargo.toml`：`license = "MIT"`、version 0.5.0；仓库同时有 `LICENSE-MIT` 与 `LICENSE-APACHE`；`Readme.md` License 段写「Licensed under either of Apache License, Version 2.0 or MIT License at your option」。
- 【实际运行已验证】GitHub API 返回 `Apache-2.0`；与 `Cargo.toml` 的 MIT 字段及 README 双许可存在元数据不一致。
- 【源码已验证】`Cargo.toml` 没有 `[dependencies]` 段（无第三方 runtime 依赖）；当前 s2t-memory 的 `Cargo.lock` 未包含 `rapidfuzz` crate。
- 【建议】按 MIT 或 Apache-2.0 任选其一均可兼容；如将来引入，记录所选许可并保留对应 LICENSE 文本；分类 1/2/3。

#### espeak-ng（espeak-ng/espeak-ng）
- 【源码已验证】根 `COPYING` 为 GPLv3 全文；README「License Information」写明 **GPL version 3 or later**；另含 `COPYING.APACHE`（Android JNI 文件头声明 Apache-2.0）、`COPYING.BSD2`（NetBSD getopt 兼容实现）、`COPYING.UCD`（Unicode Terms of Use，`src/ucd-tools` 文档说明）。
- 【源码已验证】`dictsource/en_rules` 头部明确版权（Jonathan Duddington 2005-2014；Reece H. Dunn 2016-2017）与 GPLv3+ 声明；`cmn_list` 3,898 行、`cmn_rules` 267 行、`yue_list` 3,827 行、`yue_rules` 139 行未见单独宽松许可；`espeak-ng-data/` 约 1.4 MB，`dictsource/` 约 51 MB，均按仓库 GPL-3.0+ 处理。
- 【建议】GPL-3.0-or-later 强 copyleft：不要将代码或词典数据并入 s2t-memory MIT 分发；仅参考音素表/设计，或作为用户自行安装的系统外部工具（分发时仍需履行 GPL 义务；注意 GPL 数据文件）。分类 2/3/5。

#### phonemizer（bootphon/phonemizer）
- 【源码已验证】`LICENSE` GPLv3 全文；`pyproject.toml` classifier 为 GPLv3+，`license = {file = "LICENSE"}`；README 写 GPLv3 or later。
- 【源码已验证】`phonemizer/share/` 仅少量 festival/segments 文件（每个 93–1,378 bytes），随仓库 GPL；主要音素化依赖 espeak-ng/festival/segments 后端。README 标注 `Copyright 2015-2021 Mathieu Bernard`，pyproject authors 为 Mathieu Bernard、Hadrien Titeux；`pyproject.toml` 依赖 joblib、attrs、dlinfo、typing-extensions（未逐项审计许可证，整体分发仍按 GPL-3.0+ 处理）【未验证】。
- 【建议】仅参考接口/设计；不要作为依赖或随 MIT 产品分发（分类 2/3/5）。

### 2.4 补充基础检查：输入法词库/术语表（与 Agent C 的 `06-external-dictionaries.md` 衔接）

> 说明：本轮开始时 `docs/research/asr-correction/06-external-dictionaries.md` 尚未生成；以下是对同批新克隆仓库的**基础许可检查**（非完整逐文件审计），供后续与 Agent C 交叉核对。

| 仓库 | 代码/数据许可 | 规模/用途 | 风险 | 结论/分类 | 证据 |
|---|---|---|---|---|---|
| **THUOCL**（thunlp/THUOCL） | MIT（© 2018 THUNLP） | `data/` 2.6 MB；`THUOCL_IT.txt` 约 1.6 万条，另财经/成语/医学等；格式为 `词\tDF` | 低 | 可再分发词表（保留 MIT），需清洗年代/噪声；分类 1/2/3/4 | 【源码已验证】LICENSE、README；【未验证】全部子词表规模未逐个数 |
| **rime-ice**（iDvel/rime-ice） | GPL-3.0-only | Rime 简体词库/配置 | 高 | 仅参考，不打包；分类 2/5 | 【源码已验证】README、LICENSE |
| **rime-ice-ziranma-zhengma-huma** | GPL-3.0 系 | 双拼/形码词库 | 高 | 仅参考；分类 2/5 | 【源码已验证】LICENSE；【未验证】only 与否 |
| **rime-luna-pinyin**（rime/rime-luna-pinyin） | LGPL-3.0；数据源于 CC-CEDICT/Chewing/OpenCC/萌典等 | 朙月拼音词典/方案 | 中高 | 数据上游复杂，不打包进 MIT 产品；分类 2/5 | 【源码已验证】LICENSE、AUTHORS、`luna_pinyin.dict.yaml` 头部；【实际运行已验证】相关上游仓库许可 |
| **libime**（fcitx/libime） | LGPL-2.1-or-later | Fcitx5 通用输入法库；`data/` 无大词典 | 中 | 参考架构，不并入 MIT；分类 2/5 | 【源码已验证】`LICENSES/`、`REUSE.toml` |
| **fcitx5-chinese-addons** | LGPL-2.1+（另含 GPL-2.0-or-later 文件） | 中文输入法插件；`im/pinyin/emoji.txt` 源自 Unicode CLDR | 中 | 仅参考；分类 2/5 | 【源码已验证】README、LICENSE 目录 |
| **msp-dict**（arbaleast/msp-dict） | 工具代码 MIT（© 2026 arbaleast）；词库上游另计 | 聚合 Rime-Frost / Rime-Ice（GPL）/mw2fcitx（萌娘百科）/fcitx5-pinyin-zhwiki | 中 | 工具可参考（MIT），词库数据必须逐源核许可（含 GPL 上游），不可视为整体宽松；分类 2/3/5 | 【源码已验证】README §5、LICENSE |
| **dsh-voice-personal** | 代码 MIT；`models/SOURCES.md` 记录 `campplus.onnx` 为 Apache-2.0 | 语音输入插件 + 声纹模型（28 MB） | 低-中 | 可参考其模型溯源/校验范例；代码可参照（保留声明）；分类 1/2/3 | 【源码已验证】LICENSE、`models/SOURCES.md` |

- 【未验证/建议】未找到经本轮实证核验的、单一宽松许可的“中英技术术语大表”；`THUOCL_IT.txt` 为 MIT 的中文 IT 词表，可作为候选起点；英文技术术语/中英混排词表建议由 Agent C 的 `06-external-dictionaries.md` 继续补充或在项目内自建（注意不得从未授权词库复制）。

## 3. s2t-memory 自身依赖许可证

### 3.1 方法

- 【实际运行已验证】在 `/Users/pittcat/Dev/lua/s2t-memory` 执行 `cargo metadata --locked --format-version 1`（只读，未修改 `Cargo.lock`），使用 Python 统计 `packages[].license`。
- 机器可读结果：`research/asr-correction/results/license/cargo-license.json`（含全部 156 个 package 的 name/version/license/repository/source/workspace_member，及 workspace 直接依赖表）。

### 3.2 统计结果

- 总 package 数：**156**（153 个 crates.io registry 包 + 3 个 workspace 成员）。
- workspace 成员：`memory-core`、`memory-storage`、`memory-cli`，均 `MIT`。
- 许可证表达式分布【实际运行已验证】：

| license 字段（原文） | 数量 |
|---|---:|
| `MIT OR Apache-2.0` | 91 |
| `MIT` | 22 |
| `Apache-2.0 OR MIT` | 12 |
| `MIT/Apache-2.0` | 11 |
| `Apache-2.0` | 7 |
| `Unlicense OR MIT` | 3 |
| `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | 2 |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 2 |
| `Unlicense/MIT` | 2 |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 1 |
| `Apache-2.0 / MIT` | 1 |
| `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | 1 |
| `Zlib` | 1 |

- 缺失 license 字段的 package：**0**（`packages_with_unknown_license: []`）。
- GPL/AGPL-only package：**0**（`copyleft_only_packages: []`）。含 copyleft 选项的仅 `r-efi 7.2.0`（`MIT OR Apache-2.0 OR LGPL-2.1-or-later`），可按 MIT/Apache 履行。
- 【源码推断】所有依赖均属宽松许可（MIT/Apache-2.0/BSD/Zlib/Unlicense/Unicode-3.0）或其并集，与 s2t-memory 的 MIT 离线分发无 copyleft 冲突。

### 3.3 直接依赖

| workspace 成员 | 直接依赖（normal/build/dev）及 license |
|---|---|
| memory-cli | normal：clap 4.6.10 (MIT OR Apache-2.0)、memory-core (MIT)、memory-storage (MIT)、serde 1.0.230 (MIT OR Apache-2.0)、serde_json 1.0.157 (MIT OR Apache-2.0)；dev：assert_cmd 2.2.2 (MIT OR Apache-2.0)、rusqlite 0.44.0 (MIT)、tempfile 3.27.0 (MIT OR Apache-2.0) |
| memory-core | normal：serde (MIT OR Apache-2.0)、similar 3.3.0 (Apache-2.0)、thiserror 2.0.21 (MIT OR Apache-2.0)、unicode-segmentation 1.14.0 (MIT OR Apache-2.0)；dev：criterion 0.8.2 (Apache-2.0 OR MIT)、insta 1.49.0 (Apache-2.0)、proptest 1.12.0 (MIT OR Apache-2.0)、serde_json (MIT OR Apache-2.0) |
| memory-storage | normal：memory-core (MIT)、rusqlite 0.44.0 (MIT)、serde (MIT OR Apache-2.0)、thiserror (MIT OR Apache-2.0)、time 0.3.55 (MIT OR Apache-2.0)；dev：serde_json (MIT OR Apache-2.0)、tempfile (MIT OR Apache-2.0) |

- 【源码已验证】`rusqlite 0.44.0`（MIT）启用 `bundled`，捆绑的 SQLite 为 public domain；`libsqlite3-sys-0.38.2/README.md` §Licenses of Bundled Software 明文写明 SQLite is in the public domain。
- 【实际运行已验证】`Cargo.lock` 中未出现 `rapidfuzz` crate（rapidfuzz-rs 不在当前依赖中）。

### 3.4 合规处理建议

- 【建议】发布二进制/源码包时附 `THIRD_PARTY_NOTICES.md` 或 `licenses/`：
  - 保留 Apache-2.0 依赖（`similar`、`insta` 等）的 LICENSE 与 NOTICE（若上游提供）；
  - 对 `MIT OR Apache-2.0` / `MIT/Apache-2.0` 统一选 MIT（或显式保留双许可文本）；
  - 保留 `unicode-ident` 的 Unicode-3.0 notice、`foldhash` Zlib 声明、`aho-corasick`/`memchr`/`walkdir` 等 Unlicense/MIT 声明；
  - 在 CI 加一个 `cargo metadata --locked --format-version 1` 的 license 检查（禁止新增未知许可或 GPL/AGPL-only），防止回归。

## 4. MyVoiceTyping-Dataset 深度研究

### 4.1 仓库元数据与许可

- 【实际运行已验证】仓库：`https://github.com/botaruibo/MyVoiceTyping-Dataset`，克隆 commit `7db5fa5dc996ec914f9cbf1bbdaa7e38a307a4ab`（2026-07-17）；GitHub API：`license=NOASSERTION`、`license_name=Other`、`size=4963 KB`、`default_branch=main`、`stars=1`、`created_at=2026-07-01`。
- 【源码已验证】仓库根**没有 `LICENSE` 文件**；有 `DATA_LICENSE.md`（1,960 bytes）：
  - 声明该仓库是 derived dataset，来自多个公开上游，除非另行说明，每个样本仍受原始来源许可/引用/使用限制约束；
  - 「Current status: ... source-level license verification is still in progress. Until each upstream source is verified, please treat the dataset as suitable for research, evaluation, and reproducible experimentation only, and do not assume that the entire derived dataset can be redistributed or used commercially under a single permissive license.」
  - 「The app code, model artifacts, and dataset may have different license or usage terms.」
- 【源码已验证】`docs/SOURCES.md`（2,449 bytes）来源表 5 个源全部为 `TODO` / `needs_verification`，并写明「do not assume that the entire derived dataset can be redistributed or used commercially under a single permissive license」。
- 【实际运行已验证】ModelScope 数据集页面/API `https://www.modelscope.cn/api/v1/datasets/botaruibo/MyVoiceTyping-Dataset` 返回 `License: apache-2.0`，**与 GitHub `DATA_LICENSE.md` 限制性说明冲突**；在冲突解决前，保守处理为「未找到明确统一授权」（分类 6），不得视为 Apache-2.0 自由再分发。
- 【实际运行已验证】配套项目：App `botaruibo/MyVoiceTyping` GitHub API `license=MIT`；模型 `botaruibo/MyVoiceTyping-1.5b-q4` ModelScope API `License: apache-2.0`，模型卡说明基于 `Qwen/Qwen2.5-1.5B-Instruct` 做 LoRA 微调并导出 Q4_K_M GGUF，需同时遵守上游 Qwen/量化/推理组件许可（HF API 核实 `Qwen/Qwen2.5-1.5B-Instruct` 许可为 `apache-2.0`）。

### 4.2 数据规模与 LFS 可用性

- 【源码已验证】README 宣称总计 **144,084** 条：train 126,827（88.02%）、valid 14,751（10.24%）、test 2,506（1.74%）；`splits/split_summary.json` 同样给出 144,084，但其中路径指向作者本机 `/Users/bytedance/...`。
- 【源码已验证】`.gitattributes` 将 5 个文件设为 Git LFS：`final.jsonl`、`final_flat.jsonl`、`mlx_data/train.jsonl`、`splits/final.train.jsonl`、`splits/final_flat.train.jsonl`。
- 【实际运行已验证】克隆时 5 个 LFS 对象下载全部失败（Git LFS 日志：`Object does not exist on the server: [404]`）；`git lfs ls-files` 显示 5 个跟踪文件，全部缺失/仅指针（工作区中没有这些文件）。因此：
  - **可实际分析的只有 `splits/final_flat.valid.jsonl`（14,751 行，23,361,031 bytes）与 `splits/final_flat.test.jsonl`（2,506 行，4,048,187 bytes），合计 17,257 条（占宣称 11.97%）**。
  - `mlx_data/valid.jsonl` 与 `splits/final.valid.jsonl` SHA-256 相同（`46814bdb...`）；`mlx_data/test.jsonl` 与 `splits/final.test.jsonl` 相同（`fc0fb36c...`），即 ChatML 格式副本。
  - `splits/final_test_eval.json` 为 2,506 条 test 子集（字段：id、scene、input、expected、source、category、selection_type）。
  - `pair_selection_report.jsonl` 13,216,775 bytes / 28,057 对，可读。
- 【建议】不要依赖 README 宣称的 144k 规模做能力假设；GitHub 公开可得的有效数据只有 valid/test 17,257 条，其余需联系作者或等 LFS 修复。

### 4.3 数据来源与上游许可

| source | full 宣称数量/占比（README） | 实际可分析（valid+test） | 上游链接/许可核实（2026-12-20） | 证据 |
|---|---:|---:|---|---|
| `shibing624_CSC` | 115,341 / 80.05% | 12,046 | HF `shibing624/CSC`：`license=apache-2.0` | 【实际运行已验证】HF API |
| `shibing624_chinese_text_correction` | 26,050 / 18.08% | 3,740 | HF `shibing624/chinese_text_correction`：`license=apache-2.0` | 【实际运行已验证】HF API |
| `ASR-EC-Benchmark` | 1,986 / 1.38% | 976 | GitHub `WANGWC1996/2025EMNLP-ASR-EC-Benchmark`：`license=null`，raw `LICENSE` 404，README 无许可声明 | 【源码已验证】README；【实际运行已验证】GitHub API |
| `FCGEC` | 367 / 0.25% | 256 | GitHub `xlxwalex/FCGEC` LICENSE 为 Apache-2.0 全文；README 说明语料来自病句试题与新闻聚合网站 | 【源码已验证】LICENSE/README |
| `ChineseHP` | 340 / 0.24% | 239 | GitHub `tzyll/ChineseHP` LICENSE 为 Apache-2.0 全文；metadata `corpus` 为 `wenetspeech`（157）与 `aishell-4`（82） | 【源码已验证】LICENSE；【实际运行已验证】样本 metadata 聚合 |

- 【源码推断】虽然 4 个上游仓库明确 Apache-2.0，但本仓库是**二次整理的衍生数据集**且 `DATA_LICENSE.md` 自述「source-level license verification is still in progress」；ASR-EC-Benchmark 无任何明示许可，因此不能得出「整体可再分发」的结论。
- 【未验证】ChineseHP metadata 中的 `wenetspeech` / `aishell-4` 原始语料（语音数据集）通常有独立使用协议（可能限研究/非商业）；本轮未打开/核实其原始许可文件，列为待验证项。
- 【源码已验证】构建使用多个中间文件路径（`/Users/bytedance/...train002/...`），但仓库**未提供**清洗/构建脚本（README 建议补充：来源链接、各来源许可、清洗脚本、构建命令、评测脚本、训练配置），可复现性有限。

### 4.4 真实性、数据形态与构建方式

- 【源码已验证】数据为**纯文本配对**（`input` 与 `expected` 两条中文/中英混排文本），仓库**不包含任何音频**。构建来源是公开文本纠错/语病/ASR 转写语料，而不是用户真实语音录音。
- 【源码已验证】从 `final_build_report.md/.json` 可见构建方式：
  - 早期从 `written_csc_weak_asr` 等候选池按「真实错词→修正词」对筛选：扫描 277,337 行，命中修正对 28,057 个；
  - 按拼音相似度桶（same_or_very_close / close / medium / far）加权保留，同主题句式最多 3 条；
  - 单字错词按现代汉语词频加权抽样（`len1_freq_weighted_keep`）；
  - 合并 `missing_final_punctuation`、`numeric_style_not_normalized` review 样本来做规则补标点/数字规范化（`prompt_rule_review_keep`）；
  - 多轮 `expected` 深度修正（日期/时间/残留错别词/连接词标点/长无标点断句），以及 input 80% 相似度的近重复去重（SimHash + SequenceMatcher，并查集分组）。
- 【源码推断】因此其中相当比例（full 口径 38.90% 的 `prompt_rule_review_keep`）是**规则生成的格式化/标点修正**，不是真实 ASR 错误；ASR-EC 与 ChineseHP 合计仅 1.62%。`final_build_report.md` 自身也承认「shibing624_CSC 占 80.05%，模型可能偏 written CSC 的短句错字词纠正」「真实 ASR 错误覆盖仍偏少」。
- 【源码已验证】`is_positive=True` 仅 1,907 条（1.32%）；`selection_type=positive_no_change_keep` 9,873 条（6.85%），两者不完全一致（部分原 positive 被规则改了标点/数字）。
- 【实际运行已验证】valid+test 聚合：URL 行 0、email 行 0、疑似手机号行 0；valid 与 test 的唯一 `input` 重叠为 0。虽未发现明显 PII 模式，但仍属文本语料，使用时应遵循最小化与脱敏原则。

### 4.5 数据格式

- 【源码已验证】ChatML 格式（`splits/final.*.jsonl`、`mlx_data/*.jsonl`）：
  - `messages`: system（ASR 后处理纠错助手提示）、user（含 `<ASR_POST><MIN_EDIT><CORRECT><NO_NEW_LINKS><PRESERVE_EXISTING_LINKS>` 及场景/原文）、assistant（期望文本）；
  - `metadata`: 含 `id`、`source`、`category`、`domain`、`scene`、`split` 等。
- 【源码已验证】Flat 格式（`splits/final_flat.*.jsonl`、`final_flat.jsonl`）核心字段：
  - `id`、`source`、`category`、`domain`、`scene`、`split`、`input`、`expected`、`is_positive`、`length_bucket`、`selection_type`、`selection_score`、`selection_reason`、`metadata`；
  - 可选字段：`prompt_rule_source_label`、`wrong_word`、`corrected_word`、`correction_pair`、`pair_hit_count`、`pair_selected_rank`、`pair_target_count`、`pair_available_examples`、`wrong_pinyin`、`corrected_pinyin`、`initials_wrong`、`initials_corrected`、`finals_wrong`、`finals_corrected`、`full_same`、`initial_same`、`final_same`、`edit_similarity`、`phonetic_score`、`phonetic_bucket`、`correction_pairs`、`wrong_words`、`corrected_words`、`phonetic_buckets`、`represented_pair_count`、`selection_word`、`wrong_char`、`corrected_char`、`source_pair`、`extraction_type`、`sample_score`、`tags`。
- 【源码已验证】`pair_selection_report.jsonl` 每行：`pair`、`wrong_word`、`corrected_word`、`hit_count`、`available_examples`、`target_count`、`selected_count`、`wrong_pinyin`、`corrected_pinyin`、`initials_*`、`finals_*`、`full_same`、`initial_same`、`final_same`、`edit_similarity`、`phonetic_score`、`phonetic_bucket`。
- 【源码已验证】`splits/final_test_eval.json`：2,506 条 `{id, scene, input, expected, source, category, selection_type}` 列表，便于评测。

### 4.6 错误类型与差分统计（valid+test，17,257 条）

- 【实际运行已验证】类别分布：
  - `general_base` 12,067（69.92%）：通用错字/错词/音近/形近；
  - `grammar_semantic` 3,626（21.01%）：语病/句式/语义顺滑/标点/数字规则；
  - `asr_entity_phrase` 976（5.66%）：ASR 实体/常用词组；
  - `domain_entity` 349（2.02%）：领域实体/专名/机构/地址；
  - `asr_phonetic` 239（1.38%）：ASR 音近错误。
- 【实际运行已验证】selection 类型：
  - `prompt_rule_review_keep` 7,355（42.62%）：规则修正 expected（数字、日期、时间、句末标点、少量断句）；
  - `written_csc_pair_phonetic_keep` 6,763（39.19%）：按错词→修正词对抽取；
  - `positive_no_change_keep` 1,615（9.36%）；
  - `len1_freq_weighted_keep` 1,524（8.83%）。
- 【实际运行已验证】`input == expected`：462 行（2.68%）；变化行 16,795 行（97.32%）。
- 【实际运行已验证】diff（`difflib.SequenceMatcher`，字符级）统计：
  - 仅标点/空白不同：2,023 行（11.72%；其中 grammar_semantic 1,926、domain_entity 92、general_base 3、asr_entity_phrase 2）；
  - 有文本内容变化：14,772 行（如 general_base 12,007、asr_entity_phrase 974、grammar_semantic 1,439、asr_phonetic 239、domain_entity 113）；
  - ≤8 字符的短替换 span：29,598 个；
  - span 长度中位数 1、P95 4、最大 25（长 span 多来自 grammar_semantic/general_base 的整句改写）。
- 【实际运行已验证】`pair_selection_report.jsonl` 28,057 对：
  - 拼音桶：`same_or_very_close` 8,792、`close` 9,965、`medium` 8,331、`far` 969；
  - `full_same==1` 8,471 对；`edit_similarity >= 0.8` 12,536 对；`hit_count` 合计 201,995（最大 3,195）；`selected_count` 合计 71,472。
- 【源码推断】错误类型包含：错字/错词（形近、同音/近音）、实体专名/常用词组、数字/日期/时间格式、句末标点缺失、断句/连接词、语病/句式改写；但写作者对「真实 ASR 错误」的覆盖很低，不能把全部修正对当作 ASR 混淆分布。

### 4.7 专有名词与纠错映射提取可行性

- 【实际运行已验证】专有名词相关样本（valid+test）：
  - `domain_entity` 349 行（144 行无变化、205 行变化；其中 148 个短替换 span、113 行文本变化）；
  - `asr_entity_phrase` 976 行（全部变化；1,830 个短替换 span、974 行文本变化）；
  - `asr_phonetic` 239 行（全部变化；646 个短替换 span）。
- 【实际运行已验证】元数据修正对：
  - valid+test 中 8,287 行带 `wrong_word`/`wrong_char`/`correction_pairs` 等字段；行内唯一 `wrong_word→corrected_word` 对 5,761 个；
  - `pair_selection_report.jsonl` 含 28,057 个修正对（带拼音相似度、命中次数、选中次数）。
- 【源码推断】可通过 Diff 提取纠错映射：
  1. 对 `input`/`expected` 做字符或 grapheme 级 diff；
  2. 只保留短替换 span（如 ≤8 字符）、且不跨标点/空白的 `replace`；
  3. 过滤掉仅标点/数字格式化/长句改写的样本；
  4. 用本地 pinyin 资源计算 wrong/correct 的声母/韵母/声调相似度，按 `phonetic_bucket` 分桶；
  5. 按 pair 频次、词频、单字/多字规则和人工抽检建立候选映射。
- 【源码推断】局限：
  - 约 80% 来自书面 CSC（`shibing624_CSC`），大量修正对是书面错别字而非 ASR 误识别；
  - 规则生成的 `prompt_rule_review_keep` 与 `grammar_semantic` 多为标点/句式改写，不适合作为精确替换规则；
  - 原始样本没有逐条标注错误类型、声学相似度或说话人；命名实体只在少数行出现；
  - `expected` 经过多轮规则深度修正，存在作者规则偏置；需要人工复核与独立测试集验证；
  - **许可**：`DATA_LICENSE.md` 明确限制研究/评估，不能把提取出的 pair 列表视为可自由分发的词典。

### 4.8 数据清洗方案（若做内部研究/评测）

【建议】按以下流水线处理，且每一步保留许可证来源字段：

1. **许可证门禁**：只处理 upstream 许可已核实的来源（当前为 shibing624/CSC、shibing624/chinese_text_correction、FCGEC、ChineseHP；ASR-EC-Benchmark 先剔除）。即使如此，本仓库整体仍受 `DATA_LICENSE.md` 研究/评估限制，**产物不得进入发布包或公开再分发**。
2. **来源/许可元数据保留**：为每条样本保留 `source`、upstream URL、license、attribution/citation、split；禁止在生产 DB 或规则文件中写入原始句子。
3. **任务过滤**：丢弃 `prompt_rule_review_keep`、`grammar_semantic` 的纯标点/数字/句式改写（除非单独做规则评测）；保留 `domain_entity`、`asr_entity_phrase`、`asr_phonetic` 与 `general_base` 中的短替换。
4. **Diff 提取（字符/grapheme 级）**：
   - 只取 `replace` 型 span（必要时允许相邻 delete+insert 合并），长度上限如 8 字符（中文 1–8 字、英文 1–32 字符）；
   - 丢弃跨标点/空白、跨句、超长 span、仅标点变化、纯数字规范化；
   - 提取 `(wrong, correct)` 对；对英文保持大小写敏感并区分专名与普通词。
5. **拼音/音素过滤**：
   - 使用本地 pinyin-data/python-pinyin 或自建音节表计算声母/韵母/声调相似度；
   - 仅保留 `same_or_very_close` / `close` / `medium` 中与 ASR 音近误识别吻合的 pair；对 `far` 单独降权或丢弃；
   - 英文可考虑 Rule/CMUdict 音素相似度（本轮不依赖 GPL 工具）。
6. **频次与误伤控制**：
   - 每对设最小出现次数/来源数阈值；单字对使用词频与常用字白名单，限制高频常用字误替换（README 提到已过滤高风险 `曰→日` 类样本，仍应复核）；
   - 剔除停用词、过短/过长词、含数字/URL/Markdown/代码片段；
   - 建立黑名单（高歧义单字、常见多音字、跨领域同音词）。
7. **去重与泄漏检查**：按 `(wrong, correct)` 对去重；按输入文本归一化去重；核查 split 间无重叠（valid/test 唯一 input 重叠 0）；保留独立 holdout。
8. **隐私/合规**：扫描 URL/email/电话/身份证等模式；文档和评测报告只放聚合统计；不复制原始样本到研究文档或公开产物；对外发布前重新做逐源授权审查。
9. **人工抽检与评测**：按类别分层抽样人工审核 precision；评测指标包括 pair 精确率、误替换率、不同来源/长度/中英混排覆盖率；避免把规则生成样本当作真实 ASR 错误基线。

### 4.9 是否适合构建测试集或基础词典

- **作为基础词典（bundled）**：**不适合**。
  - 【源码已验证】许可限制（研究/评估 only，无统一明确授权，ASR-EC 无许可）；
  - 【源码推断】来源以书面 CSC 为主 + 规则生成标点/数字样本，ASR 真实错误占比低，易把书面错别字/标点风格带入产品；
  - 【实际运行已验证】train LFS 404，公开可训练/分析规模缩水至 17,257 条。
- **作为研究/评测测试集**：
  - 【源码推断】若仅限内部、不对外分发且完成上游授权核对，可用于评测「文本纠错/标点恢复模型」；但其分布是「书面 CSC + 规则规范化」，与 s2t-memory 的**精确规则匹配 + 个人学习**场景差异较大；
  - 对 s2t-memory 更合适的用途是：参考其**数据构建、拼音相似度分桶、近重复去重、diff 提取与清洗流程**，以及用经许可确认的少量样本做离线回归研究（不入库、不分发）。
- **许可结论**：分类 2（参考设计/方法）、5（兼容性/再分发风险）、6（未找到明确统一授权）。

## 5. 其他基础数据资源可复用性清单

| 资源 | 许可证（已核实） | 数据规模 | 格式 | 适合离线打包进 s2t-memory | 再分发条件 | 已知限制 |
|---|---|---|---|---|---|---|
| **cmudict** | 自定义 BSD-2 风格 CMU 许可（宽松） | 135,166 行词条；39 phones、84 symbols | 文本：`word  phonemes...`（ARPAbet，含变体） | **是** | 保留 LICENSE 全文、版权与免责声明；二进制/文档复现声明；README 请求致谢 | 英语 ARPAbet（非 IPA），需映射；多音/专名覆盖有限；不含中文 |
| **pinyin-data** | 仓库 MIT；上游 Unihan（Unicode 条款）、zdic（未明）、CC-CEDICT（CC BY-SA 4.0） | `pinyin.txt` 44,442 行；`kMandarin.txt` 44,355；`zdic.txt` 76,140；`cc_cedict.txt` 6,415；`kXHC1983` 11,072；`kTGHZ2013` 8,105；`kHanyuPinyin` 34,130 | 文本：`U+XXXX: pinyin,... # 字` | **有条件**（推荐仅选 Unihan/MIT 明确部分） | 保留 MIT；CC-CEDICT 派生遵守 CC BY-SA 4.0（署名+相同方式共享）；zdic 需确认授权；Unihan 附 Unicode 条款 | 多音字/异体字多；上游来源分层复杂；没有词组数据（需 phrase-pinyin-data） |
| **python-pinyin** | MIT（JSON 数据随仓库 MIT） | `pinyin_dict.json` 41,923 条；`phrases_dict.json` 47,111 条 | JSON（码点→拼音数组；词→拼音数组） | **有条件**（可作为依赖或参考格式） | 保留 MIT；继承 pinyin-data 上游提示 | 继承 pinyin-data 来源风险；词组覆盖/多音词策略需评估；当前 s2t-memory 已有内置保守音节表 |
| **Confused_Chinese** | 仓库 Apache-2.0；数据上游来源不完整 | 3,751 字；同音对 51,690、近音对 27,245、形近对 6,153 | JSON（按字键，含 pronunciations 与三个混淆列表）；4.0 MB；另 PNG 字图 | **否**（不建议直接打包） | 代码保留 Apache-2.0；数据需先核实/取得 zdic、kaienfr/Font、simkai 字体授权 | 数据来源链路不完整；形近字依赖字体渲染模型；只覆盖 3,751 常用字 |
| **pycorrector** | 代码 Apache-2.0；数据来源未注明 | 代码包 + data 约 10 MB：same_pinyin 3,513 行、same_stroke 831 行、word_freq 584,429 行、person_name 13,660、place_name 44,804、common_char_set 3,502、stopwords 1,396、proper_name 12 | 文本（制表符分隔） | **代码可参考；数据不建议打包** | 代码保留 Apache-2.0 LICENSE/NOTICE 与链接；数据需逐文件核实来源 | 数据上游不明；词频/人名地名词表可能含第三方语料；外部 KenLM 模型 2.8 GB 需另下载 |
| **THUOCL** | MIT（© 2018 THUNLP） | `data/` 2.6 MB；`THUOCL_IT.txt` 约 1.6 万条等 | 文本：`词\tDF` | **是**（中文领域词表） | 保留 MIT 许可与版权声明 | 2014–2016 语料统计，存在年代/噪声；非中英双语；非专有名词权威表 |
| **RapidFuzz** | MIT | 库，无词典 | Python/C++ | 可作依赖/算法参考 | 保留版权与 MIT | 不提供词典数据 |
| **rapidfuzz-rs** | MIT OR Apache-2.0（README/双 LICENSE；Cargo.toml 写 MIT；GitHub API Apache-2.0） | crate，无词典 | Rust | 可作依赖/参考 | 保留所选许可文本 | 元数据不一致；当前未在 Cargo.lock |
| **espeak-ng** | GPL-3.0-or-later（部分 BSD-2/Apache-2.0/Unicode） | cmn_list 3,898 行、cmn_rules 267 行、yue_list 3,827 行、yue_rules 139 行；dictsource 51 MB；espeak-ng-data 1.4 MB | 文本规则 + 二进制数据 | **否**（GPL copyleft） | 随产品分发需整体满足 GPL-3.0+；不建议 | 与 MIT 离线产品不兼容；数据文件无单独宽松许可 |
| **phonemizer** | GPL-3.0-or-later | share/ 少量 g2p/SCM 文件 | Python 封装 + 小数据 | **否** | GPL-3.0+ | 依赖 GPL 后端；仅参考设计 |
| **Rime/Fcitx 词库**（补充） | GPL-3.0-only / LGPL-3.0 / LGPL-2.1+ / 多上游 | 输入法词库（大） | Rime YAML 等 | **否** | 需逐项满足 GPL/LGPL/CC 上游义务 | copyleft 叠加多上游；不建议打包 |
| **msp-dict**（补充） | 工具 MIT；词库上游 Rime-Frost/Rime-Ice/zhwiki 等 | Go 工具 + 聚合词库 | 工具/生成数据 | 工具可参考；词库**否** | 工具保留 MIT；词库逐源核对 | 上游含 GPL/CC 等；不能视为整体 MIT |
| **MyVoiceTyping-Dataset** | 无统一明确授权（详见第 4 节） | valid+test 17,257 条（full 宣称 144,084，train LFS 404） | ChatML/Flat JSONL | **否** | 研究/评估限制；ASR-EC 无许可；需逐源授权 | 书面 CSC 为主、标点/数字规则占比高；文本语料 |

- 【源码已验证/实际运行已验证】以上除 “Rime/Fcitx 词库” 的完整逐文件审计外，其余关键 LICENSE/规模/格式均已按表中来源核实；`06-external-dictionaries.md` 尚未产出，后续可由 Agent C 补充输入法词库与中英技术术语表细节。
- 【未验证】未找到经本轮核验的单一宽松许可、可直接分发的“中英技术术语/中英混排大词表”；若需要，建议从 MIT/Apache-2.0 公开技术词表自建并保留来源清单，或使用 Agent C 后续核实的资源。

## 6. 合规建议

### 6.1 对 s2t-memory 的分层策略

1. **随产品离线分发的白名单（宽松许可）**
   - 现有 Rust 依赖（全部 MIT/Apache/BSD/Zlib/Unlicense/Unicode-3.0 并集，0 GPL-only）。
   - **cmudict**：可随包分发（保留 LICENSE 全文、版权与免责声明，并在文档致谢）；用于英语音素候选/近形近音启发式时，注意 ARPAbet 映射与性能预算。
   - **THUOCL_IT**（MIT）：如需要中文 IT 领域词表可打包（保留 MIT 声明），先做数据清洗与敏感/噪声过滤。
   - **pinyin-data / python-pinyin**：作为**可选数据组件**谨慎打包；建议只选来源明确的部分（Unihan 相关文件 + MIT 的人工整理文件），保留 MIT/Unicode 声明；若要包含 `cc_cedict.txt` 派生内容需按 CC BY-SA 4.0 处理（更好是排除）；`zdic.txt` 来源未明，不建议打包。
   - **RapidFuzz / rapidfuzz-rs**：算法库，可作依赖（保留许可）；当前 s2t-memory 无 razorfish/rapidfuzz 依赖，不必为许可额外引入。

2. **只能作为用户自选本地数据源（默认不随包分发）**
   - MyVoiceTyping-Dataset（研究/评估边界；即使将来部分来源确认，也建议只由用户在本地导入）。
   - Confused_Chinese 数据（需用户自行确认上游授权；产品只提供导入格式/说明，不内置）。
   - pycorrector data/*.txt（上游不明确；仅代码可参考/移植）。
   - Rime/Fcitx/msp-dict 等输入法词库（GPL/LGPL/多上游；仅由用户本地提供）。
   - FunASR/SenseVoice/Whisper 等模型权重（各自模型卡；产品不打包，用户自行选择模型）。
   - espeak-ng/phonemizer：如用户需要 IPA，可由用户自行安装外部工具；s2t-memory 不内置、不打包其二进制/数据。

3. **仅参考设计思想（不复制代码/数据）**
   - VocaMac（AGPL-3.0）、espeak-ng（GPL-3.0+）、phonemizer（GPL-3.0+）、rime-ice（GPL-3.0-only）、rime-luna-pinyin（LGPL-3.0+多上游）、libime/fcitx5（LGPL/GPL）。
   - 可以学习其架构、交互、热词匹配、纠错记忆/数据模型思想，但源码/数据不进入 MIT 仓库或二进制。

4. **需要额外判断的边界**
   - **Apache-2.0 代码**（pycorrector/FunASR/Confused_Chinese/FCGEC 等）：可在保留 LICENSE/NOTICE 与变更说明、满足专利/终止条款的前提下使用；注意 Apache-2.0 与 MIT 兼容，但分发时需附 Apache 许可文本与 NOTICE（若有）。
   - **CC BY-SA 4.0 数据**（CC-CEDICT 派生）：可以随产品作为独立数据文件分发并署名+以 CC BY-SA 4.0 共享该数据文件，但会引入 share-alike 义务；如产品希望保持 MIT/闭源数据策略，建议避免或隔离为可选用户数据。
   - **GPL/AGPL 代码**：不得链接/并入 MIT 二进制；如未来引入独立可执行文件，需单独评估分发合规（提供对应源码与许可）并避免误导为整体 MIT；默认不建议。

### 6.2 来源追踪与许可证记录规范（建议）

- 【建议】在仓库建立 `THIRD_PARTY_NOTICES.md`（或 `licenses/` 目录）+ 机器可读台账（类似本任务 `license-audit.json` / `cargo-license.json`）：
  - 每条记录字段：名称、类型（crate/Python/data/model）、版本或 commit SHA、来源 URL、获取日期、SPDX/许可名称、许可证文件路径与 SHA-256、版权方/归属要求、用途（依赖/打包数据/仅参考）、再分发条件、审核人/复核日期。
  - 引入新依赖/词典/数据前先登记台账；升级时更新 SHA 与许可；CI 用 `cargo metadata --locked` 检查未知/新增 copyleft。
  - 随发布包附带所有 MIT/Apache/BSD/CMU/Unicode/Zlib 等许可全文及 NOTICE；对数据文件保留原始 LICENSE/README 副本或 `LICENSES/<source>/`。
  - 数据集/模型单独建 `DATA_SOURCES.md`：逐来源列 upstream URL、license、citation、commercial/redistribution 状态；禁止把 `needs_verification` 的源标为可用；对研究-only 数据设置访问/分发隔离。
  - 文档与提交中记录证据等级和查询日期（如本报告的 2026-12-20），不要只写“MIT”而省略上游数据来源差异。

### 6.3 具体到 s2t-memory 的最小行动项

- 【建议】保持产品 MIT 发布；发布包附第三方许可清单（Rust crates + Rust 依赖的许可文本）；在 `README`/`docs` 标明“未内置第三方词典数据”或仅列明确许可的数据包。
- 【建议】如果短期需要中英语音相似度增强：
  - 中文：优先复用项目内置保守音节表；若需扩充，考虑 MIT 的 pinyin-data（选明确来源文件）或让用户本地导入 python-pinyin/自定义词表；
  - 英文：可评估 cmudict（BSD 风格，可打包）→ 需要实现 ARPAbet 到音素相似度的映射与体积评估；
  - 输入法大词库（Rime/Fcitx）仅做离线对照研究，不打包。
- 【建议】不把 MyVoiceTyping-Dataset 的样本、pair、派生词典带入产品仓库；如团队内部想复现其清洗流程，把脚本和统计结果放在 `research/`，不要提交原始数据或生成的可再分发词典。
- 【建议】若将来有商业分发/闭源需求，对 Apache-2.0 的 `similar`/`insta` 等以及 `unicode-ident`（Unicode-3.0）保留完整 notice；对 `r-efi` 显式选择 MIT 或 Apache-2.0 选项。

## 7. 证据缺口与待验证事项

1. **MyVoiceTyping-Dataset**
   - 【实际运行已验证】LFS 5 个文件（含 train/full）在 GitHub 返回 404；需确认是仓库 LFS 配额/对象缺失还是分支变更；train 数据与 README 宣称的 144,084 条未实际核验。
   - 【未验证】ChineseHP 上游 WenetSpeech / AISHELL-4 原始语料许可条款（metadata 显示语料来源，未打开原始许可）。
   - 【未验证】ASR-EC-Benchmark 的论文/数据使用条款（仓库无 LICENSE；不排除论文或数据集卡另有说明）。
   - 【实际运行已验证】ModelScope 数据集页标 `apache-2.0` 与 GitHub `DATA_LICENSE.md` 冲突；需向作者确认以哪个为准。
   - 【未验证】`pair_selection_report.jsonl` 的 pair 是否全部来自哪些 source（字段无 source）；若提取 pair 需回溯原始样本。
2. **pinyin-data / Confused_Chinese / pycorrector**
   - 【未验证】zdic.net 的再分发条款；CC-CEDICT 的 CC BY-SA 4.0 对衍生单字文件的适用范围（法律解释需谨慎）。
   - 【未验证】kaienfr/Font 仓库无 license 字段；中易楷体 simkai 字体授权未核实；pycorrector `same_pinyin`/`same_stroke`/`word_freq`/`person_name`/`place_name` 的具体上游来源未在仓库注明。
3. **FunASR / 模型权重**
   - 【源码已验证/实际运行已验证】`MODEL_LICENSE` v1.1 与各模型卡（HF/ModelScope）存在文本差异；`FunAudioLLM/SenseVoiceSmall` 的 `other/model-license` 与 ModelScope `Apache License 2.0` 不一致；若产品未来要打包任何权重，需按目标模型逐一确认并以权重仓库随附 LICENSE/模型卡为准。
   - 【未验证】CapsWriter-Offline/VocaMac/veery 提到的其它模型（Fun-ASR-Nano、Qwen3-ASR、Parakeet、Moonshine 等）未逐个查询模型卡许可；本轮只核对了核心示例。
4. **补充词库**
   - 【源码已验证/实际运行已验证】仅做基础检查；Rime/Fcitx 词库的逐文件许可以及 Agent C 的 `06-external-dictionaries.md` 尚未完成，需要后续交叉核对。
5. **非法律意见**：所有商用/发布决策请结合法务复核；本报告未读取任何用户私人数据，仅使用公开仓库与元数据。

## 8. 产物清单

| 路径 | 说明 |
|---|---|
| `/Users/pittcat/Dev/lua/s2t-memory/docs/research/asr-correction/10-dataset-and-license.md` | 本文档 |
| `/Users/pittcat/Dev/lua/s2t-memory/research/asr-correction/results/license/license-audit.json` | 18 个仓库 + 8 个补充词库的结构化审计（LICENSE 哈希、SPDX 启发式、pinned metadata、数据/模型许可、风险与分类） |
| `/Users/pittcat/Dev/lua/s2t-memory/research/asr-correction/results/license/cargo-license.json` | `cargo metadata --locked --format-version 1` 的 156 个 package 许可清单、分布统计、直接依赖与 GPL/未知检查 |
| `/Users/pittcat/Dev/lua/s2t-memory/research/asr-correction/results/license/myvoicetyping-report.json` | MyVoiceTyping-Dataset 统计（LFS/文件/来源/类别/diff/隐私模式，不含原始文本） |
| `/Users/pittcat/Dev/lua/s2t-memory/research/asr-correction/results/license/myvoicetyping-report.md` | 上述报告的 Markdown 摘要 |
| `/Users/pittcat/Dev/lua/s2t-memory/research/asr-correction/results/license/query-log.json` | 58 条在线元数据查询（时间戳、URL、结果摘要） |
| `/Users/pittcat/Dev/lua/s2t-memory/research/asr-correction/results/license/query-log.md` | 查询日志 Markdown 表格 |
| `/Users/pittcat/Dev/lua/s2t-memory/research/asr-correction/scripts/license_audit.py` | 可复现脚本（`--online` 重新查询元数据；离线可重算本地审计与 cargo/MyVoiceTyping 统计） |
