# 完整准确率对比、失败样例与 §6.4 误纠正反例实测结论

- 调研日期：2026-12-20
- 负责人：Agent F1
- 数据来源：`research/asr-correction/results/poc/`（`results.json`、`summary.md`、`failures.jsonl`、`failures.md`、`threshold_sensitivity.json`、`context_experiment.json`、`neovim_probe.json`、`term_only_chinese_homophone_recall.json`、`phoneme_ablation.json`、`pinyin_tone_ablation.json`）
- 实验设计详见：`11-poc-experiments.md`
- 所有指标均为**合成/构造测试集上的实际运行结果**（测试集：300 正例 = 150 known + 150 unseen；300 负例；50 歧义；50 保护；验证集 300 条仅用于阈值调参）。数据不是真实 ASR 统计；结论不能外推到真实 ASR 分布【实际运行已验证】。

## 1. 完整准确率表（所有方法 × 词典提供方式）

指标说明：
- **Pos known / unseen**：分别 150 条已知映射 / 150 条未见错误形式的端到端召回（输出完全等于 `expected_text`）。
- **Pos recall / precision / F1**：300 条正例合并；Precision = 完全正确 / 发生修改。
- **Top-1 / Top-3 / Top-5**：在 gold 错误 span 上对 100 个术语的候选排序指标（基于查询时，不依赖最终阈值接受；`exact_cli` 只有精确规则命中/未命中）。
- **Neg FCR**：300 条负例中被修改比例；**Pos abstain**：正例未修改比例（漏纠率）。
- **Amb abstain / Amb ctx success**：歧义 50 条的整体放弃率 / 20 条上下文可判定场景成功纠正率。
- **Prot viol**：50 条保护场景中被修改条数。
- **Combined F1**：300 正例 + 300 负例合并（负例被改或正例改错计 FP，正例未完全纠正计 FN）。
- 阈值与调参：每个 `(method, mode)` 在 `validation.jsonl`（120 正例 + 120 负例）上用两轮坐标搜索（`min_score` 0.25–0.95、`min_margin` 0–0.30）最大化 validation F1；测试集不参与调参，测试阈值敏感性另报（§4）。

