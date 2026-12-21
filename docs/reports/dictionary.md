# Agent Dictionary Maintenance Acceptance Report

日期：2026-12-21。范围：U1–U7（CSV/JSON/TXT 导入契约、schema 5 版本化候选词库、索引检索、`s2t-memory-dictionary` Skill、增量刷新、授权热词导出、验收与发布）。

## 1. 环境、构建与未覆盖平台

- 系统：Linux x86_64（`Linux 7.0.0-43-generic #43~24.04.1-Ubuntu`），仅本地合成数据与临时 HOME/数据目录。
- 工具链：固定 `rustc 1.100.1`（`host: x86_64-unknown-linux-gnu`）；声明 MSRV `1.89`。
- 协议/schema：`0.1.0 (protocol 1, schema 5)`，新增迁移 `0005_dictionaries.sql`；原 schema 4 的 `projects`/`project_*` 与个人规则保持兼容。
- 构建变体实测（同一合成请求与 `setup`）：
  - 默认构建：`enhance_options = ["unicode","pinyin","spelling"]`；
  - 最小构建（`--no-default-features`）：`enhance_options = []`；
  - 全特性实验构建（`unicode,pinyin,spelling,index`）：`enhance_options = ["unicode","pinyin","spelling","index"]`，未把 `index` 伪报进入正式组合。
- **未覆盖平台**：macOS 未在本机运行；`S2T.nvim` 外部仓库的适配器未在本仓库测试，适配器是否传递项目 ID 的记录属于插件侧待验证项。未执行真实 ASR 服务/模型验证，也不以合成结果宣称真实 ASR 准确率提升。

## 2. 验证命令与结果

