import { emitToast } from "../../services/appEvents";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { MAX_SHOT_DURATION_SECONDS } from "../../product/shotDuration";
import { productClient } from "../../product/client";
import { defaultGenerator } from "../create/createModel";
import { normalizeProductError } from "../../product/errors";
import { invalidateVideoInputs } from "../../product/videoInputInvalidation";
import { defaultGenerationValues } from "../../stores/studioStore";
import type { BoardReceipt, GeneratorOption } from "../../product/types";
import { recordBoardEdits, type BoardDraftSession, type BoardImage, type BoardRow } from "./boardDraftSession";
import { toMediaByteArray, type LibraryItem } from "../../product/libraryTypes";
import type { ShotInputValues } from "../../types/shot";
import type { VideoInputAsset } from "../../types/shotVideoInput";

const modes: Record<string, string> = { text: "文生视频", image: "单图视频", firstLast: "首尾帧", reference: "混合参考" };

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

function pendingOperationKey(projectId: string) {return "ai-studio.board.operation:"+projectId;}
function readPendingOperation(projectId: string) {
  try {
    const id=localStorage.getItem(pendingOperationKey(projectId));
    return id && /^bdo_[0-9a-f-]{36}$/i.test(id) ? id : undefined;
  } catch {return undefined;}
}
function writePendingOperation(projectId: string,id: string|undefined) {
  try {
    if(id) localStorage.setItem(pendingOperationKey(projectId),id);
    else localStorage.removeItem(pendingOperationKey(projectId));
  } catch { /* The same-session operation and durable backend receipt still remain available. */ }
}

