---
name: h3-context-ir-director
description: Turn a creative brief, script, storyboard, image/audio/video references, or existing H3 output into directed and validated MiniMax H3 prompts or an AI Studio storyboard production folder. Use for H3 Context-IR, AI Studio batch-package preparation or review, shot revisions, and multimodal directing. Use the actual AI Studio importer and keep render execution user-controlled.
---

# H3 Context-IR 导演

已有文件夹验包时，先运行 `python scripts/check_package.py <包目录>`，再用目标 AI Studio 的真实预览确认工作流、项目实体和行级错误。仅验包的任务到预览为止。

1. 读取项目 brief、锁定对白及素材用途。从创作意图确定首帧、尾帧、全能参考或纯文本。标注事实来源和需要确认的项。已有素材和新建素材分开记录，保持原素材只读。
2. 涉及图片、视频、音频、生成首帧或修订既有影片时，读 [多模态观察规则](references/MULTIMODAL_ANALYSIS_RULES.md)。在用户要求补图时使用内置 ImageGen，把生成文件复制到创作项目并观察后登记 SHA-256。
3. 按 [导演策略](references/DIRECTOR_RULES.md) 选择一种主策略，按需加辅策略。用 [事件模型](references/SEMANTIC_EVENT_MODEL.md) 和 [时间轴](references/TIMELINE_RULES.md) 让每个动作推动已记录的状态变化。整集和多集按片段计划，关联前一片段的动作、场景和状态证据。连续拍摄用 `continuity.render_handoffs: true`，开场状态只写可见的身份、道具归属、视线或接续动作。独立生成单元须在本镜重新绑定必要素材。
4. 按 [IR 说明](references/CONTEXT_IR_SPECIFICATION.md)、[绑定规则](references/ASSET_BINDING_RULES.md) 和 [Schema](references/CONTEXT_IR_SCHEMA.json) 写 `context-ir.json`。保留真实原词，修订时删除旧的 `final_prompt` 与 `reference_mapping` 再编译。按 [编译与质检](references/PROMPT_AND_QA.md) 逐镜审意图、身份、动作时序、资产和声音，记录通过或待确认项。
5. 运行 `python scripts/director.py <IR> --media-root <素材目录> --compiled <新JSON>`。修复可定位的结构、绑定、时间或路径错误，再重新运行。涉及事实或身份的未知项留在 IR，等待证据后才能改成已观察。若用户只要提示词，在此交付。
6. AI Studio 打包时，从目标安装读取真实数据库的工作流元数据，或使用已知的精确对照表。`python scripts/director.py <IR> --media-root <素材目录> --database <目标AI Studio app.db> --output <新目录>`。若默认内置版本未注册，可在仍可用的真实 catalog 中找到匹配模式的精确 pair，用 `--profile <JSON>` 传入；参考模式还需提供目标目录的 `packageName` 以校验配方的媒体要求，生成器仍由精确 ID 对识别。可用 `profile.py <数据库>` 导出。如果模式超出文件夹契约，交付已编译审计结果，并明确阻塞。用户的真实项目只在明确要求导入时才写入。
   默认优先选择可用的 2.2.0 质量版，缺少时首尾帧尝试 SelfLift，参考模式依次尝试电影质感、武戏大动态。用 `--first-last-package minimax_h3_fl2va_first_last_selflift_1_1_0` 或 `--reference-package` 指定精确包，后者支持 `minimax_h3_reference_selflift_cinema_1_1_0`、`minimax_h3_reference_action_apex_1_1_0`、`minimax_h3_reference_audiolock_dialogue_1_1_0` 和 Veda 1.3.0。原生锁音对白必须有音频。参考图、视频、音频按各自编号写入清单。单包最多 100 镜、1 MiB，超限自动分包。
7. 交付 `production_package/`、编译后 `source_context/` 和 `validation/`。批量时按文件夹顺序导入到分镜工作台，预览确认后可创建队列。真实视频生成、收费 API 和效果对照需要当前任务中的明确授权；保留 `NOT_RUN` 证据状态。

运行依赖为 Python 3.12、`jsonschema`、FFmpeg 与 ffprobe。完整公开协议在 MiniMax H3 的 `h3-prompt-writing` skill；字段和格式摘要见 [编译与质检](references/PROMPT_AND_QA.md)。
动作戏可按 [编译与质检](references/PROMPT_AND_QA.md) 启用事件驱动输出，让镜头正文直接来自 IR 的可见动作，而不是复制导演说明。