| Method | Mode | Pos known | Pos unseen | Pos recall | Pos prec | Pos F1 | Top-1 | Top-3 | Top-5 | Pos abstain | Neg FCR | Amb abstain | Amb ctx success | Prot viol | Combined F1 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `noop` | 任意 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 1.000 | 0.000 | 1.000 | 0.000 | 0 | 0.000 |
| `exact_cli` | term_only | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 1.000 | 0.000 | 1.000 | 0.000 | 0 | 0.000 |
| `exact_cli` | term_alias | 0.667 | 0.000 | 0.333 | 0.935 | 0.491 | 0.333 | 0.333 | 0.333 | 0.643 | 0.000 | 0.880 | 0.000 | 1 | 0.491 |
| `exact_cli` | known_maps | 1.000 | 0.000 | 0.500 | 0.968 | 0.659 | 0.500 | 0.500 | 0.500 | 0.483 | 0.000 | 0.800 | 0.000 | 2 | 0.659 |
| `exact_cli` | personal_memory | 0.320 | 0.000 | 0.160 | 0.960 | 0.274 | 0.160 | 0.160 | 0.160 | 0.833 | 0.000 | 0.940 | 0.000 | 1 | 0.274 |
| `string_ratio` | term_only | 0.033 | 0.240 | 0.137 | 0.820 | 0.234 | 0.257 | 0.283 | 0.283 | 0.833 | 0.077 | 0.840 | 0.100 | 7 | 0.220 |
| `string_ratio` | term_alias | 0.760 | 0.373 | 0.567 | 0.749 | 0.645 | 0.903 | 0.953 | 0.963 | 0.243 | 0.133 | 0.360 | 0.200 | 47 | 0.600 |
| `string_ratio` | known_maps | 0.987 | 0.307 | 0.647 | 0.840 | 0.731 | 0.943 | 0.980 | 0.990 | 0.230 | 0.063 | 0.440 | 0.100 | 50 | 0.706 |
| `string_ratio` | personal_memory | 0.387 | 0.220 | 0.303 | 0.615 | 0.406 | 0.677 | 0.763 | 0.777 | 0.507 | 0.057 | 0.580 | 0.150 | 37 | 0.391 |
| `string_levenshtein` | term_only | 0.047 | 0.220 | 0.133 | 0.800 | 0.229 | 0.273 | 0.290 | 0.290 | 0.833 | 0.067 | 0.840 | 0.050 | 9 | 0.216 |
| `string_levenshtein` | term_alias | 0.827 | 0.453 | 0.640 | 0.906 | 0.750 | 0.940 | 0.970 | 0.970 | 0.293 | 0.057 | 0.420 | 0.300 | 47 | 0.726 |
| `string_levenshtein` | known_maps | 1.000 | 0.507 | 0.753 | 0.922 | 0.829 | 0.960 | 0.990 | 0.990 | 0.183 | 0.083 | 0.200 | 0.450 | 50 | 0.793 |
| `string_levenshtein` | personal_memory | 0.487 | 0.227 | 0.357 | 0.922 | 0.514 | 0.707 | 0.780 | 0.787 | 0.613 | 0.037 | 0.700 | 0.200 | 21 | 0.501 |
| `pinyin_strict` | term_only | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 1.000 | 0.000 | 1.000 | 0.000 | 0 | 0.000 |
| `pinyin_strict` | term_alias | 0.827 | 0.493 | 0.660 | 0.975 | 0.787 | 0.723 | 0.733 | 0.737 | 0.323 | 0.003 | 0.560 | 0.500 | 41 | 0.786 |
| `pinyin_strict` | known_maps | 0.893 | 0.407 | 0.650 | 0.970 | 0.778 | 0.727 | 0.733 | 0.737 | 0.330 | 0.013 | 0.680 | 0.350 | 44 | 0.772 |
| `pinyin_strict` | personal_memory | 0.600 | 0.287 | 0.443 | 0.821 | 0.576 | 0.503 | 0.510 | 0.517 | 0.460 | 0.020 | 0.620 | 0.450 | 40 | 0.568 |
| `pinyin_fuzzy` | term_only | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 1.000 | 0.000 | 1.000 | 0.000 | 0 | 0.000 |
| `pinyin_fuzzy` | term_alias | 0.787 | 0.513 | 0.650 | 0.995 | 0.786 | 0.723 | 0.733 | 0.733 | 0.347 | 0.013 | 0.680 | 0.350 | 38 | 0.780 |
| `pinyin_fuzzy` | known_maps | 0.893 | 0.513 | 0.703 | 0.986 | 0.821 | 0.727 | 0.733 | 0.733 | 0.287 | 0.030 | 0.660 | 0.400 | 44 | 0.807 |
| `pinyin_fuzzy` | personal_memory | 0.567 | 0.273 | 0.420 | 0.875 | 0.568 | 0.507 | 0.510 | 0.510 | 0.520 | 0.023 | 0.680 | 0.400 | 37 | 0.559 |
| `cross_phoneme` | term_only | 0.433 | 0.473 | 0.453 | 0.677 | 0.543 | 0.790 | 0.913 | 0.937 | 0.330 | 0.360 | 0.380 | 0.400 | 35 | 0.447 |
| `cross_phoneme` | term_alias | 0.900 | 0.700 | 0.800 | 0.960 | 0.873 | 0.953 | 0.987 | 0.990 | 0.167 | 0.183 | 0.400 | 0.400 | 50 | 0.793 |
| `cross_phoneme` | known_maps | 1.000 | 0.587 | 0.793 | 0.992 | 0.881 | 0.970 | 0.993 | 0.993 | 0.200 | 0.103 | 0.520 | 0.550 | 50 | 0.834 |
| `cross_phoneme` | personal_memory | 0.673 | 0.427 | 0.550 | 0.829 | 0.661 | 0.893 | 0.947 | 0.950 | 0.337 | 0.127 | 0.440 | 0.550 | 46 | 0.615 |
| `hybrid_no_context` | term_only | 0.440 | 0.507 | 0.473 | 0.686 | 0.560 | 0.813 | 0.913 | 0.937 | 0.310 | 0.143 | 0.380 | 0.450 | 0 | 0.516 |
| `hybrid_no_context` | term_alias | 0.907 | 0.700 | 0.803 | 0.956 | 0.873 | 0.977 | 0.987 | 0.990 | 0.160 | 0.037 | 0.340 | 0.500 | 0 | 0.856 |
| `hybrid_no_context` | known_maps | 1.000 | 0.673 | 0.837 | 0.965 | 0.896 | 0.987 | 0.993 | 0.993 | 0.133 | 0.010 | 0.360 | 0.500 | 0 | 0.892 |
| `hybrid_no_context` | personal_memory | 0.713 | 0.467 | 0.590 | 0.876 | 0.705 | 0.927 | 0.943 | 0.943 | 0.327 | 0.007 | 0.440 | 0.500 | 0 | 0.702 |
| `hybrid_context` | term_only | 0.500 | 0.613 | 0.557 | 0.746 | 0.637 | 0.840 | 0.920 | 0.937 | 0.253 | 0.143 | 0.320 | 0.500 | 0 | 0.589 |
| `hybrid_context` | term_alias | 0.933 | 0.787 | 0.860 | 0.970 | 0.912 | 0.977 | 0.987 | 0.990 | 0.113 | 0.040 | 0.280 | 0.600 | 0 | 0.893 |
| `hybrid_context` | known_maps | 1.000 | 0.767 | 0.883 | 0.982 | 0.930 | 0.987 | 0.993 | 0.993 | 0.100 | 0.010 | 0.360 | 0.650 | 0 | **0.925** |
| `hybrid_context` | personal_memory | 0.753 | 0.553 | 0.653 | 0.887 | 0.752 | 0.927 | 0.943 | 0.950 | 0.263 | 0.007 | 0.420 | 0.550 | 0 | 0.750 |