| 验证 | 命令 | 结果 |
|---|---|---|
| 格式/静态检查 | `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过 |
| Rust 测试 | `cargo test --workspace --locked`（含新增 `memory-storage/tests/dictionary.rs`、`memory-cli/tests/dictionary.rs`、`candidate_guards.rs`） | 通过 |
| 字典端到端 | `python3 scripts/test_dictionary_e2e.py --bin target/release/s2t-memory --minimal-bin /tmp/s2t-memory-minimal --full-bin /tmp/s2t-memory-full --baseline-bin <schema4-old-binary> --bench <bench.json>` | 通过 |
| Skill/增量刷新 | `python3 scripts/test_dictionary_skill.py --bin target/release/s2t-memory` | 通过 |
| 既有 NLP/术语 E2E | `python3 scripts/test_nlp_e2e.py`、`python3 scripts/test_term_e2e.py`（需已构建对应 release/baseline 二进制） | 见验证摘要；协议/schema 5 已同步 |
| 性能基准 | `python3 scripts/bench_cli.py --bin target/release/s2t-memory --skip-legacy --dictionary-iterations 200 --timeout 0.5 --out <json>` | 通过，见下表 |
| 发布包 | `bash scripts/package_release.sh` | 通过，包含二进制、三项 Skill 与文档 |

### 2.1 U1/U2 导入契约与版本化存储

- CSV（BOM、引号、逗号、重复行）：预览只读、重复行稳定行号报告；`--apply` 必须同时携带 `--preview-token`；批准前不改正文，批准后精确替换；再次导入跳过重复项（AE3）。
- 无效末行/未知版本/无效 UTF-8：整批拒绝且无部分写入；错误 JSON/stderr 只含稳定错误码，不回显合成哨兵。
- 不可写目录中的预览不迁移、不清理、不创建文件；输入变化使旧 token 返回 `stale_suggestion`；并发 apply 同 token 仅一个成功；`dictionary_import_abort`/`dictionary_rollback_abort` 注入失败后指针、索引和内容不变。
- schema 4 → 5 升级保留原项目包与 `db_generation`，生成 `memory.sqlite3.bak.v4`（0600）；迁移中断可重试；schema 6 拒绝写入且 `correct` 降级原文。
- 停用后更新仍停用；回滚保留启停状态并清除旧授权；回滚后再更新使用历史最大版本 + 1；删除需 `--yes`，删后同名重建分配新库 ID 并拒绝旧凭据。
- 500、501、1,200、10,000 条标准词/别名合计可完整 `show`；10,001 条报告 `term_limit_exceeded` 且无写入、不截断。

### 2.2 U3 检索、排序与隔离

- 词库检索按 `literal_v1`、`unicode_fold_v1`、`pinyin_v1`、`spelling_v1` 能力版本建索引；请求只加载匹配片段/窗口/读音/拼写距离的索引行，不把完整词库放入请求 JSON。
- `correct` 仅返回只读 `suggestions`；`applied` 永远不包含词库建议；`off`/`protect`/`observe`、保护区、已有个人替换后的原始字节区间、组合字符与损坏库降级均有回归测试。
- 词库来源不进入个人确认、混淆学习或自动晋升证据；`ConfusionModel` 仅使用个人确认别名。
- 能力缺失时（例如人工将版本索引能力降为仅 `literal_v1` 后请求 `--enhance pinyin`）跳过该通道并在 `dictionary_report.skipped_channels` 报告 `capability_unavailable`。
- 项目 A/B 与无 `project_id` 交替请求无串用；个人拒绝优先于词库映射；停用立即生效。
- AE1：仅标准词版本允许拼写建议（`配置Neovm时检查插件` → `Neovim`，原因 `spelling_levenshtein_1`），不识别 `牛维姆`；加入别名后 `安装牛维姆插件` 命中 `dictionary_term`，正文与 `applied` 不变。
- AE4：跨项目违规 0；默认个人导出 0 条；未授权项目导出 0 条；仅授权目标导出 1 条 `Alpha`，文件 0600。

### 2.3 Success Criteria 合成对照

冻结数据：`testdata/dictionary/cases.json`（编程/通信各 6 个正例、3 个日常负例；合成数据，非真实 ASR）。每个场景 200 次以内本地进程 `correct --enhance spelling`（带只读 `dictionary_diagnostics`）。

| 分组 | 域 | 正例总数 | 首选正确 | 未召回 | 召回后弃答 | 正例误建议 | 负例总数 | 负例误建议 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 无词库 | programming | 6 | 0 | 6 | 0 | 0 | 3 | 0 |
| 无词库 | communication | 6 | 0 | 6 | 0 | 0 | 3 | 0 |
| 仅标准词 | programming | 6 | 3 | 3 | 0 | 0 | 3 | 0 |
| 仅标准词 | communication | 6 | 3 | 3 | 0 | 0 | 3 | 0 |
| 标准词+已选别名 | programming | 6 | 6 | 0 | 0 | 0 | 3 | 0 |
| 标准词+已选别名 | communication | 6 | 6 | 0 | 0 | 0 | 3 | 0 |

- 合计：无词库 0/12 首选正确、12 未召回；仅标准词 6/12（3 编程 + 3 通信）；标准词+别名 12/12，未召回 0、召回后弃答 0、误建议 0（正例和 6 个日常负例均 0）。
- 失败样例：无词库组 12 个正例全部未召回（6 个拼写近形 + 6 个别名）；仅标准词组 6 个别名正例未召回；标准词+别名组无失败样例。完整失败 ID 与原始响应记录在测试 JSON 输出中。
- 保护区违规 0、跨项目违规 0、未授权自动应用违规 0（词库建议不修改正文、`applied` 为空）。
- 说明：以上为冻结合成结果，只证明本地实现与权限边界，不代表真实 ASR 准确率提升。

### 2.4 U4/U5 字典 Skill 与增量刷新

- 新增 `.agents/skills/s2t-memory-dictionary/`（`SKILL.md`、`references/{formats,project-sources,update}.md`、`scripts/refresh.py`、`evals/cases.json`），并同步 `s2t-memory-setup`、`s2t-memory-analyze` 到 schema 5 与三项 Skill 安装/验证命令。
- `test_dictionary_skill.py` 实测：
  - 合成项目扫描排除 `.env`、敏感哨兵、符号链接、越界链接；仅跟踪普通文件，未跟踪文件需 `--allow-untracked`；日志/输出无哨兵。
  - AE2 增量：Git 改名转移来源、删除单一来源只移除该来源、最后来源消失标 `suspected_stale`、人工锁定保留、人工删除转为排除、已拒绝别名抑制、重复刷新 `changes` 为空。
  - 预览后修改文件或人工编辑词库使 `verify-preview` 退出 `3` 并要求重新预览；旧 token 返回 `stale_suggestion`；同内容再次 apply `changed=false` 不建重复版本。
  - 缺基线/Git 基点、分支分叉、回滚或本地记录与库版本不符时进入 `full_reconcile`，只建议新增不误删；不可读文件使 `coverage_complete=false` 且不标记过期。
  - `record-accepted` 在不可写基线目录退出 `4`，报告 `baseline_write_failed`、`committed_version`/`committed_revision` 与 `rebuild_required`。

### 2.5 U6 授权热词与 U7 兼容/发布

- 授权绑定 `(dictionary_id, current_version, target)`；更新、回滚、删除清除旧授权；停用期间导出 0 条；撤销后导出 0 条；别名/来源/ID/其他项目词不输出。
- 旧 schema 4 客户端读取 schema 5 库安全降级为 `not_ready` 并返回原文；升级时保留 `memory.sqlite3.bak.v4`（0600）；恢复备份到 `memory.sqlite3` 后旧二进制 `memory list`/`correct` 正常。
- `package_release.sh` 校验 `protocol 1, schema 5`、字典命令帮助与生产锁文件不含 Jieba，发布包含 `s2t-memory`、README、LICENSE、协议/运维/本报告及三项 Skill。

### 2.6 性能基准（1,000 条已激活规则 + 0/500/1,200/10,000 条词库候选）

每个场景 200 次独立 release 进程，短句 `用术语42打开项目，配置词典术语42时检查插件。`，超时上限 0.5s；`ru_maxrss` 记录峰值 RSS。

| 候选条目 | 运行数 | P50 (ms) | P95 (ms) | P99 (ms) | 峰值 RSS (KiB) | 超时 | 错误 |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 0 | 200 | 9.435 | 12.874 | 14.251 | 17,724 | 0 | 0 |
| 500 | 200 | 11.706 | 12.957 | 14.554 | 17,980 | 0 | 0 |
| 1,200 | 200 | 11.731 | 14.580 | 16.907 | 18,816 | 0 | 0 |
| 10,000 | 200 | 12.848 | 17.656 | 19.712 | 26,776 | 0 | 0 |

- 0 与 1,200 条场景 P95 均 ≤50 ms（实测 12.874/14.580 ms）。
- 10,000 条（标准词+别名合计上限边界，本场景为 9,999 标准词 + 1 别名）实测 P95 17.656 ms、峰值 RSS 26,776 KiB，无静默截断；10,001 条在预览/提交阶段明确拒绝。

## 3. 生命周期与恢复说明（停用/回滚/恢复）

- **停用**：`memory dictionary disable --name <N> --scope personal|project [--project-id <ID>] --expected-revision <R>`；停用后不再参与 `correct` 检索，热词导出为 0 条；再次更新仍保持停用。
- **回滚**：`memory dictionary rollback ... --expected-revision <R> [--to-version <V>]`；切换当前版本指针，保留版本历史，清除该库全部导出授权；保留停用/启用状态；后续更新使用历史最大版本 + 1。
- **删除**：`memory dictionary delete ... --expected-revision <R> --yes`；级联删除版本、词条、别名、索引与授权，独立个人规则与拒绝记录保留。
- **清空**：`memory clear --yes` 同事务清除词库表并轮换 `db_generation`；外部草稿/baseline 文件由用户按 Skill 文档位置独立清理。
- **升级备份恢复**：升级 schema 4→5 自动保留 `memory.sqlite3.bak.v4`（0600）；回退到旧客户端前先停止写入，将备份复制回 `memory.sqlite3`（保持 0600）再使用旧二进制；升级后的新词库/规则不在该备份中。schema 5 库不得由只支持旧 schema 的客户端写入。

## 4. 未验证项与边界

- 未在本机运行 macOS 发布包；未构建/运行 Windows（不支持）。
- 外部 `S2T.nvim` 适配器仓库未包含在本仓库：插件是否传递 `project_id`、真实编辑器确认窗覆盖和真实适配器回归需在插件仓库单独执行并记录；本报告只证明 CLI 与 Skill 侧的权限边界和兼容行为。
- `--enhance index` 仍为实验特性，不进入正式默认发布组合；跨语言音译仍为独立实验，未接入 `correct`。
