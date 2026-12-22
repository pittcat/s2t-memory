# Per-Rule ASR Split Term Confirmation - 验证记录

日期：2026-12-22。仅使用合成数据与临时目录验证；未修改 S2T.nvim、ASR、格式化命令或词典行为。

## 环境与工具链

- 平台：`Darwin 24.6.0 arm64`（macOS，Apple Silicon）。
- 编译器：`rustc 1.100.1 (20ddd0171 2026-11-25)`（`rust-toolchain.toml` 固定版本）。
- 二进制：`s2t-memory 0.1.0 (protocol 1, schema 6)`，qualified release 特性 `unicode,pinyin,spelling`。
- 冻结基线：
  - schema-5 基线：由提交 `be81b35` 经 `git archive` 独立编译到临时目录（`s2t-memory 0.1.0 (protocol 1, schema 5)`），仅用于回放对照与迁移/备份/恢复 E2E。
  - 拆分功能前 schema-6 基线：由当前分支拆分前提交 `17be40a` 独立编译到临时目录（`s2t-memory 0.1.0 (protocol 1, schema 6)`），用于 `bench_match_mode.py` 对照。

## 质量门结果

全部通过：

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked`
- `PROPTEST_CASES=4096 cargo test --locked -p memory-core roundtrip`（`diff_roundtrip_is_lossless` 通过）
- `python3 scripts/test_match_mode_e2e.py --bin target/release/s2t-memory --baseline /tmp/s2t-memory-schema5`（含新增 `split_confirmation` 组、schema 5→6 迁移备份、故障注入、并发与反馈序列；输出 `all checks passed`）
- `python3 scripts/test_nlp_e2e.py`（`ok: true`）
- `python3 scripts/test_replay_match_mode.py -v`（全部契约注入自检通过）
- `python3 scripts/replay_match_mode.py --baseline /tmp/s2t-memory-schema5 --bin target/release/s2t-memory --data testdata/match-mode --split holdout`（A–E 组与既有负例全部保留，`ok: true`，`hard_failures: []`）

## 合成命中与确认前后对照

`test_match_mode_e2e.py` 的 AE 正反例对照（目标 `DemoTerm`，原规则 `Cmax`）：

| 组别 | 应命中数 (expected_hits) | 实际正确命中数 (actual_correct_hits) | 误替换数 (false_replacements) | 分母 (denominator) | 负例分母 | 相对确认前新增误替换 |
|---|---:|---:|---:|---:|---:|---:|
| 确认前 | 5 | 1 | 0 | 5 | 6 | — |
| 确认后 | 5 | 5 | 0 | 5 | 6 | 0 |

- 正例覆盖 AE2/AE3：`Cmax`、`C Max`、`c  max`、`C-max`、`Ｃ　ｍａｘ`；确认前仅字面 `Cmax` 命中，确认后 5/5 命中且 `applied.from` 与实际 UTF-8 字节范围逐条一致。
- 负例（零新增误替换）：`C maximum`、`ABC max`、`Cm ax`、`I am`、5 空格、换行。

`replay_match_mode.py` 的独立对照块（12 条连写规则，每条 5 个变体）：

| 组别 | 应命中数 | 实际正确命中数 | 误替换数 | 分母 | 负例分母 |
|---|---:|---:|---:|---:|---:|
| 确认前 | 60 | 12 | 0 | 60 | 60 |
| 确认后 | 60 | 60 | 0 | 60 | 60 |

- 确认后 AE 正例全中（60/60），60 条负例误替换为 0；同时对照检查原 `holdout` 全部 2000 条既有语料句子，确认前后输出新增变化数为 **0**（若未来非零将触发 `hard_failures`）。

## 性能基准（1000 条活动规则，进程级 `correct`，P95 <= 50 ms）

`bench_match_mode.py`（命令参数：`--rule-counts 1000 --compositions exact,mixed,normalized,split --inputs short_zero,short_one,split_variants`，预热 20、正式 200 × 3 轮；下表为中位 P50、中位/最大 P95，单位 ms，全部 0 超时，`hard_failures: []`）：

| 组合 | 输入 | 规则构成 | 中位 P50 | 中位 P95 | 最大 P95 |
|---|---|---|---:|---:|---:|
| exact baseline_exact | short_zero | 1000 条 exact 连写 | 5.43 | 6.83 | 7.34 |
| exact current | short_zero | 1000 条 exact 连写 | 5.54 | 10.29 | 10.75 |
| exact current | short_one | 1000 条 exact 连写 | 5.16 | 7.06 | 8.48 |
| mixed current | short_zero | 50% exact / 25% CI / 25% normalized | 5.39 | 7.43 | 7.61 |
| mixed current | short_one | 混合模式 | 5.33 | 7.11 | 6.79 |
| normalized current | short_zero | 1000 条 normalized | 5.64 | 8.50 | 15.10 |
| normalized current | short_one | 1000 条 normalized | 6.03 | 8.67 | 8.88 |
| split pre_confirm | split_variants | 1000 条连写 exact（确认前） | 5.15 | 7.07 | 7.74 |
| split confirmed_split | short_zero | 1000 条首字母分写 normalized（确认后） | 5.23 | 7.26 | 7.80 |
| split confirmed_split | short_one | 同上 | 5.49 | 7.60 | 10.59 |
| split confirmed_split | split_variants（高命中，84 候选） | 同上 | 16.27 | 18.26 | 18.41 |

`bench_cli.py --bin target/release/s2t-memory --iterations 50 --timeout 0.5`：

- 100 条规则：`correct` P50 = 5.281 ms，P95 = 8.137 ms。
- 1000 条规则：`correct` P50 = 9.538 ms，P95 = 10.547 ms（远低于 50 ms 目标）。

## 兼容性说明

- 协议仍为 v1，schema 仍为 6，不需要新迁移或新表；JSON 导出字段与契约不变（扩展后的 `source`/`match_mode` 按既有导出规则序列化，`import` 导入为普通 `pending` 规则，不保留确认元数据）。
- 升级、`memory init`、预览、观察、取消和重复学习都不会自动开启扩展。未确认规则保持原来源、原模式、原版本与原行为；关联的分写编辑在 `learning_guard` 开启时不进入普通候选/正票/自动晋升，其他独立编辑照常学习，同事件仍按 `event_id`/`utterance_id` 去重。
- `split_suggestions` 仅在增强开启（`mode != "off"`）且 `learning_guard` 开启时出现在 `analyze`/`learn` 响应；关闭开关时不输出该字段。
- `correct` 在 `mode=off` 仍按规则自身 `match_mode` 匹配已确认扩展；`observe: true` 只观察不改正文；`suggest`/`protect` 对个人手动确认规则保持精确输出语义；`correct` 遇损坏库 fail-open 返回原文（`not_ready: true`，退出 0）且不改动数据库字节。
- 仅回滚二进制不会撤销已确认的拆分扩展（旧 schema-6 二进制同样支持 `"C max"` 的 `normalized` 匹配）；回滚行为需走反向描述恢复（或 `memory edit` 恢复原 `source`/`match_mode`），或恢复迁移前备份。Linux 平台代码路径与既有跨平台存储/CLI 代码一致，但本次未在 Linux 主机上实机运行。真实个人语料中的误替换率不能由合成集推断。

## 恢复与撤销示例（合成路径 `<DIR>`）

```bash
# 1. 只读预览（有阻碍时 applicable:false 且不返回 preview_token）
s2t-memory --data-dir <DIR> memory split-preview --id <RULE_ID> --text "Cmax 与 C max"

