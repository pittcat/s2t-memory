# S2T Memory 独立验收与缺陷修复报告

日期：2026-12-20。验收对象：`docs/plans/2026-12-20-2037-feat-memory-inference-correction-plan.md`（protocol 1、schema 3、当前策略 `dynamic-v2`）。

## 1. 最终验收结论

**PASS（P0/P1 阻塞缺陷已全部修复；无遗留 P0/P1 缺陷）。**

- P0：未发现。
- P1：独立审查确认的缺陷均已修复、补充回归测试并复验：迁移/备份并发竞争、词典包中间目录符号链接删除越界、邮箱结尾标点绕过保护、跨录音反馈 occurrence ID 冲突、CJK 邻接路径保护失真、建议通道绕过快照 veto。
- P2/P3：确认的权限/原子写入、反馈修订隔离、伪造 applied 引用、推翻检测、编辑确认状态、包 digest/并发、清理计数、覆盖率、报告/脚本/夹具问题均已修复或记录残余项。
- 修复提交：`b3fa201 fix: resolve independent review defects for memory inference plan`。
- 用户要求停止“修复→再审”循环并提交；**未继续启动后续新上下文复审轮次**，该未完成项与剩余风险在第 7 节明确列出，不标记为 PASS。

## 2. 需求覆盖矩阵

| 计划项 | 结论 | 验证证据 |
|---|---|---|
| U1 mock replay 基线 | PASS | `scripts/generate_mock.py` 确定性生成；`testdata/learning/mock/*` manifest 校验通过；`replay.rs` 2 项通过 |
| U2 protected spans | PASS | 邮箱结尾标点、行内代码、混合行 URL/参数/秘密、CJK 邻接路径、路径内中文、行内命令均通过 core/CLI/实验工具测试与手工复验 |
| U3 whole-term extraction | PASS | `learning.rs`/`features.rs` 与 golden、extra-hits 测试通过；mock 教学 test 143/150（95.3%） |
| U4 transactional feedback | PASS | schema 3 迁移、备份、回滚、occurrence 按 utterance 去重、多 occurrence 撤销归因、legacy applied 坐标校验、伪造引用防护、清理报告均有回归测试 |
| U5 category evaluation | PASS | dynamic-v2 资格、Wilson 区间、阻断原因、覆盖率按录音去重、explain 输出 `extra_hits_review_only`；shadow/core/policy 测试通过 |
| U6 term review | PASS | 分组审核、批量批准 revision 冲突回滚、活动规则编辑保留确认；相关 storage/CLI 测试通过 |
| U7 hotwords & dictionary packs | PASS | 热词去重/权限/排序；包 root/store 符号链接拒绝、移除顺序、内容 digest 校验、并发安装状态锁均通过实验工程测试 |
| U8 suggest-only inference | PASS | 只读快照、通道开关、上下文弃答、所有通道执行 veto；`poc.rs` 6 项、`packs.rs` 3 项通过；生产无实验依赖 |
| U9 evaluation & release evidence | PASS | 新颖的 mock validation/test JSON 均由真实 release CLI + release 实验工具生成；`docs/reports/memory-mock-evaluation.md`、`REPORT.md`、`README.md`、protocol/operations/baseline 与两个 skill/evals 已同步 |
| R1 保护区间，同句其他文字可处理 | PASS | 新增混合行/路径边界/内联代码/邮箱测试；`correct`/`learn`/suggest 一致 |
| R2 完整词对、额外命中只送审 | PASS | 核心完整词对与 extra-hits 测试、golden、mock 回放通过 |
| R3 同录音同词对一票、反馈分类 | PASS | occurrence 去重含 utterance_id；三个独立录音同位置 keep/revert/competing 正确累计；存储/CLI/审查复现通过 |
| R4 精确撤销暂停、自动竞争暂停 | PASS | 精确撤销只暂停、无反向规则；自动规则竞争暂停；legacy 伪造引用与旧 revision 不误暂停 |
| R5 类别资格与原因可查 | PASS | `explain` 现返回 `extra_hits_review_only`；无合格类别/非法模式/版本不匹配均拒绝 auto |
| R6 分组审核与批量批准 | PASS | 分组排序、批量 revision 校验、并发批准测试通过；活动规则编辑保留确认版本 |
| R7 最多三候选/位置/来源/理由/弃答 | PASS | `poc.rs`、mock validation/test 推断结果；无上下文弃答与保护弃答通过 |
| R8 离线词典包生命周期 | PASS | 安装/禁用/启用/移除、符号链接拒绝、digest 校验、并发安装、卸载不影响个人规则 |
| R9 热词导出 | PASS | 仅确认 active 目标、去重、0600、排除换行与未确认；常规 export 格式不变 |
| R10 固定种子 mock 验证 | PASS | 重新生成夹具与报告；Python 5 项测试通过；失败 ID 与分母/区间更新 |
| R11 协议 v1/离线/隐私/事务/恢复 | PASS | 协议 v1、schema 3；事务回滚、并发 init、损坏/未来/零字节库不覆盖、只读降级、无正文泄露均有测试 |
| R12 CLI/skill 同步 | PASS | README 示例修正；setup JSON 增加 `policy_version`；setup/analyze skill 与 eval 修正并通过合成工作流验证 |
| AE1–AE8 | PASS | core/storage/CLI/实验工具测试覆盖；AE4 跨录音反馈与撤销复现通过；AE6/AE8 隔离/移除包通过 |

