# AI Studio 导入验收报告

## 当前源码与 Native

2026-12-04 在 `740ea4d806497d73c4c7b7ccd33d7c7e5e32ba6b` 上构建 `cargo build --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol`。隔离运行使用任务拥有的数据根、WebView 配置及临时项目。通过 Native Tauri IPC 执行应用注册的 `folder_batch_import_pick_path` 和 `folder_batch_import_commit`。复核 SQLite 冻结值、资产实际字节及 SHA-256。Native 运行器未执行 GUI 点击路径。

| 独立检查 | 结果 |
|---|---|
| 最小一条文生视频 | 1/1 预览及提交，提示词和配方冻结正确，队列 READY，0 Tasks |
| 组合验收 | 30/30 预览及提交。22 文生、2 首帧、2 首尾帧、4 图片参考。导入 5 张源图，4 个角色/场景/道具实体，11 条实体绑定，0 Tasks |
| 组合验收重放 | 新隔离数据根生成新的工作流 pin，30/30 重放成功 |
| Veda 模式 | 1/1 预览和提交，3 张参考图的顺序及字节摘要正确，0 Tasks |
| 配方与提示词 | 所有正式队列项都是 `PENDING`、`task_id = NULL`。每条完整提示词与清单一致，使用该目录的 exact workflow version 和 recipe |

组合包中 30 条逐项对照见 [机器回执](acceptance/native-receipt.json)。生产目录只含实际导入清单与图片。每个案例的 `validation/report.json` 指向组合导入的证据；这些案例的独立小包仅做过打包，一次合并导入复核逐镜值。

## 回归和工具

- Rust `application::folder_batch_import_service` 52 项通过，覆盖真实源素材、预览回滚、正式冻结、重复、版本兼容及阻止非支持的旧版音视频引用。
- Python 15 项通过，覆盖路径、哈希、损坏文件、标签、重复素材、时长、帧槽、模式、身份、对白、未知字段、缺少精确工作流，以及无法打包的官方模式。
- 已安装技能通过 `quick_validate.py`，从安装路径实际复编译 ImageGen 的首帧案例并验证当前工作站参考包的结构与媒体。
- 日常数据库以只读方式取得 Veda 精确对，在本机输出一条图片参考示例。隔离环境验证同款 Veda recipe，日常项目未写入。

## 效果验收

真实 GPU 视频生成和官方/开源 A/B 结果为 `NOT_RUN`。现场应用中的手动 GUI 验收、整套前后端测试和远端 CI 也未执行。当前改动范围为独立技能、研究记录、打包和验收数据。
