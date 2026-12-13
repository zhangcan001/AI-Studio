import type { FolderImportRow } from "../../types/folderBatchImport";
import { emitToast } from "../../services/appEvents";
import { useEffect, useMemo, useRef, useState } from "react";
import { MAX_SHOT_DURATION_SECONDS } from "../../product/shotDuration";
import { productClient } from "../../product/client";
import { WorkflowPackageReceipt } from "../generators/WorkflowPackageReceipt";
import { FolderImportRecovery } from "./FolderImportRecovery";
import { FolderGeneratorRebind } from "./FolderGeneratorRebind";
import { useFolderBatchImportController } from "./useFolderBatchImportController";
import { resolveBatchModeKey, VisualBatchBoard } from "./VisualBatchBoard";
import { createBoardDraftSession, type BoardDraftSession } from "./boardDraftSession";

export interface FolderBatchImportProps {
  projectId: string;
  initialTab?: "board" | "folder";
  boardSession?: BoardDraftSession;
  onImported: (shotIds: readonly string[]) => unknown;
  onCancel: () => void;
  onOpenBatch?: () => void;
  onOpenQueue?: (batchId: string) => void;
  onOpenShot?: (shotId: string) => unknown;
  onOpenLegacy?: () => void;
}
const targetLabels: Record<string, string> = { batch: "批次", shot: "镜头", entity: "角色/场景", asset: "素材", "source-files": "素材文件" };
const modes: Record<FolderImportRow["mode"], string> = { text: "文生视频", image: "单图视频", firstLast: "首尾帧", reference: "混合参考" };

function decodeSelectionRef(ref: string): { workflowVersionId: string; recipeId: string } | undefined {
  if (!ref.startsWith("generator:v1:")) return undefined;
  const hex = ref.slice("generator:v1:".length);
  if (!hex || hex.length % 2 !== 0 || !/^[0-9a-f]+$/i.test(hex)) return undefined;
  try {
    const bytes = new Uint8Array(hex.length / 2);
    for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
    const pair = JSON.parse(new TextDecoder().decode(bytes)) as unknown;
    if (Array.isArray(pair) && pair.length === 2 && typeof pair[0] === "string" && typeof pair[1] === "string") {
      return { workflowVersionId: pair[0], recipeId: pair[1] };
    }
  } catch { /* ignore */ }
  return undefined;
}

