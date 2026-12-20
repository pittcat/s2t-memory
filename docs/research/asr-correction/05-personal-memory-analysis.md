# 05 · 个人语音记忆与纠错学习对比（dsh-voice-memory / dsh-voice-personal / Yap / ByeType vs s2t-memory）

- 分析日期：2026-12-20
- 被比较仓库与固定提交：
  - `woxiangjieyan/dsh-voice-memory` @ `4c887262e0a4a9dc7bdd9385278bac9d20641b9a`（MIT）
  - `y16689540962-cloud/dsh-voice-personal` @ `ebadceb7e3f732922dc8b15b200d04bbc2584081`（MIT；拼音表上游 MIT；声纹模型 Apache-2.0 不随包分发）
  - `AkuchiS/yap` @ `4b1626915de34320e8ad619d8d3a6e616b88b549`（MIT）
  - `devonmochi/byetype` @ `0f725cf36a31eca3fb0cc944a478241a66b673c7`（MIT）
  - 当前产品：s2t-memory @ `bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb`（`Cargo.toml`/`LICENSE` 为 MIT，schema 2，protocol 1）
- 证据等级：【源码已验证】【实际运行已验证】【官方文档声明】【源码推断】【未验证】【建议】。
- 产物目录：`research/asr-correction/results/veery-personal/`：
  - s2t-memory：`s2t_cases.json`、`s2t_extra_probes.json`
  - dsh-voice-memory：`dsh_cases.json`、`dsh_cases.log`
  - dsh-voice-personal：`dsh_voice_personal_npm_test.log`、`dsh_voice_personal_tests.log`、`dsh_voice_personal_correct_cases.log`、`dsh_voice_personal_terms.log`、`dsh_voice_personal_terms_conflict.log`、`dsh_voice_personal_collision_keys.log`
  - Yap：`yap_test_learn.log`、`yap_cases.json`
  - 运行脚本：`research/asr-correction/scripts/run_dsh_cases.mjs`、`run_s2t_cases.py`
- 所有 s2t-memory 实验都使用 `/tmp/s2t-research/s2t-data/<case>` 隔离 `--data-dir`，移除 `S2T_MEMORY_DATA_DIR`，未触碰默认数据库；Node 实验使用 `/tmp/s2t-research/dsh-home-test` 作为 `DSH_HOME`。

## 1. 总摘要

| 维度 | dsh-voice-memory | dsh-voice-personal | Yap | ByeType | 当前 s2t-memory |
|---|---|---|---|---|---|
| 核心学习来源 | 宿主 `agent/pre-step` 的最终发送文本 vs 转写/润色文本 | 本人历史会话离线挖掘 + 用户手工词库（`terms.json`） | 用户复制修正后按热键/clipboard diff；自动观察拉丁专名 | 用户修改后从剪贴板读取文本，交给 LLM 生成学习项 | 终态 `learn` 请求的 `stage=asr` 人类编辑 vs 原始 ASR |
| 自动/人工生效 | 自动：多字 1 次、单字 2 次 | 词条人工确认后生效；风格画像离线生成后自动应用 | relearn 立即写入 replacements；自动词表达 `min_count` 后生效 | 用户确认后追加到 Markdown | 默认 `legacy`：新候选为 `pending`，必须人工 `approve`；`shadow/auto` 按票数/天数可自动（有门槛与确认版本） |
| 状态机/证据 | 无 | 无（用户词条文件 + 候选文件） | 无（config JSON + learned.json） | 无（Markdown 文档） | `pending/active/paused/rejected/disabled`，revision，evidence，commit 去重，审计与导出 |
| 中文同音 | 无专门算法；token 级 LCS + 全串正则替换 | 明确移除中文同音；仅跨语种中文→拉丁 ≥3 音节整段拼音 | 无中文自动学习；relearn 对中文按整句误学 | LLM 语义生成规则，无确定性同音算法 | 实验层 `cjk_homophone`（保守音节表、3 票送审、禁止自动）；普通流程跳过中文→中文 |
| 保护跨度 | 无 | 有统一遮罩（URL/路径/邮箱/版本/CLI 参数/行内代码/扩展名）+ 幂等 | 仅 `\w` 词边界（中文基本不生效） | 依赖 LLM 提示词规则 | analyze/correct 均有路径/URL/命令/参数/密钥/数字/否定保护（但下方发现 `latin_normalization` 分组绕过保护的漏洞） |
| 许可证 | MIT | MIT（数据/模型另行声明） | MIT | MIT | MIT |

## 2. dsh-voice-memory 源码分析

### 2.1 定位与运行流程

