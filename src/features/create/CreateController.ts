import { emitToast } from "../../services/appEvents";
import { useEffect, useRef, useState } from "react";
import { productClient } from "../../product/client";
import { subscribeRunInvalidation } from "../../product/runInvalidation";
import { normalizeProductError } from "../../product/errors";
import { LAST_GENERATOR_SESSION_KEY, type CreationAccepted, type CreationContext, type CreationReadiness, type GeneratorOption, type ProductRun, type RunRef, type CreationPromptChoice, type CreationPromptProvenance } from "../../product/types";
import { onGeneratorBindingsChanged } from "../../services/appEvents";
import { requestConfirm } from "../../services/confirmDialog";
import type { GenerationValues, DraftValue } from "../../types/generation";
import type { AppRoute } from "../../app/routes/types";
import { creationDraftKey, creationProjectHasUnsavedDraft, storyboardDraftKeys, useStudioStore } from "../../stores/studioStore";
import type { ComfyStatus } from "../../types/comfy";
import { assetIds, defaultGenerator, draftFor, mediaKind, mediaValue, packageKind, scopeKey, type CreateRoute } from "./createModel";
import { modeLabel } from "../../product/generatorPresentation";
import { usePersistentVideoInputs } from "./usePersistentVideoInputs";

const LAST_GENERATOR_KEY = LAST_GENERATOR_SESSION_KEY;
function readLastGenerator(projectId: string, stage: string): string | undefined {
  try {
    const raw = sessionStorage.getItem(`${LAST_GENERATOR_KEY}:${projectId}:${stage}`);
    return raw && raw.length <= 512 ? raw : undefined;
  } catch { return undefined; }
}
function writeLastGenerator(projectId: string, stage: string, selectionRef: string) {
  try {
    if (selectionRef) sessionStorage.setItem(`${LAST_GENERATOR_KEY}:${projectId}:${stage}`, selectionRef);
  } catch { /* convenience only */ }
}

// Only editable shot inputs belong here. A new task or review receipt does
// not conflict with a draft; persistent media has its own revision token.
function formalVersion(shot: CreationContext["selectedShot"]) {
  return shot ? JSON.stringify([shot.selectionRef, shot.prompt,
    Object.keys(shot.values).sort().map(key => [key, shot.values[key]])]) : undefined;
}

