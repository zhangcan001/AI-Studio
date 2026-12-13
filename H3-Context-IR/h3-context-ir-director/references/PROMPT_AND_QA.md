# 提示词与质量审核

Base 使用三段结构。I2VA、FL2VA、L2VA 的对齐前缀由模式、片段秒数和末镜序号计算。Ref2VA 使用六段，引用的标签、保留策略和顺序从实际绑定生成。对话、动作和镜头标记放在逐镜描述，环境声和非叙事配乐各自使用对应字段。

资产保留值按媒介验证。图片、人物、视频使用 `fully_preserved`、`partially_preserved`、`attribute_transfer` 或 `weak_reference`。音频使用 `fully_copy`、`partially_copy`、`reference` 或 `weak_reference`。纯参考用 `reference generation`。只有原视频作为编辑或后续播放对象才用 `video editing` 或 `video continuation`。音频作为参考或复制时，摘要对应添加其任务标签。 [官方 Ref2VA 指南](https://github.com/MiniMax-AI/MiniMax-H3/blob/199b7d0e1fd95e7b3eafa8c15eca692534142427/skills/h3-prompt-writing/references/ref-en.txt)

硬性门检查 Schema、素材类型、存在性、哈希、路径、ID 唯一性、H3 媒体容量、模式、槽位、标记、时序、对白和正式包结构。时间、标签和外部 ID 可由原始结构确定性重建。素材缺失、无明确工作流、用户意图或身份冲突应定位后停在对应门，保留能够审计的上下文。

语义门逐镜说明意图保留、表演动机、身份和道具、摄影轴线、情绪、声音、动作密度和可执行性。助理能用证据解决的错误修订 IR 并重编译。未知项保留明确记录，影响执行时填 `uncertain`。视频质量需用实际结果验收。

## 动作戏：将事件编成最终提示词

开启 `continuity.event_driven: true`，镜内按时间排序输出 `events[].action`。每条写可见的动作和即时结果；镜头描述只补取景或收尾。让下一镜的第一个动作承接上一镜尾，不同时开启 `render_handoffs`。事件时间用于排序和检查，只有切镜时间写进提示词，不是逐帧控制。

图片仅用于角色外观时，在该引用设 `subject_source_only: true`，并用角色的 `cover` 指向该图。图片仍在原输入槽位，只出现在角色定义中；不要用它要求构图或动作。其他参考图只借明确景别或地标。

实测固定工作流、参考图及顺序、时长、分辨率和种子。静音检验发招、碰撞和紧随其后的反应；提示词通过检查不代表视频通过。
