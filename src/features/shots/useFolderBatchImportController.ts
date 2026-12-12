import { emitStoryEntitiesChanged, emitToast } from "../../services/appEvents";
import { useEffect, useRef, useState } from "react";
import type { GeneratorOption } from "../../product/types";
import type { FolderImportLegacyDefaults } from "../../types/folderBatchImport";
import { productClient } from "../../product/client";
import { invalidateRuns } from "../../product/runInvalidation";
import { invalidateVideoInputs } from "../../product/videoInputInvalidation";
import { IpcError } from "../../services/ipc";
import { toUserMessage } from "../../i18n/errorMessages";
function importError(e:unknown):string {if(e instanceof IpcError && typeof e.details==="object" && e.details!==null && "code" in e.details && typeof e.details.code==="string")return e.message || toUserMessage(e);return toUserMessage(e);}
import type { FolderImportPreview, FolderImportResult, FolderImportRow } from "../../types/folderBatchImport";

const noOverrides: FolderImportLegacyDefaults = { selectionRef: "", durationSeconds: 0, width: 0, height: 0 };

function uniqueRows(rows: readonly FolderImportRow[]) {
  const unique = new Map<string, FolderImportRow>();
  const duplicates = new Set<string>();
  for (const row of rows) {
    const key = row.selectionKey ?? row.rowKey;
    if (unique.has(key)) duplicates.add(key);
    unique.set(key, row);
  }
  for (const key of duplicates) unique.delete(key);
  return unique;
}

