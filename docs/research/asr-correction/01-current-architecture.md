# 01 · 当前 s2t-memory 架构与源码审计

- 审计日期：2026-12-20
- 被审计仓库：`/Users/pittcat/Dev/lua/s2t-memory`
- 被审计提交：`bdc63ce95d394c3e9bd95a420ad3919ee62ae4bb`（`test: cover setup help and installation instructions`）
- 版本握手：`s2t-memory 0.1.0 (protocol 1, schema 2)`（`crates/memory-cli/src/commands.rs:20`）
- 许可证：MIT（根 `LICENSE`）
- 证据等级标注：【源码已验证】【实际运行已验证】【源码推断】【未验证】【建议】

> 本文只描述**源码中真实存在**的能力。`AGENTS.md` 与 `README.md` 中关于早期 v1 的描述已落后于 schema 2 实现（例如 `AGENTS.md` 仍写 `CURRENT_SCHEMA_VERSION = 1`、`VERSION_STRING = "(protocol 1, schema 1)"`、中文同音"内置保守音节表"，而实际源码已升级为 schema 2 并新增 shadow/auto 实验；`README.md` 已更新）。下文以源码为准。

## 1. 总体分层

依赖方向单向：`memory-cli` → `memory-storage` → `memory-core`（`Cargo.toml` workspace 三个成员，edition 2021，MSRV 1.89，固定工具链 1.100.1）。

| Crate | 职责 | 关键文件（行数约值） |
|---|---|---|
| `memory-core` | 无 I/O 纯函数库：UTF-8 字素/字节映射、Myers diff、无损重建、学习分类与保护、实验特征（英文近形 / 中文同音）、策略阈值、精确匹配与范围追踪 | `model.rs`(307)、`diff.rs`(353)、`boundary.rs`(555)、`learning.rs`(589)、`matching.rs`(146)、`features.rs`(802)、`policy.rs`(139)、`lib.rs`(19) |
| `memory-storage` | 全部 SQLite 访问：连接/权限/迁移、单事务 `learn`、审计状态机、去重、保留期清理、导出导入、影子评估/观察/竞争/策略切换 | `db.rs`(376)、`migration.rs`(30)、`repository.rs`(1956)、`experiment.rs`(1388)、`error.rs`(70)、`migrations/0001_init.sql`(43)、`0002_learning.sql`(81) |
| `memory-cli` | 二进制 `s2t-memory`：clap 子命令、stdin/stdout 单 JSON 协议、错误码、惰性打开数据库 | `main.rs`(60)、`protocol.rs`(102)、`commands.rs`(596) |

外部依赖（`docs/dependencies.md` 与本次读取的 `Cargo.toml` 一致）：`serde`/`serde_json`、`similar 3.3`（`capture_diff_slices` + `Algorithm::Myers`）、`unicode-segmentation 1.14`、`thiserror 2`、`rusqlite 0.44`（`bundled`，静态编入 SQLite）、`time`、`clap 4.6`。没有异步运行时、没有网络、没有分词/拼音库、没有模型。

## 2. Unicode 与字节范围语义

- `GraphemeTable`（`crates/memory-core/src/diff.rs:10-54`）用 `unicode_segmentation::grapheme_indices(true)` 构造字素切片与并行 UTF-8 字节偏移表，`offsets` 长度为 `graphemes.len() + 1`，末项恒为 `text.len()`；`byte_range()` 校验字素边界和 UTF-8 字符边界（`diff.rs:41-53`）。
- 协议范围是 0 起始 UTF-8 字节半开区间 `[start, end)`，序列化为两元素数组；`ByteRange::deserialize` 拒绝 `start > end`（`model.rs:92-125`）。
- 输入上限：每侧最多 16 KiB 且 4096 个扩展字素，超限整批放弃（`model.rs:6-8`、`diff.rs:56-65`）；`learn` 最多 8 个阶段（`model.rs:8`、`repository.rs:829`）。
- `reconstruct_after` / `reconstruct_before` / `verify_reconstruction`（`diff.rs:238-306`）双向重建；任何一侧不匹配返回 `reconstruction_mismatch` 并整批拒绝。
- 单测覆盖空串、emoji ZWJ 组合、CRLF、组合重音（`diff.rs:326-352`、金样最后一条）。

## 3. Diff 与候选提取（`analyze`）

