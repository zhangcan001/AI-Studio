# 开源源码研究

| 候选 | 已阅读源码及行为 | 测试证据和本项目选择 |
|---|---|---|
| OpenH3-IR | `h3ir/compile.py` 先检查请求与容量，随后构建语义卡、导演计划和引用连线；在生成后核对作用域、音频声明、对白和编译输出。 | 已读 `test_contract.py`、`test_capacity.py`、`test_dialogue_across_a_cut.py` 等测试入口。引用身份与严格拒绝思路可用；完整编译路径耦合自己的 Brief、服务及推理后端。 |
| ComfyUI-OpenH3-IR | `compiler.py` 通过后端协调编译并检查错误；`media.py` 按素材计算哈希、解析图像、读取视频和音频。 | GitHub 可见 `tests/`，测试内容复核有限。其文件模型和 UI 属于 ComfyUI 节点工作流。 |
| Prompt Rewriter | `media.py` 用像素预算与抽帧索引准备视觉输入，并处理本地音频；`prompt_check.py` 通过 ComfyUI 节点实现提示词检查；`api_multimedia.py` 配置外部多模态调用。 | 已定位 API 连接、图像及管理用例。输入类型耦合节点张量，现环境直接使用 FFmpeg 文件工具。 |
| Prompt Writer | `backend/assembly.py` 固定模式和媒介上下文并校验引用；`prompt_audit.py` 检查时间戳与提示词问题；另有 `prompt_repair.py` 及 `sequence_format.py`。 | 已定位 assembly、media transactions、sequence、audit、frontend 和外部后端测试。整套服务超出 Codex 插件的交付范围。 |
| DeepScene | `lib/storyboard.py` 以 FFmpeg 场景切换与时间戳抽帧，分块抽音轨，调用外部模型分析后归并到 storyboard JSON。`parse_json_with_repair` 有模型恢复并保留原始输出的路径。 | 下载源码未发现对应自动化套件。用作多遍观察和时间证据的设计参照。 |
| Prompt Enhancer | `api.py` 查询模型目录，`qwen_image21_pe.py` 是 Qwen 系列图像增强入口，仓库附官方 H3 技能。 | 当前检查范围未找到 AI Studio 导入或确定性 H3 绑定测试，确认根 LICENSE 后仍没有适合直接移植到本契约的模块。 |
| VLM Prompt Enhancer | `media.py` 用均匀采样索引创建图片或视频模型输入，`h3_modes.py` 维护模式路由，`nodes.py` 提供 ComfyUI 接口。 | `tests/test_core.py` 覆盖媒体和模式。可借鉴抽样思路，直接依赖会引入节点及模型装载。 |
| Director Enhanced | 固定 commit 的 `__init__.py` 注册导演、提示词增强、末帧、预览、重拍拼接与 NG 节点。 | 只确认注册入口及 GitHub 树上的 `tests/ng`。内部连续镜头算法及测试执行未核实。 |
| Yi-Biao Context-IR Skill | `skills/h3-context-ir/scripts/validate.py` 校验段落、模式、时间和引用。`eval/` 有独立格式验证、配对、请求和评分脚本。 | 可借鉴明确输入冻结及 A/B 数据结构。上游 API 和 ComfyUI 评估入口需要独立授权。 |

这些项目覆盖张量输入、推理后端、视频切分和格式验证。当前交付直接复用 Codex 多模态环境与 AI Studio 的正式导入、持久化和队列路径。语义事件与人物连续性由 Codex 结合素材证据规划，工具确定性检查时序、绑定和格式。