### 1.1 主要对比结论
- **exact_cli 的边界**：`known_maps` known 1.000（401 条 active 规则）但 unseen 0.000；`term_only` 全 0。精确规则 Precision 0.935–0.968，FCR 0.000，但完全没有未见错误泛化能力；真实 CLI 流程/协议抽查通过【实际运行已验证】。
- **纯字符串模糊**：`string_ratio` 与 `string_levenshtein` 对中文谐音不敏感（term_only 召回 0.000–0.047）；对 ASCII 拼写错误较有用（known_maps Latin unseen 由 0.333–0.507），但负例 FCR 0.037–0.133 且无保护（保护违规 7–50）。`string_levenshtein` 普遍优于 `string_ratio`（known_maps F1 0.829 vs 0.731；term_alias 0.750 vs 0.645）【实际运行已验证】。
- **纯拼音**：`term_only` 完全不可用（0.000）；`term_alias`/`known_maps` 对 222 条 CJK 正例召回 0.878–0.950（`pinyin_strict/term_alias` 0.8919、`pinyin_fuzzy/known_maps` 0.9505），整体正例 F1 0.778–0.821、FCR 仅 0.003–0.030；但它只处理 CJK 形式，对 Latin 拼写错误召回为 0（仅靠 CJK 子集得分），且未实现保护层导致保护违规 37–44 条【实际运行已验证】。
- **跨语言音素**：`term_only` Top-1 0.790 / Top-3 0.913 说明音素信号有效，但端到端正例 F1 仅 0.543、负例 FCR 0.360、保护违规 35；提供别名/映射后召回最高 0.881 F1（known_maps），但仍有过高 FCR（0.103–0.183）与 46–50 条保护违规【实际运行已验证】。
- **混合方法最优**：`hybrid_context` 在四个模式下均优于 `hybrid_no_context`（正例召回提升 8.4/5.7/4.6/6.3 个百分点，FCR 持平或略升但 ≤0.04，保护 0 违规）；`hybrid_context/known_maps` 取得最佳 Combined F1 0.925、正例 F1 0.930、FCR 0.010、保护 0；`hybrid_context/personal_memory` FCR 最低 0.007（2/300 负例误改）【实际运行已验证】。
- **Unseen 是主要瓶颈**：即使 `hybrid_context/known_maps` known 1.000，unseen 也只有 0.767；主要漏纠 ASCII 拼写/换位/替换错误、部分近音字替换，以及中文歧义/子串截断【实际运行已验证】。

## 2. 负例、歧义、保护切片细分

### 2.1 负例按类别（被修改条数 / 总数）

| 配置 | Chinese homophone (80) | English confusable (80) | Hard negative (70) | Unrelated (70) | 总 FCR (300) |
|---|---:|---:|---:|---:|---:|
| `exact_cli`（任意模式） | 0 | 0 | 0 | 0 | 0.000 |
| `string_ratio/term_only` | 0 | 16 | 7 | 0 | 0.077 |
| `string_ratio/term_alias` | 0 | 28 | 11 | 1 | 0.133 |
| `string_ratio/known_maps` | 0 | 11 | 8 | 0 | 0.063 |
| `string_levenshtein/term_only` | 0 | 15 | 4 | 1 | 0.067 |
| `string_levenshtein/known_maps` | 0 | 17 | 8 | 0 | 0.083 |
| `pinyin_fuzzy/term_only` | 0 | 0 | 0 | 0 | 0.000 |
| `pinyin_fuzzy/term_alias` | 3 | 0 | 0 | 1 | 0.013 |
| `pinyin_fuzzy/known_maps` | 4 | 0 | 4 | 1 | 0.030 |
| `cross_phoneme/term_only` | 11 | 66 | 17 | 14 | 0.360 |
| `cross_phoneme/term_alias` | 12 | 30 | 7 | 6 | 0.183 |
| `cross_phoneme/known_maps` | 6 | 13 | 7 | 5 | 0.103 |
| `cross_phoneme/personal_memory` | 6 | 16 | 8 | 8 | 0.127 |
| `hybrid_no_context/term_only` | 14 | 8 | 7 | 14 | 0.143 |
| `hybrid_no_context/term_alias` | 4 | 2 | 3 | 2 | 0.037 |
| `hybrid_no_context/known_maps` | 1 | 0 | 2 | 0 | 0.010 |
| `hybrid_no_context/personal_memory` | 0 | 0 | 2 | 0 | 0.007 |
| `hybrid_context/term_only` | 14 | 8 | 7 | 14 | 0.143 |
| `hybrid_context/term_alias` | 5 | 2 | 3 | 2 | 0.040 |
| `hybrid_context/known_maps` | 1 | 0 | 2 | 0 | 0.010 |
| `hybrid_context/personal_memory` | 0 | 0 | 2 | 0 | 0.007 |

### 2.2 歧义切片（50 条：30 neutral 期望 abstain + 20 上下文可判定）

| 配置 | 整体 abstain | 整体 wrong correction | neutral abstain | neutral wrong correction | context success | context wrong | context miss |
|---|---:|---:|---:|---:|---:|---:|---:|
| `exact_cli/known_maps` | 0.800 | 0.200 | 0.900 | 0.100 | 0.000 | 0.350 | 0.650 |
| `pinyin_fuzzy/known_maps` | 0.660 | 0.180 | 0.900 | 0.100 | 0.400 | 0.300 | 0.300 |
| `cross_phoneme/known_maps` | 0.520 | 0.260 | 0.800 | 0.200 | 0.550 | 0.350 | 0.100 |
| `hybrid_no_context/known_maps` | 0.360 | 0.440 | 0.567 | 0.433 | 0.500 | 0.450 | 0.050 |
| `hybrid_context/term_only` | 0.320 | 0.480 | 0.500 | 0.500 | 0.500 | 0.450 | 0.050 |
| `hybrid_context/term_alias` | 0.280 | 0.480 | 0.433 | 0.567 | 0.600 | 0.350 | 0.050 |
| `hybrid_context/known_maps` | 0.360 | 0.380 | 0.567 | 0.433 | 0.650 | 0.300 | 0.050 |
| `hybrid_context/personal_memory` | 0.420 | 0.360 | 0.633 | 0.367 | 0.550 | 0.350 | 0.100 |