### 3.1 流程（`crates/memory-core/src/learning.rs:40-213`）

1. 校验两侧大小，相同文本直接返回空分析（`learning.rs:46-53`）。
2. 以**字素切片**为元素运行 `similar` 的 Myers diff（`diff.rs:78-83`），`raw_from_ops` 将连续的 Delete/Insert/Replace 合并为单个 `RawChange`（`diff.rs:97-193`），保留空格、换行、标点与大小写。
3. `verify_reconstruction` 双向校验。
4. **先处理 `applied` 反馈**（`handle_applied`，`learning.rs:228-352`）：对 `correct` 返回过的 `AppliedRef.display_bytes`，若用户完整改回 `from` 且上下文唯一则产生 `reverted`（附 `rule_id`/`revision`）；部分改写、整段删除、重复出现位置歧义产生 `uncertain`（`revert_uncertain`/`applied_deleted`/`ambiguous_alignment`）；显示文本与 `applied.to` 不符为 `stale_applied_ref`。**不生成反向候选**。
5. **拉丁规范化分组**（`learning.rs:78-126`）：把同一短语内相邻的零散改合并，如 `neo vim → Neovim`、`github → GitHub`，仅在规范化后相等时产出 `candidate`，原因 `case_normalization`（忽略大小写相等）或 `separator_normalization`（去除空格/点/横线/下划线后忽略大小写相等）（`latin_normalization`，`learning.rs:469-486`）。
6. **其余原始变化**：先做 ASCII 标识符边界扩展（`boundary::expand_identifier_bounds`，`boundary.rs:369-395`；仅当两侧均为 ASCII 术语字符/横向空白；CJK 不吸收），再做单字素对多字素时的共享前缀扩展（`shared_term_prefix_extension`，最多两个非停用词 token，`boundary.rs:471-555`）。
7. `classify_change`（`learning.rs:499-589`）按**固定优先顺序**分类：空白→密钥→URL→路径→命令→参数→数字/中文数词→否定→长改写（>24 字素或 >80 字节）→纯插入/纯删除（重复子串歧义为 `ambiguous_alignment`）→单字素（任一侧 ≤1 字素）→CJK 到带内部大写拉丁词且源 ≥4 字的拆分歧义（`ambiguous_split`）→拉丁到拉丁（规范化候选，否则 `english_to_english` 跳过）→CJK 到拉丁（`term_like` 候选）→其余 `non_term_replacement` 跳过。保护优先于学习。
8. 每条原始变化恰好归属一个 decision；`decisions[i]` 与 `analyze_detailed` 的 `ranges[i]` 一一对应，`ranges.protected` 记录是否属于受保护原因（`learning.rs:215-226`）。

### 3.2 边界/保护实现（`crates/memory-core/src/boundary.rs`）

