# 追逐与双人递物 A/B

## 固定条件

先冻结 [共同导演稿](DIRECTOR_BRIEF.md)、[参考照](media/relay-stage.png) 和 [逐项盲评表](REVIEW_SHEET.md)。A 为 Codex 阅读导演稿后直接撰写的六段式文本。严格的人工作者基线可在生成前用同一导演稿另写 A 文本并重新发布。B 由 Codex 把同一导演稿拆成可见事件，再用工作树中的事件驱动模式编译。A 先写完，再起草 B 的 IR。两臂共用同一导演稿和 Ref2VA 格式，比较结果适用于本轮两种写法、两个案例及配对种子。

| 案例 | 切点 | 主要成片判据 |
|---|---|---|
| 追逐 | 3.500 秒 | 方向一致，持牌者先过蓝柱，追者停在近侧并作出可见反应 |
| 双人递物 | 2.500、5.000 秒 | 先握稳再松手，切回后红牌留在接收者手里，接收者抬眼并点头 |

每个案例使用种子 `1103`、`2249`、`4937`，共 6 对、12 条，均为 7 秒、16:9、0.4 MP。两臂使用同一个已安装的 H3 Veda Turbo Ref2VA 配方和同一张图的同一输入槽。对照包用编号代替臂名，并使臂次在配对内变化。准备脚本检查配对内除提示词与显示标识外的所有字段相同，并记录图、工作流、配方、清单及提示词的哈希。

## 参考依据

- MiniMax 的抱羊案例提供输入脚本、改写文本和视频链接。公开文本把人物和画面、原背景音乐及音色参考分配不同的保留方式，并给出台词之后能看到的面部动作。这里借鉴用途及可见后果的写法，`context-ir.json` 使用项目自己的结构。 [官方输入脚本](https://github.com/MiniMax-AI/MiniMax-H3/blob/main/scripts/readme/full-2k-ref2va-h3-context-ir.sh) · [官方改写与示例视频](https://github.com/MiniMax-AI/MiniMax-H3/blob/main/README.md#case-ref2va) · [Ref2VA 六段规范](https://github.com/MiniMax-AI/MiniMax-H3/blob/main/.agents/skills/h3-prompt-writing/references/ref-en.txt)
- Pika 的乒乓球例让摄影跟随交锋，落到扣杀与扑空。蛋糕例用偷吃后留下的奶油和人的反应兑现剧情，唱片店例分别绑定人物、地点及舞蹈。公开展示提供了创作取样，成片对照仍需在目标工作流上生成。 [Pika 官方展示](https://github.com/Pika-Labs/Pika-H3-Flex/blob/main/docs/showcases.md)
- 首轮锁定导演稿、素材、生成条件和评分项。看完成片之后，才定位时间戳、诊断失败并另起修订，保留首轮证据。 [DiRev 论文](https://arxiv.org/abs/2612.03782v1) · [同种子验证的开源参考](https://github.com/Yi-Biao/MiniMax-H3-Context-IR-Skill/blob/dc744c9fecc497dc65e8543c5d4ab688d7b84a8f/README.en.md)

## 发布和盲评

[A 追逐](direct/chase.txt) · [A 递物](direct/handoff.txt) · [B 源 IR](context-ir.json) · [B 冻结编译结果](compiled-b.json)。冻结的 B 带事件驱动输出，发布脚本可用现有打包接口复用结果。重新编译 B 需要支持 `continuity.event_driven` 的编译器。编译器文件的哈希在 `prepare.py` 中登记。

在 `H3-Context-IR` 目录，用日常 AI Studio 数据根中的 `app.db` 只读取得精确配方：

```powershell
python -B evaluation/ir-ab/prepare.py --database 'C:\path\to\app.db' --output output/ir-ab-20261205
```

选择 `production_package` 可做导入预览。获准生成后，保持已选模型、采样器、步数、设备和后处理设置，按编号导出成片。记录实际使用的 checkpoint、运行时、生成错误和媒体文件哈希。盲审人只拿共同导演稿、参考照、编号视频和评分表。保存逐项判定之后，再打开 `review/unblind-after-review.json`。

目前 6 对已通过静态预检。Native 导入、视频生成和盲评均为 `NOT_RUN`。
