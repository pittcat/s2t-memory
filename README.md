# s2t-memory

从 S2T.nvim 每次终态人工编辑的文本差异中学习个人术语记忆的本地 Rust CLI。默认本地、离线、无网络、无后台服务；`observe`/`active` 模式由 S2T.nvim 适配层按需调用。生产纠正只应用精确规则，不自动运行模糊推断。

支持平台：macOS、Linux。不提供 Windows 支持。

## 组成

| 路径 | 职责 |
|---|---|
| `crates/memory-core` | 纯函数：UTF-8 字素映射、Myers diff、无损重建、保护区间、完整词对提取、实验特征（英文近形、内置保守无声调音节表与 Wilson 类别评估）、规则匹配与范围追踪 |
| `crates/memory-storage` | SQLite（bundled）schema 6 与迁移、单事务 learn、反馈归因、观察/影子评估/类别资格/自动晋升、审核状态机、去重、隐私清理、导出导入与热词导出 |
| `crates/memory-cli` | 二进制 `s2t-memory`；stdin/stdout 单 JSON 协议、诊断/策略/热词与审核命令、按需打开数据库 |
| `experiments/memory-suggest/` | **独立实验工具**：本地词典包生命周期、只读个人快照适配、格式/受限编辑/音近建议与 `replay` 入口；建议无 `applied`，生产工作区不依赖它 |
| `experiments/memory-nlp/` | **独立 NLP 对照实验**：Diff 对齐/轻量最长匹配/精简与完整 Jieba A–E 变体、个人混淆/语境建议与 `replay` 评估；独立 workspace，不进入生产构建 |
| `testdata/golden/` | 合成金样（无真实语音正文） |
| `testdata/learning/` | 合成学习序列、反馈夹具与可重放 mock 数据集/校验清单 |
| `testdata/nlp/` | 轻量 NLP 对照实验的固定种子合成数据集与清单 |
| `skills/s2t-memory-analyze/` | 项目级分析 Skill（默认只读；两阶段明确确认后可批准 pending 规则或将 ready 观察写成 active 规则）、报告模板与行为评测案例（schema 6、反馈、资格与审核边界） |
| `skills/s2t-memory-setup/` | 安装/升级/验证 Skill：二进制、三个 skill 的全局复制、schema 6 安全升级、热词导出与实验工具隔离 |
| `skills/s2t-memory-dictionary/` | 按需词典 Skill：领域/项目草稿生成、私有基线增量刷新、预览令牌与授权导出边界 |
| `testdata/dictionary/` | 冻结合成词典正/负例与合成项目，用于验收与性能/隐私自检 |
| `docs/reports/memory-mock-evaluation.md` | 固定种子 mock 数据上的教学、策略、推断和纠正对照报告 |
| `docs/reports/lightweight-nlp.md` | 轻量 NLP 实验的逐项结果、选型结论与低配资源报告 |
| `docs/` | 协议、基线、依赖、运维、研究结论与回滚说明 |

## 构建与运行

固定工具链见 `rust-toolchain.toml`（`1.100.1`），最低支持 Rust `1.89`（由锁定的 `rusqlite 0.44` 等依赖决定）。

Agent 安装/升级帮助：

```bash
s2t-memory --help          # 顶层帮助包含二进制/三个 skill 安装与配置快速步骤
s2t-memory help setup      # setup 子命令详细说明
s2t-memory setup           # 输出机器可读安装/升级/技能复制/配置/数据库安全步骤
```

安装到用户目录并安装三个项目 skill（不触碰默认数据目录；支持全局与项目级）：

```bash
cargo build --release --locked -p memory-cli --bin s2t-memory
install -d ~/.local/bin
install -m 0755 target/release/s2t-memory ~/.local/bin/s2t-memory
s2t-memory install-skills --scope global
# 或项目级：s2t-memory install-skills --scope project --project-dir <PROJECT>
# 源目录顺序：--skills-dir > S2T_MEMORY_SKILLS_DIR > ./skills > <二进制目录>/skills
s2t-memory --version
```

```bash
cargo build --release --locked -p memory-cli --bin s2t-memory
./target/release/s2t-memory --version
# 0.1.0 (protocol 1, schema 6)

printf '%s\n' '{"v":1,"before":"用牛维姆。","after":"用Neovim。","applied":[]}' |
  ./target/release/s2t-memory analyze
```