## 3. 测试环境与执行结果

环境：macOS arm64（Darwin 24.6.0），Rust `1.100.1`，Python 3，隔离临时 `HOME`/数据目录/词典包目录；未触碰默认用户数据库。

| 命令 | 结果 |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS |
| `cargo test --workspace --locked` | **110 passed, 0 failed**（CLI 15 + replay 2；core 46；storage storage 34 + shadow 13） |
| `PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip` | PASS（`diff_roundtrip_is_lossless`，4096 cases） |
| 实验工程 `cargo fmt -- --check` / `cargo clippy --locked --all-targets -- -D warnings` | PASS |
| 实验工程 `cargo test --locked` | **9 passed, 0 failed**（packs 3 + poc 6） |
| `python3 -m unittest scripts/test_replay_memory.py -v` | **5 passed** |
| `python3 scripts/generate_mock.py --check --out testdata/learning/mock` | PASS（manifest 校验通过） |
| Release 构建 | `s2t-memory 0.1.0 (protocol 1, schema 3)`；`memory-suggest 0.1.0` |

### Mock 评估复算

使用最终 release 二进制与最终夹具（种子 `20261220`，checksums 见报告）：

- 教学：validation 54/60（90.0%），test 143/150（95.3%）；错改 0；提取失败 6/7 条（均为保护跳过）。
- 实际精确策略：负例误改 0、保护违规 0；test 正例错改 2/300（0.67%，≤1%）；validation 2/120（1.67%，保留列示）。
- 离线影子：`fixed-1/2/3` 与 `dynamic-v1/v2` 的 consistent 为 174/116/58/58/58，unknown 为 3/2/1/1/1，策略覆盖率 177/118/59/59/59，均 `auto_enabled=false`；`term_like` 达标。
- 推断 `all_channels`：validation 已知 59/60、未见 48/60、总 107/120；test 已知 144/150、未见 126/150、总 270/300；两套首选精确率均 100%；负例建议 0/120、0/300；保护建议 0/20、0/50；中性弃答 24/24、30/30；上下文首选 16/16、20/20（`no_context` 0/16、0/20）。
- `phonetic_only` 仍有 validation 2/test 4 条错误建议，仅作为辅助通道，无上下文时弃答。
- 撤销探针：`paused=1`、`feedback.reverted=1`、`post_revert_applied=0`、`reverse_rule_created=false`、`user_reverted=1`。

### 进程延迟与并发

`python3 scripts/bench_cli.py --bin target/release/s2t-memory --iterations 50 --learn-iterations 30 --timeout 0.5 --learn-timeout 2.0`：

| 场景 | 结果 |
|---|---|
| `correct` 1000 active | P50 5.927 ms / P95 8.219 ms / max 21.423 ms，超时 0、错误 0 |
| `correct` 10000 active | P50 10.868 ms / P95 27.474 ms / max 53.805 ms，超时 0、错误 0 |
| `learn` 1000 active + 5000 observations | P50 10.328 ms / P95 25.503 ms / max 31.097 ms，超时 0、错误 0 |
| 8 并发 `learn` | 63.481 ms，failures 0、lock_errors 0 |

实验工具独立计时（release，临时自制包；不混入生产延迟）：`memory-suggest --version` 启动 P50 4.651 ms / P95 22.25 ms；`suggest` 单次请求进程 P50 6.133 ms / P95 23.806 ms。

## 4. 对抗性测试与修复缺陷清单

### P1 已修复

