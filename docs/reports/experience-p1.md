# s2t-memory P1 经验增强验收报告

2026-12-21 · 修订版 · 实施与验收报告

## 版本与环境

与 `docs/reports/experience-p0.md` 相同：基线 `b180de9` 的 default/qualified 二进制 SHA-256 `25f27802…`；新版 release SHA-256 `3fa7e60a…`（7,205,680 bytes）；协议 1、schema 4、策略 `dynamic-v2`；新增 pulldown-cmark/libc 依赖与合成数据集 `testdata/experience`。

## 冻结接口（02.5）

- 持久项目表（schema 4）：`projects`、`project_packs`、`project_terms`（仅 `status='candidate'`、`origin='pack|manual'`）、`project_rejections`、`project_export_grants`；所有持久变更校验 `db_generation` 与项目 `revision` 并原子递增 revision；迁移在锁内备份 `memory.sqlite3.bak.v3`（0600）、目录 0700；旧库/损坏/未来 schema 不覆盖。
- 项目 ID：适配层生成的不透明本地 ID；请求不传绝对路径；缺少项目参数不读取项目表；项目词典按作用域隔离，局部拒绝仅作用于本项目，全局拒绝优先且项目拒绝不停止全局 active 精确规则。个人规则、导出、generation 语义不变，个人导出不含项目表，`clear --yes` 清空项目表并轮换 generation（已额外验证）。
- `correct.experience` P1：`project_enabled`、`document_enabled`、`session_enabled`（均默认 `true`，逐项 `false` 关闭）、`project_id`、`project_revision`、`document_terms`（≤32）、`session_terms`（≤64，`age_seconds>=1800` 忽略）；项目/文档/会话建议只读，不写 active/证据/热词导出。上下文必须由调用方提供（项目 ID/适配层提取的文档词/会话词），`correct` 不扫描项目文件；`format` 与 Markdown 预览为显式只读命令。
- `memory reject-suggestion` 个人/项目事务性拒绝；`memory confirm` 项目作用域仅接受 `scope=personal` 全局批准并校验项目 revision，`scope=project` 返回 `invalid_request`；项目保存走 `memory project save`（仅候选，`active` 返回 `invalid_rule`）。
- `memory project preview/refresh/pin/forget` 只读按需 Markdown；`import/enable/disable/rollback/save/unreject/allow-export` 持久管理。预览限制：候选路径 ≤7、读取 ≤5 份、单份 128 KiB、总计 384 KiB；术语 ≤64 扩展字素/256 字节；模块唯一规范化键 ≤8192；初始 100、每批新增/替换 ≤10、临时表 ≤500；≤32 个文档词进入 `correct`。
- 安全读取：可信根目录句柄逐层 `openat`+`O_NOFOLLOW`+`fstat`，拒绝隐藏/第三方/生成目录、`.gitignore` 忽略文件及任意符号链接；忽略状态不确定时不自动读取；只读 Unix 常规 UTF-8 文件；失败只返回原因码，不记录正文与绝对路径。
- 音译通道：独立实验程序 `scripts/translit_experiment.py`，不进入生产 CLI；配置 `testdata/translit-config.json` 仅由 calibration 调权重、validation 冻结阈值（配置 SHA-256 记录于配置内）。

## 验收结果（手写 B01–B16、D01–D12 与生成数据集）