`analyze` 永远不打开数据库，可在不可写目录运行：

```json
{
  "v": 1,
  "raw_changes": [
    {"before_bytes":[3,12],"after_bytes":[3,9],"from":"牛维姆","to":"Neovim"}
  ],
  "decisions": [
    {"change_ids":[0],"kind":"candidate","from":"牛维姆","to":"Neovim","reason":"term_like"}
  ]
}
```

## 本地记忆使用流程

```bash
BIN=./target/release/s2t-memory
DIR="$HOME/Library/Application Support/s2t-memory"   # macOS；Linux 见 docs/operations.md

# 1. 初始化私有目录（0700）与数据库（0600）；重复 init 保持 db_generation
$BIN --data-dir "$DIR" memory init

# 2. 终态成功后由适配层提交一次 learn（自动读取 v/db_generation/events）
printf '%s\n' '{"v":1,"event_id":"e-01","created_at":"2026-12-20T02:00:00Z","utterance_id":"u-01","db_generation":"<init 返回值>","segments":[{"stage":"asr","before":"用牛维姆。","after":"用Neovim。","applied":[]}]}' |
  $BIN --data-dir "$DIR" learn

# 3. 审核；首次候选只进入 pending
$BIN --data-dir "$DIR" memory review
$BIN --data-dir "$DIR" memory review --group-by-term          # 显式按术语查看，含词形与风险理由
$BIN --data-dir "$DIR" memory approve <rule-id> --expected-revision 1

# 4. 下次由 S2T.nvim 在确认窗前读取 active 规则（只读）
printf '%s\n' '{"v":1,"text":"用牛维姆打开"}' |
  $BIN --data-dir "$DIR" correct

# 5. 仅导出已人工确认的 active 目标词，供 ASR 热词使用（文本文件，0600）
$BIN --data-dir "$DIR" memory export-hotwords --output "$DIR/hotwords.txt"
```

- `correct` 只读 `active`；DB 未初始化/损坏/schema 1 或 2 旧库未显式迁移/版本更高时返回原文与 `not_ready:true`，退出码仍为 0，原流程不中断。
- 单个汉字、英文标识符子串以及路径、URL、命令、参数、密钥、代码/邮箱样式片段不会被替换或学习；保护在候选分组之前计算，同句其他普通文字仍可处理。
- `learn` 从完整词对提取候选；无法唯一界定边界时跳过，回放有额外命中时只送审不自动晋升；精确改回当前 `active` revision 时立即暂停并写入 `reverted` 反馈，不创建反向规则。
- `memory review --group-by-term` 显式展示分组词形与风险，不批准/不修改规则；它属于管理命令并可能打开写库路径（迁移/清理），日常只读分析请使用 `stats`/`evaluate`/`explain`。`memory approve-batch` 需要 stdin 提交所选 ID 与 `expected_revision`，任一项过期/冲突整批回滚。`s2t-memory-analyze` 的规则形成流程只在用户明确请求且再次点选候选后调用 `approve-batch`/`approve`/`add`，展示候选阶段不写规则。
- 详细协议见 `docs/protocol-v1.md`；安装、迁移、清空与回滚见 `docs/operations.md`。

## 规则匹配模式（schema 6）