歧义仍是混合方法最弱切片：`hybrid_context/known_maps` 在 30 条中性歧义上仍有 43.3% 误改；上下文可判定 20 条成功 65%、错纠 30%、漏纠 5%。部分原因是中文词典形式/别名存在前缀/子串关系（如 `加瓦→Java` 命中 `加瓦特`、`克劳德→Claude` 命中 `克劳德弗`），“多候选冲突放弃”规则无法仅靠分数区分【实际运行已验证】。

### 2.3 保护切片（50 条：path 10 / url 8 / command 10 / parameter 8 / secret 8 / code 6）

| 方法 | term_only | term_alias | known_maps | personal_memory | 说明 |
|---|---:|---:|---:|---:|---|
| `exact_cli`（真实 Rust） | 0 | 1 | 2 | 1 | 缺口：`TEST-PROT-049` 行内 `$` 提示符、`TEST-PROT-050` 多行代码围栏 |
| `string_ratio` | 7 | 47 | 50 | 37 | 无保护层 |
| `string_levenshtein` | 9 | 47 | 50 | 21 | 无保护层 |
| `pinyin_strict` | 0 | 41 | 44 | 40 | 无保护层 |
| `pinyin_fuzzy` | 0 | 38 | 44 | 37 | 无保护层 |
| `cross_phoneme` | 35 | 50 | 50 | 46 | 无保护层 |
| `hybrid_no_context` | 0 | 0 | 0 | 0 | 移植 Rust 保护 + 代码围栏/行内 `$` 扩展 |
| `hybrid_context` | 0 | 0 | 0 | 0 | 同上 + 短语/停用词/短词守卫 |

**§6.4 保护反例实测结论**【实际运行已验证】：
- 当前 Rust `exact_cli` 的 `looks_like_command` 只检查行首 `$`/反引号/`&&`/`|`/命令前缀，不识别中文句子里行内 `$` 提示符（`在终端输入 $ 派森 启动。` → 被改为 `Python`）；多行代码围栏只在含反引号的行检测，中间纯文本行（`多克`）会被误改（`TEST-PROT-050`）。这 2 条是**真实保护规则缺口**（`results/poc/exact_cli_consistency.json` 之外的保护切片实测；失败样例 F047/F052）。
- Python PoC 的 `protection.py` 在移植 Rust 规则的基础上增加行内 `$` 检测与多行 fence 状态机后，`hybrid_*` 四模式保护违规则全部为 0。**建议**产品补上这两条规则（并评估更多真实代码/配置语境）【建议】。
- 无保护层的纯基线保护违规高达 7–50/50，即使其正例 F1 较高也不能直接上线。

## 3. 阈值、调参方式与敏感性

- 阈值选择方法：见 `11-poc-experiments.md` §3.3；所有模式调参只使用 `validation.jsonl`，测试阈值敏感性见 `threshold_sensitivity.json` / `.md`。
- 调好的阈值与耗时（测试集平均每例决策耗时；debug 纯 Python，不含环境初始化；CLI 含进程启动）：

| 配置 | min_score | min_margin | Avg ms/case | Config wall time | 测试正例召回 | 测试 FCR |
|---|---:|---:|---:|---:|---:|---:|
| `exact_cli/term_alias` | — | — | 3.03 ms | 2.1 s | 0.333 | 0.000 |
| `exact_cli/known_maps` | — | — | 5.72 ms | 4.2 s | 0.500 | 0.000 |
| `exact_cli/personal_memory` | — | — | 3.94 ms | 2.7 s | 0.160 | 0.000 |
| `string_ratio/term_only` | 0.70 | 0.05 | 1.56 ms | 1.5 s | 0.137 | 0.077 |
| `string_ratio/term_alias` | 0.65 | 0.05 | 2.58 ms | 2.6 s | 0.567 | 0.133 |
| `string_ratio/known_maps` | 0.75 | 0.20 | 5.49 ms | 5.3 s | 0.647 | 0.063 |
| `string_levenshtein/term_alias` | 0.65 | 0.05 | 2.71 ms | 2.6 s | 0.640 | 0.057 |
| `string_levenshtein/known_maps` | 0.65 | 0.05 | 5.73 ms | 5.4 s | 0.753 | 0.083 |
| `pinyin_fuzzy/term_alias` | 0.95 | 0.05 | 3.19 ms | 3.3 s | 0.650 | 0.013 |
| `pinyin_fuzzy/known_maps` | 0.95 | 0.05 | 4.00 ms | 4.1 s | 0.703 | 0.030 |
| `cross_phoneme/term_only` | 0.65 | 0.08 | 7.33 ms | 7.2 s | 0.453 | 0.360 |
| `cross_phoneme/term_alias` | 0.80 | 0.05 | 13.49 ms | 13.0 s | 0.800 | 0.183 |
| `cross_phoneme/known_maps` | 0.90 | 0.05 | 22.53 ms | 21.6 s | 0.793 | 0.103 |
| `cross_phoneme/personal_memory` | 0.85 | 0.05 | 15.16 ms | 14.5 s | 0.550 | 0.127 |
| `hybrid_no_context/term_only` | 0.65 | 0.00 | 2.22 ms | 2.4 s | 0.473 | 0.143 |
| `hybrid_no_context/term_alias` | 0.75 | 0.08 | 3.72 ms | 3.7 s | 0.803 | 0.037 |
| `hybrid_no_context/known_maps` | 0.80 | 0.05 | 3.71 ms | 3.7 s | 0.837 | 0.010 |
| `hybrid_no_context/personal_memory` | 0.80 | 0.05 | 3.16 ms | 3.4 s | 0.590 | 0.007 |
| `hybrid_context/term_only` | 0.65 | 0.03 | 2.23 ms | 2.5 s | 0.557 | 0.143 |
| `hybrid_context/term_alias` | 0.75 | 0.05 | 3.49 ms | 3.6 s | 0.860 | 0.040 |
| `hybrid_context/known_maps` | 0.80 | 0.05 | 3.20 ms | 3.7 s | 0.883 | 0.010 |
| `hybrid_context/personal_memory` | 0.80 | 0.05 | 2.96 ms | 3.3 s | 0.653 | 0.007 |

