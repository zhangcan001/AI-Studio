# MiniMax H3 公开规范

研究基线为 `199b7d0e1fd95e7b3eafa8c15eca692534142427`。H3-Base 的 FL2VA checkpoint 接受文字、首帧、尾帧或首尾两帧。Ref2VA checkpoint 接受全能参考。官方公开了提示词指南、Base 权重和托管 API 接口。仓库中的本地 IR 使用自己的版本与字段。 [官方仓库](https://github.com/MiniMax-AI/MiniMax-H3/tree/199b7d0e1fd95e7b3eafa8c15eca692534142427)

| 模式 | 目标条件 | 提示词开头 |
|---|---|---|
| T2VA | 纯文字 | 三段直接开始 |
| I2VA | 首帧 | 在 0.00 秒对齐第一张图 |
| L2VA | 尾帧 | 在总时长对齐第一张图及真正的最后镜头 |
| FL2VA | 独立首尾两帧 | 指明两图、镜头和对齐时间 |
| Ref2VA | 图片、视频、音频承担明确参考角色 | 六段格式 |

三段依次为 `integrated_multimodal_description`、`overall_soundscape`、`non_diegetic_music`。六段依次为 `subject_definitions`、`summary`、`retention_analysis`、`detailed_description`、`overall_soundscape`、`non_diegetic_music`。Ref2VA 的 Subject、Picture、Video 和 Audio 分别编号，按所引用内容定义角色及保留程度，摘要标明任务类型。首镜使用 `[Shot 1]`，下一镜从 `At MM:SS.mmm` 标明切点。对白用稳定说话人 ID 和 `<d>[Language] …</d>`，用户锁定文本逐字保留。画内环境及动作声进入 `overall_soundscape`，观众听见的非叙事配乐进入 `non_diegetic_music`。 [官方 Skill](https://github.com/MiniMax-AI/MiniMax-H3/blob/199b7d0e1fd95e7b3eafa8c15eca692534142427/skills/h3-prompt-writing/SKILL.md) · [Base 指南](https://github.com/MiniMax-AI/MiniMax-H3/blob/199b7d0e1fd95e7b3eafa8c15eca692534142427/skills/h3-prompt-writing/references/base-en.txt) · [Reference 指南](https://github.com/MiniMax-AI/MiniMax-H3/blob/199b7d0e1fd95e7b3eafa8c15eca692534142427/skills/h3-prompt-writing/references/ref-en.txt)

官方输出为 4–15 秒、24 FPS、32 kHz 立体声，Base 默认短边 768。模型的时域 VAE 有 4 倍压缩，帧数取整依具体推理实现处理。本适配器使用整数秒交给 AI Studio recipe，Native 生产路径当前另有 11 秒产品上限。Ref2VA 每次最多 9 图、3 视频、3 音频，合计最多 12 个文件。每条参考音视频为 2–15 秒，两种媒介各自合计最多 15 秒。 [官方规格](https://github.com/MiniMax-AI/MiniMax-H3/blob/199b7d0e1fd95e7b3eafa8c15eca692534142427/README.md#system-overview)

官方托管接口 `POST /v2/h3_context_ir` 接受 `model`、含非空文字的 `content`、`duration` 以及按模式使用的 `ratio`。`content` 可带 `image_url`、`video_url`、`audio_url` 及相应的首尾帧或参考角色。首尾帧组和全能参考组互斥。创建返回 `task_id`，成功的查询结果通过 `content.prompt` 提供改写文本，任务类型为 `h3_context_ir`。 [官方 API](https://platform.minimax.io/docs/api-reference/video-generation-v2-h3-context-ir)