# 2. 用户明确确认后提交（保存响应中的 reverse 字段）
s2t-memory --data-dir <DIR> memory split-apply \
  --id <RULE_ID> --expected-revision 1 --preview-token <stok-...>

# 3. 独立恢复原来源与模式（产生更高 revision，不回退历史版本号）
s2t-memory --data-dir <DIR> memory split-preview --restore '<reverse JSON>'
s2t-memory --data-dir <DIR> memory split-apply \
  --restore '<reverse JSON>' --preview-token <新的 stok-...>

# 4. 区分：用户逐字改回本次命中的原文（applied.from），learn 仅暂停当前 revision，不学习反向规则
```

## 本地部署与验证记录

- 安装二进制：`install -m 0755 target/release/s2t-memory ~/.local/bin/s2t-memory`；`~/.local/bin/s2t-memory --version` 输出 `s2t-memory 0.1.0 (protocol 1, schema 6)`。
- 同步全局技能：运行 `install-skills --scope global` 返回 `ok: true`，将 `s2t-memory-analyze`、`s2t-memory-setup`、`s2t-memory-dictionary` 同步到 `~/.agents/skills/` 与 `~/.claude/skills/` 下；抽查已安装 `SKILL.md` 均包含 `split-preview`/`split-apply` 说明。`setup` JSON `match_modes.commands` 含全部 4 条 `split-preview`/`split-apply` 入口。
- 本地已有默认数据库 `/Users/pittcat/Library/Application Support/s2t-memory/memory.sqlite3`：显式执行 `--data-dir <DIR> memory init` 返回 `ok: true`、`created: false`、`schema_version: 6`、`migrated_from: null`（库已是 schema 6，因此未触发新迁移，未产生新的备份文件），`db_generation` 保持不变；随后只读 `stats` 成功返回。
- 数据库文件权限为 `0600`，数据目录权限为 `0700`；既有迁移前备份 `memory.sqlite3.bak.v1`、`memory.sqlite3.bak.v2`、`memory.sqlite3.bak.v3`、`memory.sqlite3.bak.v5` 全部原样保留且权限均为 `0600`（未删除、未覆盖）。
