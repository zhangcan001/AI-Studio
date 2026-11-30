import { emitToast } from "../../services/appEvents";
import { useEffect, useMemo, useRef, useState } from "react";
import { MAX_SHOT_DURATION_SECONDS } from "../../product/shotDuration";
import { productClient } from "../../product/client";
import { normalizeProductError } from "../../product/errors";
import { invalidateRuns } from "../../product/runInvalidation";
import { invalidateVideoInputs } from "../../product/videoInputInvalidation";
import { defaultGenerationValues } from "../../stores/studioStore";
import type { GeneratorOption } from "../../product/types";
import { toMediaByteArray, type LibraryItem } from "../../product/libraryTypes";
import type { ShotInputValues } from "../../types/shot";
import type { VideoInputAsset } from "../../types/shotVideoInput";

const modes: Record<string, string> = { text: "文生视频", image: "单图视频", firstLast: "首尾帧", reference: "混合参考" };

interface BoardImage {
  assetId: string;
  name: string;
}

interface BoardRow {
  key: string;
  checked: boolean;
  name: string;
  prompt: string;
  durationSeconds?: number;
  firstFrame?: BoardImage;
  lastFrame?: BoardImage;
  references: BoardImage[];
}

function naturalCompare(a: string, b: string): number {
  return a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });
}

function fileStem(name: string): string {
  const base = name.replace(/^.*[\\/]/, "");
  return base.replace(/\.[^.]+$/, "").trim() || base.trim();
}

let boardRowSeq = 1;
function nextBoardKey(): string {
  return `brow_${boardRowSeq++}`;
}

function BoardImageThumb(props: {
  projectId: string;
  assetId: string;
  name: string;
  onZoom?: (url: string, name: string) => void;
}) {
  const { projectId, assetId, name, onZoom } = props;
  const [url, setUrl] = useState<string>();
  useEffect(() => {
    let alive = true;
    let objectUrl: string | undefined;
    const load = async () => {
      try {
        const loader = typeof productClient.library?.thumbnailGet === "function"
          ? productClient.library.thumbnailGet
          : productClient.library?.imageGet;
        if (typeof loader !== "function") return;
        const bytes = await loader(projectId, { kind: "asset", id: assetId });
        if (!alive) return;
        objectUrl = URL.createObjectURL(new Blob([toMediaByteArray(bytes)], { type: "image/png" }));
        setUrl(objectUrl);
      } catch {
        try {
          if (typeof productClient.library?.imageGet !== "function") return;
          const bytes = await productClient.library.imageGet(projectId, { kind: "asset", id: assetId });
          if (!alive) return;
          objectUrl = URL.createObjectURL(new Blob([toMediaByteArray(bytes)], { type: "image/png" }));
          setUrl(objectUrl);
        } catch { /* fallback placeholder */ }
      }
    };
    void load();
    return () => { alive = false; if (objectUrl) URL.revokeObjectURL(objectUrl); };
  }, [projectId, assetId]);

  if (!url) {
    return <span className="board-import-thumb-placeholder" title={name}>{name.slice(0, 6)}</span>;
  }
  if (!onZoom) {
    return <span className="board-import-thumb" title={name}><img src={url} alt={`${name}缩略图`} /></span>;
  }
  return (
    <button type="button" className="board-import-thumb" title={`点击放大查看 ${name}`} aria-label={`查看 ${name}`} onClick={() => onZoom(url, name)}>
      <img src={url} alt={`${name}缩略图`} />
    </button>
  );
}

interface ParsedPasteShot {
  name: string;
  prompt: string;
}

