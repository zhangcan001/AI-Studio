# AI Studio 当前文件夹导入契约

源码基线 `740ea4d806497d73c4c7b7ccd33d7c7e5e32ba6b`。`772280e8` 移除了旧 `production-package.json` Inspector、服务及桌面入口。旧 fixture、备份溯源表和历史文档仍可见。当前目录清单为 `manifest.json`，结构见 [JSON Schema](h3-context-ir-director/references/AI_STUDIO_IMPORT_SCHEMA.json)。Schema 表达结构边界，文件、工作流、项目状态和正式输入由 Rust 进一步验证。

## 调用链

分镜工作台 → `FolderBatchImportPanel` / `useFolderBatchImportController` → `src/services/tauriClient.ts` → `commands::folder_batch_import` → `application::folder_batch_import_service`。选择或拖入目录会调用 `folder_batch_import_pick` 或 `folder_batch_import_pick_path`。预览返回逐行错误、顺序、合法计数及本次会话。提交使用同一会话 ID、previewVersion、清单 SHA-256、选中行 keys、后缀和队列开关。

## 字段与检查

- 根字段 `format: ai-studio-shot-batch`、`version: 1`、`name`、`generators`、`shots`，可选 `defaults`、`characters` 和 `queue`。现代清单拒绝未知字段。历史 `h3-batch.json`、`h3-omni-batch.json` 由另一条兼容分支解析。
- 行模式为 `text`、`image`、`firstLast`、`reference`。`prompt` 是视频文本，`description` 为其别名，可另写 `style`、`summary`、`soundscape`、`music` 供 Ref2VA 编译。已经包含合法六个段头的 Ref2VA 文本由现有编译器保留；使用实体 `@` 和构图排序的工作流另有绑定规则。本适配器使用显式固定顺序及完整文本。
- `image` 填 `firstFrame`。`firstLast` 填独立的 `firstFrame`、`lastFrame`。`reference` 可填 `references`（图片）、`referenceVideos` 和 `referenceAudios`，也可用角色、场景、道具和构图实体。音频需搭配图片或视频，生成器需支持所填媒体槽位。`text` 使用纯文字。
- `characters` 声明可使用 `character`、`scene`、`prop`、`composition`。本适配器提供图片及可用的角色、场景和道具声明，其他创作分类保存在 IR。显式图片顺序在前，`@` 封面按出现顺序在后。已有同名同类实体可以复用，异类同名会失败。启用开场或结束构图的其他包可能重排图片。
- 媒体必须位于根目录内，使用相对路径，无越界、绝对路径或符号链接。预览校验文件类型，并通过 ffprobe 读取音视频时长和视频尺寸。正式导入经 `SourceAssetImportService` 保存为项目自有源素材并校验摘要。清单不超过 1 MiB、500 行、100 实体；选中用于一个队列的行不超过 100。目录扫描还有深度、条目和选中文件限制。
- 每行可设时长、种子以及 MP 档位加画幅，或给出精确宽高。清单默认 5 秒、16:9、0.98 MP（1344×768）；H3 2.2.0 严格版 recipe 的最短时长为 4 秒，产品最多 11 秒。可用画幅为 16:9、9:16、1:1、4:3、3:4，显式尺寸亦须通过 H3 尺寸表和 recipe。文档示例使用 0.4 MP。每条提示词支持 1–8000 个 Unicode 字符。
- `generators` 为各模式提供默认的 `workflowVersionId` + `recipeId` 精确组合。行内 `generator` 优先，可在同一批次为不同镜头指定独立组合。组合由当前安装的数据库提供。重复外部镜头 ID 拒绝，外部 ID 保留作预览标签。项目由导入入口选择，镜头、资产、批次 ID 由项目服务生成。

## 持久化和队列

预览只读。确认后依次导入源素材、创建缺少的实体、镜头、配置与提示词，再通过现有配置服务保存正式输入。随后由 ShotBatchService 准备现有 Production Queue 批次，冻结提示词、工作流和素材 ID。准备结果为 `READY` 和 `PENDING`，当前工具始终设 `autoStart: false`。

同会话、同请求重复提交返回保存的结果。重开应用后依靠项目内同名检查；有意重复时使用后缀重新预览。提交前会复核清单摘要、文件证据、实体状态和生成器指纹。写入失败执行已有补偿，残留由真实 `compensated` 或 `partial` 回执记录。

源码定位 `src-tauri/src/application/mod.rs` 的 `parse_manifest`、`normalize`、`ordered_reference_preview`、`validate_definition` 和 `FolderBatchImportService::commit`，以及 `src-tauri/src/application/shot_video_input_service.rs` 中的 Ref2VA 编译与输入保存。