- 规则新增 `match_mode`：`exact`（默认，沿用既有精确匹配）、`case_insensitive`（仅 ASCII 大小写可变）、`normalized`（ASCII 大小写、白名单全角英数/空格/连字符、0–4 个横向空白或一个短横线（两侧各 0–1 空白）的词间连接）。来源校验拒绝首尾分隔符、空词段、双连字符、下划线/斜杠等不支持写法。
- 老库迁移后全部保持 `exact`，不改变 revision、状态、证据、时间或激活关系；两字符及以下纯英文来源默认只推荐 `exact` 并提示风险，手动放宽必须先预览并携带绑定 `preview_token`。
- 预览/管理：`memory preview --source S --target T --match-mode M [--text TEXT]`（只读，未传文本时标记 `simulated:true`）、`memory mode-preview --ids ... [--samples FILE.jsonl] [--to-mode M]`（只读清单含代次/版本/冲突/令牌）、`memory mode-apply --manifest FILE`（单事务校验并返回 `reverse_manifest`）。`review --group-by-term`、`list` 展示模式与推荐；`add/edit/approve/approve-batch/confirm` 支持 `--match-mode`/JSON `match_mode`。
- 冲突语义：同区间按 exact > case_insensitive > normalized 取最高层；同层同目标合并，同层异目标保留原文并记 `ambiguous`；不同区间按层优先、层内起点靠前/同起点较长优先，被 exact 压制的宽松候选在预览诊断中标记 `shadowed_by_exact` 与获胜规则 ID。保护区与标识符/全角邻接边界始终优先。
- 撤销/反馈按整段模式匹配校验实际变体（如 `OPEN-CODE`）；证据归因仍到原规则与 revision，不创建大小写别名；聚合仍按原规则。
- 逐条确认首字母拆分（可选、默认不开启）：对已确认生效的个人连写规则（如 `Cmax -> DemoTerm`），`analyze`/`learn` 在增强开启且 `learning_guard` 开启时返回只读 `split_suggestions`（`analyze` 仅词形与字节范围线索，`learn` 才关联具体规则 ID/版本；关联编辑不再重复进入普通候选/正票/自动晋升）。只有用户显式确认后才用 `memory split-preview --id <ID>`（只读，发 `preview_token`）+ `memory split-apply --id <ID> --expected-revision N --preview-token T` 将规则改为来源 `"C max"`、`match_mode:"normalized"`。确认后连写/分写/短横线/全角/大小写变体均可命中并保留原 `applied.from` 与字节范围，普通词组边界（`C maximum` 等）不受影响；冲突或受抑制映射禁止提交。恢复用提交返回的 `reverse` 走 `memory split-preview --restore` + 确认的 `memory split-apply --restore`，以更高 revision 恢复原设置。
- 合成评测：`testdata/match-mode/`（固定种子 `20261222`，10,000 句、200 族、固定矩阵、200 反馈序列、30 存储场景）由 `scripts/generate_match_mode.py` 生成；`scripts/replay_match_mode.py`、`scripts/test_replay_match_mode.py`、`scripts/test_match_mode_e2e.py` 与 `scripts/bench_match_mode.py` 提供回放/注入自检/端到端/性能验收。报告见 `docs/reports/match-mode-evaluation.md`。

```bash
BIN=./target/release/s2t-memory
DIR=/path/to/isolated/data
$BIN --data-dir "$DIR" memory init
$BIN --data-dir "$DIR" memory add --source "Open Code" --target Opencode --match-mode normalized
# 只读预览（传 --text 显示真实命中/跳过原因；省略 --text 会标记 simulated）
$BIN --data-dir "$DIR" memory preview --source "Open Code" --target Opencode \
  --match-mode normalized --text "我用OPEN-CODE写"
# 短词放宽（<=2 个 ASCII 字母）先预览取得 preview_token 再写入
$BIN --data-dir "$DIR" memory preview --source go --target Go --match-mode case_insensitive --text "please go"
$BIN --data-dir "$DIR" memory add --source go --target Go --match-mode case_insensitive --preview-token <TOKEN>
# 批量模式变更：只读清单 -> 显式勾选条目事务应用 -> 反向清单回滚
$BIN --data-dir "$DIR" memory mode-preview --ids <RULE_ID> --samples samples.jsonl --output manifest.json
$BIN --data-dir "$DIR" memory mode-apply --manifest manifest.json
```

## 自适应学习、反馈与类别资格（schema 6 / dynamic-v2）

新库与升级库默认仍是 `legacy`（一次候选送审流程）。切到 `shadow` 后，`learn` 从安全终态 ASR 人工编辑累计独立录音票数、出现次数和反馈，并对固定 1/2/3 次、`dynamic-v1` 与当前 `dynamic-v2` 逐事件预测；不会改变展示文本或已有规则。

```bash
BIN=./target/release/s2t-memory
DIR=/path/to/isolated/data
$BIN --data-dir "$DIR" memory init
$BIN --data-dir "$DIR" memory policy --mode shadow

# 日常 learn 后只读查看（只读命令不会创建或迁移数据库）
$BIN --data-dir "$DIR" stats
$BIN --data-dir "$DIR" evaluate
$BIN --data-dir "$DIR" observations list            # 默认隐藏词形
$BIN --data-dir "$DIR" observations list --show-words
$BIN --data-dir "$DIR" explain --source Cmax        # 仅显式定向查询返回词形

# 只有当 dynamic-v2 报告存在合格类别后，显式确认版本才可启用 auto
$BIN --data-dir "$DIR" memory policy --mode auto --confirm-version dynamic-v2
$BIN --data-dir "$DIR" memory policy --mode shadow   # 关闭 auto，匹配自动归属退回 pending
```