export function VisualBatchBoard(props: {
  projectId: string;
  session: BoardDraftSession;
  onImported: (shotIds: readonly string[]) => unknown;
  onCancel: () => void;
  onOpenBatch?: () => void;
  onBusyChange: (busy: boolean) => void;
}) {
  const { projectId, session, onImported, onCancel, onOpenBatch, onBusyChange } = props;
  const [generators, setGenerators] = useState<GeneratorOption[]>([]);
  const [options, setOptions] = useState(session.options ?? { selectionRef: "", presetId: "", defaultDuration: 5 });
  const { selectionRef, presetId, defaultDuration } = options;
  function changeOptions(next: typeof options, userEdit = false) {
    const previous = session.options;
    if (userEdit && (previous?.selectionRef !== next.selectionRef || previous?.presetId !== next.presetId
      || previous?.defaultDuration !== next.defaultDuration)) session.optionsRevision++;
    session.options = next;
    setOptions(next);
  }
  const [rows, publishRows] = useState(session.rows);
  // Publish from the same write as the session, not a passive effect: the
  // dialog may close before the next render. Unchecking a row never saves it.
  function syncDraftGuard() {
    session.onDirtyChange?.(session.projectId, session.rows.length > 0 || session.pasteText.trim().length > 0);
  }
  function setRows(update: (previous: BoardRow[]) => BoardRow[]) {
    const previous = session.rows;
    session.rows = recordBoardEdits(previous, update(previous));
    syncDraftGuard();
    publishRows(session.rows);
  }
  const [importingImages, setImportingImages] = useState(false);
  const [pasteOpen, setPasteOpen] = useState(Boolean(session.pasteText));
  const [pasteText, publishPasteText] = useState(session.pasteText);
  function setPasteText(text: string) {
    session.pasteText = text;
    syncDraftGuard();
    publishPasteText(text);
  }
  const [pasteLineMode, setPasteLineMode] = useState(session.pasteLineMode);
  const [pastePrefix, setPastePrefix] = useState(session.pastePrefix);
  const [pickerTarget, setPickerTarget] = useState<PickerTarget | null>(null);
  const [libraryItems, setLibraryItems] = useState<LibraryItem[]>([]);
  const [libraryLoading, setLibraryLoading] = useState(false);
  const [libraryQuery, setLibraryQuery] = useState("");
  const [librarySource, setLibrarySource] = useState<import("../../product/libraryTypes").LibrarySourceKind>("all");
  const [libraryCursor, setLibraryCursor] = useState<import("../../product/libraryTypes").LibraryCursor | null>(null);
  const libraryOwner = useMemo(() => ({ projectId, pickerTarget, libraryQuery, librarySource }), [projectId,pickerTarget,libraryQuery,librarySource]);
  const liveLibrary = useRef(libraryOwner);
  liveLibrary.current = libraryOwner;
  const readLibraryRef = useRef<(more?: boolean) => void>(()=>{});
  const projectScope = useMemo(() => ({ projectId }), [projectId]);
  const liveProject = useRef<typeof projectScope | null>(projectScope);
  useLayoutEffect(() => {
    liveProject.current = projectScope;
    return () => { liveProject.current = null; };
  }, [projectScope]);
  const [librarySelected, setLibrarySelected] = useState<BoardImage[]>([]);
  const [committing, setCommitting] = useState(false);
  const commitLock = useRef(false);
  const [pendingOperation, setPendingOperation] = useState(() => session.pending?.request.operationId ?? readPendingOperation(projectId));
  const [retryBlocked, setRetryBlocked] = useState(Boolean(pendingOperation));
  const [recentReceipt, setRecentReceipt] = useState<BoardReceipt | null>(null);
  const [progress, setProgress] = useState<string>();
  const [error, setError] = useState<string>();
  const [createdCount, setCreatedCount] = useState<number>();
  const [zoomed, setZoomed] = useState<{ url: string; name: string } | null>(null);

  useEffect(() => {
    onBusyChange(committing || importingImages);
  }, [committing, importingImages, onBusyChange]);

  useEffect(() => {
    let alive = true;
    if (typeof productClient.creation?.generatorsList !== "function") return;
    void productClient.creation.generatorsList(projectId, "video").then(list => {
      if (!alive) return;
      const videoList = list.filter(g => (g.mediaKind ?? "video") === "video");
      setGenerators(videoList);
      const available = videoList.filter(g => g.availability);
      const preferred = defaultGenerator(videoList)
        ?? (videoList.every(option => option.selectionSource === undefined)
          ? available.find(g => ["I2V", "REF2VA", "FIRST_LAST"].includes((g.mode ?? "").toUpperCase())) ?? available[0]
          : undefined);
      const blocked = videoList.find(option => option.selectionSource === "projectDefault" && !option.availability);
      if (blocked) setError(blocked.availabilityReason ?? "项目默认生成器已失效，请手动选择版本。");
      if (preferred && !session.options) {
        const durField = preferred.fields.find(f => f.key === "duration_seconds" && (f.type === "integer" || f.type === "number"));
        const def = durField && "default" in durField && typeof durField.default === "number" ? Math.round(durField.default) : 5;
        changeOptions({ selectionRef: preferred.selectionRef, presetId: preferred.resolutionPresets?.[0]?.id ?? "",
          defaultDuration: Math.min(MAX_SHOT_DURATION_SECONDS, Math.max(1, def)) });
      }
    }).catch(cause => {
      if (alive) setError(normalizeProductError(cause).message);
    });
    return () => { alive = false; };
  }, [projectId, session]);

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
    const owner = liveProject.current;
    if (!owner) return;
    setImportingImages(true);
    setError(undefined);
    try {
      const res = await productClient.creation.assetsImport(projectId, folder);
      if (liveProject.current !== owner || res.cancelled) return;
      const images: BoardImage[] = res.items
        ? res.items.flatMap(item => item.status !== "failed" && item.assetId && item.mediaKind === "image"
          ? [{ assetId: item.assetId, name: item.displayName }] : [])
        : res.imported.filter(asset => asset.mediaKind === "image").map(asset => ({ assetId: asset.id, name: asset.name }));
      images.sort((a, b) => naturalCompare(a.name, b.name));
      if (!images.length) {
        setError(res.failed.length ? `未导入可用图片：${res.failed[0].displayName}（${res.failed[0].error}）` : "所选位置未发现可用的图片文件（png/jpg/jpeg/webp）。");
        return;
      }
      attachImagesInOrder(images);
      emitToast(`已载入 ${images.length} 张分镜图（按自然顺序排列）`, "success");
    } catch (cause) {
      if (liveProject.current === owner) setError("导入图片失败：" + normalizeProductError(cause).message);
    } finally {
      if (liveProject.current === owner) setImportingImages(false);
    }
  };

  const openLibraryPicker = (target: PickerTarget) => {
    setPickerTarget(target);
    setLibrarySelected([]);
    setLibraryQuery("");
    setLibrarySource("all");
  };
  useEffect(() => {
    if (!libraryOwner.pickerTarget || typeof productClient.library?.list !== "function") return;
    let active = true;
    let running = false;
    let cursor: import("../../product/libraryTypes").LibraryCursor | null = null;
    const current = () => active && liveLibrary.current === libraryOwner;
    setLibraryItems([]); setLibraryCursor(null);
    async function read(more = false) {
      if (!current() || running || (more && !cursor)) return;
      running = true; setLibraryLoading(true);
      try {
        const res = await productClient.library.list(libraryOwner.projectId, {
          category:"images", keyword:libraryOwner.libraryQuery.trim() || null, favoriteOnly:null, tagId:null,
          sourceKind:libraryOwner.librarySource === "all" ? null : libraryOwner.librarySource,
          cursor:more ? cursor : null, limit:100,
        });
        if (!current()) return;
        cursor = res.nextCursor ?? null;
        setLibraryCursor(cursor);
        setLibraryItems(previous => {
          const merged = new Map((more ? previous : []).map(item=>[item.resourceRef.id,item]));
          for (const item of res.items) if (item.resourceRef.kind === "asset") merged.set(item.resourceRef.id,item);
          return [...merged.values()];
        });
      } catch (cause) {
        if (current()) setError("读取素材库失败：" + normalizeProductError(cause).message);
      } finally {
        if (current()) { running = false; setLibraryLoading(false); }
      }
    }
    readLibraryRef.current = more => void read(more);
    let timer: ReturnType<typeof setTimeout> | undefined;
    if (libraryOwner.libraryQuery) timer = setTimeout(()=>void read(),180);
    else void read();
    return () => {active=false; clearTimeout(timer); readLibraryRef.current=()=>{};};
  },[libraryOwner]);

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
  const canCommitBoard = Boolean(!committing && !importingImages && !pendingOperation && !retryBlocked && selectedGenerator && checkedRows.length > 0 && invalidCheckedCount === 0);

  async function acceptBoardReceipt(receipt: BoardReceipt, owner: typeof projectScope, expectedId: string) {
    const submission = session.pending;
    if (liveProject.current !== owner || session.projectId !== owner.projectId || receipt.projectId !== owner.projectId
      || receipt.operationId !== expectedId || (submission && (submission.request.operationId !== expectedId
        || submission.rows.size !== receipt.shotIds.length))) return false;
    // Without a same-session snapshot (e.g. after a restart), a receipt is
    // informative only. New input must never be matched by position or name.
    if (submission) setRows(previous => previous.flatMap(row => {
      const sent = submission.rows.get(row.key);
      if (!sent) return [row];
      if (sent.revision === (row.revision ?? 0) && submission.optionsRevision === session.optionsRevision) return [];
      return [{ ...row, checked: false, committedShotId: receipt.shotIds[sent.index] }];
    }));
    writePendingOperation(owner.projectId,undefined);
    session.pending = undefined;
    setPendingOperation(undefined); setRetryBlocked(false); setRecentReceipt(receipt);
    invalidateVideoInputs(owner.projectId);
    setCreatedCount(receipt.shotIds.length);
    emitToast("已创建 " + receipt.shotIds.length + " 个分镜并完成绑图与配参", "success");
    try { await onImported(receipt.shotIds); }
    catch (cause) {
      if (liveProject.current === owner) setError("镜头已创建，但列表刷新失败。请手动刷新，不要重复提交。"+normalizeProductError(cause).message);
    }
    return true;
  }

  const checkBoardReceipt = async (replay = false) => {
    if (committing || commitLock.current || !pendingOperation) return;
    const owner=liveProject.current, id=pendingOperation;
    if (!owner) return;
    commitLock.current=true; setCommitting(true); setError(undefined);
    try {
      const current=await productClient.creation.boardReceipt(owner.projectId,id);
      if (liveProject.current!==owner) return;
      if (current) {
        if (!await acceptBoardReceipt(current,owner,id)) throw {code:"BOARD_OPERATION_CONFLICT"};
        return;
      }
      const owned=session.pending;
      if (replay && owned?.request.operationId===id && owned.request.projectId===owner.projectId) {
        const receipt=await productClient.creation.boardCommit(owned.request);
        if (!await acceptBoardReceipt(receipt,owner,id) && liveProject.current===owner) throw {code:"BOARD_OPERATION_CONFLICT"};
      } else {
        setError("未找到已完成的回执，本次可能尚未提交或仍在写入。请核对后，再决定是否重试同一操作。");
      }
    } catch (cause) {
      if (liveProject.current===owner) setError("核对本次回执失败："+normalizeProductError(cause).message);
    } finally { commitLock.current=false; if (liveProject.current===owner) setCommitting(false); }
  };

  const closeUncommittedBoard = async () => {
    if (committing || commitLock.current || !pendingOperation) return;
    const owner=liveProject.current, id=pendingOperation;
    if (!owner) return;
    commitLock.current=true; setCommitting(true); setError(undefined);
    try {
      const current=await productClient.creation.boardCloseUncommitted(owner.projectId,id);
      if (liveProject.current!==owner) return;
      if (current) {
        if (!await acceptBoardReceipt(current,owner,id)) throw {code:"BOARD_OPERATION_CONFLICT"};
        return;
      }
      writePendingOperation(owner.projectId,undefined);
      session.pending=undefined;
      setPendingOperation(undefined);
      setRetryBlocked(false);
      setProgress("确认这次没有写入镜头，原操作已关闭，可以重新提交。");
    } catch (cause) {
      if (liveProject.current===owner) setError("没能确认操作已关闭，请不要用新编号重试。"+normalizeProductError(cause).message);
    } finally { commitLock.current=false; if (liveProject.current===owner) setCommitting(false); }
  };

  const showLatestBoardReceipt = async () => {
    const owner=liveProject.current;
    if (!owner) return;
    try {
      const page=await productClient.creation.boardReceipts(owner.projectId);
      if (liveProject.current!==owner) return;
      const receipt=page.items.find(item=>item.projectId===owner.projectId);
      setRecentReceipt(receipt??null);
      if (!receipt) setError("这个项目还没有已完成的看板回执。");
    } catch (cause) { if(liveProject.current===owner) setError(normalizeProductError(cause).message); }
  };

  const commitBoard = async () => {
    if (commitLock.current || !canCommitBoard || !selectedGenerator) return;
    const owner=liveProject.current;
    if (!owner) return;
    const preset=selectedGenerator.resolutionPresets?.find(pr=>pr.id===presetId) ?? selectedGenerator.resolutionPresets?.[0];
    const durationField=selectedGenerator.fields.find(f=>f.key==="duration_seconds" && (f.type==="integer" || f.type==="number"));
    const requestRows=checkedRows.map((row,index)=>{
      const inputs: VideoInputAsset[]=[];
      if ((modeKey==="image" || modeKey==="firstLast") && row.firstFrame) {
        inputs.push({inputKey:"first_frame",ordinal:0,assetId:row.firstFrame.assetId});
      }
      if (modeKey==="firstLast" && row.lastFrame) inputs.push({inputKey:"last_frame",ordinal:0,assetId:row.lastFrame.assetId});
      if (modeKey==="reference") row.references.forEach((img,ordinal)=>inputs.push({inputKey:"reference_images",ordinal,assetId:img.assetId}));
      const values=Object.fromEntries(Object.entries(defaultGenerationValues({fields:selectedGenerator.fields}))
        .filter(([,v])=>["integer","number","seed_fixed","seed_random"].includes(v.type))) as ShotInputValues;
      const duration=Math.min(MAX_SHOT_DURATION_SECONDS,Math.max(1,Math.round(row.durationSeconds??defaultDuration)));
      if (durationField) values.duration_seconds={type:durationField.type==="number"?"number":"integer",value:duration};
      if (preset) {values.width={type:"integer",value:preset.width}; values.height={type:"integer",value:preset.height};}
      return {name:row.name.trim() || "镜头 "+String(index+1).padStart(2,"0"),prompt:row.prompt.trim(),values,inputs};
    });
    const selectionRef=selectedGenerator.selectionRef;
    const id="bdo_"+crypto.randomUUID();
    const request={projectId:owner.projectId,operationId:id,selectionRef,rows:requestRows};
    session.pending={request, optionsRevision: session.optionsRevision,
      rows: new Map(checkedRows.map((row,index) => [row.key, { revision: row.revision ?? 0, index }]))};
    writePendingOperation(owner.projectId,id); setPendingOperation(id);
    commitLock.current=true; setCommitting(true); setError(undefined); setCreatedCount(undefined);
    setProgress("正在一次提交 "+requestRows.length+" 个分镜…");
    try {
      const receipt=await productClient.creation.boardCommit(request);
      if (!await acceptBoardReceipt(receipt,owner,id) && liveProject.current===owner) throw {code:"BOARD_OPERATION_CONFLICT"};
    } catch (cause) {
      if (liveProject.current!==owner) return;
      const problem=normalizeProductError(cause);
      if (["BOARD_ROW_INVALID","GENERATOR_UNAVAILABLE","STALE_PREVIEW","INVALID_INPUT"].includes(problem.code)) {
        session.pending=undefined; writePendingOperation(owner.projectId,undefined); setPendingOperation(undefined);
        setError(problem.details.inputRow
          ? "第 "+problem.details.inputRow+" 行："+(problem.details.inputReason ?? "输入无法确认")+"。"+problem.message
          : problem.message);
      } else {
        setRetryBlocked(true);
        setError("提交结果暂无法确认。请先核对本次回执，不要用新编号再次创建。");
      }
    } finally {
      commitLock.current=false;
      if (liveProject.current===owner) {setCommitting(false); setProgress(undefined);}
    }
  };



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
              changeOptions({ ...options, selectionRef: e.target.value, presetId: g?.resolutionPresets?.[0]?.id ?? "" }, true);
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
            onChange={e => changeOptions({ ...options, defaultDuration: Math.min(MAX_SHOT_DURATION_SECONDS, Math.max(1, Number(e.target.value) || 5)) }, true)}
          />
        </label>
        {selectedGenerator?.resolutionPresets?.length ? (
          <label>
            画幅与分辨率
            <select aria-label="配对表分辨率" disabled={committing} value={presetId} onChange={e => changeOptions({ ...options, presetId: e.target.value }, true)}>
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
          {rows.length > 0 && <button type="button" disabled={committing} onClick={() => { setRows(() => []); setCreatedCount(undefined); }}>清空表格</button>}
        </div>
      </div>

      {pasteOpen && (
        <div className="board-import-drawer" aria-label="批量粘贴提示词区">
          <div className="board-import-drawer-head">
            <label>默认镜名前缀<input value={pastePrefix} maxLength={40} onChange={e => { session.pastePrefix = e.target.value; setPastePrefix(session.pastePrefix); }} /></label>
            <label><input type="checkbox" checked={pasteLineMode} onChange={e => { session.pasteLineMode = e.target.checked; setPasteLineMode(session.pasteLineMode); }} /> 按每行一条拆分（默认空行分段 / JSON / Markdown）</label>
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
              <label>来源 <select aria-label="图片来源" value={librarySource} onChange={e=>setLibrarySource(e.target.value as typeof librarySource)}>
                <option value="all">全部</option><option value="source">导入图片</option><option value="generated">生成图片</option>
              </select></label>
              {pickerTarget.kind === "bulk" && (
                <button type="button" className="primary" disabled={!librarySelected.length} onClick={applyLibraryBulk}>
                  填入配对表（{librarySelected.length} 张）
                </button>
              )}
              <button type="button" onClick={() => setPickerTarget(null)}>关闭</button>
            </div>
          </div>
          {libraryLoading && !libraryItems.length ? <p role="status">正在读取项目素材库…</p> : libraryItems.length === 0 ? (
            <p>素材库中暂无匹配图片，可先点「+ 导入图片文件夹」。</p>
          ) : (
            <div className="board-import-lib-grid">
              {libraryItems.map(item => {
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
          {libraryCursor && <button type="button" disabled={libraryLoading} onClick={()=>readLibraryRef.current(true)}>加载更多图片</button>}
        </div>
      )}

      {(error || retryBlocked) && <p className="folder-import-error" role="alert">{error ?? "本次导入仍有镜头状态需要核查，请返回分镜核查后再导入；已停止直接重试。"}</p>}
      {progress && <p role="status">{progress}</p>}
      {retryBlocked && pendingOperation && <div className="board-import-toolbar-group">
        <button type="button" disabled={committing} onClick={()=>void checkBoardReceipt()}>核对本次回执</button>
        {session.pending && <button type="button" disabled={committing} onClick={()=>void checkBoardReceipt(true)}>核对后重试同一操作</button>}
        <button type="button" disabled={committing} onClick={()=>void closeUncommittedBoard()}>若尚未写入，关闭本次操作</button>
      </div>}
      <button type="button" className="quiet-button" disabled={committing} onClick={()=>void showLatestBoardReceipt()}>查看最近看板回执</button>
      {recentReceipt && createdCount === undefined && <div className="board-import-receipt" role="status">
        <strong>最近一次看板创建 {recentReceipt.shotIds.length} 个镜头。</strong>
        <button type="button" onClick={()=>void onImported(recentReceipt.shotIds)}>查看这些镜头</button>
      </div>}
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
                        {row.committedShotId && <p className="board-import-row-err">原镜头已创建，后续编辑未提交。再次勾选会新建镜头，不会覆盖原镜头。</p>}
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