- ASCII 术语字符：`[A-Za-z0-9.+#_-]`（`boundary.rs:24-26`），同时也是标识符边界字符（`boundary.rs:29-31`）。
- `looks_like_secret`（`:255-296`）：关键字（password/secret/token/api_key/bearer/authorization/private key/ssh-rsa/begin/sk-）或 ≥32 位 token 或 ≥20 位含大小写数字的 token。
- `looks_like_url`（`:218-231`）：`://`、`www.`、`mailto:`、常见 TLD 后缀。
- `looks_like_path`（`:189-216`）：`/`、`./`、`../`、`~/`、`\\` 开头或字符间 `/`、`\` 两侧为路径字符。
- `looks_like_command`（`:233-253`）：`$`、反引号、`&&`、` | `、`||` 或常见命令前缀（sudo/git/cargo/npm/…）。
- `looks_like_parameter`（`:145-187`）：`--flag`、token 开头 `-x`、`key=value`。
- `contains_numeric`（`:104-106`）：ASCII 数字、全角数字、中文数词（零〇一二三四五六七八九十百千万亿两兆大写数字）。
- `contains_negation`（`:108-124`）：中文否定字（不没别勿未非无莫）与英文否定词（not/no/never/without/don't/…）。

### 3.3 已知局限（源码事实）

- 仅**精确文本**匹配与字素级 diff；不做拼音、发音、模糊匹配或语义判断。
- 英文到英文的非规范化改写一律 `english_to_english` 跳过（`learning.rs:577-582`），因此 `Cloud → Claude` 这类替换不会产生普通候选；但实验特征层会为等长 ≥4 且距离 1 的纯 ASCII 近形词生成 `latin_near` 观察（见 §5）。
- 中文到中文替换一律 `non_term_replacement` 跳过，只有等长 2–8 汉字且同音节时才进入实验特征 `cjk_homophone`（送审但禁止自动）。
- 单字素规则永不自动应用（`matching.rs:45-47`），单字素修改不产生普通候选。
- `analyze` 拒绝超限输入而不是截断；错误信息不含正文。

## 4. 精确匹配（`correct`）

`crates/memory-core/src/matching.rs:37-105`：

1. 跳过空 `source`、`source == target`、≤1 字素规则（`:41-47`）。
2. 对每条规则在**原始输入文本**上 `match_indices` 找全部出现（`:48`）。
3. 完整边界检查（`has_complete_boundary`，`:120-146`）：若 `source` 首/尾字符是 ASCII 标识符字符，则前后相邻字符也不能是标识符字符 → `Go` 不匹配 `Google`/`Django`；CJK 边缘不受此限制。
4. 受保护上下文检查（`is_protected_occurrence`，`:107-118`）：token 或整行命中 path/URL/secret/parameter/command 样式则跳过。
5. 排序确定性（`:60-66`）：`start` 升序 → `end` 降序（同起点最长）→ `rule_id` → `revision`。
6. 交叉冲突跳过：一旦选中，其后起点小于 `last_end` 的候选丢弃（`:68-78`）。
7. 单遍从原始位置拼接输出（`:80-104`），**不对输出递归匹配**；`AppliedRef` 记录 `occurrence_id = occ-<rule_id>-<start>-<end>`、`rule_id`、`revision`、`from`、`to`、`source_bytes`、`display_bytes`。

`correct` 命令（`crates/memory-cli/src/commands.rs:238-278`）只读打开数据库 → 单读事务 `active_snapshot()`（`repository.rs:371-386`）→ `observe: true` 只返回代次与原文 → 否者调用 `correct`。任何打开/读取错误或未初始化/旧 schema/损坏/未来 schema 都调用 `degraded_correct`（`:269-278`）：退出码 0，返回原文、`applied: []`、`db_generation: null`、`not_ready: true`，stderr 输出稳定错误码。只读打开用 `SQLITE_OPEN_READ_ONLY | NO_MUTEX`，`PRAGMA query_only = ON`，`busy_timeout = 2000ms`，不执行迁移（`db.rs:272-311`）。

## 5. 实验特征层（schema 2 / shadow / auto）

来源：`crates/memory-core/src/features.rs`、`policy.rs`、`crates/memory-storage/src/experiment.rs`、`repository.rs:1062-1653`、`migrations/0002_learning.sql`。

### 5.1 四类实验类别与阈值

定义在 `features.rs:10-96` 与 `policy.rs`：

| 类别 (`Category`) | 识别条件 | 送审票数 (`review_votes`) | 动态 auto 阈值 (`votes, days`) | 目标资格要求 |
|---|---|---:|---|---|
| `case_separator` | 拉丁规范化（大小写/分隔符） | 1 | (2, 1) | 否 |
| `term_like` | CJK → 拉丁术语 | 1 | (3, 2) | 是：目标含数字/内部大写/分隔符之一，或被其他人工确认 active 目标确认 |
| `latin_near` | 纯 ASCII 标识符、等长 ≥4、小写 Levenshtein 距离 = 1 | 2 | (3, 2) | 同 `term_like` |
| `cjk_homophone` | 2–8 汉字等长、无声调音节序列完全相同 | 3 | 禁止自动 (`None`) | — |

- `is_technical_target`（`features.rs:342-359`）：ASCII 数字、`. + # - _`、内部大写或 camel 边界。
- 中文同音使用自撰小型保守无声调表（`SYLLABLE_GROUPS`，`features.rs:442-802`）与硬编码多音字表（`POLYPHONIC_CHARS`，`:440`）；多音字或表外字返回 `polyphonic_or_unknown`/`missing_pinyin`（记为跳过原因），**不猜音**。
- `extract_candidates`（`features.rs:116-216`）只读取 `analyze_detailed` 结果，不改 v1 `analyze` 输出；受保护 decision 不进入特征；`skipped` 中的 `single_grapheme`/`non_term_replacement` 若为 2–8 等长汉字对会尝试同音特征；单字对单字时最多向左右各扩 1 个相同汉字（窗口 ≤3 字，`features.rs:394-436`）。

