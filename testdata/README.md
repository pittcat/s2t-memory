# testdata

- `golden/cases.json`：基于开发计划第 3.3 节和第 7 节整理的合成金样，供 `crates/memory-core/tests/golden.rs` 与 `examples/compare.rs` 使用。
- 当前没有经用户同意的真实/脱敏语音转写样本；遵循计划“经同意的脱敏样本”约束，不在此目录放置真实语音正文或历史记录。
- 后续授权回放时，请只放脱敏文本对（before/after，可选 applied 元数据），不要放音频、token、接收端会话 ID 或完整历史文件。

- `learning/sequences.json`：U1 合成学习序列，覆盖 AE1/AE2、中文同音、受保护内容、润色推翻、重复事件、无修改与跨 UTC 日。所有录音编号、时间与文本均为虚构；供 `crates/memory-core/tests/sequences.rs` 与存储回放测试使用。
- `learning/sequences.json` 不得加入真实转写、真实录音编号或用户观察数据；生成模式只能输出同结构的虚构草稿。

- `learning/mock/{terms,splits,manifest}.json`：U1/U9 固定种子（20261220）合成 mock 数据。`terms.json` 含 100 个公开技术词与自造中文别名；`splits.json` 含 300 条 validation 与 700 条 test（known/unseen/negative/ambiguity/protection），由 `scripts/generate_mock.py` 生成并做重复、词典泄漏与交叉重叠校验；`manifest.json` 记录计数与文件 SHA-256。不要把真实转写或私有词形写回这些文件。
- `learning/mock` 的验证集只用于调参，test 为锁定后一次性评估；生成脚本与 `scripts/replay_memory.py` 都不得引入真实文本。
- `learning/feedback.json`：U4 合成反馈夹具（同录音去重、十次保留后精确撤销、第三词竞争、保护/润色/旧 revision），规则引用在测试中解析，不含真实录音编号或规则正文历史。
- `learning/term-suggestions.json`：v2 术语建议合成夹具（calibration/validation/test 词族隔离、规范化/拼音/拼写正例、300 普通负例、保护/暂停/拒绝/禁用/歧义安全例），由 `scripts/generate_term_cases.py` 以固定种子 `20261220` 生成；`learning/term-suggestions-baseline.json` 记录增强关闭时的基线建议输出。全部为自撰合成文本，不得写入真实转写或私有词形。

- `jieba-reeval/`：Jieba 中文术语学习复评的独立封存合成数据集（种子 `20261221`，由 `scripts/generate_jieba_reeval.py` 生成）。包含 validation（200 个三句组 + 20 保护 + 20 撤销 = 640 输入）与 test（600 个三句组 + 50 保护 + 50 撤销 = 1,900 输入）两组；`inputs_*.json` 不含期望映射答案，`answers_*.json` 仅供评分端使用；`lexicons/{suite}_k0|k1|k2.json` 为锁定词表条件；`manifest.json` 记录每个文件的 SHA-256 与计数。所有句子、术语、别名与近似写法均为自撰合成文本，不含真实语音、转写、令牌或私有数据；不得把真实文本写回该目录。