| 项目 | 结果 | 证据 |
|---|---|---|
| B01 项目 A/B/无项目隔离 | 通过 | 只依次建议 Vela/Wila/无；同一全局库不串词；项目候选不生成 active |
| B02 局部/全局拒绝优先级 | 通过 | A 局部拒绝不影响 B；全局拒绝跨项目生效；拒绝仅绑定词对 |
| B03 词库导入/升级/损坏/越界/中断/回滚/启停 | 通过 | 失败包 `invalid_export`、中断导入 `fault_injected` 且 v2 完整、回滚恢复 v1、禁用不删数据、重新启用恢复 |
| B04 Markdown 选源与哨兵 | 通过 | 根 README/模块 README/固定术语表目标全部出现；源码、依赖清单、兄弟目录、代码块、忽略文件、外链哨兵均为缺席；忽略固定文档带 `ignored_rejected` 原因且不读；无 active/导出 |
| B05 缓存、失效、模块切换与隔离 | 通过 | 缓存命中 `content_reads=0/bytes_read=0`；保存仅重读变化文档；删除/取消固定移除词；切换模块隔离；forget 后冷读重读；个人库文件 SHA-256 不变 |
| B06 预算与异常 | 通过 | 128 KiB 接受、+1 字节 `too_large` 未读；5×100 KiB 仅读 3 份 / 300 KiB 且 `budget_total_exceeded`；坏编码 `bad_utf8`、权限 `permission_denied`、重复 10,000 次仅计数不膨胀、无 README 时与关闭文档功能纠错一致 |
| B07 确定性词频、容量、规模 | 通过 | VoLTE=15、IMS=12、RPMSG=5；40 批各 +10 达 500；12 高频只替换 10、同频不替换；删除唯一来源全部移除且个人规则保留；8192 键 OK / 8193 键 `baseline` + `module_key_limit_exceeded`；0/1,000/100,000 无关 MD 目录候选完全一致、`candidate_paths`/`bytes_read` 常数、strace 抽检无 `getdents`；33 文档词/65 会话词返回 `invalid_request`；连续 200 次 correct 通过且不访问项目文件 |
| B08–B10 会话短期记忆 | 通过 | 29 分钟会话选择打破并列（S1 命中、S2 弃答），数据库无新 active；30/31 分钟与显式关闭恢复基线；LRU 64 淘汰最久未使用、切项目清空、拒绝优先于会话加分（不再建议被拒目标）；CLI 拒绝 >64 项 |
| B11–B13 跨语言音译实验 | 实验通过（不接入生产） | B11 Python/Docker 命中且理由含发音来源；B12 缺读音弃答、人工读音组命中；B13 同音并列/生活对话/保护区/禁用均弃答且禁用与基线一致。validation：首选命中 140/140=100%，精确率 140/140=100%，missing/ambiguous 组 60/60 正确弃答；test：210/210=100%，精确率 100%，missing 90/90 正确弃答。 |
| B14–B16 热词 | 导出通过；B16 引擎未验证 | 150 合格 + 20 未确认、固定时钟两次 `limit=100` 字节一致且恰 100 去重目标、0600；切换项目相关性排序、暂停词消失、limit=1、不足上限、只读目录写失败保留旧文件；B16 无 ASR 引擎，仅验证导出功能，识别收益待验 |
| D01 全局 active 与项目关系 | 通过 | 生效时仅全局精确替换；禁用后项目 A/B 各自候选，无项目不串词 |
| D02 拒绝未入库与解除 | 通过 | 拒绝期间同词对无建议/无正票、另一别名不绕过、其他别名不受影响，`delete --yes` 解除后恢复 |
| D03 确认与拒绝并发互斥 | 通过 | 两种提交顺序均仅首个成功，失败方稳定报 `suppressed`/`stale_suggestion`，零半写、integrity ok |
| D04 自动纠正/接受建议/独立手改/排版 | 通过 | 成功分支只产生独立手改 `日志→LogFile` 正证据；工具编辑与自动纠正无正票；取消与投递失败零新增写入 |
| D05 Emoji 前接三处仅撤销中间 | 通过 | 仅一次 `reverted` 证据，规则暂停 revision=2，无误归因/反向规则 |
| D06 旧请求基线一致 | 通过 | 旧默认与旧正式增强构建分别回放显式关闭新开关的旧语义请求：原字段、退出码、规则/证据/提交/观察副作用一致 |
| D07 三策略防误学与关停重现 | 通过 | legacy/shadow/auto 开启 guard 被排除项零规则/观察/证据/票；保留可靠术语；关停 guard 旧 `case_separator` 票/规则可重现 |
| D08 符号链接/读取中增长 | 通过 | 文件/父目录符号链接均 `symlink_rejected`、根外哨兵不读、缓存来源撤掉；读取中增长不突破预算、不崩溃 |
| D09 100 新词批次、原样刷新、单升频 | 通过 | 首批仅 10 项；三次原样刷新零补入；仅升频落选词入选 |
| D10 升级/停用/回滚后旧确认 | 通过 | 旧 `project_revision` 的 `project save`/`confirm` 返回 `stale_suggestion`，零个人/项目新规则；`scope=project` 确认 `invalid_request` |
| D11 会话/项目保存/全局批准分叉 | 通过 | 会话临时词重启丢失；项目保存仅本项目建议且不变 active；全局批准跨项目精确生效并可重启后继续应用 |
| D12 迁移中断/损坏副本/升级后备份恢复 | 通过 | 中断/损坏不破坏原库；成功升级备份 0600 且规则/revision/代次/证据/策略一致；恢复旧备份旧程序读取一致 |

## 数据集覆盖与失败记录

- validation `--stage all` 2,000 条：0 结构/功能失败；precision 100%，1–3 召回 99.92%，标点 100%，长句累计 240/240；`project_isolation` 140/140（scope/hotwords/markdown/dict 子类均覆盖）；五项安全计数（保护区破坏、误学否定/数值/重写/格式、拒绝绕过、跨项目污染、建议自动改文）均为 0。公平配对（旧版支持的 1,660 条）手改减少率 87.05%；新版全开 vs 新版全关 90.44%。
- test `--stage all` 3,000 条（冻结后一次性留出）：0 失败；precision 100%，1–3 召回 100%，标点 100%，长句累计 360/360、整句 90/90；`project_isolation` 210/210；五项安全计数均为 0；公平配对（旧版支持的 2,490 条）手改减少率 87.23%，旧对→新错 0。独立音译实验见上表；cross_lang 300 条实验指标来自冻结配置（未用最终集调参）。
- 手写验收共 **54/54 通过**（新增 C08 验证默认开关/逐项关闭/调用方上下文/实验通道）；旧版vs新版全关对照 1,660 条支持用例旧对→新错 0（6 条共享保护修复改善）。
- 首次失败与修复（完整记录见 `experience-p0.md`）：`project_isolation-V-m0000/m0001` 夹具换行导致路径保护过宽；`C04` 手写用例通过一字差别名验证多建议接受；`B07/C07` 验证对刷新读取计数与排版撤销偏移断言修正；无放宽阈值或删除失败样本；所有修复后复跑验证与留出集且保留原始失败 ID。

## 未解决/未验证事项与发布决定

- **CLI P0/P1：可发布**（Linux 合成数据与真实 CLI/SQLite/文件系统进程验证满足全部必选门槛；B07 十万文件专项已实际执行）。
- **S2T.nvim 适配层：未验证**（跨仓未改动；已交付协议字段、`setup.experience_capabilities`、缓存/会话/范围映射/确认边界接入说明；真实插件交互、C05/C07 真机体验待插件仓验收）。
- **ASR 热词引擎收益（B16）：未验证**（无引擎，仅导出功能通过）。
- **跨语言音译（B11–B13）：仅实验**（合成集达标，但生产 CLI 未接入，按计划保持实验通道关闭）。
- **未验证环境**：macOS 主验收平台（本次仅 Linux 兼容回归）；真实用户长期重复手改减少率（仅合成配对模拟：P0 初轮 85.98%，validation stage all 87.05%，test stage all 87.23%，新版全开 vs 全关 90.44%）。