| 编号 | 缺陷与根因 | 修复与证据 |
|---|---|---|
| P1-1 | 并发初始化可交错迁移，出现 `user_version=2` 但 DDL 不完整、错误备份 | `db.rs` 将版本检查、备份与迁移放入同一 `BEGIN IMMEDIATE` 事务，`migration.rs` 在事务内按版本迁移；`concurrent_init_converges_and_preserves_integrity`、20 组并发手工复验均全部成功、integrity ok |
| P1-2 | `packs remove` 未校验 `root/store` 中间符号链接，可删除外部目录 | `packs.rs` 逐级校验 root/store/name/version，移除前验证、失败不改 state；`pack_symlink_tamper_and_concurrent_install_regressions` |
| P1-3 | 邮箱结尾 `.`/`:` 使 `looks_like_email` 失败，active 规则可改邮箱局部 | `protection.rs` 裁剪结尾标点并用邮箱子范围保护；core/matching 新回归测试、CLI 手工复验 |
| P1-4 | `occurrence_id` 仅由规则+范围生成，跨录音被去重，重复 keep/revert/competing 丢失，自动规则竞争暂停失效 | schema 3 反馈表 PK 与查询加入 `utterance_id`；存储/CLI 新测试验证跨录音计数与自动暂停；E2E 复验通过 |
| P1-5 | 路径保护按整个空白 token 判定：CJK 前路径不保护、路径旁的 CJK 普通文字反被误保护；行内反引号/URL/参数/秘密污染整行 | `protection.rs` 增加子范围邮箱/URL/路径识别、选项值保护、inline code 精确区间；`boundary.rs` 不再把反引号行一律视作命令；`learning.rs`/`matching.rs` 去除整行/整 token 回退；新增 core/matching 测试，E2E/对抗复验通过 |
| P1-6 | 建议快照的拒绝词对与暂停来源只过滤 alias 词典项，变体/编辑距离/音素通道仍可建议 | `pipeline.rs` 在候选过滤阶段按 source/target 对所有通道执行 veto；实验工程新增 rejected/paused 回归测试 |

### P2/P3 已修复

- 迁移备份/数据库/导出路径拒绝符号链接，导出与备份使用同目录临时文件 + 原子 rename，创建即 `0600`；写路径收紧 `0700/0600`；非 init 打开零字节库返回 `not_ready` 且不修改。新增 storage 测试。
- 反馈按当前规则 revision 查询，旧版本不再泄漏到 explain/review；多 occurrence 撤销只影响对应显示区间；伪造 applied 引用按来源/目标校验，legacy 与 shadow 均不暂停或学习反向规则；推翻检测改为逐 occurrence 映射而非全文 `contains`；活动规则编辑保留确认版本。新增 storage/CLI/实验测试。
- `explain` 返回 `extra_hits_review_only`；`observations --limit 0` 返回空集；策略覆盖率按录音去重（`strategy_coverage` 表），不再超过 1；显式 `memory cleanup` 使用无自动清理打开路径，返回实际删除计数。
- 词典包在加载时校验内容 digest、所有路径符号链接；并发安装使用状态文件锁且不丢更新；卸载失败不改 state。
- 修复 README 实验工具示例（stdin 与无 `--yes`）、setup eval 的平台 stat/隔离断言、setup JSON 增加 `policy_version`；修正回放 Top-1 错选指标、校准 limit=0/重复别名冲突、revert probe 的撤销后校验与脚本输出错误退出；修正 mock 音节组（西/约/尤）并重新生成夹具，更新报告数字与失败 ID。
- 文档更新：`docs/operations.md`、`docs/protocol-v1.md` 补充 schema 3 表与串行迁移说明；`docs/baseline.md` 标注历史 schema 2 基线；`docs/reports/memory-mock-evaluation.md` 更新新校验值、分母、区间、失败 ID 与受限项。

## 5. 独立审查与回归轮次

1. **初始独立审查轮（6 个只读 Agent A–F 并行）**：覆盖需求/计划、E2E、对抗边界、代码质量/并发、测试有效性、安全/恢复；所有测试使用隔离临时目录，未互相参考结论。共确认 P1 6 类、P2/P3 多项（见第 4 节）。
2. **修复与回归轮**：主 Agent 逐项复现、编写失败回归测试、修复代码、运行 fmt/clippy/全量测试、实验工程测试、Python 测试、proptest、mock 重算、release 基准与手工 E2E 复验。修复后 110 个 Rust workspace 测试、9 个实验测试、5 个 Python 测试全部通过。
3. **后续新上下文复审**：按用户要求在修复并提交后停止“修复→再审”循环，**未完成第二轮/第三轮全新上下文复审**；不将该项标记为 PASS。已完成的初始审查、缺陷复现、针对性回归与全量回归证据见上。

## 6. 未验证项、阻塞与残余风险

- **BLOCKED / NOT TESTED（不标记 PASS）**：Linux 原生 runner 全量回归；真实 S2T.nvim 外部插件的 schema 3 握手、真实 applied 坐标与无编辑终态提交；真实个人语音/录音与真实云端 ASR 分布；真实外部接收端投递；真实环境 auto 长期效果。
- **NOT TESTED**：用户要求停止循环后的第二轮独立复审未执行。
- 既有旧库“可疑短规则”的专项复核提示未新增独立字段；当前通过单字素禁止、已有 review 风险排序、revision/竞争/暂停规则与缺少原句时不自动补全来保守处理，列为后续改进项。
- 已知启发式限制：命令保护仅覆盖行首/提示符/常见前缀/管道符号，CJK 前缀直接跟命令的写法可能不保护；`memory-suggest` 对异常超长 Han 文本无显式大小上限，极端输入存在性能风险；英文受限变体只覆盖单字符增删改与相邻换位。
- 所有 mock 指标仅代表合成数据，不代表真实 ASR 或真实用户收益；`validate/test` 调参期间曾查看结果，不能宣称完全盲测。