完整评测总耗时 157.7 秒（Apple M1 Pro / macOS 15.7.3 / Python 3.12.13 / pypinyin 0.55.0 / rapidfuzz 4.0.1；`environment.json`）。

**阈值敏感性实测（测试集，固定调好的 margin）**：
- `hybrid_context/known_maps`：`min_score=0.55/0.65/0.75/0.85/0.95` → F1 0.392/0.772/0.918/0.897/0.776，负例 FCR 0.753/0.247/0.053/0.007/0.000，保护违规 0/0/0/0/0；验证集选出 0.80（F1 0.930，FCR 0.010）。
- `hybrid_context/term_only`：0.55/0.65/0.75/0.85 → F1 0.295/0.589/0.450/0.215，FCR 0.710/0.143/0.010/0.000；低阈值会大量误纠普通中文短词。
- `pinyin_fuzzy/term_alias`：0.75/0.85/0.95 → F1 0.623/0.751/0.780，FCR 0.270/0.050/0.013；保护违规始终 38–44（无保护层）。
- `cross_phoneme/term_only`：0.65/0.75/0.85 → F1 0.447/0.350/0.166，FCR 0.360/0.130/0.053；召回与误纠权衡非常陡峭。
- 全部曲线（含 precision/recall/ambiguous modified rate）见 `threshold_sensitivity.json` 与 `threshold_sensitivity.md`。

## 4. §6.1 七种提供方式：机器可读矩阵摘要

`provision_methods.json` 包含完整 `method × mode` 矩阵；每个模式的最佳方法（按 Combined F1）：

| 提供方式 | 最佳方法 | known 召回 | unseen 召回 | 正例 F1 | 负例 FCR | 保护违规 | Combined F1 |
|---|---|---:|---:|---:|---:|---:|---:|
| (1) term_only | `hybrid_context` | 0.500 | 0.613 | 0.637 | 0.143 | 0 | 0.589 |
| (2) term + alias | `hybrid_context` | 0.933 | 0.787 | 0.912 | 0.040 | 0 | 0.893 |
| (3) known_maps | `hybrid_context` | 1.000 | 0.767 | 0.930 | 0.010 | 0 | 0.925 |
| (4) personal_memory | `hybrid_context` | 0.753 | 0.553 | 0.752 | 0.007 | 0 | 0.750 |
| (5) context_assisted | `hybrid_context`（见 §2 上下文表/`context_experiment.json`） | — | — | — | — | — | — |
| (6) ASR hotwords | 未实测 | — | — | — | — | — | — |
| (7) post-ASR correction | 即本 PoC | — | — | — | — | — | — |

- (6) 的证据等级为【未验证】：本机离线 PoC 不运行 ASR 模型/解码器；原理与限制见 `11-poc-experiments.md` §5 及 Agent A/D 文档 `03-asr-hotword-analysis.md`、`07-asr-native-hotwords.md`，不伪造实验数字。
- (5) 上下文实验：`hybrid_context` 对比 `hybrid_no_context` 四个模式（term_only/term_alias/known_maps/personal_memory）正例增益 25/17/14/19、损失 0/0/0/0；负例伤害 0/1/0/0；歧义上下文成功 0.50→0.65（known_maps）。详见 `context_experiment.json`。

## 5. §6.4 误纠正反例实测结论

### 5.1 普通中文同音词/普通句反例（`chinese_homophone` 80 条：权力/权利、公司/公式、部署/部属、反应/反映、牛奶/牛排等）
- `exact_cli` 0/80；`pinyin_fuzzy` term_alias 3/80、known_maps 4/80（来自中文近音短词/单字别名残片）；`hybrid_context` known_maps 1/80（例：`八十→bash`，`这座桥建于上世纪八十年代。`→`…上世纪bash年代。`，0.80 分）、term_alias 5/80、term_only 14/80；`cross_phoneme` term_only 11/80、known_maps 6/80。
- 原因：中文无空格分词时，2–4 字普通词可与英文术语音素产生偶然高分；`hybrid` 的停用词/短词保护把 known_maps 压到 1/80，但 `八十`/`多科` 这类非停用词仍偶发误中。**结论**：在 term_only/alias 覆盖不足时，中文谐音匹配的 false positive 不容忽视；保护词表与阈值必须保守【实际运行已验证】。

