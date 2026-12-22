# testdata/match-mode

合成规则级匹配模式评测数据（种子 `20261222`，由 `scripts/generate_match_mode.py` 生成）。

- `rules.json`：200 个术语族（100 个公开技术名称 + 100 个自撰虚构名称）及其规则集、A–E 实验组模式映射与排除原因；冲突场景使用独立固定规则集。
- `splits/{dev,validation,holdout}.jsonl`：6,000 / 2,000 / 2,000 句，按大小写、空格与拼接、连字符、宽度、混排多命中、标准形式、非法连接与边界、保护区、自然语言歧义、规则冲突、Unicode 与极端输入互斥分层。每句带 `intent_text`/`intent_edits` 与各组 `expected`。
- `fixed_matrix.json`：第 6 节固定回归矩阵与额外场景。
- `feedback_sequences.jsonl`：200 组撤销与反馈序列（五类各 40）。
- `storage_scenarios.jsonl`：30 组存储场景（六类各 5）。
- `manifest.json`：生成器/模板版本、种子、配额、族分配、文件 SHA-256。

全部内容为自撰合成文本与公开技术名称，不含真实语音、转写、令牌或私有数据。期望值由构造时的变体标签与模式允许表生成，未调用生产匹配器或参照匹配器回填，也不得把真实个人数据写入本目录。