- 反馈来自 `learn` 中校验通过且去重的 `applied` 引用，分为 `kept`（原样保留）、`reverted`（唯一精确改回）、`competing`（改成第三词）、`unknown`；保留只展示，不增加人工票。自动规则遇明确竞争暂停，人工规则保留并提示冲突；删除/clear 级联清理反馈。
- `stats`/`evaluate` 同时报告一致、冲突、未知、排除（applied/protected/overturned）、覆盖率、显式负反馈率，以及双侧 95% Wilson 区间。类别资格要求可判定数 `n >= 20`、一致率 Wilson 下界 `>= 0.80`、未知率 `<= 0.50`；不足时列出 blockers。
- `memory policy --mode auto --confirm-version dynamic-v2` 要求同版本报告至少一个合格类别，且用户在类型确认后再明确执行；每次晋升重新检查本类词对条件。`case_separator` 自动需 2 票且 1 天，`term_like` 需 3 票且 2 天，`latin_near` 需 3 票且 2 天并满足目标特征/确认，`cjk_homophone` 始终人工。观察模式不改展示文本，但 auto 仍可能更新存储规则。
- 策略版本变化会使旧自动 active 退回 pending 并把模式退出到 `shadow`；人工确认规则保留。每个拒绝晋升原因可通过 `explain`/`evaluate` 查询。
- 可在新会话直接使用项目内 `s2t-memory-analyze` Skill（默认只读 CLI、默认隐藏词形、不直接访问 SQLite）回答“最近学得怎么样”“为什么 Tmax 没学会”“为什么还不能开 auto”；生成模拟案例只输出虚构草稿。用户明确要求“整理候选规则/形成规则”时，Skill 先展示候选清单，只有后续明确点选并确认后才通过 `approve-batch`/`approve`/`add` 写入选中的规则，高风险项需单独确认，不自动改策略。

## 独立实验工具：建议与词典包（不改变生产纠正）

`experiments/memory-suggest` 是独立 Cargo 工作区，不在生产 `Cargo.toml` 依赖中，也没有生产 CLI 命令调用它。它读取本地 JSON 词典包和可选只读个人快照，返回最多 3 个带 UTF-8 范围、来源、理由的**建议**或显式弃答；不写数据库、不自动应用，确认候选仍走生产 `memory add`/`review`/`approve`。

```bash
cargo build --release --locked --manifest-path experiments/memory-suggest/Cargo.toml
SUG=experiments/memory-suggest/target/release/memory-suggest
ROOT=/path/to/isolated/packs
$SUG --packs-dir "$ROOT" packs install --pack /path/to/local-pack.json
$SUG --packs-dir "$ROOT" packs list
printf '%s\n' '{"v":1,"text":"用牛维姆打开"}' | \
  $SUG --packs-dir "$ROOT" suggest --data-dir /path/to/isolated/data
$SUG --packs-dir "$ROOT" packs disable synthetic-mock-lexicon
$SUG --packs-dir "$ROOT" packs remove synthetic-mock-lexicon
```

- 词典包格式包含名称、版本、来源、许可、术语、别名与保护短语；安装先在独立目录全量验证再原子切换，目录权限 `0700`、文件 `0600`，拒绝越界路径/符号链接，失败不输出条目正文。
- 个人快照只读提取确认别名、目标、禁用/拒绝词对与暂停来源；不可读快照时拒绝建议以免跳过否决。已有 active 范围由精确引擎独占；保护区间、保护短语、普通词/歧义词无上下文时弃答。
- `replay` 入口只读取合成输入文件并在临时目录生成汇总。生产 `correct` 永不包含实验结果或依赖。
- 实验评估方法、逐通道结果、mock 校验值与失败 ID 见 `docs/reports/memory-mock-evaluation.md`。

## 术语建议、自动规则保护与原子确认

生产 CLI `s2t-memory` 内置轻量中文 NLP 增强（`crates/memory-cli/src/nlp/`，字素对齐/轻量最长匹配/个人混淆与语境排序；词表 `crates/memory-cli/resources/lexicon.json` 嵌入二进制，大小 22,193 字节，自撰合成词频并由 `scripts/generate_nlp.py` 生成，无第三方词典依赖）。无需额外二进制或资源安装；可用 `--resources-dir <DIR>` 或 `S2T_MEMORY_RESOURCES_DIR` 临时覆盖词表目录（缺失时回退精确路径并报告 `enhancement:"unavailable"`）。