### 5.2 存储 schema 2（`0002_learning.sql`）

新增表：`policy_state`（单行，`mode ∈ legacy|shadow|auto`、`policy_version='dynamic-v1'`、`auto_confirmed_version`）、`rule_meta`（`rule_id`、`experiment_policy_version`、`confirmed_revision`、`auto_policy_version`、`auto_revision`）、`observations`（按 `(scope, source, target, utterance_id)` 唯一，含 `category`、`occurrences`、`feature_version`、`received_at`、`received_date`）、`daily_stats`（按 `day, strategy, category, outcome` 计数：`consistent|conflict|unknown|excluded_applied|excluded_protected|excluded_overturned`）、`skip_daily`、`telemetry_daily`、`competitions`（按 `(scope, source, target, utterance_id)` 唯一）。

### 5.3 三种策略模式

- **legacy**（初始化/升级默认）：`learn` 走原始 v1 流程（`repository.rs:884-1060`）：任何 `candidate` 立即建立/追加 `pending` 规则（不投票、不去重跨录音）；仅 `stage == "asr"` 参与；后续阶段推翻的候选（`final_text` 不含目标或后续阶段移除目标）记为 `overturned`；`rejected`/`disabled` 规则对应词对被抑制；精确改回暂停当前 revision 的 active 规则并记 `reverted` 证据（`repository.rs:1014-1047`）。
- **shadow**：`learn_experiment`（`repository.rs:1062-1653`）：
  1. 对每个 asr 阶段 `analyze_detailed` + `extract_candidates`，校验 `applied` 坐标（`applied_coordinates_valid`，`repository.rs:1874-1886`），统计跳过原因。
  2. 在任何写入前加载快照、30 天窗口内的观察聚合（`load_prior_aggregates`，`experiment.rs:504-566`）与竞争记录。
  3. 对 `fixed-1`、`fixed-2`、`fixed-3`、`dynamic-v1`（当前策略版本）四个策略，用**此前**观察预测会 active 的规则（`strategy_candidates`，`experiment.rs:761-818`），再将模拟 `correct` 的结果与本次人工编辑 span 对比，逐 span 记 `consistent`/`conflict`/`unknown`/排除原因（`repository.rs:1214-1291`）；预测前需过滤竞争目标、同源 active、拒绝/禁用/暂停与阈值/资格。此过程幂等且不改规则。
  4. 只把安全人工编辑写入 `observations`（同一录音同词对只一票并记 `occurrences`；`rejected`/`disabled`/`paused` 对应词对抑制）；达到类别 `review_votes()` 才新建 `pending` 规则并写 `experiment_policy_version`（`repository.rs:1356-1384`）。
  5. 处理 revert 暂停（清实验归属、`rule_meta` 与观察/竞争历史）、记录竞争 markers（`:1424-1509`）。
  6. `auto` 模式额外：自动 active 规则遇新竞争 target 暂停并清观察/归属（`:1513-1559`）；仅晋升**本轮实验生成**且早于本事件的 learned pending 规则，要求同版本、新正证据、类别允许 auto、目标有资格、票数与独立天数达标、同源无其他 active、窗口内无竞争目标（`:1563-1637`）。
- **auto**：`set_policy_mode`（`experiment.rs:340-441`）要求当前版本为 `dynamic-v1`、`--confirm-version dynamic-v1` 且 30 天窗口内 `daily_stats` 存在同版本 `consistent` 或 `conflict` 样本（`has_decided_samples`，`:452-468`），否则返回 `confirmation_required` / `policy_version_mismatch` / `policy_not_evaluated`。切回 `shadow`/`legacy` 时把版本/修订仍匹配的自动 active 退回 `pending` 并 `revision+1`、清自动归属（人工确认规则保留）。
- 存在 `reconcile_policy_version`（`db.rs:229/261` 调用）：策略版本变化时退出 `auto`（`experiment.rs` 中实现）。

### 5.4 只读诊断命令

