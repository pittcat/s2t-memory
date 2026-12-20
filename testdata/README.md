# testdata

- `golden/cases.json`：基于开发计划第 3.3 节和第 7 节整理的合成金样，供 `crates/memory-core/tests/golden.rs` 与 `examples/compare.rs` 使用。
- 当前没有经用户同意的真实/脱敏语音转写样本；遵循计划“经同意的脱敏样本”约束，不在此目录放置真实语音正文或历史记录。
- 后续授权回放时，请只放脱敏文本对（before/after，可选 applied 元数据），不要放音频、token、接收端会话 ID 或完整历史文件。

- `learning/sequences.json`：U1 合成学习序列，覆盖 AE1/AE2、中文同音、受保护内容、润色推翻、重复事件、无修改与跨 UTC 日。所有录音编号、时间与文本均为虚构；供 `crates/memory-core/tests/sequences.rs` 与存储回放测试使用。
- `learning/sequences.json` 不得加入真实转写、真实录音编号或用户观察数据；生成模式只能输出同结构的虚构草稿。