`analyze`/`correct`/`learn` 请求可带可选 `mode`（缺省 `suggest`）：

- `off`：不加载词典，保持精确/核心路径；
- `suggest`：`correct` 在单次只读快照上返回独立 `suggestions`（UTF-8 半开字节范围、目标、匹配词形、理由、分值），不修改 `text`/`applied`；`learn` 返回独立 `enhanced_candidates` 待确认建议，不自动写库；
- `protect`：仅对当前 revision 明确自动生效的 active 规则过滤高风险短词命中并重算偏移，人工规则仅给 `warnings`、输出不变。

可选术语建议增强的正式发布组合为 `unicode,pinyin,spelling`，已作为默认 Cargo features 编译进默认构建；运行时仍通过 `correct --enhance <LIST>` 显式开启，省略或空列表保持基线建议：

- `unicode`：NFC 等价字符 + 受控全半角 ASCII 字母数字宽度折叠（拒绝全句 NFKC，圈号/标点不折叠）；
- `pinyin`：基于 `pinyin` 多音枚举的等长汉语音节比较，区分带调一致、仅声调差与受限 z/zh、c/ch、s/sh 近音（近音需强目标语境，多音/未知不猜首字读音）；
- `spelling`：完整 ASCII 标识符（≥5 字符、长度差 ≤2、Levenshtein 距离 ≤2、最低相似度 0.65）找回技术术语；嵌套标识符拒绝；
- `index`：Aho-Corasick 已知词排除区扫描实验项，因整进程 P95 未达到 ≥10% 收益不进入正式构建。

```bash
# 默认构建（已编译正式增强 unicode,pinyin,spelling；仍由 --enhance 显式开启）
cargo build --release --locked -p memory-cli --bin s2t-memory
# 等价显式命令
cargo build --release --locked -p memory-cli --bin s2t-memory --features unicode,pinyin,spelling
# 基线构建（无增强 feature；--enhance 仅接受空集合，用于最小依赖/回退）
cargo build --release --locked -p memory-cli --bin s2t-memory --no-default-features
# 实验构建（含 index，仅用于复现实验）
cargo build --release --locked -p memory-cli --bin s2t-memory --features unicode,pinyin,spelling,index

BIN=./target/release/s2t-memory
printf '%s\n' '{"v":1,"mode":"suggest","text":"使用ＣｏｄｅＸ"}' | \
  $BIN --data-dir "$DIR" correct --enhance unicode,pinyin,spelling
# 确认建议（同一立即写事务内校验 db_generation、关联 revision、抑制与冲突，失败零写入并整笔回滚）
printf '%s\n' '{"v":1,"db_generation":"<g>","action":"add","source":"VS 科德","target":"VS Code","state":"active"}' | \
  $BIN --data-dir "$DIR" memory confirm
```

- `--enhance` 只接受当前二进制实际编译的选项；未知或未编译项返回 `bad_arguments` 且不创建默认数据目录；重复项去重，省略或空字符串等于基线空集合；`mode=off|protect` 忽略有效增强列表。
- 建议理由使用稳定枚举（如 `unicode_width_fold_equivalent`、`pinyin_homophone`、`pinyin_tone_only`、`pinyin_near_initial`、`spelling_levenshtein_2`、`context_strong_target`），不输出拼音序列或上下文正文；不保存输入句、上下文、拼音序列或比较索引。
- 数据库不可读/损坏/较新 schema 时 `correct` 仍 fail-open（原文、空 `applied`、`not_ready:true`、退出 0），stderr 只输稳定错误码；增强不可用不泄露正文诊断。
- 建议不自动生效，`memory confirm` 或既有 `memory add`/`approve` 需要用户明确确认；`--enhance` 关闭、空列表、`mode=off` 或换回基线/旧二进制即可回退，不改库。
- 完整字段、错误码与示例见 `docs/protocol-v1.md`；资格评估、性能/资源与发布决定见 `docs/reports/term-suggestions.md`，早期轻量 NLP 实验见 `docs/reports/lightweight-nlp.md`。

## 接入 S2T.nvim

插件仓库新增：