`stats`、`evaluate`、`observations list [--show-words] [--category] [--limit]`、`explain --source WORD`、`memory policy`（只读查询）以及 `setup`（不打开数据库）。只读命令走 `open_readonly`，不创建目录、不迁移数据库；未初始化/旧 schema 返回 `not_ready`。`observations list` 默认隐藏词形；`explain` 仅对显式点名词返回词形与 `no_record`/`insufficient`/`conflict`/`ready`/`pending`/`active`/`paused`/`rejected`/`disabled` 状态及否决原因（协议见 `docs/protocol-v1.md:173-187`）。

## 6. SQLite 数据模型与事务

### 6.1 Schema 1（`0001_init.sql`）

- `meta(key, value)`：保存 `db_generation`（`g-` + 32 位十六进制；初始化随机生成，重复 init 保留；`clear` 轮换；`S2T_MEMORY_GENERATION` 可覆盖初始值）。
- `rules(id, scope, source, target, state, origin, revision, created_at, updated_at)`：`scope` 仅 `personal`；`state ∈ pending|active|paused|rejected|disabled`；`origin ∈ learned|manual|imported`；`revision ≥ 1`；`UNIQUE(scope, source, target)`；部分唯一索引 `rules_active_source ON rules(scope, source) WHERE state='active'` 保证同源至多一条 active；每次变更递增 `revision` 并更新 `updated_at`。
- `commits(event_id PK, utterance_id UNIQUE, committed_at)` 幂等与保留期基础。
- `evidence(rule_id FK CASCADE, utterance_id FK CASCADE, kind ∈ correction|reverted|paused|manual|imported, occurrences ≥1, stage, created_at)`，唯一 `(rule_id, utterance_id, kind)`。

### 6.2 迁移与权限（`db.rs`、`migration.rs`）

- `CURRENT_SCHEMA_VERSION = 2`；迁移列表内嵌 SQL，按版本各自在事务中执行并更新 `user_version`，失败回滚并返回 `migration_failed`（`migration.rs:15-30`）。
- 写路径打开时若 `user_version < 2` 且文件非空，先复制 `memory.sqlite3.bak.v<old>` 并设 `0600`（`db.rs:176-185`）；版本更高返回 `schema_too_new` 且不写库；损坏库（`DatabaseCorrupt`/`NotADatabase`）分类为 `db_corrupt`，不会覆盖（`db.rs:116-125`）。
- 目录 `0700`、数据库/备份/导出 `0600`（`db.rs:77-114`）；`write_private_file` 以 `mode(0o600)` 创建并 `sync_all`。
- 连接配置：`SQLITE_OPEN_NO_MUTEX`、`busy_timeout = 2000ms`、`PRAGMA foreign_keys = ON`（`db.rs:127-133`）；写事务 `BEGIN IMMEDIATE`（`repository.rs:148-150`）。
- 读取 `learn` 写路径会先调用 `run_cleanup_on_connection`（`db.rs:262`）；`learn` 事务末尾也调用 `cleanup_in_tx`（`repository.rs:1049/1643`）。

### 6.3 `learn` 事务顺序（两模式公共前置）

1. 校验 `event_id`/`utterance_id` 非空、阶段数 1–8、`created_at` 可解析（`repository.rs:822-832`）。
2. `BEGIN IMMEDIATE` 后核对当前 `db_generation`（不匹配 → `stale_generation: true`，不写库）。
3. 事件时间窗口：`[now-24h, now+5min]`（`db.rs:17`、`repository.rs:852-860`；`S2T_MEMORY_NOW` 可固定时钟）。
4. 按 `event_id` 或 `utterance_id` 去重 → `duplicate: true`。
5. 读取 `policy_state`，`legacy` 走原流程，否则 `learn_experiment`。

### 6.4 状态机与用户操作