export interface CreateProps { route: CreateRoute; runtime?: ComfyStatus; navigate: (route: AppRoute) => unknown; onDirtyChange?: (dirty: boolean) => void }
export function useCreateController({ route, runtime, navigate, onDirtyChange }: CreateProps) {
  const values = useStudioStore(state => state.values);
  const dirty = useStudioStore(state => state.draftDirty);
  const provenance = useStudioStore(state => state.creationPromptProvenance);
  const pendingRunIntent = useStudioStore(state => state.pendingRunIntent);
  const [context, setContext] = useState<CreationContext>();
  const [draftConflict, setDraftConflict] = useState(false);
  const [generators, setGenerators] = useState<GeneratorOption[]>([]);
  const [selection, setSelection] = useState("");
  const [restoredDraft, setRestoredDraft] = useState<{ key: string; selection: string; values: GenerationValues }>();
  const [accepted, setAccepted] = useState<CreationAccepted | null>(null);
  const [runRef, setRunRef] = useState<RunRef | null>(null);
  const [run, setRun] = useState<ProductRun>();
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [pendingStandardRun, setPendingStandardRun] = useState<{ scope: string; selectionRef: string }>();
  const [libraryAssetMeta, setLibraryAssetMeta] = useState<{assetId:string;category:string;sourceTaskId?:string|null;mediaKind:string}>();
  const [libraryMetaFailed, setLibraryMetaFailed] = useState(false);
  const [generatedVideoConfirm, setGeneratedVideoConfirm] = useState(false);
  const live = useRef<{ selection: string; runRef: RunRef | null; accepted: CreationAccepted | null; context?: CreationContext }>({ selection, runRef, accepted, context });
  live.current = { selection, runRef, accepted, context };
  const epoch = useRef(0);
  const readinessEpoch = useRef(0);
  const mounted = useRef(false);
  const attempt = useRef<string | null>(null);
  const attemptFingerprint = useRef<string | undefined>(undefined);
  const actionLock = useRef(false);
  const key = scopeKey(route);
  const draftKey = creationDraftKey([route.projectId, route.shotId ?? null, route.stage]);
  const draftVisit = useStudioStore(state => state.creationVisit);
  const draftRevision = useStudioStore(state => state.creationRevision);
  const projectDirty = useStudioStore(state => creationProjectHasUnsavedDraft(state, route.projectId));
  const runtimeStatus = runtime?.status, runtimeEndpoint = runtime?.endpoint, runtimeGeneration = runtime?.runtimeGeneration;
  const runStatus = run?.status;
  const generator = generators.find(item => item.selectionRef === selection);
  const videoInputs = usePersistentVideoInputs(route, generator, loading, restoredDraft?.key === key && restoredDraft.selection === selection ? restoredDraft.values : undefined);
  // Server-side readiness depends on the saved Recipe input revision, not only the draft fields.
  const inputRevision = videoInputs.enabled ? JSON.stringify(videoInputs.view?.token ?? null) : null;
  const currentDraft = useRef({ key, selection, values, provenance, runtimeStatus, runtimeEndpoint, runtimeGeneration, runRef, runStatus, inputRevision, draftVisit, draftRevision });
  currentDraft.current = { key, selection, values, provenance, runtimeStatus, runtimeEndpoint, runtimeGeneration, runRef, runStatus, inputRevision, draftVisit, draftRevision };
  const [readinessCheck, setReadinessCheck] = useState<{ result: CreationReadiness; draft: typeof currentDraft.current }>();
  function matchesDraft(draft: typeof currentDraft.current) {
    const current = currentDraft.current;
    return draft.key === current.key && draft.selection === current.selection && draft.values === current.values && draft.provenance === current.provenance
      && draft.runtimeStatus === current.runtimeStatus && draft.runtimeEndpoint === current.runtimeEndpoint && draft.runtimeGeneration === current.runtimeGeneration
      && draft.inputRevision === current.inputRevision && draft.draftVisit === current.draftVisit && draft.draftRevision === current.draftRevision;
  }
  function matchesReadiness(draft: typeof currentDraft.current) {
    return matchesDraft(draft) && draft.runRef === currentDraft.current.runRef && draft.runStatus === currentDraft.current.runStatus;
  }
  // Both positive and transient negative prechecks belong to the observed run lifecycle.
  const readiness = readinessCheck && matchesReadiness(readinessCheck.draft) && runtimeStatus === "CONNECTED" ? readinessCheck.result : undefined;
  const readinessState = !runtime ? "CHECKING" : runtimeStatus !== "CONNECTED" ? "RUNTIME_OFFLINE" : readiness ? readiness.ready ? "READY" : "NOT_READY" : "CHECKING";
  useEffect(() => {
    const token = ++epoch.current;
    let cancelled = false; let initialized = false;
    setLoading(true); setContext(undefined); setReadinessCheck(undefined); setRun(undefined); setError(undefined); setPendingStandardRun(undefined);
    attempt.current = null;
    const store = useStudioStore.getState();
    const labReturn = store.creationLabReturn?.scope === key ? { ...store.creationLabReturn, values: store.values, dirty: store.draftDirty, provenance: store.creationPromptProvenance } : undefined;
    const parked = store.creationDrafts[draftKey]?.dirty ? store.creationDrafts[draftKey] : undefined;
    let baseVersion = parked?.formalVersion;
    setDraftConflict(false);
    const visit = store.activateCreation(draftKey);
    if (!labReturn) store.loadCreationDraft(parked?.values ?? {}, parked?.dirty ?? false, parked?.provenance);
    Promise.all([productClient.creation.get(route.projectId, route.shotId ?? null, route.stage), productClient.creation.generatorsList(route.projectId, route.stage, route.shotId ?? null)])
      .then(([next, options]) => {
        if (cancelled || token !== epoch.current) return;
        const saved = labReturn?.dirty ? { selection: labReturn.selectionRef, values: labReturn.values, dirty: true, provenance: labReturn.provenance } : parked;
        const receipt = useStudioStore.getState().creationReceipts[draftKey];
        const intent = useStudioStore.getState().pendingRunIntent;
        // Legacy workflow-lab handoff initializes with the route. Targeted Runs
        // intents are consumed separately, including same-Shot in-place reuse.
        const reuse = intent && !intent.target && intent.projectId === route.projectId && intent.stage === route.stage ? intent : undefined;
        const lastUsedRef = !reuse && !saved ? readLastGenerator(route.projectId, route.stage) : undefined;
        const configuredRef = next.selectedShot?.selectionRef;
        const selected = reuse ? options.find(item => item.selectionRef === reuse.selectionRef) : saved ? options.find(item => item.selectionRef === saved.selection) : configuredRef ? options.find(item => item.selectionRef === configuredRef) : defaultGenerator(options, lastUsedRef);
        const unavailableDefault = !reuse && !saved && !configuredRef
          ? options.find(option => option.selectionSource === "projectDefault" && !option.availability) : undefined;
        if (((reuse || saved || configuredRef) && (!selected || !selected.availability)) || unavailableDefault) {
          setError("原生成器当前不可用，请明确选择其他生成器；未自动替换。");
        }
        initialized = true; setContext(next); setGenerators(options); setSelection(selected?.selectionRef ?? saved?.selection ?? configuredRef ?? unavailableDefault?.selectionRef ?? "");
        if (selected?.selectionRef) writeLastGenerator(route.projectId, route.stage, selected.selectionRef);
        setRestoredDraft(saved && selected ? { key, selection: selected.selectionRef, values: saved.values } : undefined);
        const reused = reuse && selected?.selectionRef === reuse.selectionRef && next.selectedShot;
        const latest = formalVersion(next.selectedShot);
        if (!saved || reused || baseVersion === undefined) baseVersion = latest;
        setDraftConflict(baseVersion !== latest);
        useStudioStore.getState().loadCreationDraft(reused ? draftFor(selected, null, reuse.values) : saved?.values ?? (selected ? draftFor(selected, next.selectedShot) : {}), reused ? true : saved?.dirty ?? false, reused ? undefined : saved?.provenance);
        if (reused) useStudioStore.getState().setPendingRunIntent(undefined);
        setRunRef(receipt?.runRef ?? labReturn?.runRef ?? next.selectedShot?.recentRun ?? null); setAccepted(labReturn?.accepted ?? (parked?.dirty ? null : receipt?.accepted ?? null));
        useStudioStore.getState().setCreationLabReturn(undefined);
      }).catch(error => { if (!cancelled) setError(normalizeProductError(error).message); })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => {
      cancelled = true;
      const store = useStudioStore.getState();
      if (initialized || parked || labReturn) {
        store.parkCreation(draftKey, visit, initialized ? live.current.selection : parked?.selection ?? labReturn?.selectionRef ?? "", initialized ? currentDraft.current.inputRevision : parked?.inputRevision ?? null, baseVersion);
      }
    };
  }, [key]); // Canonical route is the only Shot/stage owner.
  const pickerOwner = useRef<{key:string;requestId:string} | undefined>(undefined);
  useEffect(() => {
    const intent = pendingRunIntent;
    if (!intent?.target || intent.target.shotId !== null || intent.projectId !== route.projectId || intent.stage !== route.stage || route.shotId) return;
    const owner = {key,requestId:intent.target.requestId};
    pickerOwner.current=owner;
    // Defer disposal one microtask so StrictMode's immediate same-owner replay
    // can renew ownership; a genuine exit still abandons the unassigned draft.
    return () => { queueMicrotask(() => {
      if (pickerOwner.current !== owner && pickerOwner.current?.key === owner.key) return;
      const pending = useStudioStore.getState().pendingRunIntent;
      if (pending?.target?.requestId === owner.requestId && pending.target.shotId === null) useStudioStore.getState().setPendingRunIntent(undefined);
    }); };
  }, [pendingRunIntent?.target?.requestId, key]);
  useEffect(() => {
    const intent = pendingRunIntent;
    const shot = context?.selectedShot;
    if (!intent?.target?.approved || loading || !shot || shot.summary.id !== route.shotId || !route.shotId
      || intent.projectId !== route.projectId || intent.stage !== route.stage
      || (intent.target.shotId !== null && intent.target.shotId !== route.shotId)) return;
    const option = generators.find(item => item.selectionRef === intent.selectionRef && item.availability);
    setPendingStandardRun(undefined);
    if (!option) {
      setError("原生成器当前不可用，请明确选择其他生成器；未自动替换。");
    } else {
      const next = draftFor(option, null, intent.values);
      attempt.current = null; setAccepted(null); setError(undefined); setSelection(option.selectionRef);
      setRestoredDraft({ key, selection: option.selectionRef, values: next });
      writeLastGenerator(route.projectId, route.stage, option.selectionRef);
      useStudioStore.getState().loadCreationDraft(next, true);
    }
    if (useStudioStore.getState().pendingRunIntent === intent) useStudioStore.getState().setPendingRunIntent(undefined);
  }, [pendingRunIntent, loading, context, generators, key]);
  useEffect(() => { onDirtyChange?.(dirty || projectDirty); }, [dirty, projectDirty, onDirtyChange]);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  useEffect(() => () => { onDirtyChange?.(false); const store = useStudioStore.getState(); if (!store.creationLabReturn) store.loadCreationDraft({}); }, [onDirtyChange]);
  function submission() {
    const store = useStudioStore.getState();
    return { expectedVideoInputs: videoInputs.enabled ? videoInputs.view?.token ?? null : undefined, projectId: route.projectId, shotId: route.shotId ?? "", stage: route.stage, selectionRef: selection, values: store.values, ...store.creationPromptProvenance, submissionIdempotencyKey: attempt.current ?? "readiness-only" };
  }
  useEffect(() => {
    ++readinessEpoch.current;
    setReadinessCheck(undefined);
  }, [values, provenance, selection, loading, key, runtimeStatus, runtimeEndpoint, runtimeGeneration, runRef, runStatus, inputRevision]);
  useEffect(() => {
    if (loading || busy || (videoInputs.enabled && !videoInputs.ready) || readiness || runtimeStatus !== "CONNECTED" || !route.shotId || !generator?.availability) return;
    const timer = setTimeout(() => { void recheckReadiness(); }, 600);
    return () => { ++readinessEpoch.current; clearTimeout(timer); };
  }, [values, provenance, selection, loading, key, runtimeStatus, runtimeEndpoint, runtimeGeneration, runRef, runStatus, busy, inputRevision, videoInputs.ready]);
  async function recheckReadiness() {
    if (loading || (videoInputs.enabled && !videoInputs.ready) || !route.shotId || !generator?.availability || actionLock.current) return;
    const token = epoch.current;
    const requestEpoch = ++readinessEpoch.current;
    const draft = currentDraft.current;
    const isCurrent = () => mounted.current && token === epoch.current && requestEpoch === readinessEpoch.current && matchesReadiness(draft);
    try {
      const next = await productClient.creation.readinessGet({ ...submission(), submissionIdempotencyKey: "readiness-only" });
      if (isCurrent()) { setReadinessCheck({ result: next, draft }); setError(undefined); }
    } catch (error) { if (isCurrent()) setError(normalizeProductError(error).message); }
  }
  async function refreshContext(token = epoch.current) {
    const next = await productClient.creation.get(route.projectId, route.shotId ?? null, route.stage);
    if (mounted.current && token === epoch.current) setContext(next);
  }
  const latestMeta = useRef({ loading, projectId: route.projectId });
  latestMeta.current = { loading, projectId: route.projectId };
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const unsubscribe = subscribeRunInvalidation?.((changedProject, options) => {
      if (changedProject !== route.projectId || options?.statusOnly) return;
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (!mounted.current || latestMeta.current.loading || actionLock.current) return;
        void refreshContext(epoch.current).catch(() => {});
      }, 250);
    });
    return () => { clearTimeout(timer); unsubscribe?.(); };
  }, [key]);
  useEffect(() => {
    return onGeneratorBindingsChanged((detail) => {
      if (detail.projectId && detail.projectId !== route.projectId) return;
      const token = epoch.current;
      void Promise.resolve(productClient.creation.generatorsList(route.projectId, route.stage, route.shotId ?? null))
        .then(options => {
          if (!mounted.current || token !== epoch.current) return;
          setGenerators(options);
          const store = useStudioStore.getState();
          const selectedShot = live.current.context?.selectedShot;
          if (!latestMeta.current.loading && !actionLock.current && !store.draftDirty && !selectedShot?.selectionRef) {
            const lastUsedRef = readLastGenerator(route.projectId, route.stage);
            const nextSelected = defaultGenerator(options, lastUsedRef);
            if (nextSelected && nextSelected.selectionRef !== live.current.selection) {
              setSelection(nextSelected.selectionRef);
              store.loadCreationDraft(draftFor(nextSelected, selectedShot ?? null), false);
            }
          }
        })
        .catch(() => {});
    });
  }, [key]);
  useEffect(() => {
    if (loading || !runRef) return;
    let cancelled = false; let timer: ReturnType<typeof setTimeout>;
    const token = epoch.current;
    async function poll() {
      try {
        const next = await productClient.run.get(route.projectId, runRef!);
        if (cancelled) return;
        setRun(next);
        if (["SUCCEEDED", "PARTIAL", "FAILED", "CANCELLED"].includes(next.status)) { await refreshContext(token); return; }
      } catch (error) { if (!cancelled) setError(normalizeProductError(error).message); }
      if (!cancelled) timer = setTimeout(poll, 1500);
    }
    void poll(); return () => { cancelled = true; clearTimeout(timer); };
  }, [runRef, key, loading]);
  // Existing Library intent is consumed into a schema-selected draft slot only.
  const intent = useStudioStore(state => state.pendingAssetIntent);
  useEffect(() => {
    if (loading || !route.shotId || !context?.selectedShot || !generator || !intent || intent.projectId !== route.projectId) return;
    const asset = context.mediaInputs.find(item => item.id === intent.assetId && item.mediaKind === intent.assetType);
    if (!asset) { setError("此素材不存在或不属于当前项目。"); useStudioStore.getState().clearPendingAssetIntent(); return; }
    const fields = generator.fields.filter(field => mediaKind(field) === asset.mediaKind);
    if (fields.length === 1) { setValue(fields[0].key, mediaValue(fields[0], [asset.id])); useStudioStore.getState().clearPendingAssetIntent(); }
    else setError("请在明确的首帧、尾帧或素材输入框中选择此素材。");
  }, [intent, generator, loading, context, key]);
  const libraryIntent = useStudioStore(state => state.pendingLibraryIntent);
  useEffect(() => {
    if (!libraryIntent) { setLibraryAssetMeta(undefined); setLibraryMetaFailed(false); setGeneratedVideoConfirm(false); return; }
    if (libraryIntent.projectId !== route.projectId) { useStudioStore.getState().setPendingLibraryIntent(undefined); return; }
    if (loading || !context) return;
    if (libraryIntent.kind === "prompt" && context.selectedShot && generator?.fields.some(field => field.key === "prompt" && field.type === "textarea")) {
      applyPromptChoice(libraryIntent);
      useStudioStore.getState().setPendingLibraryIntent(undefined);
    }
    if (libraryIntent.kind !== "asset") return;
    if (libraryAssetMeta?.assetId === libraryIntent.assetId) {
      if (!context.mediaInputs.some(a => a.id === libraryIntent.assetId)) {
        setContext(current=>current?.projectId===route.projectId ? {...current,mediaInputs:[...current.mediaInputs,{id:libraryIntent.assetId,name:libraryIntent.assetId,mediaKind:libraryIntent.mediaKind,selected:false}]} : current);
      }
      return;
    }
    let alive=true; const token=epoch.current; const project=route.projectId;
    setLibraryMetaFailed(false);
    void productClient.library.get(route.projectId,{kind:"asset",id:libraryIntent.assetId}).then(detail=>{
      if(!alive || token!==epoch.current) return;
      // Fail closed when category/meta cannot be confirmed — never inject empty category into Apply.
      if(detail.kind!=="asset" || detail.asset.assetType!==libraryIntent.mediaKind || !(detail.asset.category ?? "").trim()){
        setLibraryAssetMeta(undefined);
        setLibraryMetaFailed(true);
        setError("无法确认素材来源类别，已阻止应用到镜头输入槽。");
        return;
      }
      setLibraryAssetMeta({assetId:detail.asset.id,category:detail.asset.category,sourceTaskId:detail.asset.sourceTaskId,mediaKind:libraryIntent.mediaKind});
      setLibraryMetaFailed(false);
      setGeneratedVideoConfirm(false);
      setContext(current=>current?.projectId===project ? {...current,mediaInputs:[...current.mediaInputs.filter(a=>a.id!==detail.asset.id),{id:detail.asset.id,name:detail.asset.name,mediaKind:libraryIntent.mediaKind,selected:false}]} : current);
    }).catch(()=>{
      if(alive && token===epoch.current){
        setLibraryAssetMeta(undefined);
        setLibraryMetaFailed(true);
        setError("无法确认素材来源类别，已阻止应用到镜头输入槽。");
      }
    });
    return()=>{alive=false;};
  },[libraryIntent,loading,context,generator,key]);
  // A returned draft may still reference an older asset after its intent was consumed.
  // Resolve only those explicit field identities, never widen the recent picker.
  useEffect(() => {
    if (loading || !context || !generator) return;
    const missing=generator.fields.flatMap(field=>assetIds(values[field.key]).map(id=>({id,kind:mediaKind(field)})))
      .filter(item=>item.kind && !context.mediaInputs.some(a=>a.id===item.id));
    if (!missing.length) return;
    let alive=true; const token=epoch.current; const project=route.projectId;
    void Promise.all([...new Map(missing.map(item=>[item.id,item])).values()].map(async item=>{
      const detail=await productClient.library.get(project,{kind:"asset",id:item.id});
      return detail.kind==="asset" && detail.asset.assetType===item.kind ? {id:item.id,name:detail.asset.name,mediaKind:item.kind!,selected:false} : undefined;
    })).then(items=>{
      if (!alive || token!==epoch.current) return;
      if (!items.some(Boolean)) {setError("草稿素材不存在或类型不兼容，请重新选择。");return;}
      setContext(current=>current?.projectId===project ? {...current,mediaInputs:[...current.mediaInputs,...items.filter((a):a is NonNullable<typeof a>=>!!a && !current.mediaInputs.some(b=>b.id===a.id))]} : current);
    }).catch(error=>{if(alive && token===epoch.current)setError(normalizeProductError(error).message);});
    return()=>{alive=false;};
  },[values,loading,context,generator,key]);
  const libraryAssetCompatible = (fieldKey: string) => {
    if (libraryIntent?.kind !== "asset" || !libraryAssetMeta || libraryAssetMeta.assetId !== libraryIntent.assetId) return false;
    const field = generator?.fields.find(f => f.key === fieldKey);
    const kind = field ? mediaKind(field) : null;
    if (!kind || kind !== libraryIntent.mediaKind) return false;
    const category = (libraryAssetMeta.category ?? "").trim();
    if (!category) return false; // unknown meta must not look allowed
    const generated = !!libraryAssetMeta.sourceTaskId || category.startsWith("generated_");
    // Batch-video product: image slots accept external source images only.
    if (kind === "image") return !generated && category === "source_image";
    // Videos (external or generated) only as video reference slots — never auto-extracted as frames.
    if (kind === "video") return category.includes("video");
    if (kind === "audio") return category.includes("audio");
    return false;
  };
  const librarySlots = libraryIntent?.kind === "asset" && !libraryMetaFailed
    ? (generator?.fields.filter(field => {
        if (mediaKind(field) !== libraryIntent.mediaKind) return false;
        // Until meta resolves, show mediaKind slots disabled; Apply stays gated on resolved compatible meta.
        if (!libraryAssetMeta || libraryAssetMeta.assetId !== libraryIntent.assetId) return true;
        return libraryAssetCompatible(field.key);
      }) ?? [])
    : [];
  const libraryRejectReason = libraryIntent?.kind === "asset"
    ? (libraryMetaFailed
        ? "无法确认素材来源类别，已阻止应用到镜头输入槽。"
        : (libraryAssetMeta?.assetId === libraryIntent.assetId
            ? (libraryIntent.mediaKind === "image" && (!!libraryAssetMeta.sourceTaskId || (libraryAssetMeta.category ?? "").startsWith("generated_"))
                ? "历史生成图片可预览，但不能再绑定为首帧/尾帧或参考图；请使用外部导入图片。"
                : (!librarySlots.length ? "当前生成器没有与此素材类型兼容的正式输入槽。" : undefined))
            : undefined))
    : undefined;
  const libraryNeedsGeneratedVideoConfirm = !!(libraryIntent?.kind === "asset" && libraryAssetMeta?.assetId === libraryIntent.assetId
    && libraryIntent.mediaKind === "video" && (!!libraryAssetMeta.sourceTaskId || (libraryAssetMeta.category ?? "").startsWith("generated_")));
  // Apply requires resolved compatible meta (fail closed on unknown category) plus mediaInputs + OCC view.
  const libraryApplyReady = !!(libraryIntent?.kind === "asset"
    && !libraryMetaFailed
    && libraryAssetMeta?.assetId === libraryIntent.assetId
    && !!libraryAssetMeta.category?.trim()
    && context?.mediaInputs.some(a => a.id === libraryIntent.assetId && a.mediaKind === libraryIntent.mediaKind)
    && (!videoInputs.enabled || (!!videoInputs.view && !videoInputs.loading && !videoInputs.busy)));
  async function applyLibraryAsset(fieldKey:string) {
    if (busy || (videoInputs.enabled && (videoInputs.loading || videoInputs.busy || !videoInputs.view))) return;
    if(libraryIntent?.kind!=="asset" || libraryIntent.projectId!==route.projectId || !context?.selectedShot)return;
    if (libraryMetaFailed || !libraryAssetMeta || libraryAssetMeta.assetId !== libraryIntent.assetId) return;
    if (!libraryAssetCompatible(fieldKey)) return;
    const field=librarySlots.find(f=>f.key===fieldKey);
    if(!field)return;
    // Serialize Apply with generate/select/retry through the same actionLock.
    return mutate(async () => {
      if(libraryIntent?.kind!=="asset" || libraryIntent.projectId!==route.projectId || !context?.selectedShot)return;
      if (libraryMetaFailed || !libraryAssetMeta || libraryAssetMeta.assetId !== libraryIntent.assetId) return;
      if (!libraryAssetCompatible(fieldKey)) return;
      if(!context.mediaInputs.some(a=>a.id===libraryIntent.assetId && a.mediaKind===libraryIntent.mediaKind)){
        setContext(current=>current?.projectId===route.projectId ? {...current,mediaInputs:[...current.mediaInputs.filter(a=>a.id!==libraryIntent.assetId),{id:libraryIntent.assetId,name:libraryIntent.assetId,mediaKind:libraryIntent.mediaKind,selected:false}]} : current);
      }
      if (libraryNeedsGeneratedVideoConfirm && !generatedVideoConfirm) {
        setError("生成视频仅可作为视频参考绑定。请确认后再应用到参考视频槽，系统不会抽帧作为首帧。");
        return;
      }
      if (videoInputs.enabled) {
        const ok = await videoInputs.bindAsset(field.key, libraryIntent.assetId);
        if (!ok) return;
        setPendingStandardRun(undefined); attempt.current = null; setAccepted(null);
      } else setValue(field.key,mediaValue(field,[libraryIntent.assetId]));
      useStudioStore.getState().setPendingLibraryIntent(undefined);
      setLibraryAssetMeta(undefined);
      setLibraryMetaFailed(false);
      setGeneratedVideoConfirm(false);
    });
  }
  function setValue(field: string, value: DraftValue) { const intent = useStudioStore.getState().pendingAssetIntent; if (intent && (("assetId" in value && value.assetId === intent.assetId) || ("assetIds" in value && value.assetIds.includes(intent.assetId)))) useStudioStore.getState().clearPendingAssetIntent(); setPendingStandardRun(undefined); useStudioStore.getState().clearCreationAttempts(draftKey); attempt.current = null; setAccepted(null); useStudioStore.getState().setValue(field, value); }
  function removeValue(field: string) { setPendingStandardRun(undefined); useStudioStore.getState().clearCreationAttempts(draftKey); attempt.current = null; setAccepted(null); useStudioStore.getState().removeValue(field); }
  function chooseResolution(id: string) {
    const preset = generator?.resolutionPresets?.find(item => item.id === id);
    if (!preset || busy) return;
    setPendingStandardRun(undefined); useStudioStore.getState().clearCreationAttempts(draftKey); attempt.current = null; setAccepted(null);
    const store = useStudioStore.getState();
    store.loadCreationDraft({ ...store.values, width: { type: "integer", value: preset.width }, height: { type: "integer", value: preset.height } }, true, store.creationPromptProvenance);
  }
  function applyPromptChoice(choice: CreationPromptChoice | (CreationPromptProvenance & {text:string})) {
    if (!context?.selectedShot || !generator?.fields.some(field=>field.key==="prompt" && field.type==="textarea")) return;
    setPendingStandardRun(undefined); useStudioStore.getState().clearCreationAttempts(draftKey); attempt.current=null; setAccepted(null); useStudioStore.getState().applyCreationPrompt(choice);
  }
  function openLibrary(filter: "prompts" | "images" | "videos" | "audio" | "media") {
    useStudioStore.getState().setCreationLabReturn({scope:key, route, selectionRef:selection, runRef, accepted});
    return navigate({kind:"library",projectId:route.projectId,filter});
  }
  async function chooseGenerator(ref: string) {
    const option = generators.find(item => item.selectionRef === ref); if (!option || busy || videoInputs.busy || !option.availability) return;
    const stripsMedia = option.persistentInputs && Object.values(values).some(value => "assetId" in value || "assetIds" in value);
    if ((videoInputs.dirty || stripsMedia) && !(await requestConfirm({ title: "切换生成器", message: "切换生成器会丢弃当前未保存的媒体输入草稿，已保存的正式输入仍按 Recipe 保留。确定继续？", confirmLabel: "继续切换" }))) return;
    useStudioStore.getState().setPendingRunIntent(undefined);
    setPendingStandardRun(undefined); useStudioStore.getState().clearCreationAttempts(draftKey); attempt.current = null; setSelection(ref); writeLastGenerator(route.projectId, route.stage, ref); setAccepted(null); setRestoredDraft(undefined);
    const previous = option.persistentInputs ? Object.fromEntries(Object.entries(values).filter(([,v]) => !("assetId" in v || "assetIds" in v))) : values;
    useStudioStore.getState().loadCreationDraft(draftFor(option, context?.selectedShot ?? null, previous), true, option.fields.some(field=>field.key==="prompt" && field.type==="textarea") ? useStudioStore.getState().creationPromptProvenance : undefined);
  }
  async function mutate(action: () => Promise<void>) {
    if (actionLock.current) return;
    actionLock.current = true; setBusy(true); setError(undefined);
    const token = epoch.current;
    try { await action(); } catch (error) { if (mounted.current && token === epoch.current) setError(normalizeProductError(error).message); }
    finally { actionLock.current = false; if (mounted.current) setBusy(false); }
  }
  async function commitGenerate(overrides?: { values?: typeof values; selectionRef?: string }) {
    if (!videoInputs.ready) { setError("请先加载并保存当前 Recipe 的视频输入。"); return; }
    const token = epoch.current;
    const store = useStudioStore.getState();
    const selectionRef = overrides?.selectionRef ?? selection;
    const requestValues = overrides?.values ?? store.values;
    const conflicts = storyboardDraftKeys(store, route.projectId, route.shotId).some(key => {
      const row = store.storyboardFields[key];
      const rowPrompt = store.storyboardPrompts[key];
      const prompt = requestValues.prompt;
      const duration = requestValues.duration_seconds;
      return (rowPrompt !== undefined && (prompt?.type !== "string" || rowPrompt !== prompt.value))
        || (row?.duration !== undefined && ((duration?.type !== "integer" && duration?.type !== "number") || row.duration !== String(duration.value)));
    });
    if (conflicts) { setError("分镜行与当前创作的提示词或时长有未保存冲突。请先回分镜行保存或放弃，再生成。"); return; }
    const draft = {
      key,
      selection: selectionRef,
      values: requestValues,
      provenance: store.creationPromptProvenance,
      runtimeStatus,
      runtimeEndpoint,
      runtimeGeneration,
      runRef,
      runStatus,
      inputRevision,
      draftVisit: store.creationVisit,
      draftRevision: store.creationRevision,
    };
    if (dirty && draftConflict) {
      const confirmed = await requestConfirm({
        title: "正式分镜已更新", message: "当前内容是你保留的草稿，与最新正式分镜不同。仍按当前草稿生成吗？",
        confirmLabel: "按草稿生成", cancelLabel: "返回比较",
      });
      if (!confirmed || !mounted.current || token !== epoch.current || !matchesDraft(draft)) return;
    }
    ++readinessEpoch.current; // An earlier read-only check cannot replace submit-time readiness.
    // Transport retries retain identity only for the same semantic submission.
    // Formal input refreshes bypass field setters, so object identity is insufficient.
    const fingerprint = JSON.stringify({
      projectId: route.projectId, shotId: route.shotId ?? "", stage: route.stage,
      selectionRef, values: requestValues, ...store.creationPromptProvenance, inputRevision,
    }, (_key, value) => value && typeof value === "object" && !Array.isArray(value)
      ? Object.fromEntries(Object.keys(value).sort().map(key => [key, value[key]])) : value);
    if (!attempt.current || attemptFingerprint.current !== fingerprint) {
      attempt.current = store.creationAttempt(draftKey, fingerprint);
      attemptFingerprint.current = fingerprint;
    }
    const request = {
      projectId: route.projectId,
      shotId: route.shotId ?? "",
      stage: route.stage,
      selectionRef,
      values: requestValues,
      ...store.creationPromptProvenance,
      submissionIdempotencyKey: attempt.current,
      expectedVideoInputs: videoInputs.enabled ? videoInputs.view?.token ?? null : undefined,
    };
    const ready = await productClient.creation.readinessGet(request);
    // Compare against live currentDraft, not the closed-over render locals — otherwise
    // a runtimeGeneration/status change during readiness cannot invalidate the submit.
    if (!mounted.current || token !== epoch.current || !matchesDraft(draft)) return;
    setReadinessCheck({ result: ready, draft }); if (!ready.ready || draft.runtimeStatus !== "CONNECTED") return;
    const ack = await productClient.creation.generate(request);
    // A lost response must retain its key; a confirmed acceptance ends this attempt.
    // The next explicit generation is a new intent, even if its values are unchanged.
    if (ack.accepted) {
      const liveStore = useStudioStore.getState();
      if (liveStore.creationAttempts[draftKey]?.[fingerprint] === request.submissionIdempotencyKey) {
        liveStore.clearCreationAttempts(draftKey, fingerprint);
      }
      liveStore.rememberCreationReceipt(draftKey, { runRef: ack.runRef, accepted: ack });
      if (attempt.current === request.submissionIdempotencyKey) attempt.current = null;
      const toastMsg = ack.startOutcome === "FAILED_TO_START"
        ? "已保存运行，但启动失败，请在运行页查看原因"
        : ack.startOutcome === "QUEUED"
          ? "已加入生产队列，将在当前任务结束后自动启动"
          : "已提交视频生成任务";
      emitToast(toastMsg, ack.startOutcome === "FAILED_TO_START" ? "warning" : "success");
    }
    if (!mounted.current || token !== epoch.current || draft.key !== currentDraft.current.key) return;
    // A committed run belongs to this scope even if runtime/input evidence changed
    // in flight. Keep its locator without accepting or overwriting a newer draft.
    const unchanged = matchesDraft(draft);
    setAccepted(unchanged ? ack : null); setRunRef(ack.runRef); setRun(undefined);
    if (!unchanged || !useStudioStore.getState().saveCreationRevision(draftKey, draft.draftVisit, draft.draftRevision)) return;
    setDraftConflict(false);
    useStudioStore.getState().loadCreationDraft(request.values, false, request.promptId && request.promptVersionId ? {promptId:request.promptId,promptVersionId:request.promptVersionId} : undefined);
  }
  function generate() { setPendingStandardRun(undefined); return mutate(() => commitGenerate()); }
  function generateWithRandomSeed() {
    setPendingStandardRun(undefined);
    return mutate(async () => {
      const store = useStudioStore.getState();
      const seedField = generator?.fields.find(item => item.type === "seed" || item.key === "seed");
      const nextValues = { ...store.values };
      if (seedField) {
        const nextSeed = Math.floor(Math.random() * 2_000_000_000) + 1;
        nextValues[seedField.key] = { type: "integer", value: nextSeed };
        store.loadCreationDraft(nextValues, true, store.creationPromptProvenance);
      }
      attempt.current = null;
      setAccepted(null);
      await commitGenerate({ values: nextValues });
    });
  }
  function generateWithResolution(presetId: string) {
    return mutate(async () => {
      const preset = generator?.resolutionPresets?.find(item => item.id === presetId);
      if (!preset) { setError("当前生成器没有可用的目标分辨率预设。"); return; }
      const store = useStudioStore.getState();
      const next = { ...store.values, width: { type: "integer" as const, value: preset.width }, height: { type: "integer" as const, value: preset.height } };
      store.loadCreationDraft(next, true, store.creationPromptProvenance);
      attempt.current = null; setAccepted(null);
      await commitGenerate({ values: next });
    });
  }
  function generateWithStandardPackage() {
    return mutate(async () => {
      if (!generator) { setError("请先选择生成器。"); return; }
      const mode = modeLabel(generator);
      const standard = generators.find(item => item.availability && modeLabel(item) === mode && packageKind(item) === "standard");
      if (!standard) { setError("当前模式没有可用的 Standard 高质量包。"); return; }
      if (standard.selectionRef === selection) {
        await commitGenerate();
        return;
      }
      const stripsMedia = Boolean(standard.persistentInputs && Object.values(values).some(value => "assetId" in value || "assetIds" in value));
      if ((videoInputs.dirty || stripsMedia) && !(await requestConfirm({ title: "切换生成器", message: "切换生成器会丢弃当前未保存的媒体输入草稿，已保存的正式输入仍按 Recipe 保留。确定继续？", confirmLabel: "继续切换" }))) return;
      useStudioStore.getState().setPendingRunIntent(undefined);
      attempt.current = null; setSelection(standard.selectionRef); writeLastGenerator(route.projectId, route.stage, standard.selectionRef); setAccepted(null); setRestoredDraft(undefined);
      const previous = standard.persistentInputs ? Object.fromEntries(Object.entries(values).filter(([, v]) => !("assetId" in v || "assetIds" in v))) : values;
      const nextValues = draftFor(standard, context?.selectedShot ?? null, previous);
      useStudioStore.getState().loadCreationDraft(nextValues, true, standard.fields.some(field => field.key === "prompt" && field.type === "textarea") ? useStudioStore.getState().creationPromptProvenance : undefined);
      // Only the target Recipe's own saved inputs may authorize this rerun.
      // Its input hook must settle before the current-render submit closure is used.
      setPendingStandardRun({ scope: key, selectionRef: standard.selectionRef });
    });
  }
  useEffect(() => {
    if (!pendingStandardRun) return;
    if (pendingStandardRun.scope !== key || pendingStandardRun.selectionRef !== selection) {
      setPendingStandardRun(undefined);
      return;
    }
    if (loading || busy || videoInputs.loading || videoInputs.busy || actionLock.current
      || (videoInputs.enabled && !videoInputs.view && !videoInputs.error)) return;
    setPendingStandardRun(undefined);
    if (!generator?.availability || !videoInputs.ready) {
      setError(videoInputs.error ?? "请先加载并保存 Standard 生成器自己的视频输入，再明确点击生成。");
      return;
    }
    void mutate(() => commitGenerate());
  }, [pendingStandardRun, key, selection, loading, busy, generator, videoInputs.enabled, videoInputs.view, videoInputs.loading, videoInputs.busy, videoInputs.ready, videoInputs.error]);
  const selectShot = async (shotId: string) => {
      const intent = useStudioStore.getState().pendingRunIntent;
      const choosingForReuse = Boolean(shotId && !route.shotId && intent?.target?.shotId === null && intent.projectId === route.projectId && intent.stage === route.stage);
      if (choosingForReuse && intent?.target) useStudioStore.getState().setPendingRunIntent({ ...intent, target: { ...intent.target, shotId } });
      try {
        const accepted = await navigate({ ...route, shotId: shotId || undefined });
        if (accepted === false && choosingForReuse && useStudioStore.getState().pendingRunIntent?.target?.requestId === intent?.target?.requestId) useStudioStore.getState().setPendingRunIntent(undefined);
        return accepted;
      } catch (cause) {
        if (choosingForReuse && useStudioStore.getState().pendingRunIntent?.target?.requestId === intent?.target?.requestId) useStudioStore.getState().setPendingRunIntent(undefined);
        throw cause;
      }
    };
  const createShot = () => mutate(async () => { const token = epoch.current; const shot = await productClient.creation.createShot(route.projectId);  if (token === epoch.current) await selectShot(shot.id); });
  const selectResult = (id: string) => mutate(async () => { const token = epoch.current; await productClient.creation.selectResult(route.projectId, route.shotId!, route.stage, id);  await refreshContext(token); });
  const setReferences = (ids: string[]) => mutate(async () => { const token = epoch.current; await productClient.creation.referencesSet(route.projectId, route.shotId!, route.stage, ids); await refreshContext(token); });
  const retry = () => mutate(async () => { if (!run?.availableActions.includes("RETRY")) return; const token = epoch.current; const next = await productClient.run.retry(route.projectId, { ref: run.ref, selectedItemIds: run.recoverability.retryItemIds }); if (!mounted.current || token !== epoch.current) return; setRun(next); setRunRef(next.ref); setAccepted(null); });
  return { draftConflict: dirty && draftConflict, videoInputs, libraryIntent, librarySlots, libraryRejectReason, libraryNeedsGeneratedVideoConfirm, libraryApplyReady, generatedVideoConfirm, setGeneratedVideoConfirm, libraryAssetMeta, applyLibraryAsset, context, generators, generator, selection, values, readiness, readinessState, accepted, run, runRef, error, loading, busy: busy || Boolean(pendingStandardRun),
    setValue, removeValue, chooseResolution, applyPromptChoice, openLibrary, chooseGenerator, generate, generateWithRandomSeed, generateWithResolution, generateWithStandardPackage, createShot, selectResult, setReferences, retry, recheckReadiness,
    openRuntimeSettings: () => {
      useStudioStore.getState().setCreationLabReturn({ scope: key, selectionRef: selection, runRef, accepted });
      return navigate({ kind: "system-settings", section: "general", returnTo: route });
    },
    openProjects: () => navigate({ kind: "project-list" }),
    refresh: () => mutate(() => refreshContext()),
    selectShot,
    selectStage: (stage: "image" | "video") => navigate({ ...route, stage }),
    openRun: () => runRef && navigate({ kind: "runs", projectId: route.projectId, run: runRef }),
    openRunsList: () => navigate({ kind: "runs", projectId: route.projectId }),
    openStoryboard: () => navigate({ kind: "create", projectId: route.projectId, stage: "video" }),
    openAdvanced: (section: "batch" | "production" | "generators") => {
      if (section === "generators") useStudioStore.getState().setCreationLabReturn({ scope: key, selectionRef: selection, runRef, accepted });
      return navigate(section === "generators" ? { kind: "project-settings", projectId: route.projectId, section: "generators" } : { kind: "runs", projectId: route.projectId, filter: "production" });
    },
  };
}
export type CreateController = ReturnType<typeof useCreateController>;