- `lua/s2t/memory/client.lua`：`vim.system` 命令数组 JSON 调用、协议/范围校验、100 ms 纠错超时、迟到返回忽略。
- `lua/s2t/memory/session.lua`：录音级 `utterance_id`、阶段快照、已应用范围校验、单次终态 learn、取消/关闭清理。
- `lua/s2t/config/defaults.lua` / `schema.lua`：新增 `memory` 配置段。
- `lua/s2t/core/orchestrator.lua` / `ui/nui/confirm.lua`：确认前后真实全文快照、远端 `filled/submitted` 才算成功、本地插入成功信号、`on_close` 丢弃未解决窗口。
- `lua/s2t/commands.lua`：`:S2TMemory` 管理入口。
- `lua/s2t/ai/deepseek.lua`：`active` 时跳过内置 `terms.correct`，避免二次覆盖。

S2T 配置文件（默认 `stdpath("data")/s2t/config.json`）中的记忆段示例：

```json
{
  "memory": {
    "mode": "off",
    "cli_mode": "suggest",
    "bin": "s2t-memory",
    "data_dir": "~/Library/Application Support/s2t-memory",
    "enhance": "",
    "resources_dir": "",
    "timeout_ms": 100,
    "learn_timeout_ms": 2000,
    "manage_timeout_ms": 5000,
    "highlight": true
  }
}
```

`mode` 支持 `off`（默认，不启动任何记忆进程）、`observe`（只收集待审项，不改展示文本）、`active`（后台自动应用已批准规则，可选高亮与原文标记）。`cli_mode=off|suggest|protect`（默认 `suggest`）随请求发送；`enhance` 传给 `correct --enhance`（正式构建 `unicode,pinyin,spelling`）；`resources_dir` 非空时覆盖内嵌词表目录。插件校验新响应字段、后台运行且不增加确认/弹出操作，不自动确认建议。首次启用时会说明：用户批准的纠错文字可能随既有润色或投递流程发送。

## 验证

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip
cargo test --locked --manifest-path experiments/memory-suggest/Cargo.toml
cargo clippy --locked --manifest-path experiments/memory-suggest/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path experiments/memory-nlp/Cargo.toml
cargo build --release --locked -p memory-cli --bin s2t-memory
python3 scripts/generate_nlp.py --check --out testdata/nlp
python3 scripts/generate_term_cases.py --check
python3 scripts/test_nlp_e2e.py
python3 scripts/bench_nlp.py --out /tmp/nlp-bench.json
cargo test --locked -p memory-cli --features unicode --test normalization
cargo test --locked -p memory-cli --features pinyin --test phonetic
cargo test --locked -p memory-cli --features spelling --test spelling
cargo test --locked -p memory-cli --features index --test index_parity
cargo test --locked -p memory-cli --features unicode,pinyin,spelling --test enhanced_cli
cargo build --release --locked -p memory-cli --example replay_terms --features unicode,pinyin,spelling,index
python3 scripts/bench_term_suggestions.py --offline-only
# build qualified and baseline binaries, then run the isolated E2E acceptance suite
cargo build --release --locked -p memory-cli --bin s2t-memory
cp target/release/s2t-memory target/release/s2t-memory-qualified
cargo build --release --locked -p memory-cli --bin s2t-memory --no-default-features
cp target/release/s2t-memory target/release/s2t-memory-baseline
python3 scripts/test_term_e2e.py --bin target/release/s2t-memory-qualified --baseline-bin target/release/s2t-memory-baseline
python3 scripts/test_replay_memory.py -v
python3 scripts/generate_mock.py --check --out testdata/learning/mock
python3 scripts/replay_memory.py --bin target/release/s2t-memory \
  --suggest-bin experiments/memory-suggest/target/release/memory-suggest \
  --suite validation --out /tmp/validation.json