### 5.2 Cloud/Claude、Google Cloud、Cloud Native、Google/Go、rust/swift 等反例（`english_confusable` 80 条）
- `exact_cli` 0/80；`string_ratio` term_only 16/80、alias 28/80、known_maps 11/80（大小写/编辑距离把 `cloud`、`open`、`last` 等改为术语）；`cross_phoneme` term_only **66/80**（音素把 `cloud` 识别为 `Claude`，把普通 `go/rust/swift/react/fish/bash/bun` 等读近术语）、known_maps 13/80；`pinyin_fuzzy` 0/80（不处理拉丁词）；`hybrid_context` known_maps **0/80**、term_only 8/80、term_alias 2/80。
- 典型通过/失败样例（`failures.jsonl`）：
  - `A cloud passed over the mountain.`：纯方法与早期 hybrid 曾改为 `A Claude…`（原因：关键词 `AI` 作为子串命中 `mountain`/`air`；加入词边界后消除）；修复后 `hybrid_context/known_maps` 0/80。
  - `We use Google Cloud for storage.` / `Google Cloud 提供云主机和存储服务。`：早期 `string_ratio/term_only` 曾把 `Google Cloud` 改写成分裂的 `Google Cloud`（去掉 `is`/重复词）或 `Google Cloud Cloud`；规范化术语包含守卫 + 短语黑名单 + 功能词多词守卫后不再发生；`string_ratio/term_only` 仍例 F084。
  - `The bash was loud at the party.` → hybrid term_alias 曾把 `loud→Claude`（0.7662）；`It rained heavily last night.` → `last→Rust`（0.7856）；`The children go to school by bus.` → `bus→bash`（hybrid term_only）——均为无上下文/别名不足时普通英文词音近误纠【实际运行已验证】。
  - `Please open the window for fresh air.` → 早期 `open→OpenAI`（`AI` 命中 `air`）；词边界修复后消除。
- **结论**：Cloud/Claude 与 Google/Go、rust/swift 等反例是**真实高发误纠正风险**：音素相似（cloud/Claude 编辑距离/音素极近）且普通英文词在技术文本中常见。`hybrid_context/known_maps` 通过短语黑名单 + 上下文词门控 + 普通词上下文支持达到 0% 英文混淆 FCR；但这依赖词表和上下文元数据，当前 `term_only`/`term_alias` 仍有 2–8% 英文混淆 FCR。**建议把这套拒绝机制作为产品默认层，而不是仅靠相似度阈值**【实际运行已验证/建议】。

### 5.3 硬负例（其他技术名与规范术语提及，70 条）
- `exact_cli` 0/70；`string_ratio` 7–11/70；`string_levenshtein` 3–8/70；`cross_phoneme` term_only 17/70、known_maps 7/70；`hybrid_context` known_maps/personal_memory 2/70、term_alias 3/70、term_only 7/70。
- 成功防误纠案例：`Neovim 的配置写在 init.lua 里。`、`Claude Monet 是法国印象派画家。`、`Cloud Native 架构…`、`Google Cloud 提供…`、`Rust 和 Go 都编译成原生二进制。` 在 hybrid 中均保持不变（规范术语/短语/大小写与上下文门控）【实际运行已验证】。
- 残余误纠：`Anaconda 自带了很多科学计算包。` → `Anaconda 自带了很Docker学计算包。`（`多科→Docker`，0.90）；`tmux 可以在终端里管理多个会话。` → `管理Docker会话`（`多个→Docker`，0.8685）；`Elixir 运行在 BEAM 虚拟机上。` → term_only 中 `Elixir→Helix`（字符串近似）；`Linux 内核由 Linus Torvalds 发起。` → term_alias 中 `Linus→Linux`（0.7538）。这些是**字典/别名与普通中文词/相似英文专名碰撞**的典型残留风险【实际运行已验证】。

### 5.4 未见形式与歧义/子串反例（`failures.jsonl` 113 条）
- 类型计数：ambiguous_context_wrong_or_missed 22、ambiguous_neutral_false_correction 19、miss_term_only_cross_language 14、false_correction_hard_negative 12、false_correction_chinese_ordinary 9、wrong_replacement 9、miss_unseen_form 7、false_correction_english_ordinary_word 6、false_correction_unrelated 6、miss_known_mapping 5、miss_alias_unseen_homophone 2、protected_context_violation 2。
- 主要根因：
  1. **中文子串截断/部分替换**：`扭维募→扭Vim`（短子串 `维募/维姆→Vim` 分数更高）、`吉特特→Git特`、`加瓦特→Java特`、`克劳德弗→Claude弗`、`拉玛特→Llama特`、`法尔贝丝特→Firebase特`；exact 字典规则对中文无词边界，子串匹配会截断长词。
  2. **ASCII unseen 未过阈值**：`Crsor`→Cursor、`intelli idea`→IntelliJ IDEA（混合方法只替换前缀 `intelli`→`IntelliJ IDEA`，残留 `idea`）；`尾模`→Vim（近音字替换，常见漏纠）。
  3. **普通词误纠**：`八十→bash`、`多科/多个→Docker`、`门 的部→MongoDB`、`记得→Git`、`loud→Claude`、`last→Rust` 等。
  4. **歧义取舍**：中性歧义（`gitlib`、`nod.js`、`加瓦特`）被强制改为一个候选；上下文场景（`吉特特`、`githb`、`克劳德弗`）或被截断/漏纠。
  5. **保护缺口**：当前 Rust CLI 的行内 `$` 与多行代码围栏；PoC hybrid 已修复为 0 违规。
  6. **term_only 跨语言噪声**：`他把这份文件复印三份→请你Python文件复印三份`、`他是我们部门的部属→部MongoDB属`、`听马克思→听macOS`、`杰金斯→未纠正`。
