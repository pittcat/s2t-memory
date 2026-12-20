# s2t-memory · Rust 开发计划｜从最终文本差异学习个人术语

状态为待实现设计。交付物为独立 Rust CLI 和 S2T.nvim 可选适配层。交付平台为 macOS 和 Linux，第一验收平台为 macOS，Linux 跑同一套 CLI 回归，不提供 Windows 支持。以下命令、协议、阈值均为拟定接口。

## 1. 一次修正如何变成下次可用的记忆

用户第一次把「用克劳德扣打开牛维姆，跑十次」改成「用Claude Code打开Neovim，跑二十次」。后台应生成两条待审核记录，数字变更只在诊断结果中标记。用户只批准第一条。下次输入同一句话，窗口显示「用Claude Code打开牛维姆，跑十次」。第二条仍待审核，次数保持原文。实际程序只替换批准范围，绝不额外加空格。

**核心约定**：每段人工编辑只比较打开窗口时看到的全文和离开该编辑阶段时的全文。仅在最终输出成功后提交这一组快照。不记录按键，不监听逐字变化，不读取撤销栈。只给两份文本时可以确定一种文本变换，无法还原唯一编辑路径或用户意图。

```mermaid
flowchart TD
  A[豆包原文保留在历史] --> B[读取已批准规则]
  B --> C[实际展示文本]
  C --> D[人工编辑结束]
  D -->|润色| E[暂存本段前后快照]
  E --> F[模型返回新文本]
  F --> C
  D -->|取消| G[丢弃整组快照]
  D -->|确认| H[按原流程输出]
  H -->|终态成功| I[异步提交一次 learn]
  I --> J[计算差异并审核候选]
  J -->|批准后下次可用| B
```

日常仍用原来的录音、编辑、润色、确认和取消操作。新增可选管理命令。第一版不开启自动晋升，不加每次确认弹窗，不改发送快捷键，不新增云端请求。CLI 失效时保持原流程。用户批准的纠错文字可能随既有润色或投递流程发送，首次开启时说明这一点。

## 2. Rust 工程与 GitHub 选型

### 2.1 交付边界

建立独立的 s2t-memory Cargo Workspace，插件仓库只保留适配代码。第一版使用同步 Rust 进程，Neovim 异步调用。每次成功转写最多调用一次 correct，终态最多提交一次 learn。observe 模式通过 correct 的 observe 参数只读库代次，不向展示文本应用规则。无 Tokio、后台服务、插件原生动态库或额外模型调用。

| Cargo package | 主要文件 | API 与边界 |
|---|---|---|
| memory-core | crates/memory-core/src/{diff,boundary,learning,matching,model}.rs | analyze、decide、correct 为纯函数。输入字符串、规则快照和命中范围，输出具有类型的变化与决策。不得读库、联网或依赖 Neovim |
| memory-storage | crates/memory-storage/src/{db,migration,repository}.rs 及 migrations/ | 依赖 core 的值类型。负责 open、load_active、commit_once、review、clear。所有写入通过事务，禁止把 SQL 放进 CLI |
| memory-cli | crates/memory-cli/src/{main,protocol,commands}.rs | 依赖前两者。用 [[bin]] 显式指定 name = "s2t-memory"。先解析命令再按需打开库，analyze 永远不打开数据库 |

根目录提交 Cargo.toml、Cargo.lock、rust-toolchain.toml、README.md、docs/protocol-v1.md、docs/dependencies.md、testdata/。用稳定版工具链，阶段 00 固定实测的工具链版本和最低 Rust 版本。每个 crate 在自己的 tests/ 中注册集成测试。虚拟 workspace 根目录只放共享夹具。CLI 进程测试通过 CARGO_BIN_EXE_s2t-memory 找到实际二进制。

### 2.2 依赖选择与阅读顺序

以下选型以源码接口为依据。提交前记录实际解析的版本、许可证、启用特性和测试结果。链接中的分支可能变化，版本冲突以锁定版本的文档和最小编译测试为准。