| 操作（命令） | 状态转移 | revision | 备注 |
|---|---|---|---|
| `memory add --source --target [--state pending\|active]` | 新建 `pending` 或 `active`（`origin=manual`） | 1 | 重复词对 `duplicate`；active 同源冲突需 `--confirm-conflict` |
| `memory learn` | 新建 `pending`（`origin=learned`）或追加证据 | 新规则 1 | 仅 `stage=asr`；legacy 立即建 pending；shadow/auto 需达类别送审票数 |
| `memory approve <id> [--confirm-conflict]` | 任意非 `active`（如 `pending`/`paused`）→ `active` | +1 | 同源其他 active 冲突需确认，确认时旧 active → `disabled` 且 revision+1；对自动 active 显式 approve 记录人工确认并清除自动归属；已人工确认 active 幂等（`repository.rs:669-719`） |
| `memory reject <id>` | → `rejected` | +1（`set_state`，状态未变则幂等） | 清实验/自动归属；保留抑制：后续同词对不再学（`rejected_suppressed`） |
| `memory disable <id>` | → `disabled` | +1 | 清实验/自动归属；同上抑制（`disabled_suppressed`） |
| `learn` 精确 revert | `active` → `paused` | +1 | 匹配 `rule.revision`；写 `reverted` 证据；清实验/自动归属与观察/竞争；不建反向规则 |
| `learn` auto 遇竞争 | 自动 `active` → `paused` | +1 | 写 `paused` 证据；清观察 |
| `memory policy --mode shadow/legacy` | 自动 `active` → `pending` | +1 | 仅版本/修订匹配的自动规则；人工确认规则保留 |
| `memory edit <id>` | 更新 source/target | +1 | active 改源冲突需确认 |
| `memory delete <id> --yes` | 删除规则，级联证据、清除词对观察/竞争 | — | 删除后未来可重新学习 |
| `memory clear --yes` | 清空规则/证据/去重/观察/统计/竞争/元数据，策略重置 `legacy`，轮换 `db_generation` | — | 迟到事件因代次不匹配被拒 |
| `memory cleanup` | 删除 >30 天的 pending/paused 及关联证据、过期非 active 证据、过期观察/竞争等 | — | active 规则及有效证据保留 |

（实现位于 `repository.rs:543-820`、`1900-1956`；`approve`/`edit`/`add` 的冲突处理见 `find_active_conflict`/`resolve_active_conflict` `:295-350`。）

### 6.5 导出 / 导入

- `export`（`repository.rs:1655-1677`）：`{"v":1,"kind":"s2t-memory-export","exported_at":...,"rules":[{scope,source,target,state,origin,revision,created_at,updated_at}]}`，写 `0600` 文件；**不含** ID、证据、观察、统计、竞争或历史正文。
- `import`（`repository.rs:1678-1827`）：先反序列化并整体校验（`validate_export`：`v`/`kind`/时间/空串/恒等/scope/state/origin/revision），无效返回 `invalid_export` 不写半份；预览报告 `duplicates`（含文件内重复与 `already_exists`）与 `conflicts`（同源已有规则）；`--apply` 时新规则统一以 `pending`、`origin=imported` 写入。**导入会跳过已存在词对、不会复活已拒绝/禁用的规则**（因 `find_rule_by_key` 命中即计 duplicate/conflict，不改变状态）【源码推断：由 `import_document` 逻辑得出】。

## 7. 隐私与保留期

- 持久化仅规则、最小证据/commit 元数据、schema 2 观察（`source`/`target`/类别/计数/时间/录音 ID）与日聚合；不保存完整句子、左右上下文、音频、目标参数或模型提示词（`README.md:214-220`、迁移 SQL）。
- 保留期 30 天（`db.rs:18`）：`cleanup_in_tx` 清理过期 pending/paused 规则、非 active 证据、观察、竞争、窗口外汇总，先删观察再删无引用 commits（`repository.rs:1900-1956`）；active 规则与有效证据保留。
- 事件接收窗口 24 小时；错误输出只含稳定错误码，不回显正文（`main.rs:20-25`、`protocol.rs`）。

## 8. CLI 协议与错误处理（现状）

- 所有响应带 `v: 1`；管理命令带 `ok: true`；失败统一 `{"v":1,"error":{"code":"..."}}`，stderr 打印 `s2t-memory: <code>`，退出码 2；协议错误码见 `protocol.rs` 与 `storage/error.rs`（`bad_arguments`、`invalid_json`、`invalid_utf8`、`invalid_request`、`version_mismatch`、`input_too_large`、`no_stages`、`too_many_stages`、`invalid_range`、`reconstruction_mismatch`、`not_ready`、`schema_too_new`、`db_corrupt`、`migration_failed`、`conflict`、`not_found`、`duplicate`、`invalid_rule`、`confirmation_required`、`invalid_policy_mode`、`policy_not_evaluated`、`policy_version_mismatch`、`invalid_time`、`invalid_export`、`io_error`、`db_error` 等）。
- 子命令：`analyze`、`correct`、`learn`、`stats`、`evaluate`、`explain --source`、`observations list`、`setup`、`memory {init,list,review,approve,reject,disable,delete,clear,add,edit,export,import,cleanup,policy}`（`commands.rs:37-160`）。
- 环境钩子：`S2T_MEMORY_NOW`（固定时钟）、`S2T_MEMORY_GENERATION`（初始代次）、`S2T_MEMORY_DATA_DIR`（数据目录优先级 `--data-dir` > 环境变量 > 平台默认）（`db.rs:30-59,364-376`）。

