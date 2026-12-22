---
title: "s2t-memory 规则级匹配模式 - Plan"
type: feat
date: 2026-12-22
deepened: 2026-12-22
---
# s2t-memory 规则级匹配模式 - Plan

适用仓库 [pittcat/s2t-memory](https://github.com/pittcat/s2t-memory) · 2026-12-22 · 供开发 Agent 顺序执行

## 交付目标

用户确认一次 `Open Code → Opencode` 后，可以统一纠正大小写、空格、连字符和拼接形式。每次替换都能定位到原文，拒绝或撤销时可以恢复用户实际说出的形式。老库升级不扩大任何已有规则的范围。

本期覆盖个人规则、格式建议与确认、审批、批量预览与升级、样本回放、导入导出和性能验证。项目词典沿用原有权限和建议策略。拼音、编辑距离、自动推断的新别名只做推荐。首版公开三种模式。外部 S2T.nvim 的交互改造单独交付，本仓以 CLI JSON 完成闭环。

**本期新增评价全部使用确定性合成数据。** 不新增人工 Golden、人工标注环节或真实历史语料要求。既有仓库测试照常回归。自动生成期望值不改变产品里的用户确认要求。

| 顺序 | 交付物 | 进入下一阶段的条件 |
|---|---|---|
| 01 | schema 5 基线、生成器、独立评分器 | 冻结第 3、6 节契约，数据可再生，评分器能识别故意注入的错误 |
| 02–03 | 参照匹配、性能选型、生产内核 | 开发集和差分测试无契约偏差 |
| 04 | schema 6、导入导出、反馈 | 迁移、恢复及撤销序列通过 |
| 05 | 格式提示、显式确认、预览和批量模式变更 | 真实 CLI 在临时库跑通，失败请求零业务写入 |
| 06 | 兼容性与独立留出集报告 | 通过 6.2 的强制条件，列出所有语义风险 |
| 07 | 性能、文档、Skills、安装及恢复记录 | 完成发布前检查后才更新本机 |

## 01　先固定行为和现有基线

执行前记录实际 HEAD、Rust 版本及 Cargo features。先运行原有测试并从未修改的基线构建旧版，避免沿用 target 下残留的 schema 4 二进制。后续在同一工作会话保留 BASELINE_BIN。用该版本在临时目录生成 schema 5 合成旧库。禁止拿个人生产库做迁移试验。

```bash
cargo build --release --locked -p memory-cli --bin s2t-memory
export BASELINE_BIN="$(mktemp -d)/s2t-memory-v5"
install -m 0755 target/release/s2t-memory "$BASELINE_BIN"
"$BASELINE_BIN" --version
```

| 入口 | 已核对的行为 | 修改重点 |
|---|---|---|
| [matching.rs](https://github.com/pittcat/s2t-memory/blob/main/crates/memory-core/src/matching.rs) | correct 按规则 match_indices，同起点取最长，输出只拼接一次 | 拆出候选生成，保留原文保护与一次拼接 |
| [repository.rs](https://github.com/pittcat/s2t-memory/blob/main/crates/memory-storage/src/repository.rs) | 多条路径构建 ActiveRule，校验拒绝相同 source 和 target | 查全快照、读写、审批、导出和反馈入口 |
| [0001_init.sql](https://github.com/pittcat/s2t-memory/blob/main/crates/memory-storage/migrations/0001_init.sql) | CHECK (source <> target)，同一 scope 仅允许一条相同原文的活动规则 | 保留约束，避免重建带外键的规则表 |
| [migration.rs](https://github.com/pittcat/s2t-memory/blob/main/crates/memory-storage/src/migration.rs) | 当前 schema 5，事务内按版本迁移 | 增加下一号迁移，同步 CLI 版本显示 |
| [commands.rs](https://github.com/pittcat/s2t-memory/blob/main/crates/memory-cli/src/commands.rs) | Add、Edit、Approve、ApproveBatch、Review 和多条 correct 路径 | 全入口共用匹配器，检查协议兼容 |

**基线验收**　固定全 exact 快照，比较文本、applied 顺序、字节范围、occurrence_id、revision。覆盖普通、项目增强和降级路径。记录原有失败，不将其计入新增通过项。

### 1.1　先冻结 mock 数据

参考 `scripts/generate_mock.py` 和 `scripts/replay_memory.py` 的确定性序列化、固定时钟和临时目录。新增 `scripts/generate_match_mode.py`、`scripts/replay_match_mode.py`、`scripts/test_match_mode_e2e.py`。独立维护 `testdata/match-mode/` 下的 README、规则集、manifest 和各拆分 JSONL，不改历史学习集。以下命令是待实现接口。

```bash
python3 scripts/generate_match_mode.py --seed 20261222 --out testdata/match-mode
python3 scripts/generate_match_mode.py --seed 20261222 --out testdata/match-mode --check
```

选择 100 个公开技术名称和 100 个虚构名称。按单词、多词、数字混排、缩写、短词及中文来源分层。先按术语族分配 dev、validation、holdout 各 120、40、40 族，再在各拆分内按下表的 60%、20%、20% 生成 6,000、2,000、2,000 句。共用别名、折叠后相同来源或有意冲突的规则放在同一族。每个拆分都包含多词和单词。多词变体只用显式词段生成，禁止向单词内部随机插空格充当正例。

| 互斥主类别 | 句数 | 生成条件 |
|---|---:|---|
| 大小写 | 1500 | 首字母、全大写、全小写、随机混合，有实际变化 |
| 空格与拼接 | 1200 | 0、1、2、3、4 个横向空白，含 Tab |
| 连字符 | 800 | 两种宽度，左右空白四种组合 |
| 宽度 | 800 | 部分及全部全角英数、全角空格 |
| 混排与多命中 | 1000 | 中文、emoji、同句长短变化、合法与受保护命中共存 |
| 标准形式 | 700 | 已等于目标，含低优先级竞争规则 |
| 非法连接和边界 | 1000 | 5 空格、换行、双横线、下划线、标识符、词内拆分 |
| 保护区 | 1000 | 路径、URL、命令、参数、邮箱、密钥样式、代码 |
| 自然语言歧义 | 1000 | 500 对同形异义句，每对分别指术语和普通词，固定模拟意图 |
| 规则冲突 | 600 | 同层异目标、同层同目标、跨层遮挡、区间交叉 |
| Unicode 和极端输入 | 400 | 组合字符、重复前缀、长连接、非白名单兼容字符 |

按规则集和原文去重，配对样本使用不同上下文。manifest 记录生成器版本、种子、每类数量、族分配、各文件 SHA-256 和模板版本。重复生成字节一致。重复 ID、跨集泄漏、引用缺失、无效范围、哈希或配额变化使 `--check` 失败。第 6 节固定矩阵、200 组反馈序列、30 组迁移与事务场景另行生成，不计入 10,000 句。固定矩阵不参与调参或收益统计。

### 1.2　预期结果与评分器自检

每句保存 id、family、category、rule_set、text、intent_text、intent_edits 和按实验组索引的 expected。规则用稳定 rule_key，建库时映射实际 ID 和 revision。下例展示混合组 E 的期望片段，生成器为全部组展开。reason 在预览中逐候选核对，普通 correct 不要求额外诊断字段。

```json
{"id":"mm-001","family":"opencode","category":"hyphen","rule_set":"oc","text":"我用OPEN-CODE写代码","intent_text":"我用Opencode写代码","intent_edits":[[6,15,"Opencode"]],"expected":{"E":{"text":"我用Opencode写代码","applied":[{"rule_key":"oc1","from":"OPEN-CODE","to":"Opencode","source_bytes":[6,15],"display_bytes":[6,14]}],"reason":"matched"}}}
```

从模板中的前缀、原始槽位、目标槽位和后缀分别拼接输入与输出，用各段 UTF-8 编码长度累计两套坐标。预期命中由构造时的变体标签和模式允许表决定，冲突模板预设赢家或保留区间。禁止调用生产匹配器、参照匹配器或用新版输出回填答案。自然语言模板单独保存意图，例如普通句 `Please open code examples.` 的 intent_edits 为空，即使显式 normalized 规则会替换。

增加 `scripts/test_replay_match_mode.py`。注入漏改、多改、错目标、错位置、错归属、重复 applied、截断 UTF-8、超时和缺行，逐项断言计数与失败退出码。仅归属错误也必须触发契约失败。先用当前版验证 A 组，再锁定数据清单。dev 用于实现，validation 用于选择推荐策略，冻结后再跑 holdout。修复后复跑须披露之前的失败与数据版本，禁止删除难例。

## 02　匹配算法选型与依赖

先读 `docs/dependencies.md`。先写 3.2 的朴素参照实现，再在 `crates/memory-core/benches/engine.rs` 对比两种候选验证方式。共同使用 Aho-Corasick 找首片段，分别用锚定 Regex 和逐段有限连接符检查。按第 7 节测量构建加首次匹配、复用和峰值内存。只比较差分零偏差的实现。优先满足 1,000 条冷启动预算，性能接近时选依赖少的逐段检查。两者均超预算时先共享前缀，重测后决定。最终用真实 CLI 复核，保留一条生产路径。仅将入选依赖加入 workspace，更新锁文件和依赖说明。

| 库与资料 | 状态和接入位置 | 具体任务 |
|---|---|---|
| regex 1 | 候选验证器，入选后才成为直接生产依赖 | 将规则片段逐个 escape，生成受限表达式，校验 normalized 的合法连接位置和真实命中范围 |
| [aho-corasick 1.1](https://github.com/BurntSushi/aho-corasick) · [搜索 API](https://docs.rs/aho-corasick/latest/aho_corasick/struct.AhoCorasick.html) | CLI 已有可选 index，core 直接接入 | 批量查找忽略 ASCII 大小写的字面词和 normalized 首片段，返回候选起点，消除逐条正则扫全文 |
| [unicode-normalization 0.1](https://github.com/unicode-rs/unicode-normalization) · [UnicodeNormalization](https://docs.rs/unicode-normalization/latest/unicode_normalization/trait.UnicodeNormalization.html) | CLI 已有可选 unicode，core 复用同版本 | 仅对允许的全角英数、空格、连字符逐字符执行 nfkc，记录原文映射。禁止全文 NFKC |
| [unicode-segmentation](https://github.com/unicode-rs/unicode-segmentation) | core 已有 | 复用现有字素计数与单字素限制，补组合字符测试 |
| [criterion](https://github.com/bheisler/criterion.rs)、[proptest](https://github.com/proptest-rs/proptest) | 已有测试依赖 | 扩展 engine 基准，对优化路径与朴素参照实现做差分测试 |

保留 CLI 的 index、unicode 开关对原功能的含义。core 三种模式在所有构建中语义一致，即使关闭 CLI 默认特性也不能静默退回 exact。记录新增常驻依赖带来的二进制体积变化。现有 rapidfuzz、pinyin 继续服务建议。暂不新增 convert_case、fst、strsim，避免未验证的分词与重复依赖。

**验收**　运行 cargo tree -d 和 cargo tree -e features，核实直接依赖、重复版本及 feature 来源。默认、无默认和全特性构建均能使用三种模式。

## 03　实现匹配内核

### 3.1　冻结规则契约

新增 MatchMode，序列化名称固定为下表取值。缺字段默认 exact，显式未知值报错。推荐值只用于展示，不自动改变已有模式。

| 模式 | 可变内容 | 保持不变的部分 |
|---|---|---|
| exact | 无 | 完整沿用现有匹配语义 |
| case_insensitive | 仅 ASCII 英文字母大小写 | 空白数量、标点、宽度、其他文字 |
| normalized | ASCII 大小写、允许的全角形式、来源已标出的词间连接 | 字母顺序、词内边界、其他符号 |

首版 normalized 只接受由 ASCII 英数词段及约定分隔符组成的来源，先做白名单宽度转换。无分隔符的来源只允许大小写与宽度变化。明确拒绝首尾分隔符、空词段和不支持的来源，提示改用 exact 或 case_insensitive。不要自动拆分 OpenCode、Neovim、ChatGPT。中文谐音沿用 exact。

输入连接符固定为零至四个横向空白，或一个短横线及两边各零至一个横向空白。来源中标出词段边界时也采用此语法，但连接符至少占一个字符，连续合法空白视为一个连接符。横向空白限普通空格、Tab、全角空格。短横线限 ASCII 连字符和全角对应字符。禁止换行、双连字符、下划线、斜杠和任意标点。上限集中定义并覆盖边界测试。

例如来源 Open Code 在宽度转换后的视图中生成以下受限模式。使用 ASCII 大小写规则，不启用全 Unicode 折叠。

```regex
(?i-u:Open(?:[ \t]{0,4}|[ \t]?-[ \t]?)Code)
```

只生成内部表达式，绝不执行用户提供的正则。go、us、it、ai 等短词即使开启 exact 也可能误改自然语言。新建时对两字符及以下的纯英文词默认只推荐精确模式并展示风险，自动学习不得扩大范围。人工明确选择宽松模式时要求预览确认。保留单字素禁止全局自动改写的限制。

### 3.2　候选生成与定位

1. 在原文上调用 find_protected_spans。全 exact 请求直接复用旧路径，保留 match_indices 对重叠项的既有行为。
2. 为宽松规则增加可复用的 CompiledMatcher。case_insensitive 在原文上扫描。normalized 仅在存在相关规则时建立宽度转换视图，保留分隔符，不删除空白。记录每个视图字符起止字节与原文字节边界。纯 ASCII 输入可直接借用原文。
3. 先写测试用的朴素参照实现，枚举合法字符起点并验证。生产实现按视图分开构建 AhoCorasick，使用 ascii_case_insensitive(true)、MatchKind::Standard 和 find_overlapping_iter。相同前缀映射到规则列表，不能覆盖彼此。
4. 在 normalized 首片段命中处锚定第 02 节选出的验证器。依次消费词段和合法连接，禁止向后另找起点。按规则最大长度限制搜索窗口，截断位置必须落在 UTF-8 边界。不要逐候选编译。大量相同首词时测量候选膨胀。
5. 将命中两端映回原文，不能用 start + source.len() 推算结束位置。先检查保护区相交，再做边界检查。宽松模式同时检查全角英数邻接。中文紧邻英文允许匹配，标识符内部禁止替换。
6. 单次 CLI 调用只构建一次索引。回放和批处理复用同一实例。长生命周期缓存须用规则集合、revision、模式及数据库代次失效，不能只看规则数量。构建失败时明确报错或沿用已有降级协议，禁止悄悄丢弃部分规则。

### 3.3　冲突、标准写法与反馈

- 同一原文区间按 exact、case_insensitive、normalized 的顺序取最高有效层。同层同目标合并并稳定选取记录归属，同层不同目标保留原文，记录 ambiguous，禁止低层接管。
- 对不同区间的重叠，先保留精确层，再处理大小写层，最后处理规范化层。每层沿用起点靠前、同起点较长优先。歧义区间也要被占用，防止局部改写。明确测试更短精确词与长宽松词重叠的结果，预览给出原因。
- 原文已等于胜出目标时保留区间，不输出 applied，不再交给更弱规则。所有输出只从原文组装一次。不得对替换结果做递归搜索。
- AppliedRef.from 必须来自 text[start..end]，to 使用规则原始 target。source_bytes 指向输入，display_bytes 指向输出。保留 occurrence_id、rule_id、revision，审计反馈链中所有假设 from 等于 rule.source 的逻辑。归因使用规则 ID 和版本，校验真实命中时使用相应版本的模式。
- 预览中报告 matched、protected、boundary、already_canonical、ambiguous、overlap 等原因。正常纠错响应沿用原协议，默认日志不记录用户全文。

**验收**　下文矩阵全部通过。只运行内核测试时也可构造三种模式，原 exact 快照无变化。

## 04　迁移 SQLite 并打通规则生命周期

1. 在 crates/memory-storage/migrations 新增 0006_match_mode.sql，若编号已占用则顺延。沿用现有事务与备份流程，不修改历史 SQL。同步 migration.rs、版本显示、快照和相关断言。

```sql
ALTER TABLE rules ADD COLUMN match_mode TEXT NOT NULL DEFAULT 'exact'
  CHECK (match_mode IN ('exact', 'case_insensitive', 'normalized'));
```

2. 同步 RuleRecord、ActiveRule、SnapshotRule、ExportRule、批量审批输入及 SQL 投影。逐一核对 map_rule_row 列序、load_active_rules、只读和可写快照、项目增强和降级分支。旧数据只补默认值，不改变 revision、状态、证据、时间或激活关系。
3. 新增、编辑、审批统一走同一套校验。编辑未传模式继承旧值，仅改模式也要递增 revision 并使旧缓存失效。复用既有编辑逻辑处理实验数据、自动策略和过期反馈。相同值重复提交不重复增加版本。审批冲突确认不得绕过运行时歧义保护。
4. 保留原始来源唯一索引。批量审批逐条携带 expected_revision 和模式，事务中重新验证所有规则与冲突，任一项过期则整体回滚。旧客户端缺模式时新建默认 exact，编辑和审批保留当前模式。
5. JSON 导出保留模式，旧数据缺字段按 exact 读取。CSV 兼容 source,target，新增可选 match_mode 列。未知模式给出行号和原因，禁止静默降级。先核对现有严格解析协议，无法向后兼容时显式升级格式并支持读取旧版。项目词典和个人规则导入分别测试，导入词典不能隐式激活个人规则。
6. **只含标准词的 TXT** 沿用词典建议入口。对 GitHub 可预览生成 github → GitHub 的 case_insensitive 规则，对 Opencode 可由用户指定 Open Code → Opencode 的 normalized 规则。生成来源等于目标时只保留词典项，不插入空操作规则。全小写标准词可使用不同大小写的显式来源，经确认再激活。自动拆词仅作后续研究。本期不移除数据库 CHECK，也不建立第二套术语表。

**验收**　用旧版本创建 active、paused、pending、disabled、rejected 及关联证据，新版升级两次，确认幂等。模拟失败、并发打开、旧只读库访问和备份恢复，执行 integrity_check、foreign_key_check。导出后在空库重新导入，逐项比较模式和实际纠错结果。

### 4.1　撤销与反馈专项

在 `crates/memory-storage/src/repository.rs` 搜索两处 `rule.source != restored` 和反馈归因的 `rule.source != app.from`。统一调用 core 的整段匹配校验，必须消费完整 from，保留目标、活动状态、revision、显示切片和原有撤销判定。不能仅验证子串。协议未提供可信原文时无法证明客户端声称的合法变体确实出现过，报告这个限制。区分实际命中文本与持久化规则来源，聚合仍按原规则和版本。

生成 200 组独立事件序列，五类各 40 组，覆盖现有学习策略和手动规则。检查响应和事务前后规则、证据及反馈计数。

1. 合法恢复 `OPEN-CODE` 时原规则暂停一次，revision 加一，新增 reverted 证据，无反向规则和别名。
2. 同句多次命中只恢复一处，另测重复提交，同一事件不重复计数。
3. 改模式后提交旧 revision，或规则已禁用、已删除，当前规则不受影响。
4. 非法来源、额外前后缀、错误目标、错位或断开的 UTF-8 范围不能使规则暂停。
5. 保留替换、改为第三词、polish 编辑不得误判为精确恢复。检查 observe 无应用、protect 拦截后显示范围重算正确。

30 组存储场景按升级和恢复、并发审批、批量变更、导入导出、确认失败、反向清单各 5 组生成。比较业务表有序快照，覆盖旧库备份 0600、已有备份不覆盖、中途失败回滚、跨进程过期版本和并发写入。恢复演练限临时目录。

## 05　CLI、审批、预览和批量升级

### 5.1　从一次人工编辑获得规则建议

当前 `Open Code → Opencode` 可被拆成 ` C → c` 并按 single_grapheme 跳过。只给 approve 增加参数无法覆盖该路径。在 `crates/memory-core/src/guard.rs` 附近增加纯函数，使用现有 diff 的两侧范围向外恢复最小完整英文术语。只考虑两侧 ASCII 英数序列经许可的大小写、宽度与连接转换后相同且不同于原文的编辑。要求来源按推荐模式能完整匹配目标的对应形式，词内拆分或无法唯一归并时放弃推荐。不得跨保护区、已归因撤销、独立改写或换行。保留原始 decisions 和无损重建。

在 `crates/memory-cli/src/protocol.rs`、`commands.rs` 和存储 learn 返回值中增加可选 `rule_suggestions`，每项含 source、target、recommended_match_mode、reason 及原始两侧范围，learn 另带 segment 索引。仅对启用增强且 learning_guard 开启的人工 ASR 修改返回，analyze 仅作无库预览。保留已有 format_preferences，按区间去重。不得凭提示写 pending、正票或激活规则。用户确认前先以当前快照预览，再扩展 `memory confirm` 的 add/approve 输入接受 match_mode，复用原事务检查代次、关联版本、拒绝、禁用与冲突。旧客户端缺字段遵循第 04 节。

**闭环验收**　在临时库依次提交 analyze、learn、preview、confirm、重启后 correct、恢复原文再 learn。验证 Open Code 和 git hub 推荐 normalized，chatgpt 推荐 case_insensitive，go 推荐 exact 且提示风险。取消、过期确认、受保护编辑、polish、observe 及关闭增强分别验证无意外应用或激活。用户仅同意 exact 后不得扩大范围。

### 5.2　管理接口

下列为拟实现接口。遵循现有 clap 和 JSON 错误格式。命令行及文档统一使用下划线枚举值，避免 clap 默认连字符造成不兼容。

```bash
s2t-memory memory preview --source "Open Code" --target "Opencode" \
  --match-mode normalized --text "我在用OPEN-CODE和OpenCode"

s2t-memory memory add --source "Open Code" --target "Opencode" \
  --match-mode normalized

s2t-memory memory review --group-by-term
s2t-memory memory approve "$RULE_ID" --expected-revision 3 --match-mode normalized
s2t-memory memory edit "$RULE_ID" --match-mode case_insensitive --expected-revision 4
```

- Add、Edit、Approve、ApproveBatch 支持模式。Edit 支持仅改模式，保留未传的来源和目标。List、Review 展示当前模式、推荐模式、理由、覆盖示例及潜在冲突。交互层可提供“采用推荐”“仅精确”“修改模式”，机器接口不弹交互提示。
- Preview 使用正式匹配器，对比当前规则集和拟变更后的规则集。传入原文时显示真实命中、前后文本、字节范围和跳过原因。未传时生成示例并明确标为模拟。预览不得写库、触发清理或更新学习统计。
- 推荐启发式先检查短词和符号，再判断显式多词边界。Open Code、Neo Vim、Git Hub 推荐 normalized，chatgpt 推荐 case_insensitive，牛维姆、go、us 推荐 exact。存在碰撞时展示相关 rule_id 和目标，默认不批量升级。
- 批量升级建议新增 memory mode-preview 和 memory mode-apply。前者读取显式 ID 列表及可选本地 JSONL 样本，输出可审阅清单，包含 db_generation、规则 ID、预期版本、原模式、新模式和冲突。后者只处理清单勾选项，在事务中校验代次、版本、旧模式和最新冲突。不能把清单当成可信 SQL 或未经校验的规则内容。回滚使用反向清单和变更后的 revision，避免覆盖之后的编辑。
- 回放 JSONL 每行至少包含 text，可选 expected。无标注时只报新增命中、变化句数、冲突、保护拦截和典型差异。有标注时另报整句正确率及由对变错的样本。不得把命中率当准确率。历史库无原文时接受用户显式提供的本地样本，不推测缺失内容。默认只输出汇总，明细需显式开启。

**验收**　使用真实 CLI 和临时 SQLite 完成添加、重启、纠错、撤销反馈、改模式、禁用、审批、导出、导入、批量预览、升级及反向恢复。验证预览前后所有业务表一致。过期 revision、错误代次、非法模式和未知 ID 均不能部分写入。

预览补充两项限制。来源 `OpenCode` 不推断 `Open Code`，列出不覆盖的示例。短 exact 压制长规则时在 overlap 下标明 `shadowed_by_exact` 和获胜 ID。两字符及以下纯英文词放宽模式必须先预览，返回绑定代次、规则内容、模式和相关版本的 preview_token，在写事务内复核。直接添加、编辑、审批、确认、导入激活及批量升级均不得绕过。批量清单附同等校验信息，过期重新预览。

## 06　必须通过的回归矩阵

除特别标注外，使用 Open Code → Opencode。表中“替换”表示输出用户指定的 Opencode 并生成一条 applied，“保留”表示零条。每组变体分别运行。

| 输入 | exact | case_insensitive | normalized |
|---|---|---|---|
| Open Code | 替换 | 替换 | 替换 |
| open Code、OPEN CODE、open code | 保留 | 替换 | 替换 |
| OpenCode、opencode、open-code、OPEN-CODE | 保留 | 保留 | 替换 |
| open 后接 2 或 4 个空格再接 code | 保留 | 保留 | 替换 |
| Ｏｐｅｎ　Ｃｏｄｅ、Open－Code、open - code | 保留 | 保留 | 替换 |
| Opencode | 保留 | 保留 | 保留 |
| o pen co de、open.code、open_code、open--code | 保留 | 保留 | 保留 |
| 两词之间为换行或 5 个空格 | 保留 | 保留 | 保留 |
| MyOpenCode、OpenCodeServer、ＡOpenCode | 保留 | 保留 | 保留 |
| 我用OpenCode写代码 | 保留 | 保留 | 替换 |
| https://example.org/open-code、/bin/open-code、行内代码 | 保留 | 保留 | 保留 |

额外场景必须形成永久回归用例。

1. 输入 `我用OPEN-CODE🚀和open  code` 得到 `我用Opencode🚀和Opencode`。第一处 source_bytes 为 [6,15)，display_bytes 为 [6,14)。第二处验证前次替换引起的偏移。逆序按 display_bytes 用 from 回填，逐字节还原原文。
2. 同时存在 Open Code → Opencode 与 Open-Code → OpenCode 两条 normalized，输入 open code 时保留并报告歧义。另加精确规则 open code → 工具甲 后只采用精确规则。规则乱序运行结果一致。
3. 精确规则 Code → 代码 与宽松规则 Open Code → Opencode 同时命中 open Code，按本期优先级输出 open 代码，预览必须展示被压制的长规则。另测同层长词优先。
4. 精确规则 Alpha → Beta、Beta → Gamma，输入 Alpha 只输出 Beta。不要将跨多次调用的全局幂等作为所有规则的性质。
5. 使用真实保护逻辑覆盖命令、URL、邮箱、代码围栏、路径和相邻普通文本。验证受保护的一处不会影响同句其他合法命中。
6. 组合字符、emoji、全角字母、空输入、超长连接符、重复前缀、正则元字符、单字素和中文短语均不崩溃。随机生成规则与文本，比较参照实现和优化实现，断言边界有效、区间有序不交叠、未命中内容逐字节一致。
7. 保存 OPEN-CODE 的反馈后，检查证据归属原规则，不能自动创建另一条大小写别名。旧 revision 的反馈按既有过期策略处理。

### 6.1　对照回放

用相同规则和样本分别初始化独立临时库。A 为冻结的 schema 5 旧版，B 为新版全 exact，C 对可放宽的英文来源仅启用 case_insensitive，D 对合法且可放宽的来源启用 normalized，其余保留 exact，E 按第 05 节推荐且模拟用户确认。C 至 E 的短词、未确认和有碰撞的升级保持 exact。专门的冲突场景由固定规则集显式建库，单列报告，不混入推荐收益。记录每组模式数量及排除原因。A/B 对齐生成的规则 ID 后比较，迁移前后同库副本直接比较 ID 和 occurrence_id。

逐句调用真实 correct。先比较各组自己的协议期望，再统一对照 intent_text 与 intent_edits。每次替换按原文区间和目标一对一配对，重复输出最多配对一次。错位置或错目标计一个 FP 和一个 FN。按类别和实验组输出分子、分母及全局微平均。零分母标 N/A，必须有样本的分组为空判验收不完整。

| 指标 | 计算 |
|---|---|
| Precision / Recall | TP/(TP+FP)，TP/(TP+FN) |
| F1 | 2TP/(2TP+FP+FN) |
| 整句正确率 | 输出逐字节等于 intent_text 的句数 / 参评句数 |
| 负样本误改率 | 应完全保留却改动的句数 / 应完全保留的句数 |
| 净收益 | A 错 E 对句数减 A 对 E 错句数，另列同对、同错和新增 FP |
| 遮挡率 | 被 exact 压制的宽松候选数 / 通过保护和边界检查的宽松候选数 |

### 6.2　发布判定

- **契约硬门槛**　全部组在各自模式契约下逐例通过。A/B 零回归，保护区违规、边界违规、歧义误改、标准形式无效应用、错误归属、非法坐标、重建失败、错误暂停和未授权激活均为零。矩阵、200 组反馈、30 组存储场景及至少 10,000 轮独立随机差分全部通过。缺行、超时、程序失败不能当作保留原文。
- **推荐策略硬门槛**　E 在 holdout 的明确意图集（排除自然语言歧义和专门冲突两类，共 1,680 句）Precision ≥ 99.5%，Recall ≥ 95%，负样本误改率 ≤ 0.5%，净收益 > 0。此集的正例必须在声明支持范围内，不能事后按是否命中过滤。支持且无冲突的大小写、连接和宽度变体各自召回率 100%。未达标则修复并复测，不自动降线。
- **语义风险单列**　另报 holdout 的 100 对同形异义样本、120 句冲突及完整 2,000 句的所有指标和 A→E 回归清单。普通词与术语同形时静态规则可能同时命中，此项用于披露推荐风险，不作为匹配器契约失败。出现普通词误改的术语族在本次模拟批量升级中必须单列警告，不能默认勾选。禁止根据 holdout 标签修改 E 组再重算本轮成绩。不得声称达到真实语音准确率。

拟新增命令如下。先分别以 dev 和 validation 完成回放，再按下列命令正式验收。宽度正例用明确推荐 normalized 的多词来源，无分隔符单词的宽度能力在 D 组单独验证。报告写入 `docs/reports/match-mode-evaluation.md`，附 manifest 哈希、二进制版本、每组原始计数、失败样本 ID、复现命令和未验证项。任何硬门槛失败均非零退出。

```bash
cargo build --release --locked -p memory-cli --bin s2t-memory
python3 scripts/test_replay_match_mode.py -v
python3 scripts/test_match_mode_e2e.py --bin target/release/s2t-memory --baseline "$BASELINE_BIN"
python3 scripts/replay_match_mode.py --baseline "$BASELINE_BIN" --bin target/release/s2t-memory --data testdata/match-mode --split holdout
```

## 07　性能、发布与回滚

在同一机器、同一工具链和 release 配置下比较基线。测试 100、1,000、10,000 条规则，另做 100,000 条压力观察。输入覆盖短句、长段、零命中、高命中、同前缀密集和全角文本。分别测全 exact、混合和全 normalized。记录编译耗时、首次 CLI 端到端、复用索引后的 P50/P95、峰值内存、候选数及二进制体积。不要只报告自动机扫描时间。

新增 `scripts/bench_match_mode.py`，沿用 `scripts/bench_cli.py` 的隔离方法。混合组按 50% exact、25% case_insensitive、25% normalized 播种。每组预热 20 次，正式 200 次，重复 3 轮。每次启动新进程，包含读库、构建和序列化。记录每轮 P50/P95/P99、最大值和超时数，按排序后向上取整的分位位置计算。500 ms 超时保留记录，强制组任一超时判失败。

**硬门槛**　同机 release、1,000 条规则、固定 128 字节 ASCII 短句（零命中与单命中分别测试），三种规则组合每轮端到端 P95 ≤ 50 ms。全 exact 内核三轮 P50 的中位数相比旧版回退 ≤ 10%。100 条混合 P95 ≤ 30 ms、10,000 条混合 ≤ 150 ms 为观察目标。十万条只记录压力表现。禁止跳过候选换取速度。

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets --all-features --locked
cargo +1.89.0 check --workspace --locked
cargo test --workspace --locked
cargo test --workspace --all-features --locked
cargo test -p memory-cli --no-default-features --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip
cargo bench --locked -p memory-core --bench engine
cargo build --release --locked -p memory-cli --bin s2t-memory
python3 scripts/test_nlp_e2e.py
python3 scripts/test_term_e2e.py
python3 scripts/test_dictionary_e2e.py
python3 scripts/test_dictionary_skill.py
python3 scripts/bench_match_mode.py --baseline "$BASELINE_BIN" --bin target/release/s2t-memory
```

每阶段先跑关联测试，再跑累计回归。发布前补充 README、CLI 示例、迁移说明、模式限制和结果报告。报告包含实际命令、工具链、通过与失败数量、未验证项、基准表、回放差异及恢复演练，禁止填入模拟成绩。

**交付检查**　主工具链为仓库固定的 1.100.1。同步 `docs/protocol-v1.md`、`docs/operations.md`、依赖说明、setup、帮助和版本。检查 setup、analyze、dictionary 三个 Skill 的 SKILL.md、references、refresh.py 与 evals/cases.json，更新受影响内容并在临时目录验证，记录不改的理由。外部 S2T.nvim 可用时运行仓库约定的 headless 回归，缺失时标未验证。

**本机部署**　仅当开发及强制验收通过后安装 release 到 `~/.local/bin/s2t-memory`，同步已变更的全局或项目 Skills。核对安装路径、`--version` 和 `setup`。已有本机库时显式执行 `memory init`，核对 `stats`、库路径与 `memory.sqlite3.bak.v<old>` 路径和 0600 权限。已有备份不得删除或覆盖。无本机库时报告缺失，不新建。个人数据不得用于评价。

**回滚顺序**　个别误改用反向清单恢复变更前模式。若需回退旧二进制，先停写并备份升级后数据，再在独立目录恢复迁移前备份并核对代次与记录数。旧版不得直接打开新版库。说明恢复备份可能丢失升级后变更，保留新版副本供后续对账。

## 可直接下发给开发 Agent 的指令

按 01 至 07 顺序实现。先阅读仓库约定并记录基线，每阶段完成后运行测试、修复真实问题、执行累计回归，通过后自动进入下一阶段。用真实 Rust CLI、临时 SQLite 和旧版生成的数据库完成端到端验证。保持旧规则 exact，禁止自动升级用户数据或将相似度候选直接用于纠错。新库必须实际接入执行路径并提供测试。最终提交代码、迁移、文档、永久回归用例和验证报告，明确列出未通过项及原因。