function buildAiManifestGuide(
  generators: { name: string; mode: string; version: string; selectionRef: string; availability: boolean; recommended?: boolean; fields?: { key: string; type: string }[] }[],
  entities: { name: string; kind: string }[] = [],
): string {
  const available = generators.filter(g => g.availability);
  const sorted = [...available].sort((a, b) => Number(Boolean(b.recommended)) - Number(Boolean(a.recommended)));
  const modeMap: Record<string, { workflowVersionId: string; recipeId: string }> = {};
  const variantLines: string[] = [];
  for (const g of sorted) {
    const key = resolveBatchModeKey(g);
    const pair = decodeSelectionRef(g.selectionRef);
    if (!key || !pair) continue;
    if (!modeMap[key]) modeMap[key] = pair;
    variantLines.push(`  - [${key}] ${g.name} (v${g.version}${g.recommended ? "，推荐" : ""}): workflowVersionId="${pair.workflowVersionId}", recipeId="${pair.recipeId}"`);
  }
  const availableModes = Object.keys(modeMap);
  const defaultMode = availableModes.includes("reference")
    ? "reference"
    : availableModes[0] ?? "text";

  const firstExistingEntity = entities[0];
  const sampleShots: Record<string, unknown>[] = [];
  if (defaultMode === "reference") {
    const refEntityName = firstExistingEntity?.name ?? "主角A";
    sampleShots.push({
      name: "镜01 开场",
      mode: "reference",
      prompt: `@${refEntityName} walking through neon-lit rain street, cinematic slow push in...`,
      durationSeconds: 5,
    });
  } else if (defaultMode === "firstLast") {
    sampleShots.push({
      name: "镜01 开场",
      mode: "firstLast",
      prompt: "Smooth camera transition from opening frame to final frame...",
      firstFrame: "frames/01_first.png",
      lastFrame: "frames/01_last.png",
      durationSeconds: 5,
    });
  } else if (defaultMode === "image") {
    sampleShots.push({
      name: "镜01 开场",
      mode: "image",
      prompt: "Subtle natural motion, cinematic camera push in...",
      firstFrame: "frames/01.png",
      durationSeconds: 5,
    });
  } else {
    sampleShots.push({
      name: "镜01 开场",
      mode: "text",
      prompt: "Cinematic wide shot, golden hour light across misty mountains...",
      durationSeconds: 5,
    });
  }

  const template = {
    format: "ai-studio-shot-batch",
    version: 1,
    name: "我的分镜批次",
    generators: Object.keys(modeMap).length ? modeMap : {
      text: { workflowVersionId: "<请在系统设置确认可用生成器>", recipeId: "<RECIPE_ID>" },
    },
    defaults: { mode: defaultMode, durationSeconds: 5, aspectRatio: "16:9", resolutionPreset: "0.98" },
    characters: defaultMode === "reference" && !firstExistingEntity ? [
      {
        name: "主角A",
        kind: "character",
        description: "young woman in red coat, cinematic realism",
        images: ["characters/hero.png"],
        cover: "characters/hero.png",
      },
    ] : [],
    shots: sampleShots,
    queue: { create: true, autoStart: false },
  };
  const entityLines = entities.length
    ? [
        "- 当前项目已存在的角色/场景/道具/构图（可直接用 @实体名 引用，无需重复在 characters 中声明）：",
        ...entities.slice(0, 40).map(e => `  - @${e.name} (${e.kind})`),
      ]
    : [];
  return [
    "请严格按照以下 JSON Schema 生成 manifest.json（开启了 deny_unknown_fields，严禁添加未列出的额外字段）：",
    "- 支持的 mode 及必填规则：",
    "  * text（纯文生视频）：禁止填 firstFrame / lastFrame / references / characters，提示词不能含 @",
    "  * image（单图视频）：必填 firstFrame，禁止填 lastFrame / references / characters，提示词不能含 @",
    "  * firstLast（首尾帧）：必填 firstFrame + lastFrame，禁止填 references / characters，提示词不能含 @",
    "  * reference（混合参考）：禁止填 firstFrame / lastFrame；必须填 references（图片相对路径数组）或在 prompt 中用 @实体名 引用已声明/已有实体",
    "- 可选的 shot 字段：id, name, mode, prompt, style, summary, soundscape, music, firstFrame, lastFrame, references, characters, openingComposition, endingComposition, durationSeconds (1-11), aspectRatio (16:9/9:16/1:1), resolutionPreset (0.5/0.98), seed",
    "- characters 中每个实体支持字段：name, kind (character/scene/prop/composition), description（建议英文）, images（相对路径数组，至少1张）, cover（需在 images 内）",
    "- 所有图片路径必须为当前文件夹内的相对路径（仅支持 png/jpg/jpeg/webp，使用正斜杠 /）",
    ...entityLines,
    ...(variantLines.length ? ["- 当前项目已检测到的全部可用生成器配对（可直接替换到 generators 中）：", ...variantLines] : []),
    "",
    JSON.stringify(template, null, 2),
  ].join("\n");
}

function buildAiScriptGuide(entities: { name: string; kind: string }[] = []): string {
  const entityLines = entities.length
    ? [
        "- 项目已有角色/场景实体（如需引用可直接写 @实体名）：",
        ...entities.slice(0, 30).map(e => `  - @${e.name} (${e.kind})`),
      ]
    : [];
  return [
    "请按以下极简文本格式生成分镜脚本，保存为 prompts.txt 并和分镜图片放在同一个文件夹中（无需 JSON，无需任何 ID）：",
    "- 视频生成器由软件统一控制（默认使用当前项目的默认视频生成器，也可在导入预览上方直接切换），提示词中不要指定生成器或模式。",
    "- 第一行可写全局默认参数：全局: 5s | 16:9 | 高清",
    "- 每个镜头用 ## 开头命名，下一行写 参数:（支持时长 1-11s / 画幅 16:9、9:16、1:1 / 清晰度 标清(0.5)、高清(0.98)、超清(2.0) 或 1344x768 / 图片名）",
    "- 图片绑定规则：",
    "  * 写 参考图: 01.png, hero.png 或 首帧: 01_a.png | 尾帧: 01_b.png 指定配图文件名",
    "  * 省略图片名则按自然数字顺序（1.png → 2.png → 10.png）自动配对文件夹里的图片",
    "- 也可直接写成行内标签：[6s 16:9 高清 参考:01.png,hero.png] 提示词正文…（导入时会自动剔除标签，只把纯提示词发给模型）",
    ...entityLines,
    "",
    "示例 prompts.txt：",
    "全局: 5s | 16:9 | 高清",
    "",
    "## 镜01 雨夜出场",
    "参数: 6s | 16:9 | 参考图: 01.png, hero.png",
    "A young woman in a red coat walks slowly through a neon-lit rain street, cinematic slow push in, moody atmospheric lighting.",
    "",
    "## 镜02 人物特写",
    "参数: 4s | 9:16 | 首帧: 02.png",
    "Close-up shot, she turns gently toward the camera, raindrops shimmering under glowing reflections.",
    "",
    "## 镜03 镜头拉远",
    "参数: 8s | 16:9 | 首帧: 03_a.png | 尾帧: 03_b.png",
    "Smooth camera pull back transitioning from the opening frame to reveal the entire glowing street.",
  ].join("\n");
}

