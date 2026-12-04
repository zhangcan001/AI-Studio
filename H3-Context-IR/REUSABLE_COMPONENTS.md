# 复用选择

- 运行时复用 AI Studio 原有的 folder import、SourceAssetImport、正式输入配置与 Production Queue。工作流使用实际注册的版本和配方 ID。
- 规则参考官方 base/ref 指南。需要现有剧本资产时，可读取 `novel-script`、`novel-storyboard` 或 `novel-art` 的交付物作为输入证据。
- 从 OpenH3-IR 和 Prompt Writer 采用稳定身份、分阶段验证、媒介范围检查的设计思路。DeepScene 提供时间证据与声画分开观察的思路。实现针对本地 IR 和导入契约编写。
- 由 FFmpeg/ffprobe 处理本地素材预检和预处理；由 Python `jsonschema` 执行 Draft 2020-12 验证。
