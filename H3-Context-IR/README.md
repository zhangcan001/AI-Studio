# H3 Context-IR 与 AI Studio 批量生产

在 Codex 输入一个创作需求即可开始。例如：

> 做一段 5 秒横屏短片。生成青色茶杯和雨窗的首帧，锁定构图，随后让蒸汽慢慢散去。保留雨声，输出 AI Studio 可导入的包。

`h3-context-ir-director` 负责原始意图、素材生成与观察、导演分镜、IR、提示词及打包。用户无需更改 JSON、提示词或素材编号。后续在目标 AI Studio 的分镜工作台选择 `production_package` 文件夹，检查预览并创建队列。分块产物逐个选择编号文件夹。

| 入口 | 用途 |
|---|---|
| [Codex Skill](h3-context-ir-director/SKILL.md) | 自然语言创作与审核 |
| [导入契约](AI_STUDIO_IMPORT_CONTRACT.md) | 目标应用可接收的文件与模式 |
| [隔离验收生产包](acceptance/corpus/combined/production_package/manifest.json) | 30 个镜头实际导入的清单与图片，工作流 ID 固定于验收安装 |
| [茶杯示例](acceptance/corpus/cases/frame-01/source_context/context-ir.json) | 带实际 ImageGen 首帧的 I2VA 示例 |
| [验收报告](IMPORT_VALIDATION_REPORT.md) | Native、数据库和边界验证证据 |

## 打包与复现

需要 Python 3.12、`jsonschema`、FFmpeg 和 ffprobe。下列命令从 `H3-Context-IR` 目录运行。目标 `app.db` 从 AI Studio 当前数据根读取，使用 SQLite 只读模式。若安装有不同工作流，`--profile` 接受从实际目录选定的 `text`、`image`、`firstLast`、`reference` 至 `{workflowVersionId, recipeId}` 映射。以目标导入预览确认工作流当前可用。

```powershell
python -B h3-context-ir-director/scripts/director.py acceptance/corpus/cases/frame-01/source_context/context-ir.json --media-root acceptance/corpus/source_media --database 'C:\path\to\app.db' --output output/raincup
```

若在日常安装里缺少同款工作流，隔离验收包可用来对照素材、提示词和结构。发布到另一安装时应由 Codex 重取对应 ID。当前安装已有 Veda 图片参考工作流的示例位于 `output/current-studio-reference/production_package`。该目录只保存在本机，清单含本地注册表精确绑定。

用以下命令测试异常与运行 Native 实际验收。Native 运行器每次使用独立数据根和 WebView 配置，生成目标数据库的真实工作流绑定，再在已有正式导入命令上创建待执行队列。

```powershell
python -B tests/acceptance.py
node tests/native_import.mjs ../src-tauri/target/debug/ai-studio.exe <暂存回执路径> --minimal
node tests/native_import.mjs ../src-tauri/target/debug/ai-studio.exe <暂存回执路径> --suite <新验收目录>
```

Native 脚本要求当前源码的嵌入前端 debug 构建。已提交的 case 文件可用 `--media-root acceptance/corpus/source_media` 重编译。日常生产使用 `output/`，示例与验收数据保留在 `acceptance/`。