/** Ephemeral import session only; never owns a Shot or Studio Store draft. */
export function useFolderBatchImportController(projectId: string, onImported: () => unknown) {
  const [uiProject,setUiProject]=useState(projectId);
  const [preview, setPreview] = useState<FolderImportPreview>();
  const [result, setResult] = useState<FolderImportResult>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState<"pick" | "rescan" | "commit">();
  const [suffix, setSuffix] = useState("");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [newlyValid, setNewlyValid] = useState<Set<string>>(new Set());
  const [createQueue, setCreateQueue] = useState(true);
  const [autoStart, setAutoStart] = useState(false);
  const [legacy,setLegacy]=useState<FolderImportLegacyDefaults>({selectionRef:"",durationSeconds:6,width:0,height:0});
  const [validatedLegacy,setValidatedLegacy]=useState("");
  const [generators,setGenerators]=useState<GeneratorOption[]>([]);
  const legacyRef=useRef(legacy);legacyRef.current=legacy;
  const scope = useRef(projectId); scope.current = projectId;
  const operation = useRef(0); const locked = useRef(false); const mounted = useRef(true);
  const session = useRef<{ project: string; id: string } | undefined>(undefined);
  const autoInitSession = useRef("");
  const imported = useRef(onImported); imported.current = onImported;
  const discard = (id: string) => { void productClient.folderImport.discard(id).catch(() => { /* backend TTL owns abandoned previews */ }); };
  useEffect(() => {
    setUiProject(projectId);
    mounted.current = true; locked.current = false; operation.current++;
    setPreview(undefined); setResult(undefined); setError(undefined); setBusy(undefined);
    setSuffix(""); setSelected(new Set()); setNewlyValid(new Set()); setAutoStart(false); setCreateQueue(true);setLegacy({selectionRef:"",durationSeconds:6,width:0,height:0});setValidatedLegacy("");setGenerators([]);
    return () => { mounted.current = false; operation.current++; if (session.current?.project === projectId) { discard(session.current.id); session.current = undefined; } };
  }, [projectId]);
  const ownsPreview=Boolean(preview && session.current?.project===projectId && uiProject===projectId);
  const legacyMode=Boolean(ownsPreview && preview?.formatSource!=="manifest");
  const autoFolderMode=Boolean(ownsPreview && preview?.formatSource==="folder-auto");
  useEffect(()=>{let cancelled=false;const project=projectId;void productClient.creation.generatorsList(project,"video").then(options=>{if(!cancelled && scope.current===project)setGenerators(options.filter(o=>o.mediaKind==="video"));}).catch(e=>{if(!cancelled && scope.current===project && legacyMode)setError(importError(e));});return()=>{cancelled=true;};},[projectId,legacyMode]);
  const current = (project: string, ticket: number) => mounted.current && scope.current === project && operation.current === ticket;
  const accept = (p: FolderImportPreview, revalidate = false, selectAllValid = false) => {
    const previousRows = uniqueRows(preview?.rows ?? []);
    const nextRows = uniqueRows(p.rows);
    setNewlyValid(new Set(revalidate && !selectAllValid
      ? [...nextRows].filter(([key, row]) => !row.errors.length && previousRows.get(key)?.errors.length).map(([, row]) => row.rowKey)
      : []));
    session.current = { project: projectId, id: p.sessionId }; setPreview(p); setResult(undefined);
    setSelected(previous => new Set(
      !revalidate || selectAllValid
        ? p.rows.filter(row => !row.errors.length).map(row => row.rowKey)
        : [...nextRows].filter(([key, row]) => {
          const old = previousRows.get(key);
          return !row.errors.length && old !== undefined && previous.has(old.rowKey);
        }).map(([, row]) => row.rowKey),
    ));
    if (!revalidate) setCreateQueue(p.createQueueDefault); setAutoStart(false); setSuffix(p.nameSuffix ?? "");setValidatedLegacy(p.formatSource==="manifest"?"":JSON.stringify(legacyRef.current));
  };
  const begin = (kind: "pick" | "rescan" | "commit") => {
    if (locked.current) return;
    locked.current = true; const ticket = ++operation.current; setBusy(kind); setError(undefined);
    return ticket;
  };
  const finish = (project: string, ticket: number) => { if (current(project, ticket)) { locked.current = false; setBusy(undefined); } };
  const resetLegacy = (p: FolderImportPreview) => {
    autoInitSession.current = "";
    const defaults = p.formatSource === "folder-auto" ? noOverrides : { ...noOverrides, durationSeconds: 6 };
    legacyRef.current = defaults;
    setLegacy(defaults);
  };
  const pick = async () => {
    const project = projectId, ticket = begin("pick"); if (ticket === undefined) return;
    try {
      const p = await productClient.folderImport.pick(project);
      if (!current(project, ticket)) { if (p) discard(p.sessionId); return; }
      if (p) { if (session.current) discard(session.current.id); resetLegacy(p); accept(p); }
    } catch (e) { if (current(project, ticket)) setError(importError(e)); }
    finally { finish(project, ticket); }
  };
  const pickPath = async (folderPath: string) => {
    const project = projectId, ticket = begin("pick"); if (ticket === undefined) return;
    try {
      const p = await productClient.folderImport.pickPath(project, folderPath);
      if (!current(project, ticket)) { discard(p.sessionId); return; }
      if (session.current) discard(session.current.id);
      resetLegacy(p);
      accept(p);
    } catch (e) { if (current(project, ticket)) setError(importError(e)); }
    finally { finish(project, ticket); }
  };
  const rescan = async (overrideLegacy?: FolderImportLegacyDefaults, selectAllValid = false) => {
    if (!ownsPreview || !preview || result) return;
    const project = projectId, ticket = begin("rescan"); if (ticket === undefined) return;
    const activeLegacy = overrideLegacy ?? legacyRef.current;
    if (overrideLegacy) { legacyRef.current = overrideLegacy; setLegacy(overrideLegacy); }
    const passLegacy = legacyMode && (!autoFolderMode
      || Boolean(activeLegacy.selectionRef || activeLegacy.durationSeconds || activeLegacy.width || activeLegacy.height));
    try {
      const p = await productClient.folderImport.rescan(preview.sessionId, {
        nameSuffix: suffix || null, ...(passLegacy ? { legacy: activeLegacy } : {}),
      });
      if (current(project, ticket)) accept(p, true, selectAllValid);
    }
    catch (e) { if (current(project, ticket)) setError(importError(e)); }
    finally { finish(project, ticket); }
  };
  useEffect(() => {
    if (!autoFolderMode || !preview || busy || result || preview.autoDefaults?.selectionRef
      || legacyRef.current.selectionRef || autoInitSession.current === preview.sessionId
      || !preview.rows.length || !preview.rows.every(row => row.errors.some(issue => issue.code === "GENERATOR_UNAVAILABLE"))) return;
    const options = generators.filter(option => option.availability);
    const fallback = options.find(option => option.recommended)
      ?? options.find(option => ["I2V", "REF2VA"].includes((option.mode ?? "").toUpperCase()));
    if (!fallback) return;
    autoInitSession.current = preview.sessionId;
    void rescan({ ...noOverrides, selectionRef: fallback.selectionRef }, true);
  }, [autoFolderMode, preview, busy, result, generators]);
  const effectiveLegacy = autoFolderMode ? {
    selectionRef: legacy.selectionRef || preview?.autoDefaults?.selectionRef || "",
    durationSeconds: legacy.durationSeconds || preview?.autoDefaults?.durationSeconds || 0,
    width: legacy.width || preview?.autoDefaults?.width || 0,
    height: legacy.height || preview?.autoDefaults?.height || 0,
  } : legacy;
  const dirty = Boolean(preview && ((preview.nameSuffix ?? "") !== suffix || (legacyMode && JSON.stringify(legacy)!==validatedLegacy)));
  const overQueueLimit = Boolean(preview && createQueue && selected.size > preview.maxQueueItems);
  const canCommit = Boolean(ownsPreview && preview && !busy && !result && !dirty && selected.size && !overQueueLimit && preview.errors.length === 0);
  const commit = async () => {
    if (!canCommit || !preview) return;
    const project = projectId, ticket = begin("commit"); if (ticket === undefined) return;
    try {
      const r = await productClient.folderImport.commit({ sessionId: preview.sessionId, previewVersion: preview.previewVersion, manifestSha256: preview.manifestSha256, includeRowKeys: preview.rows.filter(row => selected.has(row.rowKey) && !row.errors.length).map(row => row.rowKey), createQueue, autoStart: createQueue && autoStart, nameSuffix: preview.nameSuffix });
      if (r.outcome !== "compensated") {
        if (r.createdEntityIds.length > 0 || r.residual.entityIds.length > 0) {
          emitStoryEntitiesChanged(project);
        }
        if (r.importedAssetIds.length > 0 || r.residual.assetIds.length > 0) {
          invalidateVideoInputs(project);
        }
        if (
          r.batchId || r.residual.batchId
          || r.createdShotIds.length > 0 || r.residual.shotIds.length > 0
          || r.importedAssetIds.length > 0 || r.residual.assetIds.length > 0
        ) {
          invalidateRuns(project, { library: r.importedAssetIds.length > 0 || r.residual.assetIds.length > 0 });
        }
      }
      if (!current(project, ticket)) return;
      setResult(r);
      if (r.outcome === "completed") {
        emitToast(`已导入 ${r.createdShotIds.length} 个镜头${r.importedAssetIds.length ? `、${r.importedAssetIds.length} 项素材` : ""}`, "success");
      } else {
        emitToast("批量导入未完全成功，请查看回执详情", "warning");
      }
      // Refresh failures must not turn a completed write into a retryable commit.
      try { await imported.current(); } catch { if (current(project, ticket)) setError("导入结果已保存，但列表刷新失败，请手动刷新；不要重复提交。"); }
    } catch (e) { if (current(project, ticket)) setError(importError(e)); }
    finally { finish(project, ticket); }
  };
  const toggle = (key: string) => { if (busy || result || !preview?.rows.some(r => r.rowKey === key && !r.errors.length)) return; setSelected(old => { const next = new Set(old); if (next.has(key)) next.delete(key); else next.add(key); return next; }); };
  const selectRows = (keys: string[]) => {
    if (busy || result || !ownsPreview || !preview) return;
    const valid = new Set(preview.rows.filter(row => !row.errors.length).map(row => row.rowKey));
    setSelected(new Set(keys.filter(key => valid.has(key))));
  };
  const selectNewlyValid = () => { selectRows([...selected, ...newlyValid]); setNewlyValid(new Set()); };
  return { newlyValid, selectNewlyValid, selectRows, legacyMode, autoFolderMode, legacy, effectiveLegacy, setLegacy, generators, preview:ownsPreview?preview:undefined, result:ownsPreview?result:undefined, error:uiProject===projectId?error:undefined, busy:uiProject===projectId?busy:undefined, suffix, setSuffix, selected, toggle, createQueue, setCreateQueue: (value: boolean) => { setCreateQueue(value); if (!value) setAutoStart(false); }, autoStart, setAutoStart, dirty, overQueueLimit, canCommit, pick, pickPath, rescan, commit };
}