function parsePastedPrompts(raw: string, lineMode: boolean, prefix: string): ParsedPasteShot[] {
  const unfenced = raw.trim().replace(/^```(?:json|text|markdown)?\s*\r?\n/i, "").replace(/\r?\n```\s*$/, "").trim();
  if (!unfenced) return [];
  const basePrefix = prefix.trim() || "导入镜头";
  if (unfenced.startsWith("[") || unfenced.startsWith("{")) {
    try {
      const parsed = JSON.parse(unfenced) as unknown;
      const list = Array.isArray(parsed)
        ? parsed
        : parsed && typeof parsed === "object"
          ? ((parsed as Record<string, unknown>).shots ?? (parsed as Record<string, unknown>).items ?? (parsed as Record<string, unknown>).prompts)
          : undefined;
      if (Array.isArray(list)) {
        const out: ParsedPasteShot[] = [];
        list.forEach((item, idx) => {
          if (typeof item === "string" && item.trim()) {
            out.push({ name: `${basePrefix} ${String(idx + 1).padStart(2, "0")}`, prompt: item.trim() });
          } else if (item && typeof item === "object") {
            const rec = item as Record<string, unknown>;
            const text = String(rec.prompt ?? rec.description ?? rec.text ?? "").trim();
            if (!text) return;
            const name = String(rec.name ?? rec.title ?? "").trim() || `${basePrefix} ${String(idx + 1).padStart(2, "0")}`;
            out.push({ name, prompt: text });
          }
        });
        if (out.length) return out;
      }
    } catch { /* fall through to text parsing */ }
  }
  const chunks = lineMode
    ? unfenced.split(/\r?\n+/).map(s => s.trim()).filter(Boolean)
    : unfenced.split(/\r?\n\s*\r?\n+/).map(s => s.trim()).filter(Boolean);
  return chunks.map((block, idx) => {
    const clean = block.replace(/^(?:#{1,4}\s*)?(?:\*\*)?(?:(?:镜头|分镜|Shot)\s*#?\d+\s*[:：\-—.]?\s*|\d+\s*[.)、:：]\s*)(?:\*\*)?/i, "").trim();
    const headerMatch = block.match(/^(?:#{1,4}\s*)?(?:\*\*)?(?:镜头|分镜|Shot)\s*#?(\d+)(?:\s*[:：\-—]\s*([^\n*]{1,24}))?/i);
    const autoName = headerMatch?.[2]?.trim() && block.includes("\n")
      ? headerMatch[2].trim()
      : `${basePrefix} ${String(idx + 1).padStart(2, "0")}`;
    return { name: autoName, prompt: clean || block };
  }).filter(item => item.prompt.length > 0);
}

export function resolveBatchModeKey(g: { mode: string; fields?: { key: string; type: string }[] }): "text" | "image" | "firstLast" | "reference" | undefined {
  const m = (g.mode ?? "").toUpperCase();
  if (m === "T2V") return "text";
  if (m === "I2V") return "image";
  if (m === "FIRST_LAST" || m === "FL2V") return "firstLast";
  if (m === "REF2VA") return "reference";
  const fields = g.fields ?? [];
  if (fields.some(f => ["reference_images", "reference_videos", "reference_audios"].includes(f.key))) return "reference";
  if (fields.some(f => f.key === "first_frame") && fields.some(f => f.key === "last_frame")) return "firstLast";
  if (fields.some(f => f.key === "first_frame")) return "image";
  return "text";
}

type PickerTarget =
  | { kind: "bulk" }
  | { kind: "slot"; rowKey: string; slot: "firstFrame" | "lastFrame" | "reference" };

export function VisualBatchBoard(props: {
  projectId: string;
  onImported: () => unknown;
  onCancel: () => void;
  onOpenBatch?: () => void;
  onBusyChange: (busy: boolean) => void;
}) {
  const { projectId, onImported, onCancel, onOpenBatch, onBusyChange } = props;
  const [generators, setGenerators] = useState<GeneratorOption[]>([]);
  const [selectionRef, setSelectionRef] = useState("");
  const [defaultDuration, setDefaultDuration] = useState(5);
  const [presetId, setPresetId] = useState("");
  const [rows, setRows] = useState<BoardRow[]>([]);
  const [importingImages, setImportingImages] = useState(false);
  const [pasteOpen, setPasteOpen] = useState(false);
  const [pasteText, setPasteText] = useState("");
  const [pasteLineMode, setPasteLineMode] = useState(false);
  const [pastePrefix, setPastePrefix] = useState("镜头");
  const [pickerTarget, setPickerTarget] = useState<PickerTarget | null>(null);
  const [libraryItems, setLibraryItems] = useState<LibraryItem[]>([]);
  const [libraryLoading, setLibraryLoading] = useState(false);
  const [libraryQuery, setLibraryQuery] = useState("");
  const [librarySelected, setLibrarySelected] = useState<BoardImage[]>([]);
  const [committing, setCommitting] = useState(false);
  const commitLock = useRef(false);
  const [retryBlocked, setRetryBlocked] = useState(false);
  const [progress, setProgress] = useState<string>();
  const [error, setError] = useState<string>();
  const [createdCount, setCreatedCount] = useState<number>();
  const [zoomed, setZoomed] = useState<{ url: string; name: string } | null>(null);

  useEffect(() => {
    onBusyChange(committing || importingImages);
  }, [committing, importingImages, onBusyChange]);

  useEffect(() => {
    setRows([]); setError(undefined); setCreatedCount(undefined); setProgress(undefined);
    setRetryBlocked(false);
    setPickerTarget(null); setLibrarySelected([]); setPasteText(""); setPasteOpen(false);
    let alive = true;
    if (typeof productClient.creation?.generatorsList !== "function") return;
    void productClient.creation.generatorsList(projectId, "video").then(list => {
      if (!alive) return;
      const videoList = list.filter(g => (g.mediaKind ?? "video") === "video");
      setGenerators(videoList);
      const available = videoList.filter(g => g.availability);
      const preferred =
        available.find(g => g.recommended && ["I2V", "REF2VA", "FIRST_LAST"].includes((g.mode ?? "").toUpperCase()))
        ?? available.find(g => ["I2V", "REF2VA", "FIRST_LAST"].includes((g.mode ?? "").toUpperCase()))
        ?? available[0];
      if (preferred) {
        setSelectionRef(preferred.selectionRef);
        setPresetId(preferred.resolutionPresets?.[0]?.id ?? "");
        const durField = preferred.fields.find(f => f.key === "duration_seconds" && (f.type === "integer" || f.type === "number"));
        const def = durField && "default" in durField && typeof durField.default === "number" ? Math.round(durField.default) : 5;
        setDefaultDuration(Math.min(MAX_SHOT_DURATION_SECONDS, Math.max(1, def)));
      }
    }).catch(cause => {
      if (alive) setError(normalizeProductError(cause).message);
    });
    return () => { alive = false; };
  }, [projectId]);

  const selectedGenerator = generators.find(g => g.selectionRef === selectionRef && g.availability);
  const modeKey = selectedGenerator ? (resolveBatchModeKey(selectedGenerator) ?? "image") : "image";
  const parsedPaste = useMemo(() => parsePastedPrompts(pasteText, pasteLineMode, pastePrefix), [pasteText, pasteLineMode, pastePrefix]);

  const attachImagesInOrder = (incoming: BoardImage[]) => {
    if (!incoming.length) return;
    setCreatedCount(undefined);
    setError(undefined);
    setRows(prev => {
      const next = prev.map(r => ({ ...r, references: [...r.references] }));
      let cursor = 0;
      for (let i = 0; i < next.length && cursor < incoming.length; i++) {
        const row = next[i];
        if (modeKey === "reference") {
          if (row.references.length === 0) {
            row.references = [incoming[cursor]];
            if (!row.name.trim() || /^镜头\s*\d+$/.test(row.name.trim())) row.name = fileStem(incoming[cursor].name) || row.name;
            cursor++;
          }
        } else if (modeKey === "firstLast") {
          if (!row.firstFrame) {
            row.firstFrame = incoming[cursor];
            if (!row.name.trim() || /^镜头\s*\d+$/.test(row.name.trim())) row.name = fileStem(incoming[cursor].name) || row.name;
            cursor++;
          } else if (!row.lastFrame) {
            row.lastFrame = incoming[cursor];
            cursor++;
          }
        } else if (!row.firstFrame) {
          row.firstFrame = incoming[cursor];
          if (!row.name.trim() || /^镜头\s*\d+$/.test(row.name.trim())) row.name = fileStem(incoming[cursor].name) || row.name;
          cursor++;
        }
      }
      while (cursor < incoming.length) {
        const img = incoming[cursor++];
        const stem = fileStem(img.name) || `镜头 ${String(next.length + 1).padStart(2, "0")}`;
        next.push({
          key: nextBoardKey(),
          checked: true,
          name: stem,
          prompt: "",
          firstFrame: modeKey === "reference" ? undefined : img,
          references: modeKey === "reference" ? [img] : [],
        });
      }
      return next;
    });
  };

  const importLocalImages = async (folder: boolean) => {
    if (importingImages || committing) return;
    setImportingImages(true);
    setError(undefined);
    try {
      const res = await productClient.creation.assetsImport(projectId, folder);
      if (res.cancelled) return;
      const images: BoardImage[] = res.imported
        .filter(a => a.mediaKind === "image")
        .map(a => ({ assetId: a.id, name: a.name }));
      // Recover already-existing project images skipped by SHA-256 deduplication so re-picking works seamlessly.
      const dupNames = res.failed
        .filter(f => f.error.includes("重复导入") || f.error.includes("已存在"))
        .map(f => f.displayName);
      if (dupNames.length > 0 && typeof productClient.library?.list === "function") {
        const lib = await productClient.library.list(projectId, {
          category: "images", keyword: null, favoriteOnly: null, tagId: null, sourceKind: "source", cursor: null, limit: 200,
        }).catch(() => ({ items: [] as LibraryItem[] }));
        const seen = new Set(images.map(i => i.assetId));
        for (const name of dupNames) {
          const hit = lib.items.find(item => item.resourceRef.kind === "asset" && (item.title === name || fileStem(item.title) === fileStem(name)));
          if (hit && hit.resourceRef.kind === "asset" && !seen.has(hit.resourceRef.id)) {
            seen.add(hit.resourceRef.id);
            images.push({ assetId: hit.resourceRef.id, name: hit.title });
          }
        }
      }
      images.sort((a, b) => naturalCompare(a.name, b.name));
      if (!images.length) {
        setError(res.failed.length ? `未导入可用图片：${res.failed[0].displayName}（${res.failed[0].error}）` : "所选位置未发现可用的图片文件（png/jpg/jpeg/webp）。");
        return;
      }
      attachImagesInOrder(images);
      invalidateRuns(projectId, { library: true });
      emitToast(`已载入 ${images.length} 张分镜图（按自然顺序排列）`, "success");
    } catch (cause) {
      setError(`导入图片失败：${normalizeProductError(cause).message}`);
    } finally {
      setImportingImages(false);
    }
  };

  const openLibraryPicker = async (target: PickerTarget) => {
    setPickerTarget(target);
    setLibrarySelected([]);
    setLibraryQuery("");
    if (typeof productClient.library?.list !== "function") return;
    setLibraryLoading(true);
    try {
      const res = await productClient.library.list(projectId, {
        category: "images", keyword: null, favoriteOnly: null, tagId: null, sourceKind: null, cursor: null, limit: 200,
      });
      setLibraryItems(res.items.filter(item => item.resourceRef.kind === "asset"));
    } catch (cause) {
      setError(`读取素材库失败：${normalizeProductError(cause).message}`);
    } finally {
      setLibraryLoading(false);
    }
  };

  const pickFromLibraryItem = (item: LibraryItem) => {
    if (item.resourceRef.kind !== "asset" || !pickerTarget) return;
    const img: BoardImage = { assetId: item.resourceRef.id, name: item.title };
    if (pickerTarget.kind === "slot") {
      setRows(prev => prev.map(r => {
        if (r.key !== pickerTarget.rowKey) return r;
        if (pickerTarget.slot === "firstFrame") return { ...r, firstFrame: img };
        if (pickerTarget.slot === "lastFrame") return { ...r, lastFrame: img };
        if (r.references.some(x => x.assetId === img.assetId)) return r;
        return { ...r, references: [...r.references, img] };
      }));
      setPickerTarget(null);
      return;
    }
    setLibrarySelected(prev => prev.some(x => x.assetId === img.assetId) ? prev.filter(x => x.assetId !== img.assetId) : [...prev, img]);
  };

  const applyLibraryBulk = () => {
    if (!librarySelected.length) return;
    attachImagesInOrder(librarySelected);
    setPickerTarget(null);
    setLibrarySelected([]);
  };

  const applyPastedPrompts = (appendOnly: boolean) => {
    if (!parsedPaste.length) return;
    setCreatedCount(undefined);
    setError(undefined);
    setRows(prev => {
      const next = prev.map(r => ({ ...r, references: [...r.references] }));
      let cursor = 0;
      if (!appendOnly) {
        for (let i = 0; i < next.length && cursor < parsedPaste.length; i++) {
          const item = parsedPaste[cursor++];
          next[i].prompt = item.prompt;
          if (!next[i].name.trim()) next[i].name = item.name;
        }
      }
      while (cursor < parsedPaste.length) {
        const item = parsedPaste[cursor++];
        next.push({ key: nextBoardKey(), checked: true, name: item.name, prompt: item.prompt, references: [] });
      }
      return next;
    });
    setPasteText("");
    setPasteOpen(false);
    emitToast(`已按顺序填入 ${parsedPaste.length} 条提示词`, "success");
  };

  const moveRow = (index: number, delta: -1 | 1) => {
    const target = index + delta;
    setRows(prev => {
      if (target < 0 || target >= prev.length) return prev;
      const next = [...prev];
      [next[index], next[target]] = [next[target], next[index]];
      return next;
    });
  };

  const shiftImagesUpFrom = (index: number) => {
    setRows(prev => {
      const next = prev.map(r => ({ ...r, references: [...r.references] }));
      for (let i = index; i < next.length - 1; i++) {
        if (modeKey === "reference") {
          next[i].references = next[i + 1].references;
        } else {
          next[i].firstFrame = next[i + 1].firstFrame;
        }
      }
      if (next.length > 0) {
        if (modeKey === "reference") next[next.length - 1].references = [];
        else next[next.length - 1].firstFrame = undefined;
      }
      return next;
    });
  };

  const rowIssue = (row: BoardRow): string | undefined => {
    if (!row.checked) return undefined;
    if (!row.prompt.trim()) return "缺少提示词";
    if (modeKey === "image" && !row.firstFrame) return "单图视频需配首帧图";
    if (modeKey === "firstLast" && (!row.firstFrame || !row.lastFrame)) return "首尾帧模式需配齐首帧与尾帧";
    if (modeKey === "reference" && row.references.length === 0 && !row.prompt.includes("@")) return "混合参考需配参考图或 @实体";
    return undefined;
  };

  const checkedRows = rows.filter(r => r.checked);
  const invalidCheckedCount = checkedRows.filter(r => Boolean(rowIssue(r))).length;
  const canCommitBoard = Boolean(!committing && !importingImages && !retryBlocked && selectedGenerator && checkedRows.length > 0 && invalidCheckedCount === 0);

  const commitBoard = async () => {
    if (commitLock.current || !canCommitBoard || !selectedGenerator) return;
    commitLock.current = true;
    setCommitting(true);
    setError(undefined);
    setCreatedCount(undefined);
    const createdShotIds: string[] = [];
    const durationGroups = new Map<number, string[]>();
    let creatingShot = false;
    let writesCompleted = false;
    try {
      for (let i = 0; i < checkedRows.length; i++) {
        const row = checkedRows[i];
        setProgress(`正在创建并绑定第 ${i + 1} / ${checkedRows.length} 个镜头…`);
        creatingShot = true;
        const shot = await productClient.creation.createShot(projectId);
        creatingShot = false;
        // Record ownership before the next write, including a failed rename.
        createdShotIds.push(shot.id);
        const shotName = row.name.trim() || `镜头 ${String(i + 1).padStart(2, "0")}`;
        if (typeof productClient.creation.updateShot === "function") {
          await productClient.creation.updateShot(projectId, {
            shotId: shot.id,
            name: shotName,
            stage: "video",
            prompt: row.prompt.trim(),
          });
        } else {
          await productClient.creation.shotsPromptAssign(projectId, [shot.id], row.prompt.trim());
        }
        const dur = Math.min(MAX_SHOT_DURATION_SECONDS, Math.max(1, Math.round(row.durationSeconds ?? defaultDuration)));
        const bucket = durationGroups.get(dur) ?? [];
        bucket.push(shot.id);
        durationGroups.set(dur, bucket);

        const inputs: VideoInputAsset[] = [];
        if (modeKey === "image" && row.firstFrame) {
          inputs.push({ inputKey: "first_frame", ordinal: 0, assetId: row.firstFrame.assetId });
        } else if (modeKey === "firstLast") {
          if (row.firstFrame) inputs.push({ inputKey: "first_frame", ordinal: 0, assetId: row.firstFrame.assetId });
          if (row.lastFrame) inputs.push({ inputKey: "last_frame", ordinal: 0, assetId: row.lastFrame.assetId });
        } else if (modeKey === "reference" && row.references.length > 0) {
          row.references.forEach((img, ordinal) => inputs.push({ inputKey: "reference_images", ordinal, assetId: img.assetId }));
        }
        if (inputs.length > 0 && typeof productClient.creation.inputsSave === "function") {
          await productClient.creation.inputsSave({
            selection: { projectId, shotId: shot.id, selectionRef: selectedGenerator.selectionRef },
            expected: null,
            inputs,
          });
        }
      }
      if (typeof productClient.creation.shotsConfigure === "function") {
        setProgress("正在统一写入视频生成器与参数…");
        const preset = selectedGenerator.resolutionPresets?.find(pr => pr.id === presetId) ?? selectedGenerator.resolutionPresets?.[0];
        const durationField = selectedGenerator.fields.find(f => f.key === "duration_seconds" && (f.type === "integer" || f.type === "number"));
        for (const [dur, ids] of durationGroups.entries()) {
          const baseValues = Object.fromEntries(
            Object.entries(defaultGenerationValues({ fields: selectedGenerator.fields }))
              .filter(([, v]) => ["integer", "number", "seed_fixed", "seed_random"].includes(v.type)),
          ) as ShotInputValues;
          if (durationField) {
            baseValues.duration_seconds = { type: durationField.type === "number" ? "number" : "integer", value: dur };
          }
          if (preset) {
            baseValues.width = { type: "integer", value: preset.width };
            baseValues.height = { type: "integer", value: preset.height };
          }
          await productClient.creation.shotsConfigure(projectId, {
            shotIds: ids,
            selectionRef: selectedGenerator.selectionRef,
            values: baseValues,
          });
        }
      }
      writesCompleted = true;
      invalidateVideoInputs(projectId);
      invalidateRuns(projectId, { library: false });
      setCreatedCount(createdShotIds.length);
      setRows([]);
      emitToast(`已创建 ${createdShotIds.length} 个分镜并完成绑图与配参`, "success");
      await onImported();
    } catch (cause) {
      if (writesCompleted) {
        setError("已创建 " + createdShotIds.length + " 个镜头，但列表刷新失败；请手动刷新，不要重复导入。" + normalizeProductError(cause).message);
      } else {
        const retained: string[] = [];
        setProgress("正在撤回本次新建的镜头…");
        // Delete only IDs returned by this attempt; preserve existing images and shots.
        for (const id of [...createdShotIds].reverse()) {
          try {
            await productClient.creation.deleteShot(projectId, id);
          } catch {
            retained.push(id);
          }
        }
        invalidateVideoInputs(projectId);
        invalidateRuns(projectId, { library: false });
        if (creatingShot || retained.length > 0) {
          setRetryBlocked(true);
          const uncertain = creatingShot ? "一次创建请求结果无法确认。" : "";
          const residual = retained.length > 0 ? retained.length + " 个镜头未能撤回。" : "";
          setError("导入未完成：" + normalizeProductError(cause).message + "。" + uncertain + residual + "请返回分镜核查，暂不允许直接重试。");
        } else {
          setError("导入失败，已撤回本次新建的 " + createdShotIds.length + " 个镜头，可以重试。" + normalizeProductError(cause).message);
        }
      }
    } finally {
      commitLock.current = false;
      setCommitting(false);
      setProgress(undefined);
    }
  };

  const filteredLibrary = useMemo(() => {
    const q = libraryQuery.trim().toLowerCase();
    return q ? libraryItems.filter(i => i.title.toLowerCase().includes(q)) : libraryItems;
  }, [libraryItems, libraryQuery]);

  return (
    <div className="board-import" aria-label="可视化批量配对表">
      <div className="board-import-config">
        <label>
          视频生成器
          <select
            aria-label="配对表视频生成器"
            disabled={committing}
            value={selectionRef}
            onChange={e => {
              const g = generators.find(x => x.selectionRef === e.target.value);
              setSelectionRef(e.target.value);
              setPresetId(g?.resolutionPresets?.[0]?.id ?? "");
              if (g) {
                const nextMode = resolveBatchModeKey(g) ?? "image";
                setRows(prev => prev.map(r => {
                  if (nextMode === "reference" && r.references.length === 0 && r.firstFrame) {
                    return { ...r, references: [r.firstFrame] };
                  }
                  if (nextMode !== "reference" && !r.firstFrame && r.references[0]) {
                    return { ...r, firstFrame: r.references[0] };
                  }
                  return r;
                }));
              }
            }}
          >
            <option value="">请选择视频生成器</option>
            {generators.map(g => (
              <option key={g.selectionRef} value={g.selectionRef} disabled={!g.availability}>
                {g.name} · {modes[resolveBatchModeKey(g) ?? "image"]} · v{g.version}{g.availability ? "" : "（不可用）"}
              </option>
            ))}
          </select>
        </label>
        <label>
          默认时长（秒）
          <input
            aria-label="配对表默认时长"
            type="number"
            min={1}
            max={MAX_SHOT_DURATION_SECONDS}
            disabled={committing}
            value={defaultDuration}
            onChange={e => setDefaultDuration(Math.min(MAX_SHOT_DURATION_SECONDS, Math.max(1, Number(e.target.value) || 5)))}
          />
        </label>
        {selectedGenerator?.resolutionPresets?.length ? (
          <label>
            画幅与分辨率
            <select aria-label="配对表分辨率" disabled={committing} value={presetId} onChange={e => setPresetId(e.target.value)}>
              {selectedGenerator.resolutionPresets.map(pr => (
                <option key={pr.id} value={pr.id}>{pr.label} · {pr.width} × {pr.height}</option>
              ))}
            </select>
          </label>
        ) : null}
      </div>

      <div className="board-import-toolbar">
        <div className="board-import-toolbar-group">
          {modeKey !== "text" && <>
            <button type="button" className={rows.length ? undefined : "primary"} disabled={importingImages || committing} onClick={() => void importLocalImages(true)}>
              {importingImages ? "正在导入图片…" : "+ 导入图片文件夹"}
            </button>
            <button type="button" disabled={importingImages || committing} onClick={() => void importLocalImages(false)}>+ 选多张图片</button>
            <button type="button" disabled={importingImages || committing} onClick={() => void openLibraryPicker({ kind: "bulk" })}>从素材库挑选</button>
          </>}
          <button type="button" className={modeKey === "text" || rows.some(r => !r.prompt.trim()) ? "primary" : undefined} disabled={committing} onClick={() => setPasteOpen(v => !v)}>
            {pasteOpen ? "收起粘贴提示词" : "粘贴批量提示词"}
          </button>
        </div>
        <div className="board-import-toolbar-group">
          <button type="button" disabled={committing} onClick={() => setRows(prev => [...prev, { key: nextBoardKey(), checked: true, name: `镜头 ${String(prev.length + 1).padStart(2, "0")}`, prompt: "", references: [] }])}>+ 加一行</button>
          {rows.length > 0 && <button type="button" disabled={committing} onClick={() => { setRows([]); setCreatedCount(undefined); }}>清空表格</button>}
        </div>
      </div>

      {pasteOpen && (
        <div className="board-import-drawer" aria-label="批量粘贴提示词区">
          <div className="board-import-drawer-head">
            <label>默认镜名前缀<input value={pastePrefix} maxLength={40} onChange={e => setPastePrefix(e.target.value)} /></label>
            <label><input type="checkbox" checked={pasteLineMode} onChange={e => setPasteLineMode(e.target.checked)} /> 按每行一条拆分（默认空行分段 / JSON / Markdown）</label>
          </div>
          <textarea
            aria-label="粘贴批量提示词"
            className="folder-import-paste-input"
            rows={6}
            value={pasteText}
            onChange={e => setPasteText(e.target.value)}
            placeholder={'直接粘贴 AI 生成的多条提示词，会按顺序自动填到上方分镜图右侧：\n• 支持空行分段、每行一条、编号列表（1. / 镜头1：）\n• 支持 JSON 数组、{"shots":[...]} 或 Markdown 代码块'}
          />
          <div className="board-import-toolbar">
            <span>已识别 {parsedPaste.length} 条提示词</span>
            <div className="board-import-toolbar-group">
              {rows.length > 0 && <button type="button" disabled={!parsedPaste.length} onClick={() => applyPastedPrompts(true)}>追加为新行</button>}
              <button type="button" className="primary" disabled={!parsedPaste.length} onClick={() => applyPastedPrompts(false)}>
                按顺序填入配对表（{parsedPaste.length} 条）
              </button>
            </div>
          </div>
        </div>
      )}

      {pickerTarget && (
        <div className="board-import-drawer" aria-label="素材库图片选择">
          <div className="board-import-drawer-head">
            <strong>{pickerTarget.kind === "bulk" ? "从素材库按点击顺序多选分镜图" : "点击一张素材图填入该槽位"}</strong>
            <div className="board-import-toolbar-group">
              <input type="search" value={libraryQuery} onChange={e => setLibraryQuery(e.target.value)} placeholder="搜索素材文件名…" />
              {pickerTarget.kind === "bulk" && (
                <button type="button" className="primary" disabled={!librarySelected.length} onClick={applyLibraryBulk}>
                  填入配对表（{librarySelected.length} 张）
                </button>
              )}
              <button type="button" onClick={() => setPickerTarget(null)}>关闭</button>
            </div>
          </div>
          {libraryLoading ? <p role="status">正在读取项目素材库…</p> : filteredLibrary.length === 0 ? (
            <p>素材库中暂无匹配图片，可先点「+ 导入图片文件夹」。</p>
          ) : (
            <div className="board-import-lib-grid">
              {filteredLibrary.map(item => {
                if (item.resourceRef.kind !== "asset") return null;
                const selIdx = librarySelected.findIndex(x => x.assetId === item.resourceRef.id);
                return (
                  <button
                    key={item.resourceRef.id}
                    type="button"
                    className="board-import-lib-item"
                    aria-pressed={selIdx >= 0}
                    onClick={() => pickFromLibraryItem(item)}
                  >
                    {selIdx >= 0 && <em className="board-import-lib-badge">{selIdx + 1}</em>}
                    <BoardImageThumb projectId={projectId} assetId={item.resourceRef.id} name={item.title} />
                    <span title={item.title}>{item.title}</span>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      )}

      {(error || retryBlocked) && <p className="folder-import-error" role="alert">{error ?? "本次导入仍有镜头状态需要核查，请返回分镜核查后再导入；已停止直接重试。"}</p>}
      {progress && <p role="status">{progress}</p>}
      {createdCount !== undefined && (
        <div className="board-import-receipt" role="status">
          <strong>已完成：创建 {createdCount} 个分镜镜头，并绑定分镜图、视频生成器与参数（未自动启动 GPU）。</strong>
          <div className="board-import-toolbar-group">
            {onOpenBatch && <button type="button" className="primary" onClick={onOpenBatch}>去批量准备视频 / 加入生产队列</button>}
            <button type="button" onClick={onCancel}>返回分镜工作台</button>
          </div>
        </div>
      )}

      {rows.length === 0 && createdCount === undefined ? (
        <div className="board-import-empty">
          <p><strong>无需改文件名，也无需写 JSON —— 所见即所得配对分镜</strong></p>
          <p>① 点上方「+ 导入图片文件夹」载入分镜图（直接看缩略图） → ② 点「粘贴批量提示词」一键按顺序灌入右侧 → ③ 发现错位直接行内改词或「删图前移」对齐 → ④ 一键创建。</p>
        </div>
      ) : rows.length > 0 && (
        <div className="board-import-table">
          <table>
            <thead>
              <tr>
                <th>选</th>
                {modeKey !== "text" && <th>分镜图（点击放大）</th>}
                <th>镜头名称与提示词（可直接修改）</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row, idx) => {
                const issue = rowIssue(row);
                return (
                  <tr key={row.key} className={issue ? "board-import-row-invalid" : undefined}>
                    <td>
                      <label>
                        <input
                          type="checkbox"
                          aria-label={`勾选第 ${idx + 1} 行`}
                          checked={row.checked}
                          disabled={committing}
                          onChange={e => setRows(prev => prev.map(r => r.key === row.key ? { ...r, checked: e.target.checked } : r))}
                        />
                        {idx + 1}
                      </label>
                    </td>
                    {modeKey !== "text" && (
                      <td>
                        <div className="board-import-media-cell">
                          {modeKey === "reference" ? (
                            <>
                              {row.references.map(img => (
                                <div key={img.assetId} className="board-import-slot">
                                  <BoardImageThumb projectId={projectId} assetId={img.assetId} name={img.name} onZoom={(u, n) => setZoomed({ url: u, name: n })} />
                                  <small title={img.name}>{img.name}</small>
                                  <div className="board-import-slot-actions">
                                    <button type="button" disabled={committing} onClick={() => setRows(prev => prev.map(r => r.key === row.key ? { ...r, references: r.references.filter(x => x.assetId !== img.assetId) } : r))}>移除</button>
                                  </div>
                                </div>
                              ))}
                              <button type="button" className="board-import-slot-empty" disabled={committing} onClick={() => void openLibraryPicker({ kind: "slot", rowKey: row.key, slot: "reference" })}>+ 参考图</button>
                            </>
                          ) : (
                            <>
                              <div className="board-import-slot">
                                <span className="board-import-slot-label">{modeKey === "firstLast" ? "首帧" : "首帧图"}</span>
                                {row.firstFrame ? (
                                  <>
                                    <BoardImageThumb projectId={projectId} assetId={row.firstFrame.assetId} name={row.firstFrame.name} onZoom={(u, n) => setZoomed({ url: u, name: n })} />
                                    <small title={row.firstFrame.name}>{row.firstFrame.name}</small>
                                    <div className="board-import-slot-actions">
                                      <button type="button" disabled={committing} onClick={() => void openLibraryPicker({ kind: "slot", rowKey: row.key, slot: "firstFrame" })}>换图</button>
                                      <button type="button" disabled={committing} onClick={() => setRows(prev => prev.map(r => r.key === row.key ? { ...r, firstFrame: undefined } : r))}>清</button>
                                    </div>
                                  </>
                                ) : (
                                  <button type="button" className="board-import-slot-empty" disabled={committing} onClick={() => void openLibraryPicker({ kind: "slot", rowKey: row.key, slot: "firstFrame" })}>+ 选首帧</button>
                                )}
                              </div>
                              {modeKey === "firstLast" && (
                                <div className="board-import-slot">
                                  <span className="board-import-slot-label">尾帧</span>
                                  {row.lastFrame ? (
                                    <>
                                      <BoardImageThumb projectId={projectId} assetId={row.lastFrame.assetId} name={row.lastFrame.name} onZoom={(u, n) => setZoomed({ url: u, name: n })} />
                                      <small title={row.lastFrame.name}>{row.lastFrame.name}</small>
                                      <div className="board-import-slot-actions">
                                        <button type="button" disabled={committing} onClick={() => void openLibraryPicker({ kind: "slot", rowKey: row.key, slot: "lastFrame" })}>换图</button>
                                        <button type="button" disabled={committing} onClick={() => setRows(prev => prev.map(r => r.key === row.key ? { ...r, lastFrame: undefined } : r))}>清</button>
                                      </div>
                                    </>
                                  ) : (
                                    <button type="button" className="board-import-slot-empty" disabled={committing} onClick={() => void openLibraryPicker({ kind: "slot", rowKey: row.key, slot: "lastFrame" })}>+ 选尾帧</button>
                                  )}
                                </div>
                              )}
                            </>
                          )}
                        </div>
                      </td>
                    )}
                    <td>
                      <div className="board-import-prompt-cell">
                        <div className="board-import-name-row">
                          <input
                            aria-label={`第 ${idx + 1} 镜名称`}
                            value={row.name}
                            maxLength={80}
                            disabled={committing}
                            onChange={e => setRows(prev => prev.map(r => r.key === row.key ? { ...r, name: e.target.value } : r))}
                            placeholder={`镜头 ${String(idx + 1).padStart(2, "0")}`}
                          />
                          <input
                            aria-label={`第 ${idx + 1} 镜时长`}
                            type="number"
                            min={1}
                            max={MAX_SHOT_DURATION_SECONDS}
                            style={{ width: 62 }}
                            disabled={committing}
                            value={row.durationSeconds ?? defaultDuration}
                            title="单镜时长（秒）"
                            onChange={e => {
                              const n = Number(e.target.value);
                              setRows(prev => prev.map(r => r.key === row.key ? { ...r, durationSeconds: Number.isFinite(n) && n >= 1 ? Math.min(MAX_SHOT_DURATION_SECONDS, Math.round(n)) : undefined } : r));
                            }}
                          />
                        </div>
                        <textarea
                          aria-label={`第 ${idx + 1} 镜提示词`}
                          value={row.prompt}
                          disabled={committing}
                          onChange={e => setRows(prev => prev.map(r => r.key === row.key ? { ...r, prompt: e.target.value } : r))}
                          placeholder="输入或粘贴该镜头的视频提示词…"
                        />
                        {issue && <p className="board-import-row-err">{issue}</p>}
                      </div>
                    </td>
                    <td>
                      <div className="board-import-row-ops">
                        <button type="button" disabled={committing || idx === 0} title="整行上移" onClick={() => moveRow(idx, -1)}>↑ 上移</button>
                        <button type="button" disabled={committing || idx === rows.length - 1} title="整行下移" onClick={() => moveRow(idx, 1)}>↓ 下移</button>
                        {modeKey !== "text" && modeKey !== "firstLast" && idx < rows.length - 1 && (
                          <button type="button" disabled={committing} title="去掉当前行图片，把后面所有行的图片往前顺移一格（快速修正错位）" onClick={() => shiftImagesUpFrom(idx)}>删图前移</button>
                        )}
                        {modeKey === "firstLast" && (row.firstFrame || row.lastFrame) && (
                          <button type="button" disabled={committing} onClick={() => setRows(prev => prev.map(r => r.key === row.key ? { ...r, firstFrame: r.lastFrame, lastFrame: r.firstFrame } : r))}>互换首尾</button>
                        )}
                        <button type="button" disabled={committing} onClick={() => setRows(prev => prev.filter(r => r.key !== row.key))}>删除行</button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      {rows.length > 0 && (
        <div className="board-import-foot">
          <span>
            已勾选 {checkedRows.length} / {rows.length} 个镜头
            {invalidCheckedCount > 0 ? `（其中 ${invalidCheckedCount} 行待补全）` : " · 全部就绪"}
          </span>
          <button type="button" className="primary" disabled={!canCommitBoard} onClick={() => void commitBoard()}>
            {committing ? "正在批量创建…" : `一键创建 ${checkedRows.length} 个分镜并配参`}
          </button>
        </div>
      )}

      {zoomed && (
        <div className="board-import-zoom" role="dialog" aria-label={`预览 ${zoomed.name}`} onClick={() => setZoomed(null)}>
          <div className="board-import-zoom-card" onClick={e => e.stopPropagation()}>
            <div className="board-import-drawer-head">
              <strong>{zoomed.name}</strong>
              <button type="button" onClick={() => setZoomed(null)}>关闭</button>
            </div>
            <img src={zoomed.url} alt={zoomed.name} />
          </div>
        </div>
      )}
    </div>
  );
}
