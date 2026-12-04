# 导入能力矩阵

| H3 模式 | 本地提示词 | 当前 Native 文件夹 | 验收 |
|---|---|---|---|
| T2VA | Base 三段 | `text`，精确 TextOnly recipe | PASS |
| I2VA | 首帧对齐 + Base 三段 | `image`，`firstFrame` + 单帧 recipe | PASS |
| FL2VA | 首尾帧对齐 + Base 三段 | `firstLast`，独立两槽 | PASS |
| L2VA | 尾帧对齐 + Base 三段 | 无尾帧单图模式 | 编译 PASS，打包拒绝 |
| Ref2VA 图片 | 参考标签 + 六段 | `reference`，`references` 图片数组 | PASS |
| Ref2VA 视频、音频、混合 | 参考标签 + 六段 | 现代清单无这两类字段；旧 omni 分支显式拒绝非空音视频数组 | 编译 PASS，打包拒绝 |

底层 H3 Ref2VA recipe 支持音视频并不自动扩展文件夹契约。有此硬性生产需求时，需要在正式 ShotVideoInputService 上新增文件夹媒体槽和迁移兼容测试，或在 AI Studio 中按现有正式入口单独配置。当前输出会保留未适配模式的原始 IR 和编译提示词。
