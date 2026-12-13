# 本地 Context-IR 1.0

以 [版本化 JSON Schema](CONTEXT_IR_SCHEMA.json) 为结构权威。顶层是项目、原始意图、精确锁定对白、素材、主体、场景、道具和创作约束。各 `clips[]` 是独立 H3 生成单元，内部存时长、画幅、参考用途、分镜、事件、镜头、对白、环境声、配乐、连续性和审核。`episode`、`scene` 供创作审计使用。生产清单通过镜头显示名保留需要可见的集号或场号。

事实依据用 `user`、`observed`、`inferred`、`authored`、`unknown`。`source` 指向原始文本、资产、时间段或观察记录。`final_prompt` 和 `reference_mapping` 为编译产物，重新导入带这两项的文件时会核验其内容。

先选择可验证的时间轴、参考素材和创作事实。优先让每条正文描述可观察动作及空间状态，包括静止、等待、视线或声音变化。自然语言理解由 Codex 完成，Python 负责稳定重现结果。

可选的 `clips[].continuity.render_handoffs` 将镜头 `before_state` 编译为实拍可见的开场状态，不改变原对白、时间或 AI Studio 清单格式。详见[跨切交接](TIMELINE_RULES.md#跨切交接)。
