# testdata

- `golden/cases.json`：基于开发计划第 3.3 节和第 7 节整理的合成金样，供 `crates/memory-core/tests/golden.rs` 与 `examples/compare.rs` 使用。
- 当前没有经用户同意的真实/脱敏语音转写样本；遵循计划“经同意的脱敏样本”约束，不在此目录放置真实语音正文或历史记录。
- 后续授权回放时，请只放脱敏文本对（before/after，可选 applied 元数据），不要放音频、token、接收端会话 ID 或完整历史文件。
