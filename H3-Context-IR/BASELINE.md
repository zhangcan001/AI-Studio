# P0 工作基线

2026-12-04。工作区为 AI Studio，分支 `master`，起始 HEAD 为 `740ea4d8`。开始时已有未跟踪目录 `.ai-bridge-reports-kept/`，保留原状。产物位于仓库根目录下的独立 `H3-Context-IR/`。

- 指定的同级 `剧本改编` 路径不存在。检查了现存的 `minmaxh3提示词`，其中有舞蹈样例及两份双剑仙提示词。原文件只读。
- AI Studio 已有生产包 V1 规范、`dev081_t2v_3_items` fixture、文件夹导入面板、分镜批处理入口和 H3 本地 recipe。
- Python 3.12、FFmpeg、ffprobe、Cargo 和 GitHub CLI 可用。系统检查看到约 22.5 GiB 空闲内存及约 1.1 GiB GPU 已用显存。
- 默认 Schannel 在 `git fetch` 时失败，使用单次命令 OpenSSL 覆盖完成 fetch。起始 HEAD 与当时的 `origin/master` 一致。