| 级别 | GitHub 入口 | 本项目的用法和限制 |
|---|---|---|
| 必选 | [unicode-segmentation 源码](https://github.com/unicode-rs/unicode-segmentation/blob/master/src/lib.rs) | 对 &str 调用 grapheme_indices(true)，得到扩展字素和原文 UTF-8 字节起点。重点测试组合重音、肤色、ZWJ、CRLF |
| 必选 | [similar 的通用序列接口](https://github.com/mitsuhiko/similar/blob/main/src/common.rs) · [特性](https://github.com/mitsuhiko/similar/blob/main/Cargo.toml) · [DiffOp](https://docs.rs/similar/latest/similar/enum.DiffOp.html) | 先验证 3.3 系列的 capture_diff_slices、Algorithm::Myers、old_range 和 new_range。自行切分字素后使用切片 API 即可。只有使用 TextDiff::from_graphemes 做对照时才需 unicode 特性 |
| 必选 | [rusqlite](https://github.com/rusqlite/rusqlite) | 启用 bundled。构建机准备 C 工具链，macOS 用 Command Line Tools，Linux 用本机 C 编译器。验证交付的二进制不依赖另行安装 SQLite。显式事务、参数绑定、短锁等待 |
| 必选 | [clap](https://github.com/clap-rs/clap) · [serde](https://github.com/serde-rs/serde) · [serde_json](https://github.com/serde-rs/json) | clap derive 建子命令，serde 定义版本化请求和响应。正文走 stdin，协议枚举固定 snake_case。领域对象与 JSON 类型分开 |
| 推荐 | [thiserror](https://github.com/dtolnay/thiserror) · [anyhow](https://github.com/dtolnay/anyhow) | core 与 storage 提供可匹配错误类型，CLI 组织诊断上下文。外部只暴露稳定错误码，禁止打印包含正文的错误链 |
| 测试 | [proptest](https://github.com/proptest-rs/proptest) · [insta](https://github.com/mitsuhiko/insta) · [assert_cmd](https://github.com/assert-rs/assert_cmd) · [tempfile](https://github.com/Stebalien/tempfile) | 属性测试验证双向重建，快照固定学习决策，进程测试使用隔离临时库。快照变化逐项审查，不自动批准。只放 dev-dependencies |
| 基准 | [Criterion](https://github.com/criterion-rs/criterion.rs) | 单独测纯算法。每次新进程启动、SQLite 初始化与 JSON 往返另设计时器，不以微基准代替端到端结果 |
| 对照学习 | [imara-diff](https://github.com/pascalkuthe/imara-diff) | 研究 token 化和重复片段对齐。主方案低于金样要求时再做相同字素输入的对照，不把两套引擎同时带入发布包 |
| 延后 | [aho-corasick](https://github.com/BurntSushi/aho-corasick) · [rust-pinyin](https://github.com/mozillazg/rust-pinyin) · [jieba-rs](https://github.com/messense/jieba-rs) | 仅在规则扫描成为瓶颈时比较多模式匹配和索引构建成本。拼音与分词仅用于后续建议召回，不能直接批准 |
| 插件 | [Neovim Lua 文档](https://github.com/neovim/neovim/blob/master/runtime/doc/lua.txt) · 本地参考 `lua/s2t/core/jobs.lua` | 验证 vim.system 的 stdin、timeout 和回调。主线程通过 vim.schedule 更新 UI。本地基线中 jobs.spawn 只建 stdout/stderr pipe，不支持 stdin，需写薄适配器或扩展 jobs，禁止拼 shell 命令 |

### 2.3 第一条可运行路径

先实现下列分析命令，示例为阶段 02 的验收输入。该命令在不可写的数据目录也必须成功。

```bash
cargo build --locked -p memory-cli --bin s2t-memory
printf '%s\n' '{"v":1,"before":"用牛维姆跑十次","after":"用Neovim跑二十次","applied":[]}' |
  ./target/debug/s2t-memory analyze
```

预期有一条「牛维姆 → Neovim」候选和一个 protected_number 跳过原因。十变二十可能在底层只对应插入「二」。不把整句或数字写进词库。

## 3. Diff 引擎的实现规格

### 3.1 两种结果分开保留

- 原始变化 raw_changes 用于无损重放。保留空格、换行、标点和大小写。范围统一为从 0 开始的 UTF-8 字节半开区间 [start,end)，字段名带 _bytes。
- 学习结果 decisions 引用一个或多个原始变化。可扩大边界、去掉外侧排版空格或放弃学习。不得用处理后的候选对重建原文。
- 两类结果只在内存中存在。仅显式调用 analyze 时向调用方返回诊断。learn 默认只返回计数，SQLite 只持久化必要的候选片段和证据标识。

### 3.2 具体步骤

1. 校验 JSON、UTF-8、协议版本、片段数和输入上限。原文相同立即返回空结果。起始保护值为每侧 16 KiB、4096 字素、每次 8 个编辑阶段，超限放弃该次学习并返回原因，禁止截断学习。根据基准调整。
2. 分别对 before 和 after 调用 grapheme_indices(true)。保留 Vec<&str> 和 Vec<usize> 起点表，表末附加对应原文 len()。保持原文大小写、空格和全半角。空串边界表为 [0]。
3. 调用 similar::capture_diff_slices(similar::Algorithm::Myers, &old, &new)。跳过 Equal，分别用 op.old_range()、op.new_range() 查边界表，得到 [offsets[start],offsets[end])。两侧空范围对应插入或删除。用 str.get(range) 安全截取，校验单调性、合法边界与非重叠。若连续删除与插入之间没有 Equal，则在学习层组合为一次替换，保留原始操作。不得把字素序号直接用于字符串切片。
4. 用旧文本未改动部分与新文本替换切片逐段重建 after。反向同理。任何一侧失败时整批拒绝写库。单独验证一致字素前后对齐，不能靠重新搜索首个相同子串定位。
5. 先匹配本次已应用规则的输出范围。只有对应位置被完整改回原别名且锚点唯一才标记 reverted。部分改写、整段删除和重复位置歧义均标记 uncertain，不生成反向候选。已应用范围属于编辑前展示文本。
6. 对剩余变化生成术语候选。先按空白、标点、换行和脚本变化找边界。英文标识符内部允许数字和 .、+、#、-、_ 等字符，结合完整词判断。只在同一标识符内合并或在有明确共享前缀时扩展。禁止按固定字符距离把相邻变化全部合并。
7. 若只改了「Claude 扣」中的「扣」，利用两侧相同的相邻英文前缀扩展成完整词组，保留为待审项。找不到可靠前缀时丢弃单字映射。若两个术语紧邻且无法唯一拆分，只标 ambiguous，禁止猜拆。
8. 对重复词尝试左右锚点定位。若不同合法对齐导致不同归因，保留原始差异，拒绝自动学习。中文数词、否定、参数、路径、URL、命令、密钥样式、长段改写优先保护，英文词换另一英文词默认跳过，大小写和分隔符规范化可待审。
9. 只把短小、独立、边界明确的中英术语替换或规范化送审。纯新增、纯删除默认跳过，除非扩展后明确属于同一标识符的规范化。上下文仅在内存里使用。分类无法证明意图，审核始终由用户决定。

### 3.3 可手算的金样例

输入「用牛维姆。」→「用Neovim。」。两侧首字「用」均占 3 字节。左侧删除 3 个汉字共 9 字节，右侧插入 6 个 ASCII 字符。预期 analyze 返回的核心字段如下。

```json
{
  "raw_changes": [
    {"before_bytes":[3,12],"after_bytes":[3,9],"from":"牛维姆","to":"Neovim"}
  ],
  "decisions": [
    {"change_ids":[0],"kind":"candidate","from":"牛维姆","to":"Neovim","reason":"term_like"}
  ]
}
```

字节位置相对于完整快照。Lua 按换行表转成行号和行内字节列，跨行范围单独测试。禁止把 Rust 字素索引直接传给 Neovim。

## 4. 如何存和怎么用

采用一份本地 SQLite 数据库，候选和正式规则共用一张表，通过状态迁移避免重复维护。初期按精确文本区分大小写，scope 只开放 personal。macOS 默认目录为 ~/Library/Application Support/s2t-memory/，Linux 优先使用 XDG_DATA_HOME，未设时使用 ~/.local/share/s2t-memory/。允许显式指定独立测试目录。

| 表 | 必需字段及约束 | 用处 |
|---|---|---|
| rules | id, scope, source, target, state, origin, revision, created_at, updated_at，唯一 (scope,source,target) | 一条别名对应一条规则，多个别名可指向同一目标。禁止空串和恒等替换 |
| commits | event_id 主键，utterance_id 唯一，committed_at | 一次录音只有一次终态学习，识别同一回调重放 |
| evidence | rule_id, utterance_id, kind, occurrences, stage, created_at，唯一 (rule_id,utterance_id,kind) | 同句出现三次只计一次独立证据，另存次数。外键关联 rules 和 commits |
| schema 版本 | PRAGMA user_version | 迁移前备份，迁移失败回滚，不覆盖损坏数据库 |

- 新增部分唯一索引，限定 state='active' 时 (scope,source) 唯一。不同目标同时待审时显示冲突，切换前显式确认。已拒绝项不因重复观察复活。拒绝保留抑制记录，删除清除关联证据，未来允许重新学习。
- learn 单事务先登记事件，再写规则与证据，最后提交。失败整体回滚，重复回调返回 duplicate。utterance_id 是录音级随机 ID，不复用长期 tmux、Tab 或接收端会话 ID。润色、重新开窗、重试沿用相同 ID。
- 首次候选只列入 review。明确批准后 active。检测到唯一可归因的完整改回时暂停该版本并提示复核，不创建反向映射。用户保留自动修正不计为主动确认。旧 revision、已删规则或冲突反馈不得影响新规则。
- correct 只读 active，在原文上找全部精确匹配。英文实施完整标识符边界保护，如 Go 不匹配 Google。重叠时同起点优先最长，交叉冲突跳过，按原始位置一次构造输出。禁止对替换结果递归匹配。单个汉字、普通多义词、敏感片段只允许查看，不开放全局自动替换。
- SQLite 每连接启用外键，限制锁等待。读超时回退原文，写失败只报告学习失败。默认不持久化整句、左右上下文、音频、目标参数或模型提示词。目录 0700、数据库与导出 0600，覆盖临时文件及备份。历史记录沿用插件原策略，清空记忆不会删除已有 ASR 历史。
- 初始保留策略为未审项和相关证据 30 天，已批准项保留至用户删除。过期清理不得破坏有效证据或近期去重。使用录音创建时间限制事件接收时效，去重记录保留时间必须长于可接收窗口。清空前停止待处理学习并以库代次隔离迟到事件。默认导出仅含规则和版本，导入先校验、预览冲突，默认进入待审状态。

### 4.1 首次启动和空库

显式启用 observe 或 active 时异步执行 memory init，创建私有目录和数据库，迁移完成后在单行元数据表 meta 中保存随机 db_generation，重复 init 保持代次不变。clear 在事务内更换代次。correct 只读，库未初始化时返回原文及 not_ready，本次不学习。learn 必须在写事务内核对代次和事件时间，初始接受窗口为 24 小时。删除或禁用后，正在处理的旧事件不得恢复已停用规则。用户只调用 analyze 时不需要 init。

## 5. CLI 协议与数据流

统一使用命令数组调用，stdin 传单份 UTF-8 JSON，stdout 只返回一个 JSON 对象。stderr 只含错误码和非敏感诊断。退出 0 表示协议处理成功，非零表示请求或运行失败。调用方需验证版本、范围和返回值。无效响应不能修改确认窗口。

| 命令 | 输入与效果 |
|---|---|
| analyze | 一对 before/after，可带 applied。无数据库读写，输出 raw_changes 与 decisions，优先实现 |
| correct | text。返回 text、applied、库代次。每次命中返回 occurrence_id、rule_id、revision、from、to、原文和展示文本的字节范围 |
| learn | 一次终态确认的全部人工阶段与 applied，内部处理负反馈。返回候选数、暂停数、跳过原因、是否重复。无需插件另调 feedback |
| memory list / review / approve / reject / disable / delete / clear | 展示候选、批准、拒绝、停用、删除和清空。破坏性操作显示范围并确认 |
| memory add / edit / export / import | 手动维护、版本化交换。编辑后递增 revision，导入失败不产生半份数据 |

示例请求可直接作为协议测试夹具。测试时钟固定为 2026-12-20T02:01:00Z，库代次由测试环境注入。

```json
{
  "v":1,
  "event_id":"e-01",
  "created_at":"2026-12-20T02:00:00Z",
  "utterance_id":"u-01",
  "db_generation":"g-01",
  "segments":[
    {"stage":"asr","before":"用牛维姆。","after":"用Neovim。","applied":[]},
    {"stage":"polish_1","before":"请使用Neovim。","after":"请使用Neovim。","applied":[]}
  ]
}
```

预期只出现「牛维姆 → Neovim」。不生成「用 → 请使用」。润色后人工差异单独标注来源，v1 只做诊断，不用于 ASR 规则和撤销统计。若后续人工编辑明确推翻前段候选或最终文本不含该目标，保守跳过该候选。模型原样保留的术语只计一次。

## 6. 对接当前 S2T.nvim

参考代码位于本地 `/Users/pittcat/Dev/lua/S2T.nvim`，main 分支，基线提交 `5dd57f28b1d3c776d4f0b4026222074bc363573c`（2026-12-20 13:57:32 +0800），工作区干净。原始设计提案见其 `docs/speech-memory-design.zh.md`，项目架构见 `docs/ARCHITECTURE.zh.md`。开发时以该本地 checkout 为准；阶段 00 核对工作区改动并记录新提交后，再锁定基线。下列定位以函数名为准，行号为该基线的快速索引。保留现有 SoX、Python ASR、云端润色、接收端能力校验和历史格式。

| 参考文件（相对 S2T.nvim） | 基线定位与阅读重点 |
|---|---|
| `lua/s2t/core/orchestrator.lua` | `M.transcribe_wav` L903；`on_final` 内 `history.add` L1058 后构造 ctx；`do_open_confirm` L761；`open_confirm_entry` L874；`M._polish_vibe` L1164，其中 `finalize_accept` L1245、`finalize_remote_accept` L1260；`M.show_pending_confirm` L1530 |
| `lua/s2t/ui/nui/confirm.lua` | `get_buf_text` L9、`set_buf_text` L14；`M.open` L130；`M._open_remote` L249；远端 `snapshot_text` L717 及 accepted/unknown/filled/submitted 分支 L725-800 |
| `lua/s2t/core/jobs.lua` | `M.spawn` L46 使用 `uv.spawn`，`stdio` 只接 stdout/stderr，无 stdin 写入能力；新客户端用 `vim.system` 或在此加薄写入接口 |
| `lua/s2t/text/terms.lua` | `M.detect_programming_content` L209、`M.correct` L266；内置映射含「狗 → Go」等歧义项 |
| `lua/s2t/ai/deepseek.lua` | `M.process_text` L422；润色与 sanitize 属于程序修改，不进入人工快照比较 |
| `lua/s2t/store/history.lua` | `M.list` L31、`M.get` L40、`M.add` L52、`M.delete` L74；保持 raw 历史与记忆临时快照分离 |
| `lua/s2t/config/defaults.lua` | 数据目录为 `stdpath("data")/s2t`，历史在 `history.json`；记忆库使用独立目录，不复用该文件 |
| `tests/run.lua`、`tests/integration/confirm.lua` | 现有测试入口与真实确认窗夹具；新增套件登记到 `tests/run.lua` |

当前 `s2t-memory` 项目已通过 `nvim-mcp skills install --dir .claude/skills` 安装 nvim-mcp 技能集（与 S2T.nvim 的 `.claude/skills` 一致），阶段 05 用 `nvim-plugin-dev` / `nvim-debug` / `nvim-mcp` 验证插件接入。

| 位置 | 改动与约束 |
|---|---|
| `lua/s2t/core/orchestrator.lua` 的 transcribe_wav | history.add 继续保存豆包 raw。生成录音级上下文，在进入同 Tab 或 pending 分支前异步调用 correct。回调重新检查原 Tab、请求代次和取消状态。只开一次窗 |
| `lua/s2t/ui/nui/confirm.lua` 的 open、_open_remote | 在初始内容写入之后读取真实展示文本作为 before。接受或润色时取当前全文。复用现有文本读取及远端 snapshot_text。若 UI 改写了空白导致 applied 范围失效，放弃相关反馈 |
| do_open_confirm、open_confirm_entry、show_pending_confirm | 上下文跟随 ctx 和 pending 数据，禁止从全局 last_history_id 回查基线。多 Tab、目标切换、重开窗口不串数据。复制、预览、切换目标均不触发学习 |
| _polish_vibe 的 finalize_accept、finalize_remote_accept | 本地在实际应用文本后提交。远端润色确认会再次调用 open_confirm_entry，此处只保存阶段并传递上下文。新窗口使用实际显示值作为下一段 before。单独选区润色、历史重润色不进入语音学习 |
| `lua/s2t/ai/deepseek.lua` 与 `lua/s2t/text/terms.lua` | terms.correct 与 sanitize 的结果属于程序修改。禁止与人工前后快照交叉比较。增加「狗」等内置歧义规则回归。记忆开启时避免内置规则二次覆盖，关闭时保持原行为 |
| `lua/s2t/store/history.lua` | 不从旧历史自动回填，不向现有历史追加所有中间文本。取消、切换失败、关闭和超时释放临时快照 |

**远端策略**：本计划默认只有终态成功才写入记忆。与前期讨论的按确认立即写入相比，这会漏掉部分真实修正，但能避免未完成或随后取消的内容被学习。将学习判定与投递逻辑分开，绝不从学习端调用发送。

| 场景 | 学习动作 |
|---|---|
| 本地确认并完成插入 | 异步提交一次。若原函数吞掉失败，先补内部成功信号，保留已有界面语义 |
| filled 或 submitted | 按实际提交时 snapshot_text 提交一次。filled 仅表示填入，不能称为接收端已经执行 |
| accepted、unknown、failed、revalidate 失败 | 不写库、不重试、不冒充成功。此处即使 ok 为真也要排除 accepted、unknown。已有界面继续处理核对和重试 |
| 用户重新编辑后成功 | 同录音 ID，用最后成功的文本与原展示快照比较。失败尝试不能重复计数 |
| 复制、取消、仅润色确认后返回远端窗口、关闭未解决窗口 | 不提交。终止时丢弃快照 |

适配层默认关闭，配置支持 off、observe、active。observe 只收集允许的待审项，永不改展示文本。active 使用已批准项，提供可选高亮、原文对照及 :S2TMemory 管理入口。沿用现有按键。纠错超时起始值 100 ms，超时打开原文并丢弃迟到返回，不能覆盖已开始的编辑。异步学习采用尽力提交，突然退出允许漏记一次，不为补偿而持久化完整正文。

## 7. 顺序开发与阶段验收

每阶段完成代码、测试、文档和累计回归。前一阶段的硬性验收通过后再接下一层。未具备实机条件的项目标为未验证，不能用离线通过代替。

| 阶段 | 实施任务 | 交付和通过条件 |
|---|---|---|
| 00 基线与选型 | 建立三 crate Cargo Workspace，生成锁文件并完成 bundled SQLite 编译探针，记录本地 `/Users/pittcat/Dev/lua/S2T.nvim` 基线（起点提交 `5dd57f2`，核对工作区是否变化），跑原测试。建立合成金样和经同意的脱敏样本。对相同输入比较 Myers 和 Patience 的对齐结果 | docs/baseline.md、依赖清单、testdata。报告重建、错误候选、歧义跳过、耗时和内存。不能仅比较执行速度 |
| 01 无状态 analyze | 实现 memory_core::diff、字素映射、原始变化、重放、命令行 JSON | 无 SQLite、无 Neovim 也可运行。双向重建全部通过，任意有效输入不切破字素，无越界与 panic |
| 02 学习判断 | 实现 memory_core::learning 的边界、保护规则、归因、分类与原因码。保留可审核的分析输出 | 金样逐条核对具体 from/to，禁止项零错误候选。不能通过全部跳过取得通过 |
| 03 SQLite 与审核 | 实现 memory-storage、迁移、去重、learn、管理命令、隐私清理。用真实临时库启动多进程 | 回放同一请求 20 次只计一次，跨录音递增。并发批准无双 active，故障回滚后可重试，删除清空通过 |
| 04 correct 与撤销 | 实现 memory_core::matching、范围追踪、单次替换、revision 校验、暂停 | 从全新库跑通例 1，重启 CLI 仍有效。精确改回后下次不替换，不生成反向规则，冲突和重叠确定可复现 |
| 05 Neovim 接入 | 新增 lua/s2t/memory/client.lua 和 session.lua，按第 6 节接线。先 observe，再 active | 用真实 CLI、SQLite、Neovim 和 nui.nvim 验证本地与远端路径、跨 Tab、润色、降级。关闭后原套件通过 |
| 06 回放与发布 | 增加安装说明、迁移与恢复说明、版本握手、macOS 和 Linux 构建、实机验收报告 | 提供 release 包、版本信息、已知限制、回滚方式和 REPORT.md。实测前不自动开启记忆 |

### 最小验收矩阵

| 场景 | 预期 |
|---|---|
| 用牛维姆。→ 用Neovim。 | 两侧字节范围分别 [3,12)、[3,9)，仅一条候选 |
| 克劳德扣和牛维姆 → Claude Code和Neovim | 两条独立候选，保留目标内部空格 |
| Claude 扣 → Claude Code | 仅完整短语待审，绝无「扣 → Code」 |
| neo vim → Neovim，github → GitHub | 分别合并到完整术语，不生成单字母规则 |
| 用牛维姆跑十次 → 用Neovim跑二十次 | 只收术语。数字属于保护区，即使原始 Diff 只有一次插入 |
| Python → Rust，不需要 → 需要，100 → 1000，添加整句 | 全部跳过，保留原因码 |
| 同句三个相同术语全部改正 | occurrences=3，独立证据=1。只改第二处时范围指向第二处。无法区分重复删除时跳过归因 |
| 👩🏽‍💻、组合重音、中文标点、换行、空串 | 原样重建，字素完整。仅空白变化不学习 |
| 规则已将牛维姆改为 Neovim，用户改回 | 精确命中当前版本才暂停，不能学 Neovim → 牛维姆 |
| 狗、Go、Google、路径和带参数命令 | 禁止全局单字规则，标识符子串及受保护片段不替换 |
| A→B、B→C 同时生效的合成匹配器测试 | 原 A 只变 B，原 B 变 C。该例仅测试底层匹配器 |
| 模型改写、润色失败返回、取消、复制、仅编辑后又撤销 | 无模型生成候选，无取消学习，无净变化时无证据 |
| 双 Tab 交错、迟到回调、CLI 不存在或返回损坏 JSON、DB 忙或损坏 | 原文本可编辑，仅打开一次，无覆盖，无额外投递 |
| 远端 accepted/unknown 带 ok、重复成功回调、重试后成功 | 待核对不写，最终成功最多一次，投递调用次数与关闭记忆时一致 |

### 回归命令与实机证据

阶段 00 首次创建依赖后运行 cargo generate-lockfile 并提交锁文件。后续每阶段从 workspace 根执行以下命令。阶段 01 在 memory-core 中创建 roundtrip 属性测试，阶段 04 增加名为 engine 的 Criterion bench 目标并配置 harness = false。

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip
cargo build --release --locked -p memory-cli --bin s2t-memory
cargo bench --locked -p memory-core --bench engine
```

CI 在 macOS 和 Linux 原生 runner 上分别构建。检查 roundtrip 确实执行了测试，禁止用过滤后 0 个测试当作通过。用 release 二进制启动两个独立进程，模拟同库并发、迟到回执和锁冲突。属性测试失败时保存最小反例到脱敏夹具。每次更新基准都记录 CPU、系统、工具链、二进制大小与规则数。

插件仓库使用[现有运行入口](https://github.com/pittcat/S2T.nvim/blob/main/tests/run.lua)，参考[真实确认窗测试](https://github.com/pittcat/S2T.nvim/blob/main/tests/integration/confirm.lua)，新增套件登记到 tests/run.lua。

```bash
nvim --headless -u tests/minimal_init.lua -l tests/run.lua
```

在独立测试数据目录验证实际进程启动和 SQLite 打开耗时。按 0、100、1000、10000 条规则分组，报告首启、连续启动 P50/P95、超时率和实际新增等待时间。初期目标为 1000 条规则、常用短句下端到端 P95 ≤ 50 ms。超标先定位进程和 DB 成本，暂不引入常驻服务。

使用专用接收端和非敏感测试文本分别验证 Claude Code、Pi、OMP 已支持的动作。按已有能力矩阵执行，不扩展不支持的目标。记录录音 ID、终态、实际投递次数和证据行数，不记录正文。真实样本按时间分训练和验证，冻结规则后对比人工修改字素数、重复纠正次数、误替换数和漏报数。人工抽检保留未撤销的替换，不能把未撤销等同于正确。

## 8. 第一轮评审与发布回滚

第一轮只评审 analyze 的 JSON 和金样结果。用户应该能直接看到「改了哪里、提取成什么、为何学习或跳过」。若「扣 → Code」、参数变更、重复片段错位仍会进入候选，先修 Diff 和边界判断，再接 SQLite。拼音、项目上下文、AI 分类、热词、向量检索和常驻服务均留到真实回放证明有需要之后。


上线顺序为 off → observe → active。先用单独的临时目录回放金样，再在用户同意后使用个人样本。升级前备份数据库，旧 CLI 遇到更高 schema 时必须停止写入。回滚先切 off 并停止待处理任务，再切换二进制，只有确认需要恢复数据时才从匹配版本备份恢复。不要删除插件原有历史。

## 9. 给开发 Agent 的执行说明

从阶段 00 开始按顺序完成 00～06。先阅读实际 S2T.nvim 版本并记录提交，再创建或进入独立的 Rust 仓库。阶段 00～04 只改 CLI 仓库，阶段 05 再接插件。每阶段执行当前可用的测试和此前全部回归，记录变更、命令、实际结果和失败原因。修复失败后继续，不需要逐阶段等待确认。无法接入的实机、接收端或凭证要单独列为未验证，继续独立可做的部分。只使用专用测试目录与已授权测试目标，不向真实工作会话自动发送内容。最终 REPORT.md 分列已通过、失败、未验证、性能数据、依赖版本和回滚步骤。