- **改进建议**：中文候选需词典/分词引导或更强整词约束（避免无空格子串截断）；ASCII 拼写错误应走专门编辑距离/键盘邻键/音素组合而非单靠音素；建立常见英文/中文停用词与保护短语表；对歧义场景默认 abstain 或要求用户确认；对保护上下文扩大代码围栏/`$`/配置行识别【建议】。

## 6. 失败样例表（代表性 34 条；完整 113 条见 `failures.jsonl` / `failures.md`）

| ID | 方法/mode | Case | 类型 | 输入 | 实际输出 | 原因摘要 |
|---|---|---|---|---|---|---|
| F001 | hybrid_context/known_maps | TEST-AMB-012 | ambiguous_neutral_false_correction | 文档里写的是gitlib。 | 文档里写的是GitLab。 | 中性歧义应放弃；方法选了一个候选 |
| F002 | hybrid_context/known_maps | TEST-AMB-009 | ambiguous_context_wrong_or_missed | 本地用吉特特管理提交历史和分支。 | 本地用Git特管理提交历史和分支。 | 预期 Git；子串 `吉特→Git` 截断长形式 |
| F003 | hybrid_context/known_maps | TEST-NEG-ZH-031 | false_correction_chinese_ordinary | 这座桥建于上世纪八十年代。 | 这座桥建于上世纪bash年代。 | 普通中文短词 `八十` 音素误匹配 bash |
| F004 | hybrid_context/known_maps | TEST-NEG-HARD-011 | false_correction_hard_negative | Anaconda 自带了很多科学计算包。 | Anaconda 自带了很Docker学计算包。 | `多科→Docker`（0.90）硬负例误纠 |
| F005 | hybrid_context/known_maps | POS-U-002 | miss_unseen_form | 我刚装了尾模的插件。 | 我刚装了尾模的插件。 | unseen 近音 `尾模`→Vim 未过阈值/分差 |
| F006 | hybrid_context/known_maps | POS-U-001 | wrong_replacement | 这个配置是给扭维募用的。 | 这个配置是给扭Vim用的。 | 子串 `维募→Vim` 抢走整词 Neovim |
| F013 | hybrid_context/term_only | TEST-AMB-001 | ambiguous_neutral_false_correction | 文档里写的是纽姆。 | 文档里写Deno姆。 | term_only 音素误中中性歧义 |
| F014 | hybrid_context/term_only | TEST-AMB-004 | ambiguous_context_wrong_or_missed | 我还在用威母写代码，配置文件是 vimrc。 | 我还在用Vim写代码，配置文件是 Vim。 | `vimrc`→`Vim` 误替换：term_only 下 ASCII 近似/上下文不足，且应将源码/配置文件名视为受保护上下文 |
| F015 | hybrid_context/term_only | TEST-NEG-ZH-006 | false_correction_chinese_ordinary | 他是我们部门的部属。 | 他是我们部MongoDB属。 | 普通中文片段音素误中 MongoDB |
| F016 | hybrid_context/term_only | TEST-NEG-EN-013 | false_correction_english_ordinary_word | The children go to school by bus. | The children go to school by bash. | 普通英文词 `bus→bash`（音近） |
| F017 | hybrid_context/term_only | TEST-NEG-HARD-006 | false_correction_hard_negative | Elixir 运行在 BEAM 虚拟机上。 | Helix 运行在 BEAM 虚拟机上。 | 未登录技术名 Elixir 被改为近形 Helix |
| F018 | hybrid_context/term_only | TEST-NEG-UNREL-004 | false_correction_unrelated | 请你把这份文件复印三份。 | 请你Python文件复印三份。 | 无关句中文片段误中 Python |
| F019 | hybrid_context/term_only | POS-K-011 | miss_term_only_cross_language | 我们把项目托管在杰金斯上。 | 我们把项目托管在杰金斯上。 | 音素/字符串低于阈值，alias 缺失 |
| F021 | hybrid_context/term_only | POS-K-008 | wrong_replacement | 终端里我习惯用听马克思。 | 终端里我习惯用听macOS。 | `马克思→macOS` 误替换，tmux 未召回 |
| F025 | hybrid_context/term_alias | TEST-AMB-016 | ambiguous_neutral_false_correction | 文档里写的是加瓦特。 | 文档里写的是Java特。 | 别名 `加瓦→Java` 子串截断 |
| F026 | hybrid_context/term_alias | TEST-AMB-005 | ambiguous_context_wrong_or_missed | 我用尼奥威姆装插件，配置目录是 lua。 | 我用尼奥Vim装插件，配置目录是 lua。 | 子串 `维姆→Vim` 截断，Neovim 别名不足 |
| F027 | hybrid_context/term_alias | TEST-NEG-ZH-010 | false_correction_chinese_ordinary | 维护成本比想象中高。 | Vim成本比想象中高。 | `维护→Vim`（拼音模糊音短词） |
| F028 | hybrid_context/term_alias | TEST-NEG-EN-039 | false_correction_english_ordinary_word | The bash was loud at the party. | The bash was Claude at the party. | `loud→Claude` 0.7662 音素误纠 |
| F029 | hybrid_context/term_alias | TEST-NEG-HARD-011 | false_correction_hard_negative | Anaconda 自带了很多科学计算包。 | Anaconda 自带了很Docker学计算包。 | 硬负例 `多科→Docker` |
| F030 | hybrid_context/term_alias | TEST-NEG-UNREL-012 | false_correction_unrelated | 请记得给花浇水。 | 请Git给花浇水。 | `记得→Git` 0.7606 |
| F031 | hybrid_context/term_alias | POS-K-113 | miss_known_mapping | 这个配置是给vscode用的。 | 这个配置是给vscode用的。 | alias-only 无 `vscode` 映射；大小写差异未改写 |
| F032 | hybrid_context/term_alias | POS-U-002 | miss_alias_unseen_homophone | 我刚装了尾模的插件。 | 我刚装了尾模的插件。 | 只有一个别名时近音 unseen 漏纠 |
| F033 | hybrid_context/term_alias | POS-K-002 | wrong_replacement | 这个配置是给纽维姆用的。 | 这个配置是给纽Vim用的。 | `维姆` 子串高置信截断 Neovim |
| F035 | hybrid_context/personal_memory | TEST-AMB-012 | ambiguous_neutral_false_correction | 文档里写的是gitlib。 | 文档里写的是GitLab。 | 中性歧义误改 |
| F036 | hybrid_context/personal_memory | TEST-AMB-009 | ambiguous_context_wrong_or_missed | 本地用吉特特管理提交历史和分支。 | 本地用Git特管理提交历史和分支。 | 子串截断 |
| F037 | hybrid_context/personal_memory | TEST-NEG-HARD-011 | false_correction_hard_negative | Anaconda 自带了很多科学计算包。 | Anaconda 自带了很Docker学计算包。 | 硬负例误纠 |
| F038 | hybrid_context/personal_memory | POS-K-016 | miss_known_mapping | 我平时用萨布莱姆写代码。 | 我平时用萨布莱姆写代码。 | personal 只含 2 个错误映射，无 alias |
| F039 | hybrid_context/personal_memory | POS-U-002 | miss_unseen_form | 我刚装了尾模的插件。 | 我刚装了尾模的插件。 | 近音 unseen 漏纠 |
| F040 | hybrid_context/personal_memory | POS-K-004 | wrong_replacement | 团队统一用牛威姆作为编辑器。 | 团队统一用牛Vim作为编辑器。 | `维姆/威姆` 子串截断 |
| F043 | exact_cli/known_maps | TEST-AMB-016 | ambiguous_neutral_false_correction | 文档里写的是加瓦特。 | 文档里写的是Java特。 | 精确规则 `加瓦→Java` 中文子串匹配 |
| F044 | exact_cli/known_maps | TEST-AMB-004 | ambiguous_context_wrong_or_missed | 我还在用威母写代码，配置文件是 vimrc。 | 我还在用威母写代码，配置文件是 vimrc。 | `威母` 不在词典，精确规则漏纠 |
| F045 | exact_cli/known_maps | POS-U-001 | miss_unseen_form | 这个配置是给扭维募用的。 | 这个配置是给扭维募用的。 | exact 无泛化 |
| F046 | exact_cli/known_maps | POS-U-068 | wrong_replacement | 打开艾弗泽德艾户看看日志。 | 打开艾弗Zed艾户看看日志。 | 词典子串 `泽德→Zed` 截断 fzf 错误形式 |
| F047 | exact_cli/known_maps | TEST-PROT-049 | protected_context_violation | 在终端输入 $ 派森 启动。 | 在终端输入 $ Python 启动。 | 行内 `$` 提示符未被 Rust 保护规则识别 |
| F052 | exact_cli/known_maps | TEST-PROT-050 | protected_context_violation | ```\n多克\n``` | ```\nDocker\n``` | 多行代码围栏中间行未被 Rust 保护规则识别 |