## 9. 测试与已有验证（来自仓库事实）

- 测试文件：core `golden/learning/matching/roundtrip/features/policy/sequences`；storage `storage/shadow`；cli `cli`；金样 22 条合成用例（`testdata/golden/cases.json`），学习序列 `testdata/learning/sequences.json`（合成）。
- `REPORT.md` §9.2 记录（schema 2 交付时）：`cargo test --workspace --locked` 71 项通过；`PROPTEST_CASES=4096` roundtrip 通过；`correct` 1000 active：P50 4.891 ms / P95 6.546 ms；`learn` 1000 active + 5000 observations：P95 141.556 ms；8 进程并发 learn 无锁错误（均为该报告记录，本次调研未重跑）。
- `REPORT.md` §7/§9.5 明确未验证：Linux 原生 runner、真实个人语音/脱敏样本回放、真实云端 ASR/润色、真实 S2T.nvim 完整组合工作区、真实数据上的 `auto` 长期效果与误替换率。

## 10. 与本轮研究目标的能力差距（基于源码事实）

| 目标 | 当前状态 | 源码依据 |
|---|---|---|
| 冷启动（新用户无个人记忆） | 无内置领域词典/无预置规则；外部词典仅能通过 `memory import` 以 `pending` 逐条导入，无词表/发音/保护词典模型 | `commands.rs:535-554`、`repository.rs:1678` |
| 只提供正确术语即可纠正 ASR 误识别 | 不支持；`correct` 仅匹配 active 规则的 `source` 精确文本；内置中文同音表只用于学习特征且禁止自动替换 | `matching.rs:37-105`、`features.rs:46-63` |
| 中文谐音→英文术语匹配 | 仅在学习侧将 CJK→拉丁人工修改归为 `term_like`，不计算发音相似度 | `learning.rs:584-586` |
| 英文近形 | 学习侧等长 ≥4 距离 1 的特征；匹配侧无模糊匹配 | `features.rs:244-260`、`matching.rs` |
| 多 ASR 模型差异 | 协议无模型 ID 字段；`LearnRequest` 仅有 `segments.stage`；观察不区分模型 | `repository.rs:52-77`、`0002_learning.sql:20-33` |
| 词典包管理/版本/许可证追踪 | 无；只有规则级 export/import（JSON，无来源/版本/许可证元数据） | `repository.rs:102-121` |
| 负反馈/撤销 | 有精确 revert 暂停、`reject`/`disable` 抑制；无衰减/遗忘机制（30 天观察窗口清理为唯一时间衰减） | `learning.rs:228-352`、`repository.rs:1014-1047` |
| 规则冲突/上限 | 同源唯一 active、自动晋升竞争否决、精确匹配确定性冲突解决；无相似规则合并/词典冲突检测 | `0001_init.sql:20-22`、`experiment.rs:761-818` |
| 拼音/音素/模糊 | 无生产实现，无外部依赖 | `Cargo.toml`、`docs/dependencies.md` |

## 11. 对调研的直接影响

1. 需要在上层新增"候选召回 + 排序 + 决策"能力，但不能破坏现有 exact matching、`revision`、active-source 唯一、revert 暂停与 fail-open 语义。
2. 外部词典若引入，必须与 `rules` 的 `origin`/状态机、`rejected`/`disabled` 抑制、`delete`/`clear` 语义以及 `db_generation` 兼容；最自然的落点是新增词典来源/条目表 + 只读运行时索引，而不是把词典条目伪装成 `learned` 规则。
3. schema 2 已有 `observations`/`daily_stats`/`competitions` 基础设施可复用于 shadow 评估，但当前 `Category` 枚举只有 4 类且无模型维度、无发音特征版本以外的特征字段；扩展需协议兼容评估（见后续章节）。