export function FolderBatchImportPanel(props: FolderBatchImportProps) {
  const fallbackBoardSession = useMemo(() => createBoardDraftSession(props.projectId), [props.projectId]);
  const boardSession = props.boardSession?.projectId === props.projectId ? props.boardSession : fallbackBoardSession;
  const c = useFolderBatchImportController(props.projectId, props.onImported);
  const { preview: p, result: r } = c;
  const survivingBatch=r?.outcome==="completed"?r.batchId:r?.residual.batchId;
  const [tab, setTab] = useState<"board" | "folder">(props.initialTab ?? "folder");
  const [boardBusy, setBoardBusy] = useState(false);
  const [folderDragOver, setFolderDragOver] = useState(false);
  const [zipDropHint, setZipDropHint] = useState(false);
  const pickPathRef = useRef(c.pickPath);
  pickPathRef.current = c.pickPath;
  useEffect(() => {
    if (tab !== "folder" || typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) {
      setFolderDragOver(false);
      return;
    }
    let unlisten: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) => getCurrentWebview().onDragDropEvent((event) => {
        if (!alive) return;
        const payload = event.payload;
        if (payload.type === "over" || payload.type === "enter") {
          setFolderDragOver(true);
        } else if (payload.type === "leave") {
          setFolderDragOver(false);
        } else if (payload.type === "drop") {
          setFolderDragOver(false);
          if (payload.paths.some(path => path.toLowerCase().endsWith(".zip"))) {
            setZipDropHint(true);
            return;
          }
          setZipDropHint(false);
          const dropped = payload.paths[0];
          if (dropped) void pickPathRef.current(dropped);
        }
      }))
      .then((fn) => {
        if (alive) unlisten = fn;
        else fn();
      })
      .catch(() => { /* Outside Tauri runtime */ });
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [tab]);
  const [receiptPage,setReceiptPage]=useState(0);useEffect(()=>setReceiptPage(0),[r,props.projectId]);
  type RowFilter = "all" | "errors" | "selected";
  const viewKey = JSON.stringify([props.projectId, p?.sessionId, p?.previewVersion]);
  const [rowView, setRowView] = useState<{ key: string; filter: RowFilter; page: number }>({
    key: "", filter: "all", page: 0,
  });
  // Scope page state to the preview at render time. A late effect must not
  // overwrite the first filter click after a fresh preview is displayed.
  const rowFilter = rowView.key === viewKey ? rowView.filter : "all";
  const requestedPage = rowView.key === viewKey ? rowView.page : 0;
  const setRowFilter = (filter: RowFilter) => setRowView({ key: viewKey, filter, page: 0 });
  const [copyingTemplate, setCopyingTemplate] = useState(false);

  const visibleRows=p?(rowFilter==="errors"?p.rows.filter(row=>row.errors.length>0):rowFilter==="selected"?p.rows.filter(row=>c.selected.has(row.rowKey)):p.rows):[];
  const pageCount=Math.ceil(visibleRows.length/50);
  const page = Math.min(requestedPage, Math.max(0, pageCount - 1));
  const setPage = (next: number) => setRowView({ key: viewKey, filter: rowFilter, page: next });
  const pageRows = visibleRows.slice(page * 50, (page + 1) * 50);
  const validPageRows = pageRows.filter(row => row.errors.length === 0);
  const allValidKeys = p ? p.rows.filter(row => row.errors.length === 0).map(row => row.rowKey) : [];
  const hasDuplicateNames = Boolean(p?.rows.some(row => row.errors.some(e => e.code === "DUPLICATE_SHOT_NAME")));
  const selectedTotalSeconds = p
    ? p.rows.filter(row => c.selected.has(row.rowKey)).reduce((sum, row) => sum + Math.max(0, row.durationSeconds || 0), 0)
    : 0;
  const modeBreakdown = useMemo(() => {
    if (!p?.rows.length) return "";
    const counts = new Map<FolderImportRow["mode"], number>();
    for (const row of p.rows) counts.set(row.mode, (counts.get(row.mode) ?? 0) + 1);
    return [...counts.entries()].map(([m, n]) => `${modes[m] ?? m} ${n}`).join(" · ");
  }, [p]);
  const generator=c.generators.find(g=>g.selectionRef===c.effectiveLegacy.selectionRef);
  const receiptNames = new Map(r?.createdRows.map(row => [row.shotId, row.name]));

  const copyAiScriptRule = async () => {
    setCopyingTemplate(true);
    try {
      const entities = typeof productClient.storyEntities?.list === "function"
        ? await productClient.storyEntities.list(props.projectId, null).catch(() => [])
        : [];
      const guide = buildAiScriptGuide(entities);
      await navigator.clipboard?.writeText(guide);
      emitToast("已复制 AI 分镜脚本规则（可直接发给 AI 生成 prompts.txt）", "success");
    } catch {
      emitToast("复制失败，请检查剪贴板权限", "warning");
    } finally {
      setCopyingTemplate(false);
    }
  };

  const copyAiTemplate = async () => {
    setCopyingTemplate(true);
    try {
      const [list, entities] = await Promise.all([
        typeof productClient.creation?.generatorsList === "function"
          ? productClient.creation.generatorsList(props.projectId, "video").catch(() => [])
          : Promise.resolve([]),
        typeof productClient.storyEntities?.list === "function"
          ? productClient.storyEntities.list(props.projectId, null).catch(() => [])
          : Promise.resolve([]),
      ]);
      const guide = buildAiManifestGuide(list, entities);
      await navigator.clipboard?.writeText(guide);
      emitToast("已复制 JSON 清单模板（含可用生成器与已有实体）", "success");
    } catch {
      emitToast("复制失败，请检查剪贴板权限", "warning");
    } finally {
      setCopyingTemplate(false);
    }
  };

  const legacyFieldset = c.legacyMode ? (
    <fieldset disabled={Boolean(c.busy)||Boolean(r)}>
      <legend>{c.autoFolderMode ? "视频生成器与默认参数（由软件控制）" : "旧版清单：请选择生成器和默认参数"}</legend>
      <label>生成器
        <select value={c.effectiveLegacy.selectionRef} onChange={e => {
          const selectionRef = e.target.value;
          const preset = c.generators.find(g => g.selectionRef === selectionRef)?.resolutionPresets?.[0];
          const next = c.autoFolderMode
            ? { ...c.legacy, selectionRef }
            : { ...c.legacy, selectionRef, width: preset?.width ?? 0, height: preset?.height ?? 0 };
          c.setLegacy(next);
          if (c.autoFolderMode) void c.rescan(next);
        }}>
          <option value="">{c.autoFolderMode ? "使用软件默认生成器" : "请选择生成器"}</option>
          {c.generators.map(g => <option key={g.selectionRef} value={g.selectionRef} disabled={!g.availability}>{g.name} · {g.version} · {g.mode}{g.recommended ? "（项目默认）" : ""}{g.availability ? "" : "（不可用）"}</option>)}
        </select>
      </label>
      <label>默认时长（秒）
        <input type="number" min={1} max={MAX_SHOT_DURATION_SECONDS}
          value={c.legacy.durationSeconds || ""}
          placeholder={c.autoFolderMode && c.effectiveLegacy.durationSeconds ? String(c.effectiveLegacy.durationSeconds) : undefined}
          onChange={e => c.setLegacy({ ...c.legacy, durationSeconds: Number(e.target.value) })}/>
      </label>
      <label>分辨率
        <select value={generator?.resolutionPresets?.find(v => v.width === c.legacy.width && v.height === c.legacy.height)?.id ?? ""} onChange={e => {
          const preset = generator?.resolutionPresets?.find(v => v.id === e.target.value);
          c.setLegacy({ ...c.legacy, width: preset?.width ?? 0, height: preset?.height ?? 0 });
        }}>
          <option value="">{c.autoFolderMode
            ? (p?.autoDefaults?.width ? '使用脚本默认（' + p.autoDefaults.width + ' × ' + p.autoDefaults.height + '）' : "使用脚本默认")
            : "请选择分辨率"}</option>
          {generator?.resolutionPresets?.map(v => <option key={v.id} value={v.id}>{v.label} · {v.width} × {v.height}</option>)}
        </select>
      </label>
      <p>{c.autoFolderMode ? "切换生成器会重新校验。每镜写明的时长与画幅会保留。" : "选择参数后点「重新校验」。"}</p>
    </fieldset>
  ) : null;

  return <section className={`folder-import${folderDragOver ? " is-drag-over" : ""}`} aria-label="文件夹批量导入" aria-busy={Boolean(c.busy) || boardBusy}>
    <header>
      <div>
        <h2>批量导入分镜与提示词</h2>
        <p>分镜包请选包含清单或提示词的文件夹；安装生成器请直接选择工作流 ZIP，无需解压。</p>
      </div>
      <button type="button" onClick={props.onCancel} disabled={c.busy === "commit" || c.busy === "package" || boardBusy}>关闭</button>
    </header>
    <div className="folder-import-tabs" role="tablist" aria-label="批量导入方式">
      <button type="button" role="tab" aria-selected={tab === "folder"} disabled={boardBusy} onClick={() => setTab("folder")}>文件夹全自动导入（推荐）</button>
      <button type="button" role="tab" aria-selected={tab === "board"} disabled={Boolean(c.busy)} onClick={() => setTab("board")}>可视化手动配对表</button>
    </div>
    {tab === "board" ? (
      <VisualBatchBoard
        key={props.projectId}
        projectId={props.projectId}
        session={boardSession}
        onImported={props.onImported}
        onCancel={props.onCancel}
        onOpenBatch={props.onOpenBatch}
        onBusyChange={setBoardBusy}
      />
    ) : <>
    <div className="folder-import-actions">
      <button type="button" className={p ? undefined : "primary"} disabled={Boolean(c.busy)} onClick={() => void c.pick()}>{c.busy === "pick" ? "正在选择…" : p ? "重新选择文件夹" : "选择文件夹"}</button>
      {!r && <button type="button" disabled={Boolean(c.busy)} onClick={() => { setZipDropHint(false); void c.installPackage(); }}>安装工作流包（ZIP）</button>}
      <button type="button" disabled={Boolean(c.busy) || copyingTemplate} onClick={() => void copyAiScriptRule()}>{copyingTemplate ? "正在生成…" : "复制 AI 分镜脚本规则"}</button>
      <button type="button" disabled={Boolean(c.busy) || copyingTemplate} onClick={() => void copyAiTemplate()}>复制 JSON 清单模板</button>
    </div>
    {zipDropHint && !r && <p role="status">请选择「安装工作流包（ZIP）」打开工作流文件。分镜压缩包请先解压，再选择含清单的文件夹。</p>}
    {c.generatorReadFailed && !r && <div role="alert" className="folder-import-actions">
      <span>视频生成器列表读取失败，不能据此判断工作流是否可用。</span>
      <button type="button" disabled={Boolean(c.busy)} onClick={c.retryGenerators}>重新读取生成器</button>
    </div>}
    {c.packageReceipt && !r && <WorkflowPackageReceipt receipt={c.packageReceipt} inBatch disabled={Boolean(c.busy)}
      onRecheck={() => void c.installPackage(true)} />}
    {!p && (
      <div className="folder-import-guide-card">
        <p><strong>把参考图 + <code>prompts.txt</code>（或 <code>分镜.md</code>）放进同一个文件夹，直接选目录即可全自动识别</strong>：</p>
        <ul>
          <li><strong>视频生成器由软件统一控制</strong>：默认使用当前项目的默认视频生成器，也可在导入预览上方直接切换；提示词仅提供镜头名称、正文、时长/画幅（如 <code>全局: 5s | 16:9 | 高清</code>、<code>[6s 16:9 参考:01.png]</code>）与配图文件名，不再由提示词选择视频生成器。</li>
          <li><strong>省略图片名也能自动配对</strong>：按自然数字顺序（<code>1.png → 2.png → 10.png</code>）自动配对，也支持同名 <code>01.png + 01.txt</code>。</li>
          <li><strong>一步入队自动出片</strong>：预览确认后勾选「导入后立即开始生产」即可自动按队列依次生成全部视频。</li>
        </ul>
        <details>
          <summary>查看 prompts.txt 极简写法示例</summary>
          <pre>{`全局: 5s | 16:9 | 高清\n\n## 镜01 雨夜出场\n参数: 6s | 9:16 | 参考图: 01.png, hero.png\nA young woman walks slowly through neon rain...\n\n## 镜02 镜头过渡\n[4s 16:9 首帧:02_a.png 尾帧:02_b.png] Smooth camera pull back...`}</pre>
        </details>
      </div>
    )}
    {c.error && <p className="folder-import-error" role="alert">{c.error}</p>}
    {c.busy && <p role="status">{c.busy === "package" ? "正在选择或检查工作流包，请勿关闭窗口…" : c.busy === "commit" ? "正在导入，请勿关闭窗口…" : c.busy === "pick" ? "正在等待系统文件夹选择窗口…" : c.busy === "recovery" ? "正在读取导入核对记录…" : "正在读取并校验文件夹…"}</p>}
    <FolderImportRecovery operations={c.unfinished} manifestSha256={p?.manifestSha256} busy={Boolean(c.busy)}
        onAck={id => void c.acknowledge(id)} openShot={props.onOpenShot} openBatch={props.onOpenQueue} />
    {c.hasMoreRecovery && <button type="button" disabled={Boolean(c.busy)}
      onClick={() => void c.loadMoreRecovery()}>查看更多未核对导入</button>}
    {p && <>
      <dl className="folder-import-summary">
        <div><dt>文件夹</dt><dd>{p.displayRootName}</dd></div>
        <div><dt>清单镜头</dt><dd>{p.shotCount}</dd></div>
        <div><dt>可导入</dt><dd>{p.validCount}</dd></div>
        <div><dt>存在错误</dt><dd>{p.errorCount}</dd></div>
        <div><dt>已选预计时长</dt><dd>{selectedTotalSeconds}s（{String(Math.floor(selectedTotalSeconds / 60)).padStart(2, "0")}:{String(selectedTotalSeconds % 60).padStart(2, "0")}）</dd></div>
        {modeBreakdown && <div><dt>模式分布</dt><dd>{modeBreakdown}</dd></div>}
      </dl>
      {p.errors.map((e, i) => <p key={i} className="folder-import-error" role="alert">{e.message}</p>)}
      {p.warnings.map((w, i) => <p key={i} role="note">{w}</p>)}


      {p.formatSource === "manifest" && !r && <FolderGeneratorRebind rows={p.rows} options={c.generators}
        choices={c.generatorRebindings} dirty={c.rebindDirty} busy={Boolean(c.busy)}
        onChoose={c.setGeneratorRebinding} onRecheck={() => void c.rescan()} />}
      {legacyFieldset}
      <div className="folder-import-actions">
        <label>镜头名称后缀<input value={c.suffix} maxLength={80} disabled={Boolean(c.busy) || Boolean(r)} onChange={e => c.setSuffix(e.target.value)} placeholder="再次导入需填写后缀" /></label>
        {hasDuplicateNames && !r && (
          <button type="button" disabled={Boolean(c.busy)} onClick={() => {
            const now = new Date();
            const pad = (n: number) => String(n).padStart(2, "0");
            c.setSuffix(`-${pad(now.getHours())}${pad(now.getMinutes())}`);
          }}>自动填不重名后缀</button>
        )}
        <button type="button" disabled={Boolean(c.busy) || Boolean(r)} onClick={() => void c.rescan()}>重新校验</button>
        {c.packageRefreshNeeded ? <span role="status">工作流检查已完成，请核对生成器后重新校验分镜。未自动更换生成器。</span> : c.dirty && <span role="status">预览参数已修改，需重新校验才能导入。</span>}
      </div>
      {p.characters.length > 0 && <details><summary>实体计划（{p.characters.length}）</summary><ul>{p.characters.map(e => <li key={`${e.kind}:${e.name}`}>{e.name} · {e.kind === "scene" ? "场景" : e.kind === "prop" ? "道具" : e.kind === "composition" ? "构图" : "角色"} · {e.action === "reuse" ? "使用已有" : `新建，${e.imageCount} 张图`}</li>)}</ul></details>}
      {!r && <div className="folder-import-selection" aria-label="导入选择范围"><div role="group" aria-label="预览行筛选" className="folder-import-row-filters"><button type="button" aria-pressed={rowFilter === "all"} onClick={() => setRowFilter("all")}>全部（{p.rows.length}）</button><button type="button" aria-pressed={rowFilter === "errors"} onClick={() => setRowFilter("errors")}>仅看报错（{p.errorCount}）</button><button type="button" aria-pressed={rowFilter === "selected"} onClick={() => setRowFilter("selected")}>仅看已选（{c.selected.size}）</button></div><button type="button" disabled={Boolean(c.busy)} onClick={() => c.selectRows([])}>清空全部选择</button><button type="button" disabled={Boolean(c.busy) || allValidKeys.length === 0} onClick={() => c.selectRows(allValidKeys)}>全选全部可导入（{allValidKeys.length}）</button><button type="button" disabled={Boolean(c.busy) || validPageRows.length === 0} onClick={() => c.selectRows(validPageRows.map(row => row.rowKey))}>仅选当前页可导入镜头</button><button type="button" disabled={Boolean(c.busy)} onClick={() => c.selectRows(p.rows.filter(row => !row.errors.length).slice(0,p.maxQueueItems).map(row => row.rowKey))}>仅选前 {p.maxQueueItems} 个可导入镜头</button>{c.newlyValid.size > 0 && <p role="status">有 {c.newlyValid.size} 个镜头重新校验后新通过，尚未勾选。<button type="button" disabled={Boolean(c.busy)} onClick={c.selectNewlyValid}>勾选本次新通过镜头</button></p>}</div>}
      <div className="folder-import-table" tabIndex={0} aria-label="导入镜头预览"><table><thead><tr><th>选择</th><th>镜头与提示词</th><th>模式 / 生成器</th><th>参数</th><th>输入</th><th>校验结果</th></tr></thead><tbody>{pageRows.map(row => <tr key={row.rowKey}><td><input type="checkbox" aria-label={`导入 ${row.name}`} checked={c.selected.has(row.rowKey)} disabled={Boolean(c.busy) || Boolean(r) || row.errors.length > 0} onChange={() => c.toggle(row.rowKey)} /></td><td><strong>{row.rowNumber}. {row.name}</strong><p>{row.promptPreview}</p><details><summary>展开完整提示词与顺序参考图</summary><pre>{row.prompt}</pre><dl>{([["style","风格"],["summary","摘要"],["soundscape","环境声"],["music","配乐"]] as const).map(([key,label]) => <div key={key}><dt>{label}</dt><dd>{row.promptSections[key] || "未填写"}</dd></div>)}</dl><ol aria-label={`${row.name} 实际参考图编号`}>{row.referencePreview.map((identity,index) => <li key={`${index}:${identity}`}>Picture {index+1} · {identity.startsWith("managed:") ? "项目已有素材" : identity}</li>)}</ol>
        {([["Video", row.referenceVideos], ["Audio", row.referenceAudios]] as const).map(([label, files]) =>
          files?.length ? <ol key={label} aria-label={row.name + " " + label}>{files.map((file, index) =>
            <li key={index}>{label} {index + 1} · {file}</li>)}</ol> : null)}
        {row.seedPreview != null && <p>种子 {row.seedPreview}</p>}
      </details></td><td>{modes[row.mode] ?? row.mode}<small>{row.generatorLabel}</small></td><td>{row.durationSeconds}s<small>{row.width} × {row.height}</small></td><td>{row.firstFrame && <small>首帧：{row.firstFrame}</small>}{row.lastFrame && <small>尾帧：{row.lastFrame}</small>}{row.mode === "reference" && <small>参考图：{row.referenceCount} 张</small>}{row.entityNames.join("、")}{row.openingComposition && <small>开场构图：{row.openingComposition}</small>}{row.endingComposition && <small>结尾构图：{row.endingComposition}</small>}</td><td>{row.errors.length === 0 ? <span>可导入</span> : row.errors.map((e, i) => <p className="folder-import-error" key={i}>{e.message}</p>)}{row.warnings.map((w, i) => <p key={i}>{w.message}</p>)}</td></tr>)}{!visibleRows.length && <tr><td colSpan={6}>当前筛选下没有匹配的预览镜头。</td></tr>}</tbody></table></div>{pageCount>1 && <nav aria-label="导入预览分页"><button type="button" disabled={page===0} onClick={()=>setPage(page-1)}>上一页</button><span>{page+1} / {pageCount}</span><button type="button" disabled={page+1>=pageCount} onClick={()=>setPage(page+1)}>下一页</button></nav>}
      {!r && <footer><p>已选 {c.selected.size} / {p.shotCount}，未选中的 {p.shotCount - c.selected.size} 个镜头不会导入。</p><label><input type="checkbox" checked={c.createQueue} disabled={Boolean(c.busy)} onChange={e => c.setCreateQueue(e.target.checked)} />创建待启动批次</label><label><input type="checkbox" checked={c.autoStart} disabled={Boolean(c.busy) || !c.createQueue} onChange={e => c.setAutoStart(e.target.checked)} />导入后立即开始生产（忙时自动排队，需明确勾选）</label>{c.overQueueLimit && <p className="folder-import-error">单个批次最多 {p.maxQueueItems} 个镜头；请减少选择，或取消创建批次。</p>}<button type="button" className="primary" disabled={!c.canCommit} onClick={() => void c.commit()}>{c.busy === "commit" ? "正在导入…" : c.autoStart ? "导入并开始生产" : "确认导入"}</button></footer>}
      {r && <section aria-label="导入最终回执" role="status"><h3>{r.outcome === "completed" ? "导入完成" : r.outcome === "compensated" ? "导入失败，本次新增的数据已撤回" : "导入未完成，有部分数据未能撤回"}</h3><p>本次创建镜头 {r.createdShotIds.length} 个、角色/场景 {r.createdEntityIds.length} 个、素材 {r.importedAssetIds.length} 个；批次 {r.itemCount} 项。{r.autoStarted ? "已开始生产。" : r.autoQueued ? "已加入生产队列，等待前序任务完成。" : "未自动开始生产。"}</p>{r.failure && <p className="folder-import-error">{r.failure.message}</p>}{r.compensationErrors.map((e, i) => <p className="folder-import-error" key={i}>{targetLabels[e.target] ?? "数据"}：{e.message}</p>)}{r.outcome === "partial" && <p>未撤回：镜头 {r.residual.shotIds.length} 个、角色/场景 {r.residual.entityIds.length} 个、素材 {r.residual.assetIds.length} 个{r.residual.batchId ? "、批次 1 个" : ""}，请手动检查。</p>}{r.warnings.map((w, i) => <p key={i}>{w}</p>)}{r.outcome === "completed" && r.createdShotIds.length > 0 && <section aria-label="逐镜控制"><p>每个镜头均可单独修改提示词、参考素材并重新生成；不会重跑其他镜头。原批次仍保留导入时的冻结输入。</p><div className="folder-import-receipt-shots">{props.onOpenShot && r.createdShotIds.slice(receiptPage*50,(receiptPage+1)*50).map((id, index) => { const ordinal = receiptPage*50 + index; const name = receiptNames.get(id) ?? `导入镜头 ${ordinal + 1}`; return <button type="button" key={id} onClick={() => void props.onOpenShot?.(id)}>编辑「{name}」</button>; })}</div>{r.createdShotIds.length > 50 && <nav aria-label="已导入镜头分页"><button type="button" disabled={receiptPage === 0} onClick={()=>setReceiptPage(n=>n-1)}>上一组镜头</button><span>{receiptPage+1} / {Math.ceil(r.createdShotIds.length/50)}</span><button type="button" disabled={(receiptPage+1)*50 >= r.createdShotIds.length} onClick={()=>setReceiptPage(n=>n+1)}>下一组镜头</button></nav>}<div className="folder-import-actions"><button type="button" onClick={props.onCancel}>返回分镜逐镜编辑</button>{survivingBatch && props.onOpenQueue && <button type="button" className="primary" onClick={() => props.onOpenQueue?.(survivingBatch!)}>查看生产队列</button>}</div></section>}{!(r.outcome === "completed" && r.createdShotIds.length > 0) && survivingBatch && props.onOpenQueue && <button type="button" onClick={() => props.onOpenQueue?.(survivingBatch!)}>查看生产队列</button>}<p>如需再次导入，请重新选择文件夹。</p></section>}
    </>}
    </>}
  </section>;
}
/** Native dialog supplies focus trapping and Escape, retaining the workbench draft. */
export function FolderBatchImportDialog(props: FolderBatchImportProps) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { const el = ref.current; if (el && !el.open) el.showModal(); }, []);
  return <dialog ref={ref} className="folder-import-dialog" aria-label="文件夹批量导入" onCancel={e => { e.preventDefault(); /* Close is explicitly disabled while committing. */ ref.current?.querySelector<HTMLButtonElement>(".folder-import header button:not(:disabled)")?.click(); }}><FolderBatchImportPanel {...props} /></dialog>;
}