## 7. 总结（面向决策）

【实际运行已验证】
1. 在合成/构造评测中，最佳配置 `hybrid_context/known_maps`：正例 F1 0.930、Combined F1 0.925、负例 FCR 0.010、保护违规 0；但不提供别名/映射时（term_only）正例 F1 仅 0.637、FCR 0.143。**别名/已知错误映射/个人确认规则是准确率的主要来源**。
2. 只给正确术语（term_only）无法可靠纠正常见中文谐音：纯拼音/字符串召回 0–0.05；跨语言音素 Top-3 0.913 但端到端 F1 0.543、FCR 0.360；上下文+音素混合对 Neovim 特例 7/7 成功，但整体仍 FCR 0.143。**不能把“只给术语”作为唯一配置**。
3. 跨语言音素匹配需要自定义技术术语发音词典与 CMUdict 覆盖补强（fallback/mixed 术语 term_only 召回显著偏低），并与拼音/字符串模糊/保护/上下文组合；单独使用负例误纠过高。
4. §6.4 反例证明：Cloud/Claude、Google Cloud、Cloud Native、Google/Go、rust/swift、中文同音词与硬负例是实际高发误纠点；混合方法的保护 + 短语黑名单 + 词边界/上下文门控将其压到 known_maps FCR 0.010，而纯基线与 term_only 仍显著；当前 Rust 保护规则的行内 `$` 与多行代码围栏缺口应尽快修复。
5. 【未验证】真实 ASR 模型差异与解码阶段热词（模式 6）效果未在本离线 PoC 中测试，需在真实 ASR 后端上按同一数据/协议另行 A/B，不能引用本文文本纠错数字代替。