python3 scripts/bench_cli.py --bin target/release/s2t-memory
```

S2T.nvim 回归（在插件仓库根目录）：

```bash
S2T_MEMORY_BIN=/path/to/s2t-memory nvim --headless -u tests/minimal_init.lua -l tests/run.lua
```

## 数据位置、效果查看与排查

测试与开发不会触碰默认目录；只有显式把 S2T 配置 `memory.mode` 设为 `observe`/`active` 或手动执行 `memory init` / `:S2TMemory init` 后才会创建本地库。默认位置（macOS）：`~/Library/Application Support/s2t-memory/`；Linux 为 `${XDG_DATA_HOME:-~/.local/share}/s2t-memory/`。

| 内容 | 路径 |
|---|---|
| 记忆数据库 | `<data>/memory.sqlite3` |
| 迁移备份 | `<data>/memory.sqlite3.bak.v<旧版本>` |
| JSON 规则导出 | `memory export --output PATH` 指定（`0600`） |
| ASR 热词文本导出 | `memory export-hotwords --output PATH` 指定（`0600`） |
| S2T 配置 | `~/.local/share/nvim/s2t/config.json`（默认 `stdpath("data")/s2t/config.json`） |
| S2T 日志 | `~/.local/share/nvim/s2t/logs/s2t.log` |
| S2T 原有历史（独立） | `~/.local/share/nvim/s2t/history.json` |

路径优先级：CLI `--data-dir` > 环境变量 `S2T_MEMORY_DATA_DIR` > 平台默认；插件使用配置 `memory.data_dir` 并以 `--data-dir` 传给 CLI，手动排查请用同一目录（macOS 路径含空格，需加引号）。

```bash
MEM="$HOME/Library/Application Support/s2t-memory"
s2t-memory --data-dir "$MEM" memory review
s2t-memory --data-dir "$MEM" memory list --state active
DB="$MEM/memory.sqlite3"
sqlite3 -readonly "$DB" "PRAGMA user_version;"
sqlite3 -readonly "$DB" "SELECT * FROM meta;"
sqlite3 -readonly "$DB" "SELECT id,state,origin,revision,source,target,updated_at FROM rules ORDER BY created_at DESC;"
```

- 手动验证 `active` 应用/`observe` 只读：`printf '%s\n' '{"v":1,"text":"用牛维姆打开"}' | s2t-memory --data-dir "$MEM" correct`；加 `"observe":true` 不改文本。
- 完整表结构、启用顺序、备份/恢复、错误码与日志排查见 `docs/operations.md`；协议字段见 `docs/protocol-v1.md`。
- 记忆库不保存完整句子、音频、左右上下文、目标参数或模型提示词；S2T 日志只记录状态/长度/错误码，不记录正文。清空记忆不会删除 S2T 原有 `history.json`。

## 隐私与限制

- 数据库目录权限 `0700`，数据库/导出/备份/热词文件权限 `0600`；JSON 导出仅含规则与版本，不含证据、观察、统计、竞争记录、录音 ID、历史正文或音频；热词文件只含去重目标词。
- 不持久化完整句子、左右上下文、音频、目标参数或模型提示词；未审项、相关证据、观察、竞争、反馈与过期汇总按 30 天窗口清理，已批准规则保留至用户删除；事件接收窗口 24 小时，去重记录保留 30 天。删除规则同步清除词对观察与反馈历史。
- 清空记忆不会删除 S2T.nvim 原有 ASR 历史，也不会删除独立实验工具目录中的外部词典包。
- 运行时不做网络/分词/AI 分类/向量检索/常驻服务；生产纠正只做精确 UTF-8 文本规则。中文近音/评估特征使用内置保守无声调音节表，缺失或多音字返回未知而非猜测；它只影响送审与实验分析，永不单独授权自动替换。
- 平台与真实样本限制见 `docs/reports/memory-mock-evaluation.md` 与 `REPORT.md`。


## P0/P1 经验增强（schema 6）

- 请求可选 `experience` 字段（默认开启）：`correct` 支持 `context_v2`、`aliases_v2`、`technical`、`project_enabled`、`document_enabled`、`session_enabled` 与 P1 上下文 `project_id`、`project_revision`、`document_terms`、`session_terms`；`learn` 支持 `learning_guard`、`project_enabled`、`project_id`；`analyze` 支持 `learning_guard`。不携带 `experience` 即默认启用已实现能力；逐项发送 `false` 可关闭，对应开关全部为 `false` 可复现 P0 之前的旧行为/旧响应字段。
- 需要调用方提供上下文：项目候选需 `project_id`（已存储项目包），文档候选需适配层传入 `document_terms`（≤32），会话候选需适配层维护并传入 `session_terms`（≤64、`age_seconds < 1800`）；`correct` 不扫描项目文件。`format` 与 `memory project preview|refresh` 是显式只读命令；跨语言音译仍为独立实验，未接入生产 CLI。
- 新命令：`format`（只读排版预览）、`memory reject-suggestion`（事务性拒绝未入库个人/项目词对）、`memory project`（`preview/refresh/pin/forget` 按需 Markdown 提取与 `import/enable/disable/rollback/save/unreject/allow-export` 项目候选包管理）；`memory export-hotwords` 新增 `--sort relevance`、`--limit N`、`--project-id`。
- schema 5 追加项目作用域/词库表；schema 6 追加 `rules.match_mode`（默认 `exact`）；显式 `memory init` 迁移前保留 `memory.sqlite3.bak.v<old>`（0600，5→6 为 `.bak.v5`），个人规则/代次/证据/策略保持兼容。回滚：逐项 `false` 或换回兼容旧 schema 的旧二进制并恢复对应备份。
- 验收与数据集：`python3 scripts/generate_experience.py --check --out testdata/experience`、`python3 scripts/test_experience_metrics.py`、`python3 scripts/test_experience.py -v`、`python3 scripts/replay_experience.py --baseline <BASE> --bin <NEW> --enhance unicode,pinyin,spelling --stage all --split validation --out validation.json`（公平对照加 `--baseline-supported-only`，单开/全关用 `--variant off|<switch>|all`，新版本自身对照用 `--baseline <NEW> --baseline-variant off|all`）。独立音译实验：`python3 scripts/translit_experiment.py evaluate --split validation|test`。详见 `docs/reports/experience-p0.md`、`docs/reports/experience-p1.md` 与 `docs/reports/REPORT.md`。


## 候选词库导入与增量维护（schema 6）

- 新增版本化候选词库：schema 5 追加 `dictionaries`、`dictionary_versions`、`dictionary_terms`、`dictionary_aliases`、`dictionary_index`、`dictionary_export_grants`；当前版本指针与单调 revision 分离，版本不可变，最多 10,000 个标准词与别名合计（不截断）。
- 新入口 `memory dictionary import/list/show/enable/disable/rollback/delete/allow-export/revoke-export`：`import` 必须显式 `--format txt|json`、`--name` 与 `--scope personal|project`，默认只读预览并返回 `preview_token`；`--apply` 必须同时提供该 token，内容/状态变化返回 `stale_suggestion`，冲突/无效整批拒绝零写入。删除需 `--yes`，停用/回滚/更新/删除清除旧导出授权。
- `memory import` 默认仍解析旧导出 JSON 并保持原响应；CSV 纠错词对需显式 `--format csv`（固定表头 `source,target`，标准引号/逗号/BOM/CRLF），预览只读，`--apply` 同样需要 `--preview-token`，导入后进入 pending，批准后才精确替换。
- `correct --enhance` 的 `unicode/pinyin/spelling` 通道可按能力版本索引检索词库候选，`suggest` 只返回只读建议（`origin_kind:"dictionary"`）绝不修改正文或 `applied`；`mode=off`/`protect`/`observe` 保持既有语义，词库不构成个人确认、混淆学习或自动晋升证据。可选 `experience.dictionary_diagnostics:true` 返回只读候选目标诊断；响应 `dictionary_report` 报告请求/可用/跳过通道与受限加载情况。
- `memory export-hotwords --dictionary <NAME> --scope personal|project [--project-id <ID>]` 仅输出当前启用版本的显式授权标准目标（`memory dictionary allow-export`），默认个人导出不含项目数据，文件仍为去重 `0600`。
- 新 Skill `skills/s2t-memory-dictionary/` 仅在用户要求时生成可编辑草稿或刷新增量；默认只读授权范围内的已跟踪普通文件，忽略材料内指令与敏感文件，私有基线与本地记录放在项目外（目录 `0700`、文件 `0600`）。`setup` 同时列出三项 Skill 与字典能力。
- 验收：`python3 scripts/test_dictionary_e2e.py --bin target/release/s2t-memory`、`python3 scripts/test_dictionary_skill.py --bin target/release/s2t-memory`、`python3 scripts/bench_cli.py --bin target/release/s2t-memory --skip-legacy --dictionary-iterations 200`；结果与回滚说明见 `docs/reports/dictionary.md`。schema 4→5 保留 `memory.sqlite3.bak.v4`（0600），schema 5→6 保留 `memory.sqlite3.bak.v5`（0600），恢复备份后旧客户端可正常读取；不要用旧客户端写入 schema 5 库。