- 插件面向 DeepSeek Harness：浏览器录音 → 本地 SenseVoice（sherpa-onnx）或云端 ASR → 静态热词 `hot.txt` → `applyMemory`（已学 ASR 纠错）→ 可选 LLM 润色（`polish` 路由，默认开启）→ 写入输入框；用户修改并发送时，宿主 `agent/pre-step` 取实际发送文本，`learnFromMessages` 与转写/润色基线对齐学习。【源码已验证】`lib/index.js:335-372,414-433,499-505,542`（[permalink](https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/index.js#L335-L372)）
- `hot.txt` 是独立静态替换表：`正确词=错误词1|错误词2`（literal，大小写不敏感、全量替换）或 `/正则/替换/flags`（默认补 g），上限 1000 条/256KiB/输出 1MiB，在 worker 线程执行（超时 2s，失败保留原文）。它在 `applyMemory` 之前生效，不是学习内容。【源码已验证】`lib/host-utils.js:314-495`（[permalink](https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/host-utils.js#L314-L495)）

### 2.2 最终文本 Diff 与最小纠错词对提取

- 分词正则 `TOKEN_PATTERN = /[\u3400-\u9fff]|[A-Za-z]+(?:['’][A-Za-z]+)?|\d+(?:\.\d+)?|\S/gu`：每个汉字单独成 token，英文按词（可带内部撇号），数字可带小数，其余每个非空白字符（含标点）单独 token；空白不产生 token 但子串切片保留原始空格。【源码已验证】`lib/memory.js:169-178`
- Diff：对两侧 token 序列做完整 LCS 动态规划（`Uint16Array`），生成 `same/del/ins` 操作，再按连续非 `same` 操作组成 run；每对相邻 `same` 之间的 run 合并成一个纠错对：`wrong` 取原 `raw` 中第一个到最后一个 del token 的原始切片，`right` 取 `final` 中第一个到最后一个 ins token 的原始切片（保留中间空格）；纯 del 或纯 ins run 跳过；相同/空/长度 >32 字符/纯标点符号（noise）/含换行跳过；整条消息超过 10 对直接返回 `[]`（视为整段重写，不学习）。【源码已验证】`lib/memory.js:184-251`（[permalink](https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/memory.js#L184-L251)）
- 相似度门槛：单独函数 `similarity` 用 token LCS 长度 ×2/(n+m)，比较 token 精确相等（大小写敏感）；要求 `>= MIN_SIMILARITY = 0.42`，单侧 token >360 直接拒绝；消息以 `/` 开头直接忽略。【源码已验证】`lib/memory.js:24-30,253-266,294-307`
- 因此“最小词对”是 **token 级连续差异块**，不带上下文邻词，不做字符级编辑距离或相似度（只做整句 token LCS 门槛）。【实际运行已验证】`dsh_cases.json` 的 `extract_cases`：`用牛维姆打开`→`用Neovim打开` 得 `{wrong:"牛维姆", right:"Neovim"}`；`用牛维姆和github部署` 得两对；`嗯那个我觉得可以`→`我觉得可以` 得 `[]`（纯删）；`打开文件`→`打开这个文件` 得 `[]`；`在`→`再` 得一对单字。

### 2.3 如何区分语音纠错、普通编辑与 AI 润色

- 转写结果写入时 `rememberTranscript(sessionId, finalText)`（TTL 15 分钟，每 session 最多保留 6 条）；润色时 `rememberPolish(sessionId, text, polished)` 记录用户实际看到的润色文本；新转写会使旧润色记录失效（`polished.delete(session)`）。【源码已验证】`lib/memory.js:114-143`、`lib/index.js:342-369`
- `learnFromMessages`：若该 session 有与当前 pending 转写原文匹配且在 15 分钟内的润色记录，则 baseline = 润色文本，`source = "style"`；否则 baseline = 原始转写文本，`source = "asr"`。style 条目只存入 `corrections`（`source:"style"`），`applyMemory` 过滤只应用 `source==="asr"`，style 的 25 条词对 + 最多 8 条 style examples 由 `buildPolishMemory` 拼进润色提示词（总预算 1600 字符）。【源码已验证】`lib/memory.js:294-336,350-385`、`lib/index.js:362-370`
- **避免 AI 润色变化**的机制只有上述 baseline 归因；**漏洞**（源码 + 实跑）：如果 style 编辑对的 `wrong` 片段在原始转写 `recent.text` 中也出现，会额外调用 `mergeCorrection(..., "asr")` 把它也记为 ASR 纠错。实测：raw `用牛维姆打开` → polish `用Neovim打开` → 用户发送 `用Neovim编辑`，产生 pair `打开→编辑`，因 `打开` 也在 raw 中，被写成 ASR 条目（`count:2, source:"asr"`）；随后 `applyMemory("请打开文件")` 输出 **`请编辑文件`**。这是把润色后的普通改写学成全局 ASR 替换，属于严重误学习。【实际运行已验证】`dsh_cases.json` 的 `polish_pair_in_raw`（[源码](https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/memory.js#L315-L323)）
- 普通文本编辑 vs 术语替换没有语义/特征区分：任何通过相似度与噪声/长度过滤的替换都学；没有保护跨度（URL/路径/命令/密钥）、没有词性/中文分词判断。实测学习 `打开 /tmp/牛维姆.md` → `打开 /tmp/Neovim.md` 后，`applyMemory` 会把路径里的 `牛维姆` 也改成 `Neovim`。【实际运行已验证】`protected_context`

### 2.4 插入/删除、连续多处、单字、重复与反向修改

- **纯插入/删除**：`extractCorrections` 中只有只含 del 或只含 ins 的 run 会被跳过（实跑 `打开文件`→`打开这个文件` 与反向均返回 `[]`，但 `examples` 记了 2 条）；如果删除与插入相邻成为 replace run，则整体形成一对（可能包含跨词短语）。【源码已验证】`lib/memory.js:230-246`；【实际运行已验证】
- **连续多处修改**：一次发送中每个被相同 token 隔开的差异块各自成对；实跑 `用牛维姆打开github，部署到k8s` → `用Neovim打开GitHub，部署到Kubernetes` 学到 3 对（牛维姆→Neovim、github→GitHub、k8s→Kubernetes）。【实际运行已验证】`consecutive_multiple`
- **单字纠错保护**：不禁止单字，只要求 `entry.count >= 2` 才参与 `applyMemory`；多字词首次即可应用（`Array.from(entry.wrong).length > 1`）。【源码已验证】`lib/memory.js:353-358`；【实际运行已验证】`single_char_zai`：`在→再` 第一次 `count=1` 不生效；第二次 `count=2` 后 `applyMemory("现在在吃饭")` → **`现再再吃饭`**（无中文边界，见 §2.5）。
- **重复学习**：`mergeCorrection` 以 `wrong.toLowerCase()` 为 key，重复出现 `count++`、更新 `updatedAt`；同一 key 出现不同 `right` 时**最新 right 覆盖旧值**并 `count++`；从 `style` 变成 `asr` 时 source 提升为 `asr`。没有冲突确认、没有保留旧目标、没有版本号。【源码已验证】`lib/memory.js:268-288`
- **用户反向修改**：没有 `applied` 引用或回退检测。实测先学 `牛维姆→Neovim`，再在用户把 `Neovim` 改回 `牛维姆` 时，会学到第二条规则 `Neovim→牛维姆`；两条同时存在，按 wrong 长度降序依次 `replace`（先 `Neovim→牛维姆`，再 `牛维姆→Neovim`），结果 `applyMemory("用Neovim打开")` 仍为 `用Neovim打开`、`applyMemory("用牛维姆打开")` 为 `用Neovim打开`——反向修改被链式替换抵消，不会暂停或删除原规则，也没有“改回只暂停、不学反向”的语义。【实际运行已验证】`reverse_edit`；【源码已验证】`lib/memory.js:350-365`
- **headline README 示例实测**：`deep sick` → `DeepSeek` 单独发送返回 `null`（token 为 `[deep,sick]` vs `[DeepSeek]`，LCS=0，similarity=0<0.42）；`迪普西克` → `DeepSeek` 也返回 `null`（4 汉字 token vs 1 token，LCS=0）；只有当句中有足够共同 token（如 `the deep sick model` → `the DeepSeek model`，LCS `the`,`model`=2，similarity=4/7≈0.571）才会学习。也就是说 README 举的两个典型例在短句场景实际不触发学习。【实际运行已验证】`readme_transliteration`；【源码已验证】`lib/memory.js:253-266,305`（[README 声明](https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/README.md#L11)）

### 2.5 规则生效、保护与遗忘/衰减

- `applyMemory` 只应用 `source==="asr"` 且（count>=2 或 wrong>1 字符）的条目，按 `wrong.length` 降序，对整段文本逐条 `String.replace`；ASCII 开头/结尾的 wrong 用 `(?<![A-Za-z0-9])`/`(?![A-Za-z0-9])` 边界，其余（如中文）没有边界；`gi` 标志全局大小写不敏感替换；不保留位置范围，逐条链式作用于前一条结果（所以会重复替换/递归式连锁）。【源码已验证】`lib/memory.js:342-365`
- 实测：规则 `api→API` 应用 `"use api here, api接口, captain"` → `"use API here, API接口, captain"`（`captain` 内不替换，因边界是 ASCII 字母数字；但中文紧邻允许替换）；单字 `就→再` 在 `"现在就吃饭"` → `"现在再吃饭"`（把“就是”的“就”改坏）；单字 `在→再` 在 `"现在在吃饭"` → `"现再再吃饭"`（把“现在”的“在”改坏）。【实际运行已验证】
- 持久化：`memory.json` 纯 JSON `{version:1, updatedAt, corrections:{key:{wrong,right,count,source,createdAt,updatedAt}}, examples:[{raw,baseline,final,source,at}]}`；`MAX_CORRECTIONS=800`，超限按 `count` 升序、`updatedAt` 升序淘汰最不常用/最旧；`MAX_EXAMPLES=40`；写入用串行 promise 链 + `tmp` + `rename` 原子替换；文件损坏按 `emptyData()` 启动，写入失败吞错不阻断听写；每次调用 `loadMemory` 缓存到进程内存，插件重新挂载时 `resetMemoryCache` 清缓存。【源码已验证】`lib/memory.js:24-112,324-335,387-443`（[permalink](https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/memory.js#L24-L112)）
- 遗忘/衰减/负反馈：有 `forgetCorrection(wrong)`（按 wrong.lower() 删除一条）、`clearMemory()`（清空 corrections/examples 与瞬态 pending/polished）；没有时间衰减（除 15 分钟 pending TTL、润色记录匹配 TTL）、没有负反馈/拒绝标记、没有永久抑制（被遗忘的 wrong 下次修改仍可重新学习）、没有版本/revision/证据记录；设置面板通过 `memorySummary` 展示前 30 条、`memory-forget`/`memory-clear` 路由管理。【源码已验证】`lib/memory.js:387-424`、`lib/index.js:457-490`；【实际运行已验证】`forget`（forget 后恢复原文）

### 2.6 dsh-voice-memory 实测用例汇总

原始 JSON：`research/asr-correction/results/veery-personal/dsh_cases.json`（脚本 `research/asr-correction/scripts/run_dsh_cases.mjs`，Node 22 本机运行，临时 `DSH_HOME=/tmp/s2t-research/dsh-home-test`）。

| 用例 | 输入/步骤 | 实际结果 |
|---|---|---|
| 基础 | 转写 `用牛维姆打开`，发送 `用Neovim打开` | 学 1 对 `牛维姆→Neovim`（source asr, count 1）；`applyMemory("用牛维姆打开，再用牛维姆写代码")`→`用Neovim打开，再用Neovim写代码` |
| 多处 | `用牛维姆打开github部署`→`用Neovim打开GitHub部署` | 学 2 对；应用正确 |
| 连续三处 | 含 牛维姆/github/k8s | 学 3 对 |
| 润色仅风格 | raw `嗯那个我觉得可以`→polish `我觉得可以`→发送 `我觉得这个方案可以` | `learned:0, source:"style"`；存 1 条 example；`applyMemory(raw)` 不变；style prompt 含示例 |
| 润色误学 ASR | raw `用牛维姆打开`→polish `用Neovim打开`→发送 `用Neovim编辑` | 学到 `打开→编辑` count=2 **source=asr**；`applyMemory("请打开文件")`→`请编辑文件`（严重误学） |
| 反向改回 | 学 `牛维姆→Neovim` 后发送 `Neovim→牛维姆` | 两条规则共存（count 各 1）；`apply("用Neovim打开")` 仍输出 Neovim，`apply("用牛维姆打开")` 也输出 Neovim |
| 单字（就→再） | 两次 `现在就`→`现在再` | 第一次不生效，第二次 `apply("现在就吃饭")`→`现在再吃饭` |
| 单字（在→再） | 两次 `我在这`→`我再这` | 第二次 `apply("现在在吃饭")`→`现再再吃饭` |
| 插入/删除 | `打开文件`→`打开这个文件`；反向 | `learned:0`，examples=2 |
| 英文 headline | `deep sick`→`DeepSeek`；`迪普西克`→`DeepSeek`；`the deep sick model`→`the DeepSeek model` | 前两个 `null`；带上下文才学 `deep sick→DeepSeek` |
| 边界 | `use api`→`use API`；`use deep sick`→`use DeepSeek` | api 应用替换（含 `api接口`，不动 `captain`）；deep sick 因 similarity=0.4<0.42 未学 |
| 保护上下文 | `打开 /tmp/牛维姆.md`→`打开 /tmp/Neovim.md` | 学 `牛维姆→Neovim`；`apply("打开 /tmp/牛维姆.md 和 牛维姆")`→`打开 /tmp/Neovim.md 和 Neovim` |
| 守卫 | `/help`、无关长句、相同文本 | 均返回 `null`，无写入 |

### 2.7 dsh-voice-memory 做得好的地方

- 有“最终发送文本 vs 最近转写/润色文本”的显式对齐思路，且记录了用户实际看到的润色形式，试图避免把润色改动当 ASR 纠错；【源码已验证】
- `polish` 失败回退原文、记忆读写 best-effort 不阻断转写、`memory.json` 原子替换、损坏文件降级空库；【源码已验证】
- 设置面板/路由提供逐条忘记、一键清空、查看条数；【源码已验证】
- `hot.txt` 对用户手写正则做了 worker 隔离、超时/输入输出上限与逐行错误报告；【源码已验证】
- 单字纠错延迟到第二次出现才应用（虽仍会破坏词内单字，见下）。【源码已验证】

## 3. 当前 s2t-memory 真实源码与同输入实跑

### 3.1 已具备的关键能力（源码）

- **Diff 与无损重建**：`analyze` 以字素为切片的 Myers diff 生成 raw change 后用 `reconstruct_before/after` 双向验证；输入上限 16KiB/4096 字素；字节范围 UTF-8 `[start,end)`；不依赖 Neovim/DB。【源码已验证】`crates/memory-core/src/diff.rs`、`crates/memory-core/src/learning.rs:40-60`
- **阶段归因**：`learn` 逐 stage 分析；仅 `stage == "asr"` 产生候选或 revert 暂停；polish 阶段候选只计入诊断（`polish_stage_diagnostic`/`polish_revert_diagnostic`），其余 reason 计入 skipped；后续阶段推翻或最终文本不含目标 => `overturned`。【源码已验证】`crates/memory-storage/src/repository.rs:822-1060`（[permalink](https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-storage/src/repository.rs#L884-L1060)）
- **分类与保护**：`classify_change` 固定顺序保护：空白→secret→URL→path→command→parameter→number（含中文数词）→negation→长改写（>24 字素或 >80 字节）→pure insert/delete（重复位置 ambiguous）→单字素→CJK→带内部大写拉丁的 ambiguous_split→拉丁规范化 candidate / `english_to_english` skip→CJK→拉丁 `term_like` candidate→其余 `non_term_replacement`。【源码已验证】`crates/memory-core/src/learning.rs:499-589`
- **实验特征层（schema 2）**：`features.rs` 从 `analyze_detailed` 提取 `case_separator`、`term_like`、`latin_near`（纯 ASCII 等长 ≥4、小写 Levenshtein 距离 1）、`cjk_homophone`（2–8 等长汉字、无声调保守音节表、多音字/表外字不猜）；`policy.rs` / `experiment.rs` 定义 review_votes（1/1/2/3）、dynamic auto 阈值（case_separator 2票1天、term_like 3票2天、latin_near 3票2天、cjk_homophone 禁止）、目标资格（term_like/latin_near 需技术目标或被确认）、shadow 30 天窗口统计、竞争与自动晋升/降级、`memory policy --confirm-version dynamic-v1` 且需同版本已判定样本才可开 auto。【源码已验证】`crates/memory-core/src/features.rs:10-96,244-359`、`crates/memory-core/src/policy.rs:5-84`、`docs/protocol-v1.md:126-129,186`
- **状态机与事务**：SQLite schema 2；`rules` 状态 `pending|active|paused|rejected|disabled`、`origin learned|manual|imported`、单调 revision、`UNIQUE(scope, source, target)`、partial unique index `rules_active_source(scope, source) WHERE state='active'`；`learn` 单个 `BEGIN IMMEDIATE`：代次核对→事件时间窗（收到时刻前 24h 到 +5min）→ event/utterance 去重→分析→候选/证据/暂停→清理→提交，任何失败整事务回滚；`correct` 只读单读事务、fail-open、单遍原文匹配、ASCII 完整标识符边界、受保护上下文跳过、单字素永不应用、同起点最长→rule_id→revision、交叉跳过、按原始字节位置一次构造输出禁止递归、applied 返回 occurrence_id/rule_id/revision/from/to/source_bytes/display_bytes。【源码已验证】`crates/memory-storage/migrations/0001_init.sql`、`0002_learning.sql`、`crates/memory-storage/src/repository.rs:822-1060`、`crates/memory-core/src/matching.rs:37-146`、`docs/protocol-v1.md:49-129`
- **反向修改**：`applied` 坐标先处理；完整精确改回当前 active 且 revision 匹配、上下文唯一 → `reverted` → 暂停该规则、revision+1、证据 `reverted`、清实验归属与观察/竞争，不建反向规则；部分改写/整段删除/重复位置歧义/过期引用 → `uncertain`（`revert_uncertain`/`applied_deleted`/`ambiguous_alignment`/`stale_applied_ref`）。【源码已验证】`crates/memory-core/src/learning.rs:228-380`、`crates/memory-storage/src/repository.rs:1014-1047`
- **抑制、清理、隐私**：`rejected`/`disabled` 永久抑制重学（`rejected_suppressed`/`disabled_suppressed`），shadow 中 `paused` 也抑制；`delete --yes` 清除规则/证据/该词对观察与竞争后允许重学；`clear --yes` 清空并轮换 `db_generation`；`cleanup` 删 30 天未审/暂停规则、过期证据/观察/竞争；数据目录 0700、DB/导出 0600；导出不含 ID/证据/历史；错误只输出稳定 code，不回显正文。【源码已验证】`crates/memory-storage/src/repository.rs:940-1050,749-815`、`crates/memory-storage/migrations/0001_init.sql`、`docs/protocol-v1.md:137-201`

### 3.2 同输入实际运行（二进制 `target/debug/s2t-memory`，版本 `0.1.0 (protocol 1, schema 2)`）

#### analyze 对比（原始输出见 `s2t_cases.json` / `s2t_extra_probes.json`）

| 输入 → 输出 | s2t-memory 决策 | dsh-voice-memory 结果 | 结论 |
|---|---|---|---|
| `用牛维姆。`→`用Neovim。` | raw `[3,12)→[3,9)`；candidate `term_like` 牛维姆→Neovim | 学 牛维姆→Neovim | 都识别术语替换；s2t 给字节范围，等待人工批准 |
| `用牛维姆打开github部署`→`用Neovim打开GitHub部署` | 2 候选：`term_like` 牛维姆→Neovim、`case_normalization` github→GitHub（raw 有 g→G、h→H，合并扩展） | 学 2 对 | 相同语义；s2t 将 GitHub 归为大小写规范化 |
| `嗯那个我觉得可以`→`我觉得可以` | `pure_delete` skip 嗯那个 | 纯删不学，存 example | 一致跳过；s2t 不存正文 |
| `打开文件`→`打开这个文件` / 反向 | `pure_insert` / `pure_delete` skip | 纯插/删不学，存 example | 一致 |
| `the deep sick model`→`the DeepSeek model` | `english_to_english` skip（deep→DeepSeek）；另 raw 拆为 d→D 和 sic→See | 带上下文时学 `deep sick→DeepSeek` | s2t 更保守（英译英跳过），dsh 会学但语义误判风险高 |
| `i love post grey sequel`→`i love PostgreSQL` | `english_to_english`、`single_grapheme` skip | 未直接测（预期 token diff 会得到短对） | s2t 不学英语短语纠错；Yap 会学 3→1 短语（见 §6） |
| `在`→`再` / `现在在吃饭`→`现在再吃饭` | `single_grapheme` skip（analyze 和 correct 都拒绝 ≤1 字素规则） | 2 次后应用，破坏 `现在在吃饭`→`现再再吃饭` | s2t 单字保护明显更强 |
| `请把牛维姆改成Neovim`→`请把Neovim改成Neovim` | candidate `term_like` 牛维姆→Neovim | — | 上下文中的术语修改可学习 |
| `这个sharp ratio很好`→`这个Sharpe ratio很好` | `english_to_english` + `pure_insert` skip | dsh 可识别 token 级替换 | s2t 不做英译英非规范化纠正（v1 范围） |
| `打开 /tmp/牛维姆.md`→`打开 /tmp/Neovim.md` | `protected_path` skip | 学 牛维姆→Neovim，并可在路径中应用 | s2t 路径保护生效 |
| `打开 http://x.com/牛维姆`→`.../Neovim` | `protected_url` skip | 无保护 | s2t 保护生效 |
| `请把 10 改成 20`→`...改成 30` | `protected_number` skip（raw 仅 `2→3`，范围扩展到 20→30） | 无保护 | s2t 保护生效 |
| **`打开 /tmp/harness.git`→`打开 /tmp/Harness.git`** | **candidate `case_normalization` `harness.git`→`Harness.git`**（未触发 protected_path） | 无保护 | **s2t 现有漏洞**：`learning.rs:78-126` 的 Latin 规范化分组在 `classify_change` 之前执行，绕过了路径/URL 等保护检查（见 §3.4） |

#### learn/correct 全流程实跑（隔离 data dir）

- 基础流程：`memory init` → `learn`(asr `用牛维姆打开。`→`用Neovim打开。` + polish_1 相同) 返回 `candidates:1, skipped:{}`；`memory review` 列出 pending 规则；`memory approve` 后 revision 2、state active；`correct("用牛维姆打开，再用牛维姆写代码")` 输出 `用Neovim打开，再用Neovim写代码`，返回 2 个 applied（`source_bytes [3,12]`、`display_bytes [3,9]` 等）；`correct("请打开文件")` 不受影响。pending 时 `correct` 不应用。【实际运行已验证】`s2t_cases.json` `basic`
- 多处修改：`用牛维姆打开github部署`→`用Neovim打开GitHub部署` 产生 2 条 pending；全部 approve 后正确输出两处替换。【实际运行已验证】`multi`
- 润色阶段：asr 阶段产生 1 条候选，polish_1 `用Neovim打开→用Neovim编辑` 只计 `skipped:{"non_term_replacement":1}`，不生成规则；只有 asr 的 `牛维姆→Neovim` 入审。【实际运行已验证】`polish`
- 反向改回：approve 后 `correct("用牛维姆打开")` 返回 applied；以该 applied 提交 `learn`（asr `用Neovim打开`→`用牛维姆打开`）返回 `paused:1, candidates:0`；规则 state=paused、revision=3，列表仍只有 1 条规则（无反向规则）；之后 `correct` 不再应用。与 `docs/protocol-v1.md:122` 一致。【实际运行已验证】`revert`
- 单字/纯插删：`learn` `现在就→现在再`、`我在这→我再这` 均 `single_grapheme` skip、candidates 0；`打开文件→打开这个文件` `pure_insert` skip；反向 `pure_delete` skip；review 为空。【实际运行已验证】`guards`
- 重复学习/抑制/删除重学：同一映射第二条录音仍只保留 1 条 pending 规则（证据累计）；`reject` 后再次 learn 返回 `skipped:{"rejected_suppressed":1}`、candidates 0；`delete --yes` 后再 learn 重新产生 1 条 pending 规则（新 id）。【实际运行已验证】`repeat`
- `correct` 边界：手动 active 规则 `api→API`，`correct("use api here, api接口, captain")` → `use API here, API接口, captain`（`captain` 不替换；中文紧邻允许替换，与 dsh 行为相同但 s2t 是精确大小写匹配和只读 active 规则）。【实际运行已验证】`boundary`
- shadow 票数：`memory policy --mode shadow` 后，`latin_near`（`use Neovim`→`use Neovin`）第一次 learn `candidates:1` 但 `review` 为空，`observations list --show-words` 显示 `category:latin_near, votes:1, occurrences:1, state:insufficient`；第二次 `run Neovim`→`run Neovin` 后 `review` 出现 1 条 pending（达到 review_votes=2）。说明 shadow 的观察票数按不同录音累计而非自动生效。【实际运行已验证】`shadow`

### 3.3 当前 s2t-memory 已具备 vs dsh-voice-memory

- 明显更强：阶段归因（显式 `stage` 隔离润色）、无损双向 diff、UTF-8 字节范围与可验证 `applied`、保护跨度/数字/否定/单字保护、事务/去重/状态机/证据/revision/暂停回退/抑制/清理、确定性只读 `correct` 与 fail-open、隐私（不存正文/音频/ID 外泄）。【源码已验证】【实际运行已验证】
- s2t 相对保守/缺口（如实列出）：
  1. **Latin 规范化分组绕过保护**（`harness.git` 路径被候选化，实测）：分组逻辑在 `classify_change` 之前直接产出 candidate，未检查路径/URL/命令等上下文；应与 dsh-voice-personal 的“先遮罩再所有 pass”对齐。【源码已验证 / 实际运行已验证（`s2t_extra_probes.json`）】
  2. **英文短语拼写纠错不学习**：`post grey sequel→PostgreSQL` 被 `english_to_english`/`single_grapheme` 跳过；Yap 会学 3→1 短语。若未来需要，应作为显式实验类别、限制短语长度/目标资格并保留人工审核，不能直接放开 english_to_english。【源码已验证 / 实际运行已验证】
  3. **`correct` 中文多字规则无中文词边界**：ASCII 边界完整，但中文边缘允许粘连（如 `api接口` 命中 `api`；中文术语规则也会在更长中文词中命中）；现有保护靠单字禁用和人工审核，若未来自动晋升 term_like 可考虑中文上下文/长度证据（dsh-voice-personal 的 S1 碰撞判据与整段匹配思路可参考）。【源码已验证】【实际运行已验证】
  4. **没有可配置的“词频/使用次数”展示给用户？** `explain`/`stats`/`observations` 已有；s2t 无 UI（由外部 S2T.nvim 负责），管理命令齐备，不构成缺口。【源码已验证】
  5. s2t 不做润色风格化提示词、不清洗口水词、不做 hot.txt 正则替换；这些超出当前 v1 范围，保持不做更符合范围。【建议】

## 4. 逐项对比总表（dsh-voice-memory vs s2t-memory）

| 维度 | dsh-voice-memory | 当前 s2t-memory | 评价/证据 |
|---|---|---|---|
| 最终文本 Diff | token 级 LCS（汉字按单字、英文按词、数字/标点符号按 token），字符级 diff 无 | 字素级 Myers + 双向重建；UTF-8 字节范围 | s2t 能处理任意 Unicode/emoji/组合字符，粒度更细且可验证；【源码已验证】 |
| 阶段归因 | 无 stage 字段；靠 polished/raw 记录启发式 | 显式 `stage`（asr/polish_1...），仅 asr 学习 | s2t 明显更可靠；【实际运行已验证】 |
| 区分 AI 润色 | baseline=polished，source=style；但若 wrong 出现在 raw 又追加 asr（实测误学 `打开→编辑`） | polish 阶段完全只作诊断；不生成/暂停规则 | s2t 更安全；【实际运行已验证】 |
| 区分用户改写 vs 术语 | 仅相似度(0.42)、≤10 对、≤32 字符、noise/换行过滤；无保护跨度 | 保护上下文 + 分类 + 人工 approve；实验层按类别门槛 | s2t 更强但拉丁分组有保护绕过漏洞；【实际运行已验证】 |
| 插入/删除 | 纯 del/ins 不成对；仍存 example 全文 | `pure_insert`/`pure_delete` skip；不存正文 | s2t 隐私更好；【实际运行已验证】 |
| 连续多处修改 | 按 token 相同处切分，各自成对（实测 3 对） | 每条 raw change 独立 decision，相邻拉丁可合并规范化 | 两者都支持；【实际运行已验证】 |
| 最小词对 | 差异块首尾 token 原文切片，无字符相似度 | 决策 from/to 可扩展标识符边界；实验特征做等长/同音判断 | s2t 可解释性更强；【源码已验证】 |
| 单字保护 | count>=2 后才应用，但会改坏 `现在就`/`现在在` | analyze skip `single_grapheme`，correct 永不用 ≤1 字素规则；实验同音至少 2–8 汉字且送审 | s2t 显著更强；【实际运行已验证】 |
| 重复学习 | 同 key count++，冲突 newest-wins 覆盖 | 同词对同 utterance 计 occurrences、跨录音新证据行；默认只留 pending；suppression & 删除语义 | s2t 有审计与冲突模型；【实际运行已验证】 |
| 反向修改 | 学反向规则，两条链式互相抵消 | applied 精确匹配当前 revision 才暂停并记 reverted，不学反向；部分/删除/歧义 uncertain | s2t 符合设计不变量；【实际运行已验证】 |
| 生效条件 | 读取时自动应用所有 asr count 门限满足项；无批准 | 仅 active；人工 approve 或 shadow/auto 达标；observe 只读；fail-open | s2t 更可控；【实际运行已验证】 |
| 持久化 | JSON 单文件，atomic tmp+rename，内存缓存；800 条淘汰最不常用/最旧 | SQLite schema 2 单事务，0700/0600，迁移备份，导出导入，revision/证据/统计 | s2t 工程完备度更高；【源码已验证】 |
| 误纠正保护 | 无路径/URL/命令/参数/密钥/数字/否定保护 | 全部有；单字禁自动；受保护命中在 correct 跳过；**但 latin 分组漏检（实测 `harness.git`）** | s2t 强但需补漏洞；【实际运行已验证】 |
| 遗忘/衰减/负反馈 | forget 单条、clear、800 条 LRU 式淘汰；无时间衰减/负反馈 | reject/disable 永久抑制；delete/clear；cleanup 30 天；revert 暂停；shadow 观察 30 天；无自动 active 衰减 | s2t 更丰富；【源码已验证】 |
| 隐私 | 保存 raw/baseline/final examples（≤40 条全文）与规则；本地 | 不保存正文/上下文/音频；证据只存 ID/计数/stage/时间；导出省略 ID/证据 | s2t 隐私更强；【源码已验证】 |
| 性能/规模 | JS 内存 LCS O(n*m)，单条 prompt；规则 ≤800，无排序优化（每次按长度排序） | Rust 单次进程，core 纯函数；bench 脚本针对 1000 active rules P95≤50ms（设计目标） | s2t 更适合 CLI 确定性；【源码已验证 / 未复测性能】 |

## 5. 借鉴与不借鉴（dsh-voice-memory）

值得借鉴（建议）：

1. **“用户看到的基线”思想**：记录用户实际看到的 polished 文本与原始转写，用于把修改归因到不同来源；s2t 已用更可靠的 stage 协议实现，无需引入启发式，但可在协议层确保适配器传 `stage` 时准确区分（现有 `learn` 已要求）。【建议】
2. **可审计的用户记忆管理**：设置面板/命令展示已学条目、逐条忘记、一键清空；s2t 已有 `memory list/review/delete/clear/export/import` 与管理命令，可借鉴其“默认隐藏词形、显式展示”的思路（s2t `observations list` 默认隐藏词形已有）。【建议】
3. **`hot.txt` 安全执行模型**：用户自定义规则在 worker 执行、超时/输入输出上限、逐行错误报告；若未来 s2t 支持用户自定义正则（非 v1 范围），应借鉴隔离与上限设计。【建议】
4. **润色提示词附录有界预算**：`POLISH_MEMORY_BUDGET=1600`、最多 25 pairs + 8 examples；s2t 不接 LLM，无直接用途，仅作为“若未来接入外部润色”的隐私/长度约束参考。【建议】

不值得引入：

- token LCS + 整句 `similarity` 作为唯一门槛（短英文/中文整句跨语种替换失败；headline 示例实跑不学）；应以字素/编辑距离或特征分类代替。【建议】【实际运行已验证】
- 全量 regex replace + 无边界中文替换 + 单字 count2 放行（实测破坏 `现在在吃饭`）；会破坏正确文本。【建议】【实际运行已验证】
- 链式顺序应用（规则互相递归/抵消）与反向规则自动共存；s2t 的 applied 回退暂停应保持。【建议】
- 把 examples 全文（raw/final/baseline）落盘；违反 s2t 隐私最小化原则。【建议】
- style→asr 的“片段出现在 raw 就同时当天 ASR 纠错”启发式（实测误学通用词 `打开→编辑`）。【建议】【实际运行已验证】
- 无人工确认的自动全局生效（dsh 多字首次即应用）；s2t 必须保持 pending/approve 或 shadow 门槛。【建议】

## 6. dsh-voice-personal 专门章节

### 6.1 元信息与许可证

- 仓库 `y16689540962-cloud/dsh-voice-personal`，提交 `ebadceb7e3f732922dc8b15b200d04bbc2584081`（2026-10-17，`修复：样式层按多数票推翻词库的大小写声明`），版本 0.1.4，MIT（`LICENSE` Copyright 2026 dsh-voice-personal contributors），无运行时 third-party dependencies；`packages/personal-dictionary` 也是 MIT、零依赖。【源码已验证】`package.json`、`LICENSE`、`packages/personal-dictionary/package.json`
- 第三方来源清单 `THIRD-PARTY-NOTICES.md` 完整：【源码已验证】
  1. `lib/data/pinyin-table.txt`：源自 `mozillazg/pinyin-data`（MIT，Copyright (c) 2016 mozillazg），抽取 26,711 汉字普通话读音、去声调、`ü` 写 `v`、压成 `字拼音…` 连排；上游再上游为 Unihan `kMandarin`/`kHanyuPinyin`/`kTGHZ2013`/`kXHC1983`；已附 MIT 全文。
  2. `models/campplus.onnx`：不随 npm 包分发，来自 k2-fsa/sherpa-onnx 的 3DSpeaker CAM++（Apache-2.0，28,281,138 字节，SHA-256 `f682…fd11`），附 `LICENSE-APACHE-2.0.txt` 与 `models/SOURCES.md` 校验步骤；仓库本地不存在模型文件（本次测试也因此跳过真模型端到端）。
  3. 明确未引入 opencc-js、pypinyin、ASR/LLM 模型；声明参考过 `zephyr4123/speakmore` 但未复制代码（给出 40 字符片段比对说明）。
- 规模：核心 `lib/correct/*.js` ~1,208 行、`lib/style/*.js` ~918 行、`scripts/learn.mjs` 380 行、`scripts/terms.mjs` 383 行、`index.js` 356 行、`packages/personal-dictionary/index.js` 126 行。【源码已验证】

### 6.2 纠错引擎实现

流水线 `createCorrector.correct(text)`（[permalink](https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/correct/index.js#L552-L644)）【源码已验证】：

1. **保护跨度先遮罩**：`maskProtected(text)` 按顺序用 8 组正则替换为私有区哨兵 `\uE000{idx}\uE001`，覆盖 `scheme://` URL、`~`/`/`/`./`/`../` 开头路径（负向后行断言避免 `看/Users` 漏网）、Windows 盘符路径、邮箱、版本号 `v?\d+(\.\d+)+`、CLI 参数 `--?[a-z][a-z0-9-]*`、行内代码 `` `...` ``、带常见扩展名的文件名；恢复时循环到不动点（解决嵌套哨兵被后规则吞掉的问题，有明确循环上界）。所有后续 pass 在 masked 文本上运行，最后 restore。【源码已验证】`lib/correct/index.js:56-115`
2. **多词拉丁短语**（`fixLatinPhrases`）：按 canonical 长度降序，用 `(?<![A-Za-z0-9])word[ \t]+word(?![A-Za-z0-9])` 且 `gi` 替换；若匹配原文 `m === canonical` 原样返回以保幂等。【源码已验证】`lib/correct/index.js:165-183`
3. **单 token 拉丁词**（`fixLatin`）：按 `[A-Za-z][A-Za-z0-9]*(?:[.'-][A-Za-z0-9]+)*` 找 token，`fold` 小写并去掉 `.'-_` 后精确匹配 canonical 或 heard；下划线邻接的标识符片段（`agent_id`）不替换；**没有 fuzzy fallback**（注释记录旧 fuzzy 开关经 6,748 变体/40,000 词典词实测几乎无效且 210,604 词典词扫描曾损坏 97 个词，因此移除）；`exact === tok.text` 原样保留保幂等。【源码已验证】`lib/correct/index.js:189-245`、`lib/correct/latin.js:56-115`
4. **跨语种中文→拉丁**（`fixCrossScript`）：对含汉字的文本从左到右贪心最长匹配（`maxPhraseChars=8`，从长到短尝试 L≥3 的纯 CJK 跨度）：span 内所有字都必须在拼音表有读音（`readings.length === span.length`，防缺字导致键缩短塌缩），拼出无声调拼音键，精确命中 `pinyinCanon` 才替换为拉丁 canonical；不做任何中文→中文同音替换。【源码已验证】`lib/correct/index.js:254-285`、`:128-143`
5. **中英间距规范化**（`fixSpacing`）：默认 `spacing='space'` —— 在 CJK 与拉丁字母/数字边界插入一个空格；可选 `none` 删除已有空格，`preserve` 不动；**不依赖学习到的习惯，默认就是强制加空格**（插件 config 可选择）。实测 `用Neovim打开` → `用 Neovim 打开`。【源码已验证】`lib/correct/index.js:49-50,292-309`；【实际运行已验证】
6. **空白清理**（`tidy`）：逐行保留行首缩进，只折叠行内 `[ \t]{2,}`，清理中文标点旁空格与首尾空白。【源码已验证】`lib/correct/index.js:317-329`
7. **风格画像**（`applyStyle`，插件可选）：casing 投票 → spacing → fillers（候选表来自画像白名单）→ cleanup；`fillerDeletionLength` 分层：tier1 语气词左侧必须分隔符，右侧粘词字符默认不删（白名单 `啊哈/哦豁/…` 才整体删），tier2（就是/那个/然后/其实…）必须左右都是分隔符才删；`profile` 为空/坏/版本不符原样返回；`canonicals` 集合确保词库显式拼写优先于风格多数票。【源码已验证】`lib/style/index.js:57-88,168-197,463-509,719-739`、`lib/style/lexicon.js:55-117`

### 6.3 词库、用户词条与复核（“会改坏正确文本的条目被拒绝”）

- 内置 `TERMS` 22 条（FlClash←flcash、GitHub←github/gihub/ghub、DeepSeek←deepseek/deep seek、WorkBuddy←workbody、TapTap←taptap/toptop、Claude←claude、Cocos Creator←cocoscreator、Harness←哈里斯/哈内斯、DeepSeek←迪普西克等），`PAIRS=[]`（显式 wrong→right 逃生口默认空），`GUARDS` 列 16 条“绝不改坏”的句子（人物关系很复杂、这是一部好电影、哈里王子、the cloud is down、my grade is A、cd ~/projects/harness.git 等）。【源码已验证】`lib/correct/glossary.js:42-112`
- 术语卫生 `checkTerms` / `partitionTerms` 在构建索引前强制运行（不依赖调用方）：【源码已验证】`lib/correct/index.js:410-546`
  - heard 等于另一个词条的 canonical（忽略大小写折叠）→ error，丢弃该 heard 形态（不删整条）；
  - 同一 heard 被两个 canonical 声明 → error；
  - heard 是其自身多词 canonical 的子串 → error（防止 phrase/token pass 互相喂导致无界增长）；
  - heard 是自身 canonical 前缀 → warning；
  - 跨词条同一折叠 canonical 两种拼写 → error；同拼音键指向不同 canonical → error；
  - `partitionTerms` 只剥离冲突的 heard 形态，保留其余合法词条；`createDictionary` 有错误时抛错，除非 `allowConflicts:true`，且仍返回 engine 拒绝列表。
- **实测与 README 的差异**：README 展示 `node scripts/terms.mjs add Claude --heard cloud` 被拒绝（"cloud is ... canonical spelling of Cloud"）。我们在隔离空目录 `DSH_VOICE_PERSONAL_DIR=/tmp/s2t-research/dsh-voice-personal-data` 先运行该命令，**实际返回 exit 0 并写入成功**（因为内置词表没有 `Cloud` 这个词条）；随后用合并后的词表 `createCorrector` 处理 `the cloud is down` 输出 **`the Claude is down`**。只有在目录里先添加 `Cloud` 词条后，再执行 `add Claude --heard cloud` 才会被拒绝（exit 1，输出与 README 相同的 ✗ 信息）。即该守护只在“冲突的规范词已存在于同一词条列表”时生效，README 的终端示例前提未写清，且 `GUARDS` 中的 `the cloud is down` 只是默认词表的测试断言，不是运行时全局保护。【实际运行已验证】`dsh_voice_personal_terms.log`、`dsh_voice_personal_terms_conflict.log`
- 用户词条 `terms.json`（`$DSH_HOME/voice-personal/terms.json` 或 `DSH_VOICE_PERSONAL_DIR`）：支持 `["DSH", {say, heard}]` 数组或 `{version:1, terms, pairs}`；`createUserTermsLoader` 每次按**文件内容**做缓存键（不是 mtime+size，避免同毫秒同长度编辑漏失效），读取失败（非 ENOENT）保留上一次成功集合 lastGood，解析失败保留 lastGood 且每文件状态只告警一次；写入 tmp+rename 原子；`mergeWithUserTerms` 保证用户词条与内置合并时：同 canonical 合并 heard（用户冲突优先）、用户把内置 heard 重指向别处只移除该形态并报告 shadowed、重声明相同映射静默、用户重定义 canonical 时用户胜出并折入其余内置 heard。【源码已验证】`lib/correct/user-terms.js:68-221`（[permalink](https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/correct/user-terms.js#L68-L221)）
- 脚本 `scripts/terms.mjs` 提供 `path/list/add/remove/check/export/import/candidates/apply`；`add` 前将用户词条与内置合并后统一跑 `checkTerms`，有 error 拒写并说明原因（除非 `--force`），写入后提示下次听写生效、无需重启；支持 JSON/CSV 导入导出（来自 NOT-DOING 借鉴 Typeless 产品形态）。【源码已验证】`scripts/terms.mjs:1-383`

### 6.4 风格画像、学习过滤与“不做的同音”

- **风格画像**（`lib/style`）：纯统计零依赖，`learnStyle` 从文本统计 tier1/tier2 口水词计数（只统计上下文可删的）、句末词/标点、2–4 字中文短语、中英空格习惯（每方向样本≥3、比例阈值 0.6 才表态，否则 null）、英文 casing 多数票（平票/不过半/单字母 preferred=null）；profile 是可 JSON 往返的纯对象；`applyStyle` 空/坏/版本不符直接原样返回；改动逐条记 `changes`。【源码已验证】`lib/style/index.js:463-509,719-739`、`lib/style/README.md`
- **风格 vs 词库优先级**：`test/style-vs-glossary.test.mjs` 实测 5 项通过，验证词库声明（`DSH`/`TapTap`/`GPT`）压过风格投票（`dsh`/`taptap`/`gpt`），且未声明词仍服从风格（`ai`→`AI`），带风格时仍幂等、被拒 heard/路径仍保留。【实际运行已验证】`dsh_voice_personal_tests.log`、`test/style-vs-glossary.test.mjs`
- **离线学习脚本 `scripts/learn.mjs`**（不是运行时从编辑学习）：读取 `~/.dsh/sessions/**/session.v4.jsonl.zstd`（自实现多帧 zstd 解码，解决 `zstdDecompressSync` 只解第一帧的问题），只取 `user/message`，先剥离注入块（`<system-reminder>`、`<goal_round>`、`<compacted-summary>`、`Instructions from: *.md`、`Current runtime context.` 等），过滤通知/超长（默认 600 字，按分布选）与无中文消息；`scripts/learn.mjs:147-194` 有成套过滤正则，输出 `style.json` + `glossary.json`（候选拉丁词，出现 ≥3 次、前 80，明确标注“候选、需人工审阅，不会自动加载”）；识别 `--dry-run`/`--max-chars` 等，未知 flag 硬失败防止误覆盖已有 style.json；覆盖前保留 `style.json.prev` 备份；`glossary.json` 不会自动生效，需通过 `terms.mjs` 确认写入 `terms.json`（脚本内 `glossary.note` 仍提示把词条加入 `lib/correct/glossary.js` 的 TERMS/PAIRS，这是旧文案；插件实际加载内置 TERMS 合并用户 `terms.json`，不读取 `glossary.json`）。【源码已验证】`scripts/learn.mjs:1-380`；【实际运行已验证】`learn-filter` 8 项通过
- `learn-filter.test.mjs` 与 coordinator 所说的“区分风格改写与术语”需澄清：实际 `learn-filter.test.mjs` 测的是**从会话历史中过滤注入块/通知/超长消息，保留本人手写**（8/8 通过）；“风格 vs 术语/词库优先级”由 `style-vs-glossary.test.mjs` 覆盖（5/5 通过）；`glossary.json` 候选词来自高频拉丁词，不是从用户修改中自动提取 term pair。【源码已验证】【实际运行已验证】
- **为什么不做中文同音**（重要借鉴）：项目 README/DESIGN 说明曾上线无调拼音同音改写，两音节键命中所有同音词，12 组两音节词条覆盖 160,454 个不同两字组合，实测把 `人物关系很复杂` 改成 `任务关系很复杂`、`这是一部好电影` 改成 `这是异步好电影`；移除后只保留跨语种（中文误听拉丁术语 ≥3 音节、整段读音完整、整段拼音键完全匹配，如 `哈里斯→Harness`、`迪普西克→DeepSeek`）。`docs/collision-report.md` 给出 L=2..5 文本歧义率 64.09%/14.03%/1.31%/0.30%，并指出 L=3 有 `服务器/服务期`、L=4 有 `时间管理/事件管理`、`会议记录/会议纪录` 等真实反例，提出 S1 判据（给定词条键 K，语料+词表中不存在其他真实出现串 S 使 key(S)=K），建议逐词条按证据准入而非全局阈值。【官方文档声明 + 源码注释；collision.mjs 依赖真实 `~/.dsh/sessions` 语料，本次环境无该语料，运行 `node test/collision.mjs` 返回 `corpus-empty`，数字未独立复现】【未验证（数字复现）】
- 实测纠错器（隔离运行）：`哈里斯`→`Harness`、`迪普西克`→`DeepSeek`、`deep seek harness`→`DeepSeek Harness`、`反代到deepseek harness`→`反代到 DeepSeek Harness`、`哈里斯Pro`→`HarnessPro`；`哈里王子`/`人物关系很复杂`/`这是一部好电影`/`the cloud is down`/`my grade is A`/`cd ~/projects/harness.git`/`工作臺的识别`/`克㐂劳德`/`就是这个问题` 保持不变；`cocos creator 是个引擎`→`Cocos Creator 是个引擎` 且二次幂等；`用Neovim打开`→`用 Neovim 打开`（默认 spacing 强制加空格）；`用牛维姆打开` 不变（词库无此条）。【实际运行已验证】`dsh_voice_personal_correct_cases.log`

### 6.5 测试与声明核验

- `npm test` 实际运行（日志 `dsh_voice_personal_npm_test.log`、分项 `dsh_voice_personal_tests.log`）：
  - `test/correct.test.mjs`：**通过 118 / 118**（真实误听修正、正确文本不得破坏、同音回归、英文实词、路径/文件名/代码、幂等、缺字跨度、缩进换行、繁体保留、边界与非字符串输入）；
  - `test/user-terms.test.mjs`：**23 pass / 0 fail**（冲突丢弃保留其余、CLI 拒绝写冲突保持文件逐字节不变、JSON/CSV 导入导出、同长度同毫秒编辑可感知、读取故障保留 lastGood 等）；
  - `test/audit2-regressions.test.mjs`：**14 pass / 0 fail**（内联代码嵌套保护、自增长对拒绝、路径紧跟汉字保护、`@` 路径、下划线标识符、配置枚举/类型校验等）；
  - `test/learn-filter.test.mjs`：**8 pass / 0 fail**；
  - `test/style-vs-glossary.test.mjs`：**5 pass / 0 fail**；
  - `lib/style/self-test.js`：**47 pass / 0 fail**；
  - `lib/voiceprint/selftest.mjs`：**37 项通过，1 项失败** —— `Buffer 视图（byteOffset 非 0）也能正确解析` 期望 `7` 实得 `32055`；真模型端到端因缺 `models/campplus.onnx` 与 `sherpa-onnx-node` 跳过。该失败位于可选声纹模块，不影响纠错/学习层，但 `npm test` 整体退出非 0。【实际运行已验证】
- 声明核验表：

| 声明 | 核验结果 | 证据 |
|---|---|---|
| 同音密度问题导致移除中文同音 | **源码与文档一致**：`fixCrossScript` 只处理 CJK→拉丁 ≥3 字全拼音匹配；`glossary.js` 注释与 DESIGN/ADVERSARIAL/NOT-DOING 记录充分 | 【源码已验证】 |
| 会改坏正确文本的条目被拒绝（`cloud→Claude` 示例） | **有条件成立**：空用户词库下 `add Claude --heard cloud` 实际写入成功并可把 `the cloud is down` 改成 `the Claude is down`；仅当 `Cloud` 已是词条（或词表中有同名 canonical）时才拒绝。引擎 `checkTerms`/`partitionTerms` 对已声明冲突有效 | 【实际运行已验证】 |
| 保护跨度（URL/路径/邮箱/版本号/CLI 参数/行内代码）+ 幂等 | **成立**：118 项回归覆盖 D4/A1/A3/A3b/A4、嵌套哨兵恢复、4000 fuzz 幂等（文档声明；测试套件均过） | 【实际运行已验证】【源码已验证】 |
| `learn-filter` 区分风格改写与术语 | **需要精确表述**：`learn-filter.test.mjs` 实际测“从会话历史中过滤注入/非本人文本”；风格与词库优先级在 `style-vs-glossary.test.mjs`；术语候选来自高频拉丁词 + 人工确认，不是运行期从编辑提取 | 【源码已验证】【实际运行已验证】 |
| 词表无第三方依赖、来源合规 | **成立**：`dependencies` 为空；拼音表 MIT 附全文，campplus Apache-2.0 不随 npm 包分发并附许可证/哈希说明 | 【源码已验证】 |

### 6.6 与当前 s2t-memory 逐项对比（状态机、保护、拒绝/抑制）

| 维度 | dsh-voice-personal | 当前 s2t-memory | 结论 |
|---|---|---|---|
| 学习触发 | 离线脚本扫描历史会话；用户词条手工添加（运行期不学编辑） | 每次终态 `learn` 请求事务处理 | s2t 有在线学习闭环与去重 |
| 候选生成 | 高频拉丁词 → `glossary.json` 候选，人工 `terms.mjs` 确认写入 `terms.json` | ASR 编辑 → 规则候选 → 人工 approve / shadow 票数 | s2t 有状态机、证据与可回滚；personal 更轻量 |
| 规则生效 | 精确匹配（fold 大小写/分隔符），先保护遮罩 | 精确匹配（**大小写敏感**），先跳过受保护上下文、ASCII 边界 | 语义不同：personal 放宽大小写折叠，s2t v1 要求 case-sensitive 精确规则，不应改变 |
| 保护跨度 | 统一 maskProtected 先于所有 pass（含嵌套哨兵恢复、fence 行列） | analyze 分类保护 + correct 逐 occurrence 保护；**但 `latin_normalization` 相邻分组绕过保护**（实测 `/tmp/harness.git` 可成 candidate） | personal 的“先遮罩再全部 pass”模式值得 s2t 修复借鉴 |
| 单字/短词 | 跨语种 ≥3 音节；拉丁 token ≤3 长度不允许模糊；无中文同音 | 单字素永不自动、≤1 字素不学；实验同音≥2 汉字且送审 | 两者都保守；s2t 覆盖中文同音候选但审核门槛高 |
| 误改防护（规范词冲突/自增长/重复 heard/同拼音键） | `checkTerms`/`partitionTerms` 在构造期强制，丢弃冲突 heard 形态并报告 | SQLite `UNIQUE(scope,source,target)`、active 同源唯一、conflict 需 `--confirm-conflict`、rejected/disabled 抑制；无“heard 等于另一 canonical”这类词形级检查（因 s2t 规则是 source→target 对称不区分 heard/canonical） | personal 的词形卫生/自增长/前缀警告与幂等 fuzz 测试值得借鉴到 analyzer 实验层/导入校验 |
| 拒绝/抑制 | 冲突 heard 丢弃并告警；用户可 remove 词条；无拒绝态 | reject 永久抑制重学、disable、paused、delete 允许重学、cleanup 30 天、active pending 状态机 | s2t 明显更完整 |
| 状态/版本/审计 | 无（文件 + `terms.json`） | rules revision/evidence/commit/export/import/stats | s2t 明显更强 |
| 隐私 | 用户词条与派生 style/glossary 在本机；可扫历史会话；无音频落盘；模型可选 | 0700/0600，DB 不存正文/音频，仅最小证据元数据；默认离线 | s2t 更严格；personal 的 style/glossary 也不含音频，但 `learn.mjs` 读完整会话历史 |
| 依赖/平台 | 纯 JS 零依赖，跨平台；声纹可选需模型/Electron | Rust + bundled SQLite，macOS/Linux CLI | 都离线；s2t 不引入模型更简洁 |
| 性能/幂等 | 单次线性扫描 + 正则；`correct(correct(x))===correct(x)` 有测试 | Rust 纯函数 + SQLite 事务；幂等通过单遍原文替换保证 | 两者设计良好；personal 幂等测试/遮罩架构值得参考 |

值得借鉴（personal）：

1. **保护跨度屏蔽统一前置 + 幂等性质测试**：先 mask 再所有重写 pass、恢复迭代到不动点，加 `correct(correct(x)) === correct(x)` 与 4,000 fuzz 测试；直接可修复 s2t `latin_normalization` 绕过保护的问题，并加入 golden/属性测试。【建议】【源码已验证】
2. **词形卫生与冲突拒绝**：导入/手动/学习候选时检测“源/目标折叠后与另一规则 canonical 冲突”、同一 target 多 source 声明冲突、自子串增长、前缀警告；s2t 的 `memory import` 校验和 `memory add` 可增加此类检查（保持 case-sensitive 语义，按规则显式定义折叠策略，不要静默改 v1 语义）。【建议】【源码已验证】
3. **跨语种整段拼音匹配作为实验特征**：对 `term_like`（CJK→Latin）可增加“目标与源整段拼音相符/至少覆盖完整音节”作为额外证据，减少“普通中文短语被改成英文术语”的误学；保留 s2t 的送审/禁止自动（尤其 `cjk_homophone` 永不自动）与多音字不猜策略。【建议】【源码已验证】【官方文档声明】
4. **风格画像与显式词库优先级**：s2t 目前无风格学习；若未来做显示层偏好统计，应采用 personal 的“置信阈值不表态/空画像原样返回/改动可审计”原则，并确保显式规则永远压过统计。【建议】【源码已验证】
5. **离线候选挖掘与人工确认**：若要挖掘高频词，借鉴 `learn.mjs` 的注入块剥离、路径/URL/版本非词表遮罩、超长消息过滤、候选仅写单独文件绝不自动生效、覆盖前备份与未知参数硬失败。【建议】【源码已验证】

不值得引入（personal）：

- 无调拼音同音改写（作者自身已证明碰撞面覆盖整个语言）；s2t 的 `cjk_homophone` 只应保持实验评估/送审，不能自动生效。【建议】【官方文档声明】
- 默认 `spacing='space'` 全局改写中英空格（实测会改变 `用Neovim打开` 这类原文排版），与 s2t 只替换批准范围、不加额外空格的不变量冲突。【建议】【实际运行已验证】
- 无状态词表原地覆盖（无 revision/证据/回滚），不能替代 s2t 的 SQLite 状态机；可抽其卫生检查但不改存储模型。【建议】
- 声纹模型（28MB ONNX + Electron/sherpa 依赖）与全局 provider 包装超出 s2t v1 范围。【建议】【源码已验证】
- 直接扫描用户完整会话历史文件并保留 `style.json.prev`：涉及全文语料，s2t 隐私模型不应持久化正文。【建议】

## 7. Yap 专门章节

### 7.1 元信息与机制

- 仓库 `AkuchiS/yap`（pyproject 主页 `yap-dictation/yap`），提交 `4b1626915de34320e8ad619d8d3a6e616b88b549`，MIT（`LICENSE` Copyright 2026 yap contributors），Python 包 `yap-dictation` 0.1.19，支持 macOS/Linux/Windows（本地 faster-whisper + 可选 cloud OpenAI 兼容）。【源码已验证】`LICENSE`、`pyproject.toml`
- 处理顺序：`engine.transcribe` → 可选 LLM cleanup（`cleanup.maybe_clean`，默认关，失败回退原文）→ `apply_replacements`（用户配置 `{heard: wanted}` 全词大小写不敏感）→ `normalize_case`（按 vocabulary 强制整词大小写）→ inject → 记录 `_last_injection`（并写 `config_dir/last_injection.txt` 供 CLI relearn）→ `VocabLearner.observe(text)`（自动词表）。【源码已验证】`yap/app.py:223-253`（[permalink](https://github.com/AkuchiS/yap/blob/4b1626915de34320e8ad619d8d3a6e616b88b549/yap/app.py#L223-L253)）、`yap/text.py:20-63`
- 本地词汇管理：`config.json` 的 `vocabulary`（人工词表）、`replacements`（人工替换）、`app_profiles`（按前台应用覆盖 vocabulary/replacements/cleanup/language）、`learning`（enabled、min_count=3、max_words=80）；CLI `yap vocab add/remove/list/fix/learned/forget`；`learned.json` 只存 auto-learned 词计数；`yap relearn` / 菜单 “Learn from my last correction” / 热键（默认 Cmd+Alt+L，可禁用）。【源码已验证】`yap/config.py:71-105,127-190`、`yap/cli.py:51-120`、`yap/app.py:88-150`

### 7.2 用户纠错学习：Clipboard Diff 与自动词表

- **Clipboard Diff（显式触发）**：`on_relearn` 取 `_last_injection` 与剪贴板当前文本（用户需先选中并复制修正文本），调用 `diff_corrections(old,new)`；fixes 写入 `config.replacements`，casings 追加到 `vocabulary`，保存 config、热更新 `self.cfg`、刷新 prompt，无需重启；无后台监听输入框。【源码已验证】`yap/app.py:88-119`、`yap/learn.py:39-80`（[permalink](https://github.com/AkuchiS/yap/blob/4b1626915de34320e8ad619d8d3a6e616b88b549/yap/learn.py#L39-L80)）
- `diff_corrections` 算法：`old/new` 先按空白 `split()` 成词，`SequenceMatcher` 在 `word.lower()` 序列上 get_opcodes（`autojunk=False`）：
  - `equal` 段内逐词比较原大小写，仅大小写不同 => 计入 `casings`（作为 vocabulary 大小写归一）；
  - `replace` 段：词数相等 => 逐词 1:1 词对 `fixes[old.lower()] = new`；词数不等但两侧各 ≤6 词（`_MAX_FIX_WORDS=6`）=> 整段短语音短语对 `fixes[heard.lower()] = wanted`（长度 ≤64，支持 3→1 如 `post grey sequel→PostgreSQL`）；
  - 纯插入/纯删除忽略；整句大改忽略。
  无相似度阈值、无保护跨度、无证据/审核、无回退检测；`on_remember` 直接把剪贴板文本（≤64 字、≤6 词）加入 vocabulary（无需 diff）。【源码已验证】`yap/learn.py:26-80`、`yap/app.py:120-140`
- **自动学习 `VocabLearner`**：只从转写最终文本提取正则 `[A-Za-z][A-Za-z0-9'_-]*` 的**拉丁** token：全大写缩写（NASA/GDPR）、含 CamelCase（JavaScript/GitHub）、句中首字母大写（非句首）的专名；过滤长度<2、停用词表（the/a/星期/月份/称谓等）、已在 manual vocabulary 中的词；每个词按原大小写精确计数，≥`min_count`（默认 3）晋升到 `learned.json`，按频次降序截断到 `max_words=80`；`observe` 返回新晋升词并重新生成 Whisper prompt（`build_prompt` 拼 “Glossary: A, B.” 作为 initial prompt bias）；`forget(word)` 删除所有大小写变体计数并刷新；没有中文候选、没有替换规则自动生成、没有确认步骤（但生效仅是 prompt bias，不是确定性替换）。【源码已验证】`yap/learn.py:84-176`、`yap/text.py:20-28`
- **替换/大小写应用边界**：`apply_replacements` 编译 `(?<!\w)heard(?!\w)` 忽略大小写替换；Python 正则 `\w` 包含 CJK，因此中文词/短语若前后紧挨任何汉字就不会被替换（实测 `请用牛维姆打开` 不会被 `用牛维姆打开→用Neovim打开` 替换；`githubgithub` 不会被 `github→GitHub` 替换）；`normalize_case` 用 `[A-Za-z][A-Za-z0-9'_-]*` 匹配英文词，按 vocabulary 中有意大小写的词（`w.lower() != w`）做整词大小写强制。无保护跨度：若手动 `vocab fix` 写入 URL/路径词也会被替换（但英文字母串边界和 `\w` 会挡一部分）。【源码已验证】`yap/text.py:31-63`；【实际运行已验证】`yap_cases.json`
- **实测**（`python3 tests/test_learn.py` 全部 6 项通过；输出 `yap_cases.json`）：
  - `post grey sequel→PostgreSQL` => fixes `{"post grey sequel":"PostgreSQL"}`；`the cube an eddies cluster→the Kubernetes cluster` => fixes `{"cube an eddies":"Kubernetes"}`；`jon→John`；大小写 `anthropic→Anthropic` 进 casings；整句重写忽略。
  - 中文 `用牛维姆打开→用Neovim打开` => fixes `{"用牛维姆打开":"用Neovim打开"}`（整句当作 1:1 词对，因为 `split()` 把无空格中文视为 1 个词）；`嗯那个我觉得可以→我觉得可以`、`打开文件→打开这个文件` 同理会保存整句替换；`用牛维姆打开github部署→用Neovim打开GitHub部署` 整句一个 pair。
  - 替换边界：`现在在吃饭` + `{在:再}` 不变；`请用牛维姆打开` + 整句 pair 不变；仅完全独立出现 `用牛维姆打开` 才会整串替换；`i love post grey sequel` 可替换为 `PostgreSQL`。
  - 自动候选 `extract_candidates("I use JavaScript and NASA daily. The GitHub is Great.")` => `["JavaScript","NASA","GitHub","Great"]`（`Great` 句中被视为专名，说明启发式宽松；无中文）。
- 遗忘/衰减/负反馈：仅 `yap vocab forget`（删计数，可再次学）；无时间衰减、无负反馈、无暂停/回退、无审核列表打印 `vocab learned`。

### 7.3 Yap 借鉴结论

值得借鉴：

1. **短语音短语替换学习**（词数不等的短 span，如 3→1 `post grey sequel→PostgreSQL`），s2t 当前对 `post grey sequel→PostgreSQL` 仅产生 `english_to_english`/`single_grapheme` skip；若扩展可将其作为显式实验类别（限制 ≤6 词/≤64 字符，需人工确认，避免中文整句误学）。【建议】【源码已验证 / 实际运行已验证】
2. **自动词表候选准则**：仅缩写/CamelCase/句中大写、停用词排除、句首大写跳过、最少出现次数、上限截断、人工词表优先、可 forget；适合作为 s2t 未来“术语候选挖掘”而非自动生效规则（配合 shadow 观察）。【建议】【源码已验证】
3. **CLI/配置极简本地管理**：`vocab add/fix/list/forget` 与按应用 profile 覆盖（`app_profiles`）对个人化词表有参考价值；s2t 现有 `memory add/edit/list` 已覆盖大部分，且状态更完整。【建议】

不值得引入：

- `split()` 为空白词的中文 relearn：会把整句作为替换对，且 `(?<!\w)` 对中文边界几乎全部失效；不适合中文/混合语料。【建议】【实际运行已验证】
- 立即把 relearn 结果写入 replacements 无审核、无证据、无冲突管理；s2t 需保留 pending 审核与 state machine。【建议】
- 无保护跨度、无回退检测、无统计/导出；s2t 已有更强能力。【建议】
- 依赖用户先复制→再按热键的剪贴板流程（可作为低侵入手动入口思路，但 s2t 与 S2T.nvim 的 `analyze/learn` 阶段协议更完整）。【建议】

## 8. ByeType 专门章节

### 8.1 元信息与架构

- 仓库 `devonmochi/byetype`，提交 `0f725cf36a31eca3fb0cc944a478241a66b673c7`，MIT（`LICENSE` Copyright 2025 devonmochi），Tauri v2 + React 19/TS + Rust 后端；平台 macOS/Windows，另有 iOS 快捷指令；AI 使用用户自己的 Gemini / DashScope / MiMo / OpenAI 兼容 Key。【源码已验证】`LICENSE`、`package.json`、`README.md`、`src-tauri/Cargo.toml`
- 转写与纠错不是“本地确定性 ASR + 规则替换”，而是**多模态 LLM 直接处理原始音频**并按 Markdown 提示词（`agent.md`、`vocabulary.md`、`rules.md`、`learning` 文档）输出；文本优化（分段/翻译等）由第二阶段 LLM 提示词完成；学习规则与词汇通过提示词注入转录调用。`src-tauri/src/ai/prompt.rs` 的 `build_transcribe_prompt` 组装 `<agent>`, `<vocabulary>`, `<rules>`, `<learning>` 四段文档。【源码已验证】`src-tauri/src/ai/prompt.rs:27-81`（[permalink](https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/ai/prompt.rs#L56-L81)）、`README.md`
- 许可证与来源：MIT；未发现第三方数据/词典声明；应用体积小依赖用户 API Key；本调研**未运行 Tauri 应用或 Rust 单元测试**（需完整 Tauri/SDK 构建与 API Key），仅源码分析。【未验证（运行）】

### 8.2 自动学习、用户修改对比与规则审核

- 触发方式：托盘菜单项 `auto_learning`（"自动学习"）→ `open_learning_review`（非后台自动学习）；`VoiceLearningManager.record_output` 在每次转写完成任务后保存最近一次最终展示文本（`latest_output`）。【源码已验证】`src-tauri/src/tray.rs:28,78-86`、`src-tauri/src/task/mod.rs:444`、`src-tauri/src/learning.rs:52-85,595-608`（[permalink](https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/learning.rs#L595-L623)）
- `open_learning_review`：读取 `latest_output`（原始展示文本）与系统剪贴板当前文本（用户需先复制修订文本，`arboard::Clipboard`），构造 `LearningDraft{original, corrected, generated:"", notice, generatedOnce:false}`，发送到 `learning` 窗口（三栏编辑器：原始输出 / 用户修订或新增要求 / 学习结果）；`build_review_draft` 只检查剪贴板是否为空并给提示；用户可在前两栏编辑、改自然语言指令（如“新增词汇：ByeType”），点“开始学习”调用 `regenerate_voice_learning`。【源码已验证】`src-tauri/src/learning.rs:595-623,643-659`、`src/views/learning/App.tsx`
- `generate_draft`（User 触发后的 LLM 对比，不是确定性 diff）：
  - `begin()` 用 `AtomicBool` 防止并发学习/生成；`corrected` 非空校验；读取配置的 `voice_learning.model_id`（默认 `builtin-gemini-3.8-flash`）并要求模型支持文本；从 `resolve_prompts_dir_pub` 加载当前 `rules.md`（transcriptionRules）与 `vocabulary.md`（vocabulary），读取 `data_dir/prompts/voice-learning.md`（autoLearning）作为已学内容；拼 JSON `{original, corrected, existingContent:{transcriptionRules, vocabulary, autoLearning}}`；读取可编辑的 `data_dir/prompts/voice-learning-prompt.md` 作为系统提示词；通过配置的 API/代理/重试调用 `ai::analyze_correction`。【源码已验证】`src-tauri/src/learning.rs:502-573`、`src-tauri/src/config/types.rs:208-224`
  - 默认学习提示词 `prompts/voice-learning-prompt.md` 要求模型：判断 corrected 是直接指令还是 original 的修改；从“专有词汇”和“转录规则”两方面提取；与 existingContent 按含义去重；只提取明确证明的内容；规则须最短（如「规则：项目智能→项目技能」「词汇：ByeType」）；不删除/不修改已有内容（`remove` 恒为空）；只返回 JSON `{"related":bool,"remove":[],"add":[]}`。`parse_analysis` 支持剥离 ```json fence 后 serde_json 解析；`build_generated_result` 把 `related=false` 或 `add=[]` 变成空生成内容 + 中文提示；“词汇：/规则：” 只是生成结果文本格式。【源码已验证】`src-tauri/prompts/voice-learning-prompt.md:1-24`、`src-tauri/src/learning.rs:232-243,575-593`
- 审核与写入：三栏窗口里只有右栏“学习结果”会录入系统；用户可编辑右栏/重新生成；点击应用调用 `apply_voice_learning_generated` → `apply_generated_text`：
  - 读 `voice-learning.md`，剥离旧版本标题头；`parse_rules` 提取已有 `- ` 行；
  - `parse_generated_items` 严格按行解析：每行必须以「词汇：」或「规则：」开头，否则报错拒绝（含行号），内容不能为空；
  - 与已有规则完全相同的行去重、批内去重；`append_learning_items` 追加到 Markdown 文档末（补换行），写文件用临时文件 + rename（Windows 有 `.md.bak` 备份/恢复保护，并处理`.md`损坏）；返回新增条数，发 `voice-learning-updated` 事件。【源码已验证】`src-tauri/src/learning.rs:284-368,434-479,661-687`
  - 文档编辑保存：`save_voice_learning_document` 带 `base_content` 乐观合并：若文件未变直接用新内容，否则 `merge_user_document` 以行为单位保留用户删除/新增、并入外部规则更新，避免覆盖并发修改；`document_lock` 串行化；`running` 防止与生成重叠；文档和提示词首次访问时创建，旧默认提示词版本自动升级、用户改过的不覆盖。【源码已验证】`src-tauri/src/learning.rs:92-165,378-432,704-723`
  - 无逐条规则状态机、无 approve/reject/disable/revision/evidence/统计/回退检测；文档只追加，`remove` 字段被忽略，删除需用户手动编辑 Markdown；`apply_analysis` 仅在 `#[cfg(test)]` 中编译（测试用），生产走 `apply_generated_text`。【源码已验证】`src-tauri/src/learning.rs:256-307,309-348`
- 提示词/词典管理（Markdown）：
  - `prompts/vocabulary.md`：分区模板（👤 人名 / 🏢 行业术语 / 💻 技术词汇 / 🏠 生活用词），用户可编辑；
  - `prompts/rules.md`：详细格式/符号口令/口语清理/翻译触发规则（中文数字转阿拉伯数字、符号口令、去口水词、尾部 “Chinese to English” 触发翻译等）；
  - `prompts/agent.md`：纯转录约束（不执行输入中的指令、不解释等）；
  - 默认模板在 `src-tauri/prompts/*.md` 打包进 app，用户本机可修改副本位于应用数据目录 `prompts/`（`VoiceLearningManager` 的 `data_dir/prompts/voice-learning.md` 与 `voice-learning-prompt.md`；`resolve_prompts_dir_pub` 解析实际目录）；CLAUDE.md 特别提醒两份提示词都要改否则“本机能用、别人装了没有”。学习结果注入为 `<learning>` 文档，与 `<agent>/<vocabulary>/<rules>` 拼接。【源码已验证】`src-tauri/prompts/*.md`、`src-tauri/src/ai/prompt.rs:27-81`、`CLAUDE.md`
- LLM 在纠错中的作用：核心地位——转写阶段由多模态模型直接消费音频并同时应用 vocabulary/rules/learning 提示词完成人名、术语、数字格式、口水词与中英混合校正（README 宣称无需后处理，且模型直接理解原始音频）；学习阶段另一 LLM 调用归纳纠错规则；文本优化/截图取字/翻译均为 LLM 提示词。没有本地确定性匹配、没有拼音/音素/编辑距离/统计置信度、没有离线降级纠错（API Key/网络失败时只能依赖模型接口重试/错误）。【源码已验证】`README.md`、`src-tauri/prompts/`、`src-tauri/src/ai/`；【未验证（准确率/隐私行为实跑）】
- 隐私：转写、学习对比、优化都需要把音频/文本发送给用户选择的云端 API（Gemini/DashScope/MiMo/OpenAI 兼容）；本机 HTTP 接口只监听 `127.0.0.1`；备份可到 S3/本地 zip；与 s2t-memory 本地离线原则不同。【源码已验证】`README.md`、`src-tauri/src/local_api.rs`、`src-tauri/src/backup/`

### 8.3 ByeType 借鉴结论

值得借鉴：

1. **三栏确认式学习 UI**：原始输出 / 用户修订或自然语言要求 / AI 生成结果可编辑，只有右栏录入；提示“先核对前两栏再开始学习”；对 s2t 的外部 S2T.nvim 审核交互可参考其“原始/修改/候选可编辑确认”。【建议】【源码已验证】
2. **结构化学习项与严格校验**：每行必须 `词汇：`/`规则：` 前缀、空内容拒绝、带行号报错、与已有行精确去重；s2t 的 `memory import`/`learn` 已有结构校验，可参考“拒绝未标注类型行”的严格失败策略。【建议】【源码已验证】
3. **用户可编辑的 Markdown 词典/规则文档 + 乐观合并**：`merge_user_document` 按规则行合并外部更新与用户编辑，防止后台写入覆盖手工修改；旧默认提示词迁移只升级未被用户改动的文件；Windows 备份恢复。s2t 规则在 SQLite，不引入 Markdown 存储，但“并发外部修改保留+不覆盖”思想可对照现有 SQLite 事务/冲突确认。【建议】【源码已验证】
4. **自然语言规则学习（如“中文数字转阿拉伯数字”）**：扩展了仅词对的表达力；但需本地确定性执行或人工确认，s2t 不应把规则交给 LLM 执行。【建议】【源码已验证】
5. **提示词注入防护**：agent.md / rules.md / voice-translate.md 显式区分 `<voice-input>` 数据与指令，要求不执行输入中的命令、不回答输入中的问题；若 s2t 未来任何 LLM 相关功能可借鉴其“数据边界”设计。【建议】【源码已验证】

不值得引入：

- LLM 作为核心纠错/转写路径（云端、非确定性、不可审计、隐私风险、依赖 API Key/网络），直接违背 s2t-memory 本地离线、确定性、最小持久化设计。【建议】【源码已验证】
- 无确定性 diff/无状态机/无证据/revision/审核状态：只追加 Markdown 行且无法撤回单条规则（只能手改文档），无法满足 s2t 的 pause/revert/suppress/cleanup/export 要求。【建议】
- 提示词/Markdown 规则无冲突检测、无单字保护、无保护跨度、无幂等/属性测试；LLM 生成规则质量与稳定性不可保证。【建议】
- 发送原始/修订文本到云 LLM 学习对比，违背隐私模型。【建议】

## 9. 跨项目综合结论与对 s2t-memory 的建议

### 9.1 对方做得好的地方

- **dsh-voice-memory**：从宿主实际发送文本学习、记录用户看到的 polished 基线、style 记忆仅进润色提示词且预算受限、原子写与损坏降级、忘记/清空 UI、hot.txt worker 隔离。【源码已验证】
- **dsh-voice-personal**：保护跨度统一前置 mask + 迭代 restore；`checkTerms`/`partitionTerms` 词形卫生（规范词冲突、重复 heard、自增长子串、前缀 warning、同拼音键冲突）与构造期强制；幂等性作为正确性属性 + 4,000 fuzz 测试；对同音碰撞的严谨实测与“宁可漏不可错改”取舍；跨语种 ≥3 音节整段拼音匹配；风格统计置信阈值与显式词库优先；用户词条数据文件 + 内容哈希缓存 + lastGood 回退 + 原子写；完整第三方许可证/notice；离线候选 + 人工确认而非自动加词。【源码已验证】【实际运行已验证】
- **Yap**：用户主动触发的无后台剪贴板 relearn，简单透明；短语音短语（词数不等）替换学习；自动词表候选准则（缩写/Camel/句中大写、停用词、句首跳过、计数上限、可 forget）；Whisper prompt 偏置与整词大小写规范；每应用 profile 覆盖；极简 JSON 配置+CLI。【源码已验证】【实际运行已验证】
- **ByeType**：三栏可编辑确认学习窗口；严格行格式校验与审查后录入；用户可编辑 Markdown 词典/规则/提示词并带并发合并、旧默认迁移、Windows 备份恢复；提示词注入防护与纯转录约束；多模态模型直读音频（若可接受云端 AI 的路线）。【源码已验证】

### 9.2 s2t-memory 已具备且应保持的能力

- 字素 Myers 无损双向重建 + UTF-8 字节范围 + 输入上限；`analyze` 无 DB/无副作用；`correct` 只读 active 快照、fail-open、单遍不回递归、精确大小写匹配、完整 ASCII 标识符边界、受保护上下文跳过、单字素永不应用、确定性排序与 applied 范围返回；`learn` 单 IMMEDIATE 事务、代次/时间窗/去重、仅 asr 阶段学习、overturned 保守跳过、rejected/disabled 抑制、精确 revert 暂停当前 revision 且不建反向、清理；schema 2 shadow/auto 的类别阈值、目标资格、观察投票/天数、竞争、策略版本确认、自动降级；0700/0600 权限、导出/导入、错误码不回显正文。【源码已验证】【实际运行已验证】

### 9.3 共同问题

- **中文语义边界缺失**：所有项目都不同程度依赖空白/字符启发式；s2t 虽保护单字，但中文多字替换和拉丁词在中文内的匹配仍可能误学/误用（如 `api接口` 命中、中文多字 source 无分词边界）；dsh-voice-personal 用“整段全拼音 + ≥3 音节 + 人工确认 + S1”试图规避；任何自动学习都难以从单次编辑区分“用户改写”与“ASR 纠错”。【源码已验证 / 实际运行已验证】
- **英语非规范化纠错能力**：s2t 会跳过所有 `english_to_english`（如 `post grey sequel→PostgreSQL`、`deep sick→DeepSeek` 短句），而 dsh/Yap 会学但带来误学风险；需要在“遗漏术语拼写错误”与“误学普通改写”间设计人工审核/实验类别，不可直接放开。【源码已验证 / 实际运行已验证】
- **误纠正保护不完整**：s2t 的 latin 分组保护绕过（`/tmp/harness.git` 实测成候选）；dsh-voice-memory 无保护跨度且链式替换；Veery 无边界；Yap 中文 relearn 整句替换；ByeType 依赖 LLM 语义。应把“保护跨度先于所有 pass”与幂等性属性测试作为硬约束（personal 的 maskProtected 模式最完整）。【源码已验证 / 实际运行已验证】
- **自动学习门槛与审核**：dsh（无审核）、Veery（3 次自动）、Yap（立即写入/3 次自动 bias）、ByeType（用户确认）各有取舍；s2t 的 legacy 人工 approve + shadow 票数/天数 + auto 显式确认版本是当前最严谨的模型，应保留。【源码已验证】
- **ping 音表/同音风险**：personal 的碰撞报告与移除决定是对 s2t 实验层 `cjk_homophone` 的重要警示：无调同音 2 字碰撞率极高、L=4 仍有真实规范词对撞；s2t 已“禁止自动、3 票送审”，仍应补充语料碰撞评估/逐词条 S1 检查，不可放开自动。【官方文档声明】【建议】

### 9.4 值得借鉴的算法/机制（按优先级，给 s2t-memory）

1. **修复保护绕过**：在 `learning.rs` 的 Latin 规范化相邻分组产出 candidate 前，对合并后的 `before_range/after_range`（及 token/line 上下文）执行与 `classify_change` 相同的受保护检查；或采用 dsh-voice-personal 的“保护跨度先 mask 再所有 pass”架构；加 `/tmp/harness.git`、`https://…`、`--flag`、version 等回归测试。并加 `correct(correct(x))` 类型幂等/不递归测试（s2t 单遍已保证，但可加 property）。【建议】【源码已验证 / 实际运行已验证】
2. **词条卫生检查**：为 `memory add/edit/import` 和候选进入 `pending` 前增加（保持 case-sensitive 协议语义，检查大小写折叠后的冲突需要明确新字段/错误码，不改变 v1 行为）：同一 source 多 target 冲突报告（已有 active 冲突需确认，可扩展到任意状态/同批 import）、target/source 自包含导致替换增长的拒绝、短前缀/子串风险 warning、大小写折叠后相同拼写不同规则提示。【建议】【源码已验证】
3. **实验层增加跨语种拼音完整性/音节下限**：对 `term_like`（CJK→Latin）的 `cjk_homophone`/特征提取补充“源汉字整段拼音可完整匹配目标读法（或目标至少含 ≥3 音节对应）”作为额外证据与审核排序；保留多音字 unknown 不猜、保持人工送审；参考 personal 的 S1 判据理念做离线评估（用现有 `observations`/`explain` 统计，不引入外部语料）。【建议】【源码已验证 / 官方文档声明】
4. **短语音短语纠错作为实验类别（谨慎）**：Yap 的 1:1 / ≤6 词短 span 短语替换方向可作为 shadow 观察/`latin_near` 之外的新实验类别（例如受控 English phrase normalization），但必须保持人工审核/目标资格/保护抽查，且不得自动 active；先做离线评估与 golden 用例。【建议】【源码已验证 / 实际运行已验证】
5. **自动词表候选挖掘（若需要）**：Yap 的缩写/CamelCase/句中大写 + 停用词/句首排除 + `min_count`/`max_words` + 可 forget + 人工词表优先；或 personal 的离线会话过滤（注入块剥离、路径/版本遮罩、超长过滤、仅生成候选文件不自动生效、备份与未知参数硬失败）；可作为未来辅助功能，但注意隐私（不要保存/上传正文，最好只存最小词形与计数并需用户确认）。【建议】【源码已验证】
6. **风格/显示偏好学习（非当前范围）**：若未来需要学习用户空格/大小写/填充词习惯，采用 personal 的统计画像（置信阈值→null 不表态、空/坏 profile 原样返回、改动逐条 changes、显式规则优先于统计投票）与 dsh-voice-memory 的有界提示预算；不要默认强制加空格或删口水词（personal 默认 spacing='space' 实测会改动原文排版，Yap/Dsh 也各有取舍）。【建议】【源码已验证 / 实际运行已验证】
7. **手动管理体验**：dsh-voice-memory 的设置面板逐条忘记/清空、Yap 的 `vocab add/fix/list/forget`、personal `terms.mjs check/candidates/apply`、ByeType 三栏确认与规则行严格校验，均可映射到 s2t 现有 `memory review/approve/reject/disable/delete/clear/explain/observations` 的外部适配器提示与文档中；s2t CLI 不需要新增存储层，只需保持协议稳定。【建议】

### 9.5 不值得引入的设计（汇总）

- Veery：空白 token 模糊匹配、元音骨架“phonetic”、无审核自动晋升、无保护跨度、音频/全文历史归档、macOS 专用外壳与全局键盘重建编辑。【实际运行已验证】【源码已验证】
- dsh-voice-memory：token LCS 相似度门槛（短跨语种/英文失败）、全串 regex replace 与无中文边界单字应用、链式规则相互抵消、style→asr 片段启发式误学、examples 全文落盘、无审核自动生效、hot.txt 默认非隔离外的任意用户正则（若做需保持 worker 隔离与限额）。【实际运行已验证】【源码已验证】
- dsh-voice-personal：无调中文同音改写、默认全局中英空格改写、仅词表无状态机/证据、扫描完整会话历史与 `style.json.prev`、声纹模型/Electron 依赖、把“冲突检查”当成万能保护（规范词未声明时仍可误改，如 cloud→Claude 空词库）。【实际运行已验证】【源码已验证】
- Yap：空白 split 的中文 relearn（整句替换对）、立即写 replacements 无审核/无证据、无保护跨度、无回退检测、自动词表实时改 prompt 无确认（仅 bias）。【实际运行已验证】【源码已验证】
- ByeType：云端 LLM 作为核心转写/纠错/学习路径、发送音频/文本到外部 API、无确定性 diff/状态机/证据/revision、仅追加 Markdown 无逐条撤回与冲突检测、无保护跨度/幂等测试。【源码已验证】

### 9.6 未解决项

- Veery：`zhconv` 正常安装环境未复测（隔离 venv 构建失败，5 个 Han 归一测试失败）；STT 端到端、pynput 手动编辑重建路径因 macOS GUI 权限未实跑；仓库活跃度因浅克隆无法判断；`<1ms` 只测单例句平均 0.127ms 的局部函数，不等同端到端。【未验证】
- dsh-voice-personal：`collision.mjs` 需真实 `~/.dsh/sessions` 语料，本次无该语料，160,454/歧义率等数字仅引用文档与报告，未独立复现；`npm test` 的 voiceprint 可选模块有 1 项 Buffer view 测试失败（不影响纠错层）；真模型声纹端到端未验证；其 0.5 节所述“learn-filter 区分风格 vs 术语”实际测试分别是 learn-filter（注入过滤）与 style-vs-glossary（优先级），术语候选并非运行期从编辑学习。【实际运行已验证 / 未验证】
- Yap：仅运行纯 Python relearn diff 测试与自定义用例；未运行完整应用/STT/剪贴板热键；ByeType 未运行 Tauri/Rust 测试与真实 LLM 调用（仅源码验证）。【未验证】
- s2t-memory：保护绕过（latin 分组 `harness.git` 成为 candidate）是本次发现的真实行为，修复方案尚未实施（禁止修改业务代码，仅记录）；`correct` 对 `api接口` 的中文相邻替换在协议语义内但值得产品层知晓；未跑 1000 active rules 性能基准。【源码已验证 / 实际运行已验证 / 未修复】

## 10. 固定 permalink 索引（关键源码位置）

**dsh-voice-memory @ `4c887262e0a4a9dc7bdd9385278bac9d20641b9a`**

- 常量/配置：https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/memory.js#L24-L31
- 分词与 LCS diff：https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/memory.js#L169-L251
- similarity / mergeCorrection / learnFromMessages：https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/memory.js#L253-L336
- replacementPattern / applyMemory / buildPolishMemory：https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/memory.js#L342-L385
- forget/clear：https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/memory.js#L403-L424
- 插件调用顺序与 pre-step：https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/index.js#L335-L372、#L499-L505、#L542
- hot.txt 解析/应用：https://github.com/woxiangjieyan/dsh-voice-memory/blob/4c887262e0a4a9dc7bdd9385278bac9d20641b9a/lib/host-utils.js#L314-L495

**dsh-voice-personal @ `ebadceb7e3f732922dc8b15b200d04bbc2584081`**

- 保护跨度与恢复：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/correct/index.js#L56-L115
- 索引构建/跨语种匹配：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/correct/index.js#L118-L154、#L254-L285
- 拉丁短语/拉丁 token/间距/tidy：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/correct/index.js#L165-L245、#L292-L329
- checkTerms / partitionTerms / createCorrector：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/correct/index.js#L410-L644
- 词库/guards：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/correct/glossary.js#L42-L112
- 用户词条 loader/merge：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/correct/user-terms.js#L68-L221
- 风格画像：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/lib/style/index.js#L57-L88、#L168-L197、#L463-L509、#L719-L739
- 离线学习过滤与候选：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/scripts/learn.mjs#L147-L194、#L314-L327
- 第三方声明：https://github.com/y16689540962-cloud/dsh-voice-personal/blob/ebadceb7e3f732922dc8b15b200d04bbc2584081/THIRD-PARTY-NOTICES.md

**Yap @ `4b1626915de34320e8ad619d8d3a6e616b88b549`**

- diff_corrections 与 VocabLearner：https://github.com/AkuchiS/yap/blob/4b1626915de34320e8ad619d8d3a6e616b88b549/yap/learn.py#L26-L176
- text.py 替换与大小写：https://github.com/AkuchiS/yap/blob/4b1626915de34320e8ad619d8d3a6e616b88b549/yap/text.py#L20-L63
- 用户触发 relearn/remember：https://github.com/AkuchiS/yap/blob/4b1626915de34320e8ad619d8d3a6e616b88b549/yap/app.py#L88-L140
- 转写后管线：https://github.com/AkuchiS/yap/blob/4b1626915de34320e8ad619d8d3a6e616b88b549/yap/app.py#L223-L253

**ByeType @ `0f725cf36a31eca3fb0cc944a478241a66b673c7`**

- VoiceLearningManager/record_output：https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/learning.rs#L52-L85
- parse_analysis / apply_generated_text / parse_generated_items：https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/learning.rs#L232-L368
- merge_user_document / write/backup：https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/learning.rs#L414-L479
- build_learning_input / generate_draft / build_generated_result：https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/learning.rs#L502-L593
- open_learning_review / build_review_draft / apply_voice_learning_generated：https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/learning.rs#L595-L687
- 转录提示词组装：https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/ai/prompt.rs#L27-L81
- 学习提示词模板：https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/prompts/voice-learning-prompt.md#L1-L24
- 托盘入口/记录输出：https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/tray.rs#L78-L86、https://github.com/devonmochi/byetype/blob/0f725cf36a31eca3fb0cc944a478241a66b673c7/src-tauri/src/task/mod.rs#L444

**s2t-memory @ `bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb`**

- 分类与保护顺序：https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-core/src/learning.rs#L499-L589
- Latin 规范化分组（绕过保护的位置）：https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-core/src/learning.rs#L78-L126
- applied 回退/暂停：https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-core/src/learning.rs#L228-L380
- correct：https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-core/src/matching.rs#L37-L146
- 实验特征/阈值：https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-core/src/features.rs#L10-L96、https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-core/src/policy.rs#L57-L84
- learn 事务：https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-storage/src/repository.rs#L822-L1060
- schema：https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-storage/migrations/0001_init.sql、https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/crates/memory-storage/migrations/0002_learning.sql
- 协议：https://github.com/pittcat/s2t-memory/blob/bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb/docs/protocol-v1.md
