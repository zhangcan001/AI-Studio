import { useEffect, useMemo, useRef, useState, type ReactElement } from "react";
import { productClient } from "../../product/client";
import { normalizeProductError } from "../../product/errors";
import type { ShotCompositionUsage, ShotPromptSections, StoryEntity, StoryEntityKind } from "../../types/storyEntity";
import { entityAvatarAssetId } from "../../types/storyEntity";
import { onGeneratorBindingsChanged, onStoryEntitiesChanged } from "../../services/appEvents";
import { requestConfirm } from "../../services/confirmDialog";
import { CandidateThumbnail, loadLibraryImageUrl, retainLibraryImage, useMediaLightbox } from "./CreateMediaPreview";
import "./CreatePage.css";
import type { GeneratorOption, RunRef } from "../../product/types";
import type { DraftValue } from "../../types/generation";
import { explicitEntityMentions, parseShotPrompt, resolvePreset, resolvePromptSettings, type ParsedShotPrompt, type ResolutionPresetLike } from "./shotPromptParser";
import { defaultGenerator, draftFor } from "./createModel";
import type { VideoInputView } from "../../types/shotVideoInput";
import { invalidateRuns } from "../../product/runInvalidation";
import { invalidateVideoInputs, subscribeVideoInputInvalidation } from "../../product/videoInputInvalidation";
import { candidateReviewSummary, hasPendingReview, reviewLabel, coverAsset, runProgressText, runPercent, shotDuration, shotResolution, storyboardStatusLabels, storyboardStatusText, selectedResultRejected, type StoryboardShot, type StoryboardShotStatus } from "./storyboardModel";
import { shotDurationMax, editableDurationIssue } from "../../product/shotDuration";
import { h3PromptHints } from "../../product/promptLanguage";
import { useStudioStore } from "../../stores/studioStore";
import { useProjectSessionState } from "../../hooks/useProjectSessionState";
import type { CreationShotSummary } from "../../product/types";

const KIND_LABEL: Record<StoryEntityKind, string> = { character: "角色", scene: "场景", prop: "物品", composition: "构图" };
const KINDS: StoryEntityKind[] = ["scene", "character", "prop", "composition"];
export const STORYBOARD_FILTERS = ["ALL", "TODO", "QUEUED", "GENERATING", "PAUSED", "REVIEW", "UNSELECTED", "COMPLETED", "FAILED"] as const;
const FILTERS: (StoryboardShotStatus | "ALL" | "UNSELECTED")[] = [...STORYBOARD_FILTERS];

interface RowsProps {
  projectId: string;
  items: StoryboardShot[];
  busy: boolean;
  onOpen: (shotId: string) => void;
  onCreate: () => void;
  onChanged: () => void;
  onQueue: (ref?: RunRef) => void;
  onReview?: (shotId: string) => void;
  onMove?: (shotId: string, delta: -1 | 1) => void;
  onMoveTo?: (shotId: string, targetIndex: number) => void;
  onInsert?: (shotId: string) => void;
  onClone?: (shotId: string) => void;
  searchQuery?: string;
  onSearchQueryChange?: (next: string) => void;
  statusFilter?: (typeof FILTERS)[number];
  onStatusFilterChange?: (next: (typeof FILTERS)[number]) => void;
  shotIndex?: CreationShotSummary[];
  focusId?: string;
  overview?: StoryboardShot[];
  onLocate?: (shotId:string)=>void;
}

/**
 * Shot-row editing view. Every write uses an existing formal path:
 * name → creation.updateShot, delete → creation.deleteShot, entity binding →
 * storyEntities.bindShot, result → creation.selectResult, generation →
 * creation.readinessGet + creation.generate (Production Queue). Inline prompt,
 * duration and aspect/resolution persist through creation.updateShot (stage
 * prompt + generator scalar values validated by the selected recipe).
 */
export function StoryboardShotRows({ projectId, items, busy, onOpen, onCreate, onChanged, onQueue, onReview, onMove, onMoveTo, onInsert, onClone, searchQuery, onSearchQueryChange, statusFilter, onStatusFilterChange, focusId, shotIndex = [], overview=items, onLocate }: RowsProps) {
  const [localQuery, setLocalQuery] = useProjectSessionState(projectId, "storyboard.search", "", (v): v is string => typeof v === "string");
  const [localFilter, setLocalFilter] = useProjectSessionState<(typeof FILTERS)[number]>(projectId, "storyboard.filter", "ALL", (v): v is (typeof FILTERS)[number] => FILTERS.includes(v as (typeof FILTERS)[number]));
  const query = searchQuery ?? localQuery;
  const setQuery = onSearchQueryChange ?? setLocalQuery;
  const filter = statusFilter ?? localFilter;
  const setFilter = onStatusFilterChange ?? setLocalFilter;
  const [selectMode, setSelectMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchDuration, setBatchDuration] = useState("");
  const [batchPresetId, setBatchPresetId] = useState("");
  const [batchWorking, setBatchWorking] = useState(false);
  const [movePicker, setMovePicker] = useState<{ projectId: string; shotId: string }>();
  const [batchNotice, setBatchNotice] = useState<string>();
  const [batchError, setBatchError] = useState<string>();
  useEffect(() => { setSelectMode(false); setSelectedIds([]); setBatchNotice(undefined); setBatchError(undefined); }, [projectId]);
  const [entities, setEntities] = useState<StoryEntity[]>([]);
  const [entitiesOwner, setEntitiesOwner] = useState<string>();
  const [entitiesError, setEntitiesError] = useState<{ projectId: string; message: string }>();
  const [rev, setRev] = useState(0);
  useEffect(() => {
    return onStoryEntitiesChanged(() => setRev(v => v + 1));
  }, []);
  useEffect(() => {
    return onGeneratorBindingsChanged((detail) => {
      if (detail.projectId && detail.projectId !== projectId) return;
      setGeneratorsRev(v => v + 1);
    });
  }, [projectId]);
  useEffect(() => {
    let alive = true;
    setEntities([]); setEntitiesOwner(undefined); setEntitiesError(undefined);
    const list = productClient.storyEntities?.list;
    if (typeof list !== "function") return;
    void Promise.resolve().then(() => list(projectId, null)).then(next => { if (alive) { setEntities((next ?? []).filter(e => e.projectId === projectId)); setEntitiesOwner(projectId); setEntitiesError(undefined); } }).catch(cause => { if (alive) setEntitiesError({ projectId, message: normalizeProductError(cause).message }); });
    return () => { alive = false; };
  }, [projectId, rev]);
  const currentEntities = entitiesOwner === projectId ? entities : [];
  const urls = useEntityCovers(projectId, currentEntities);
  const [generatorState, setGeneratorState] = useState<{ projectId: string; items: GeneratorOption[] }>();
  const [generatorsError, setGeneratorsError] = useState<{ projectId: string; message: string }>();
  const [generatorsRev, setGeneratorsRev] = useState(0);
  const generators = generatorState?.projectId === projectId ? generatorState.items : [];
  const entityFailure = entitiesError?.projectId === projectId ? entitiesError.message : undefined;
  const generatorFailure = generatorsError?.projectId === projectId ? generatorsError.message : undefined;
  useEffect(() => {
    let alive = true;
    setGeneratorState(undefined); setGeneratorsError(undefined);
    const list = productClient.creation?.generatorsList;
    if (typeof list !== "function") return;
    void Promise.resolve().then(() => list(projectId, "video", null)).then(next => { if (alive) { setGeneratorState({ projectId, items: next ?? [] }); setGeneratorsError(undefined); } }).catch(cause => { if (alive) setGeneratorsError({ projectId, message: normalizeProductError(cause).message }); });
    return () => { alive = false; };
  }, [projectId, generatorsRev]);
  const q = query.trim().toLowerCase();
  const matching = overview.filter(item => (filter === "ALL" || (filter==="REVIEW" ? hasPendingReview(item) : filter==="UNSELECTED" ? item.candidates.length>0 && !item.shot?.selectedResultId && !item.candidates.some(a=>a.selected) : item.status === filter))
    && (!q || item.name.toLowerCase().includes(q) || (item.shot?.prompt ?? "").toLowerCase().includes(q)));
  const visible=items.filter(item=>matching.some(match=>match.id===item.id));
  const unloaded=q||filter!=="ALL"?matching.filter(item=>!items.some(loaded=>loaded.id===item.id)):[];
  // Compatibility for standalone callers which only have the old name index;
  // never invent status matches when global metadata is unavailable.
  const nameOnly=overview===items&&q&&filter==="ALL"?shotIndex.filter(s=>!items.some(i=>i.id===s.id)&&s.name.toLowerCase().includes(q)):[];
  const batchRefGen = useMemo(() => {
    const selectedItems = selectedIds.map(id => visible.find(i => i.id === id) ?? overview.find(i => i.id === id)).filter((x): x is StoryboardShot => Boolean(x));
    const refs = [...new Set(selectedItems.map(item => rowGenerator(generators, item.shot?.selectionRef ?? null)?.selectionRef).filter((x): x is string => Boolean(x)))];
    return refs.length === 1 ? generators.find(g => g.selectionRef === refs[0]) : rowGenerator(generators, null);
  }, [selectedIds, visible, overview, generators]);
  const batchPresets = batchRefGen?.resolutionPresets ?? [];
  const applyBatchConfig = async () => {
    if (batchWorking || !selectedIds.length) return;
    if (!batchDuration.trim() && !batchPresetId) { setBatchError("请至少选择要批量应用的时长或分辨率预设。"); return; }
    const chosenPreset = batchPresetId ? batchPresets.find(p => p.id === batchPresetId) : undefined;
    if (batchPresetId && !chosenPreset) { setBatchError("所选分辨率预设不可用，请重新选择。"); return; }
    const store = useStudioStore.getState();
    const plan: { item: StoryboardShot; selectionRef: string; values: Scalars }[] = [];
    for (const id of selectedIds) {
      const target = visible.find(i => i.id === id) ?? overview.find(i => i.id === id);
      if (!target) { setBatchError("部分已选分镜当前尚未加载详情，请先翻到对应页或刷新后再批量修改。"); return; }
      const rowDraftKey = JSON.stringify([projectId, target.id, target.shot?.selectionRef ?? null]);
      if (Object.prototype.hasOwnProperty.call(store.storyboardPrompts, rowDraftKey) || store.storyboardFields[rowDraftKey]) {
        setBatchError(`分镜「${target.name}」有未保存的行内草稿，请先保存或放弃后再批量修改。`);
        return;
      }
      const gen = rowGenerator(generators, target.shot?.selectionRef ?? null);
      const exactRef = target.shot?.selectionRef ?? gen?.selectionRef;
      if (!gen || !exactRef) { setBatchError(`分镜「${target.name}」尚无可用生成器，请先单独配置生成器。`); return; }
      const baseScalars = target.shot?.selectionRef
        ? scalarValues(target.shot.values)
        : scalarValues(draftFor(gen, null, scalarValues(target.shot?.values)));
      const nextScalars: Scalars = { ...baseScalars };
      if (batchDuration.trim()) {
        const durField = gen.fields.find(f => f.key === "duration_seconds" && (f.type === "integer" || f.type === "number"));
        if (!durField) { setBatchError(`分镜「${target.name}」当前生成器不支持时长参数，未修改任何镜头。`); return; }
        const num = Number(batchDuration);
        const issue = editableDurationIssue(num, durField);
        if (issue) { setBatchError(`分镜「${target.name}」：${issue}`); return; }
        nextScalars.duration_seconds = { type: durField.type === "number" ? "number" : "integer", value: num };
      }
      if (chosenPreset) {
        const matched = (gen.resolutionPresets ?? []).find(p => p.id === chosenPreset.id || (p.width === chosenPreset.width && p.height === chosenPreset.height));
        if (!matched) { setBatchError(`分镜「${target.name}」当前生成器不支持分辨率 ${chosenPreset.width}×${chosenPreset.height}，未修改任何镜头。`); return; }
        nextScalars.width = { type: "integer", value: matched.width };
        nextScalars.height = { type: "integer", value: matched.height };
      }
      plan.push({ item: target, selectionRef: exactRef, values: nextScalars });
    }
    setBatchWorking(true); setBatchError(undefined); setBatchNotice(undefined);
    const updatedIds: string[] = [];
    try {
      for (const step of plan) {
        await productClient.creation.updateShot(projectId, {
          shotId: step.item.id,
          name: step.item.name,
          stage: "video",
          selectionRef: step.selectionRef,
          values: step.values,
        });
        updatedIds.push(step.item.id);
      }
      setBatchNotice(`已为 ${updatedIds.length} 个分镜更新参数（保留各镜头原有生成器与其余配置）。`);
      onChanged();
    } catch (cause) {
      if (updatedIds.length > 0) {
        setSelectedIds(prev => prev.filter(id => !updatedIds.includes(id)));
        onChanged();
        setBatchError(`已更新 ${updatedIds.length} 个分镜，其余分镜保存失败：${normalizeProductError(cause).message}`);
      } else {
        setBatchError(normalizeProductError(cause).message);
      }
    } finally { setBatchWorking(false); }
  };
  const totalShotCount = shotIndex.length || items.length;
  return <section className="storyboard-shot-rows" aria-label="分镜编辑">
    <div className="storyboard-shot-toolbar">
      <input type="search" aria-label="搜索分镜" placeholder="搜索镜头名或提示词…" value={query} onChange={e => setQuery(e.target.value)} />
      <span className="storyboard-shot-count" title={`本页显示 ${visible.length} 个，筛选覆盖全项目`}>{matching.length}/{overview.length}</span>
      <div role="group" aria-label="状态筛选" className="storyboard-shot-filters">
        {FILTERS.map(key => <button type="button" key={key} aria-pressed={filter === key} onClick={() => setFilter(key)}>{key === "ALL" ? "全部" : key === "REVIEW" ? "待审核" : key === "UNSELECTED" ? "待选用" : storyboardStatusLabels[key]}</button>)}
      </div>
      <div className="storyboard-shot-toolbar-end">
        <button type="button" aria-pressed={selectMode} disabled={batchWorking} onClick={() => { setSelectMode(v => !v); setSelectedIds([]); setBatchError(undefined); setBatchNotice(undefined); }}>批量选择</button>
        <button type="button" onClick={() => onQueue()}>任务队列</button>
        <button type="button" title="刷新项目角色、场景、道具和构图" onClick={() => setRev(v => v + 1)}>刷新角色与场景</button>
      </div>
    </div>
    {selectMode && <div className="storyboard-batch-bar" role="region" aria-label="分镜批量操作">
      <span>已选 {selectedIds.length} 镜</span>
      <button type="button" disabled={!visible.length || batchWorking} onClick={() => setSelectedIds(visible.map(i => i.id))}>全选本页</button>
      <button type="button" disabled={!selectedIds.length || batchWorking} onClick={() => setSelectedIds([])}>清空选择</button>
      <input type="number" aria-label="批量时长（秒）" placeholder="时长(秒)" min={1} max={shotDurationMax()} disabled={batchWorking} value={batchDuration} onChange={e => setBatchDuration(e.target.value)} />
      {batchPresets.length > 0 && <select aria-label="批量分辨率预设" disabled={batchWorking} value={batchPresetId} onChange={e => setBatchPresetId(e.target.value)}><option value="">不改分辨率</option>{batchPresets.map(p => <option key={p.id} value={p.id}>{p.label || `${p.width}×${p.height}`}</option>)}</select>}
      <button type="button" className="primary" disabled={!selectedIds.length || batchWorking || !generators.length} title="保留每个镜头原有的精确生成器及未修改参数" onClick={() => void applyBatchConfig()}>{batchWorking ? "正在应用…" : "批量应用参数"}</button>
      {batchNotice && <span role="status">{batchNotice}</span>}
      {batchError && <span role="alert" className="storyboard-error">{batchError}</span>}
    </div>}
    {entityFailure && <p role="alert" className="storyboard-error">角色与场景读取失败：{entityFailure} <button type="button" onClick={() => setRev(v => v + 1)}>重试角色与场景</button></p>}
    {generatorFailure && <p role="alert" className="storyboard-error">生成器读取失败：{generatorFailure} <button type="button" onClick={() => setGeneratorsRev(v => v + 1)}>重试生成器</button></p>}
    {visible.map(item => { const pos = shotIndex.findIndex(s => s.id === item.id); return <ShotRowCard focused={focusId===item.id} key={`${projectId}:${item.id}`} projectId={projectId} item={item} position={pos >= 0 ? pos : item.ordinal} entities={currentEntities} entitiesReady={entitiesOwner === projectId} entitiesFailed={Boolean(entityFailure)} generatorsFailed={Boolean(generatorFailure)} urls={urls} busy={busy} generators={generators}
      generator={rowGenerator(generators, item.shot?.selectionRef ?? null)}
      selectable={selectMode} selected={selectedIds.includes(item.id)} onToggleSelect={() => setSelectedIds(prev => prev.includes(item.id) ? prev.filter(id => id !== item.id) : [...prev, item.id])}
      totalCount={totalShotCount} onMoveTo={onMoveTo}
      movePickerOpen={movePicker?.projectId === projectId && movePicker.shotId === item.id}
      onMovePickerChange={open => setMovePicker(open ? { projectId, shotId: item.id } : undefined)}
      onOpen={() => onOpen(item.id)} onChanged={onChanged} isFirst={shotIndex.length ? item.id === shotIndex[0]?.id : item.id === items[0]?.id} isLast={shotIndex.length ? item.id === shotIndex[shotIndex.length-1]?.id : item.id === items[items.length-1]?.id} onRun={onQueue} onReview={onReview ? () => onReview(item.id) : undefined} onMove={onMove ? delta => onMove(item.id, delta) : undefined} onInsert={onInsert ? () => onInsert(item.id) : undefined} onClone={onClone ? () => onClone(item.id) : undefined} />; })}
    {unloaded.length > 0 && <section aria-label="全项目镜头搜索结果"><p>其他页符合条件的镜头，点击定位后编辑；筛选覆盖全项目。</p>{unloaded.map(s => <button type="button" key={s.id} onClick={() => onLocate ? onLocate(s.id) : onOpen(s.id)}>定位{s.name} · {storyboardStatusText(s)}</button>)}</section>}
    {nameOnly.length>0&&<section aria-label="未加载镜头名称搜索结果"><p>以下仅匹配名称，尚无状态详情。</p>{nameOnly.map(s=><button type="button" key={s.id} onClick={()=>onOpen(s.id)}>打开{s.name}</button>)}</section>}
    {!visible.length && !unloaded.length && !nameOnly.length && <p className="storyboard-empty-note">没有符合条件的分镜。</p>}
    <button type="button" className="storyboard-add-bottom" disabled={busy || batchWorking} title="新分镜追加到末尾" onClick={onCreate}>末尾新建分镜</button>
  </section>;
}

/**
 * The shot's own generator; for a shot without a saved stage config, the same
 * default the create page picks (available REF2VA first), so
 * duration/aspect can be set inline and the first save creates the stage config.
 */
export function rowGenerator(generators: GeneratorOption[], selectionRef: string | null) {
  if (selectionRef) return generators.find(g => g.selectionRef === selectionRef);
  return defaultGenerator(generators) ?? generators.find(g => g.recommended) ?? generators[0];
}

function useEntityCovers(projectId: string, entities: StoryEntity[]) {
  const [urls, setUrls] = useState<Record<string, string>>({});
  const key = entities.map(e => entityAvatarAssetId(e) ?? "").join("|");
  useEffect(() => {
    let alive = true;
    const ids = [...new Set(entities.map(e => entityAvatarAssetId(e)).filter((v): v is string => Boolean(v)))];
    const release = ids.map(id => retainLibraryImage(projectId, id));
    setUrls({});
    for (const id of ids) {
      void loadLibraryImageUrl(projectId, id).then(u => { if (alive && u) setUrls(m => m[id] === u ? m : { ...m, [id]: u }); });
    }
    return () => { alive = false; release.forEach(fn => fn()); };
  }, [projectId, key]);
  return urls;
}

function Avatar({ entity, url }: { entity: StoryEntity; url?: string }) {
  return url ? <img className="shot-row-avatar" src={url} alt="" /> : <span className="shot-row-avatar glyph" aria-hidden="true">{entity.name.slice(0, 1)}</span>;
}

function newKey() { try { return crypto.randomUUID(); } catch { return `sb-${Date.now()}-${Math.random().toString(36).slice(2)}`; } }
function semanticJson(value: unknown) {
  return JSON.stringify(value, (_key, item) => item && typeof item === "object" && !Array.isArray(item)
    ? Object.fromEntries(Object.keys(item).sort().map(key => [key, item[key]])) : item) ?? "undefined";
}

type Scalar = Extract<DraftValue, {type: "string" | "integer" | "number" | "seed_random" | "seed_fixed"}>;
type Scalars = Record<string, Scalar>;
const SCALAR_TYPES = new Set(["integer", "number", "seed_random", "seed_fixed"]);
/** Only generator scalars are persisted in stage configs; prompt/assets are owned elsewhere. */
function scalarValues(values: Record<string, DraftValue> | undefined): Scalars {
  return Object.fromEntries(Object.entries(values ?? {}).filter((entry): entry is [string, Scalar] => SCALAR_TYPES.has(entry[1].type)));
}
function numberOf(v: DraftValue | undefined) { return v?.type === "integer" || v?.type === "number" ? v.value : undefined; }
function aspectKey(p: ResolutionPresetLike) { const m = /-(\d+)x(\d+)$/.exec(p.id); return m ? `${m[1]}:${m[2]}` : `${p.width}:${p.height}`; }

interface Recognized { parsed: ParsedShotPrompt; values?: Scalars; addEntityIds: string[]; labels: string[]; warnings: string[] }

/** Turns parser output into concrete writes for this shot + generator; labels describe them. */
function recognize(text: string, entities: StoryEntity[], bound: StoryEntity[], generator: GeneratorOption | undefined, current: Scalars, previousText: string): Recognized {
  const parsed = parseShotPrompt(text, entities);
  const before = parseShotPrompt(previousText);
  // Only newly edited parameter phrases may override later manual controls.
  const changed = { ...parsed,
    durationSeconds: before.durationSeconds !== parsed.durationSeconds ? parsed.durationSeconds : undefined,
    aspect: before.aspect !== parsed.aspect ? parsed.aspect : undefined,
    resolution: semanticJson(before.resolution) !== semanticJson(parsed.resolution) ? parsed.resolution : undefined,
  };
  const labels: string[] = [];
  let values: Scalars | undefined;
  const settings = resolvePromptSettings(changed, generator, current);
  if (changed.durationSeconds !== undefined) {
    if (settings.duration) {
      if (numberOf(current.duration_seconds) !== settings.duration.value) { values = { ...(values ?? current), duration_seconds: settings.duration }; labels.push(`时长 ${settings.duration.value} 秒`); }
    } else labels.push(`时长 ${changed.durationSeconds} 秒（当前生成器无此参数）`);
  }
  const w = numberOf(current.width), h = numberOf(current.height);
  const preset = settings.preset;
  if (preset && (preset.width !== w || preset.height !== h)) { values = { ...(values ?? current), width: { type: "integer", value: preset.width }, height: { type: "integer", value: preset.height } }; labels.push(`画幅 ${aspectKey(preset)} · ${preset.width}×${preset.height}${parsed.resolution?.kind === "pixels" ? ` · ${preset.width * preset.height} 像素` : ""}`); }
  else if ((parsed.aspect || parsed.resolution) && !generator?.resolutionPresets?.length) labels.push("画幅/分辨率（请先在详情中选择生成器）");
  const addEntityIds = parsed.entityIds.filter(id => !bound.some(b => b.id === id));
  for (const id of addEntityIds) { const e = entities.find(x => x.id === id); if (e) labels.push(`${KIND_LABEL[e.kind]} @${e.name}`); }
  if (parsed.shotNumber !== undefined) labels.push(`镜号 ${parsed.shotNumber}（仅识别，顺序不变）`);
  return { parsed, values, addEntityIds, labels, warnings: settings.warnings };
}

const EMPTY_SECTIONS: ShotPromptSections = { style: null, summary: null, soundscape: null, music: null };
const SECTION_FIELDS: [keyof ShotPromptSections, string, string][] = [
  ["style", "风格", "1–2 句英文：画风、光线、色调、景深"],
  ["summary", "摘要", "1–2 句英文：谁在哪里做了什么，可用 @名称"],
  ["soundscape", "环境声", "1 句英文：环境底噪与物理声音"],
  ["music", "配乐", "1 句英文；没有配乐留空即可"],
];

function ShotRowCard({ projectId, item, position, entities, entitiesReady, entitiesFailed, generatorsFailed, urls, busy, generator, generators, onOpen, onChanged, onRun, onReview, onMove, onMoveTo, movePickerOpen, onMovePickerChange, totalCount = 0, selectable = false, selected = false, onToggleSelect, onInsert, onClone, isFirst, isLast, focused }: {
  projectId: string; item: StoryboardShot; position?: number; entities: StoryEntity[]; entitiesReady: boolean; entitiesFailed: boolean; generatorsFailed: boolean; urls: Record<string, string>; busy: boolean; generator?: GeneratorOption; generators: GeneratorOption[];
  onOpen: () => void; onChanged: () => void;
  onRun: (ref: RunRef) => void;
  onReview?: () => void;
  isFirst?: boolean;
  isLast?: boolean;
  focused?: boolean;
  selectable?: boolean;
  selected?: boolean;
  onToggleSelect?: () => void;
  totalCount?: number;
  onMove?: (delta: -1 | 1) => void;
  onMoveTo?: (shotId: string, targetIndex: number) => void;
  movePickerOpen: boolean;
  onMovePickerChange: (open: boolean) => void;
  onInsert?: () => void;
  onClone?: () => void;
}) {
  const lightbox = useMediaLightbox();
  const promptRef = useRef<HTMLTextAreaElement>(null);
  const [atMention, setAtMention] = useState<{ start: number; end: number; query: string } | null>(null);
  const [atIdx, setAtIdx] = useState(0);
  const [dragOver, setDragOver] = useState(false);
  const [entityQuery, setEntityQuery] = useState("");
  const [bound, setBound] = useState<StoryEntity[]>([]);
  const draftKey = JSON.stringify([projectId, item.id, item.shot?.selectionRef ?? null]);
  const [prompt, setPromptLocal] = useState(() => useStudioStore.getState().storyboardPrompts[draftKey] ?? item.shot?.prompt ?? "");
  const setPrompt = (text: string) => { useStudioStore.getState().setStoryboardPrompt(draftKey, text === (item.shot?.prompt ?? "") ? undefined : text); setPromptLocal(text); };
  const fieldsDraft=useStudioStore(state=>state.storyboardFields[draftKey]);
  const setField=useStudioStore.getState().setStoryboardField;
  const clearField=<K extends keyof import("../../stores/studioStore").StoryboardFieldDraft>(field:K,submitted:import("../../stores/studioStore").StoryboardFieldDraft[K])=>{
    if(JSON.stringify(useStudioStore.getState().storyboardFields[draftKey]?.[field])===JSON.stringify(submitted))setField(draftKey,field,undefined);
  };
  const [name, setName] = useState(()=>useStudioStore.getState().storyboardFields[draftKey]?.name??item.name);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string>();
  const [note, setNote] = useState<string>();
  const [acceptedRun, setAcceptedRun] = useState<RunRef>();
  const generateButton = useRef<HTMLButtonElement>(null);
  const deferredPromptBlur = useRef(false);
  const deferredFieldBlur = useRef<"name" | "duration" | "sections" | undefined>(undefined);
  const workingLock = useRef(false);
  const [pendingSelection, setPendingSelection] = useState<string>();
  const scopeEpoch = useRef(0);
  const bindingEpoch = useRef(0);
  const [bindingsReady, setBindingsReady] = useState(false);
  useEffect(() => () => { ++scopeEpoch.current; }, [projectId, item.id]);
  useEffect(() => { setPromptLocal(useStudioStore.getState().storyboardPrompts[draftKey] ?? item.shot?.prompt ?? ""); }, [draftKey, item.shot?.prompt]);
  useEffect(() => { setName(useStudioStore.getState().storyboardFields[draftKey]?.name??item.name); }, [draftKey,item.name]);
  useEffect(() => {
    const token = ++bindingEpoch.current;
    setBindingsReady(false);
    const listForShot = productClient.storyEntities?.listForShot;
    if (typeof listForShot === "function") {
      void Promise.resolve().then(() => listForShot(projectId, item.id)).then(next => {
        if (token !== bindingEpoch.current) return;
        setBound((next ?? []).filter(e => e.projectId === projectId)); setBindingsReady(true);
      }).catch(cause => { if (token === bindingEpoch.current) setError(normalizeProductError(cause).message); });
    }
    return () => { ++bindingEpoch.current; };
  }, [projectId, item.id, entities]);
  const disabled = busy || working || Boolean(pendingSelection);
  const bindingsDisabled = disabled || !bindingsReady;
  const run = async <T,>(fn: () => Promise<T>) => {
    if (workingLock.current) return;
    workingLock.current = true;
    const token = scopeEpoch.current;
    setWorking(true); setError(undefined); setNote(undefined);
    try { return await fn(); } catch (cause) { if (token === scopeEpoch.current) setError(normalizeProductError(cause).message); } finally { workingLock.current = false; if (token === scopeEpoch.current) setWorking(false); }
  };
  const replaceBindings = async (ids: string[]) => {
    const scope = scopeEpoch.current;
    ++bindingEpoch.current;
    const next = await productClient.storyEntities.bindShot(projectId, item.id, ids);
    if (scope !== scopeEpoch.current) return;
    ++bindingEpoch.current; // A read started before this write completed is stale too.
    setBound((next ?? []).filter(e => e.projectId === projectId)); setBindingsReady(true);
  };
  const toggle = (id: string) => {
    if (bindingsDisabled) return;
    void run(() => replaceBindings(bound.some(e => e.id === id) ? bound.filter(e => e.id !== id).map(e => e.id) : [...bound.map(e => e.id), id]));
  };
  const acknowledgedName = useRef<{ base: string; value: string } | undefined>(undefined);
  const savedName = () => acknowledgedName.current?.base === item.name ? acknowledgedName.current.value : item.name;
  const saveName = () => { const next = name.trim(); if (!next) {setError("镜头名称不能为空，请修改或明确放弃。");return;} if(next===savedName()){clearField("name",name);setName(savedName());return;} void run(async () => { await productClient.creation.updateShot(projectId, { shotId: item.id, name: next }); acknowledgedName.current = { base: item.name, value: next }; clearField("name",name); onChanged(); }); };
  const cancelGeneration = async () => {
    const active = item.run;
    if (!active || !active.availableActions.includes("CANCEL")) return;
    if (!(await requestConfirm({ title: "取消生成", message: `取消分镜「${item.name}」的生成？正在生成的视频会被中断，已生成的视频和素材会保留。`, confirmLabel: "取消生成", tone: "danger" }))) return;
    void run(async () => { await productClient.run.cancel(projectId, active.ref); invalidateRuns(projectId, { library: false }); setNote("已取消生成"); onChanged(); });
  };
  const remove = async () => {
    if (!(await requestConfirm({ title: "删除分镜", message: `删除分镜「${item.name}」？此操作不可撤销。`, confirmLabel: "确认删除", tone: "danger" }))) return;
    void run(async () => { await productClient.creation.deleteShot(projectId, item.id); invalidateRuns(projectId, { library: false }); onChanged(); });
  };
  const selectionRef = item.shot?.selectionRef ?? null;
  useEffect(() => { if (pendingSelection === selectionRef) setPendingSelection(undefined); }, [pendingSelection, selectionRef]);
  const acknowledgedShot = useRef<{ base: string; shot: NonNullable<StoryboardShot["shot"]> } | undefined>(undefined);
  const shotIdentity = (shot: StoryboardShot["shot"]) => semanticJson([shot?.summary.id, shot?.selectionRef, shot?.prompt, shot?.values]);
  const savedProjection = () => acknowledgedShot.current?.base === shotIdentity(item.shot) ? acknowledgedShot.current.shot : item.shot;
  const [, renderAcknowledgement] = useState(0);
  const current = scalarValues(savedProjection()?.values);
  const chooseGenerator = (ref: string) => {
    const next = generators.find(g => g.selectionRef === ref && g.availability);
    if (!next || ref === selectionRef || disabled) return;
    const store=useStudioStore.getState();
    if(Object.prototype.hasOwnProperty.call(store.storyboardPrompts,draftKey)||store.storyboardFields[draftKey]){
      setError("当前生成器有未保存的分镜草稿，请先保存或放弃，再切换生成器。草稿和正式素材均未清除。");return;
    }
    // An explicit row selection changes only this Shot, not the project default.
    // Media are never copied between Recipes; the backend retains their own sets.
    const token = scopeEpoch.current;
    setPendingSelection(ref);
    void run(async () => {
      try {
        await productClient.creation.updateShot(projectId, { shotId: item.id, name: savedName(), stage: "video", selectionRef: ref, values: scalarValues(draftFor(next, null, current)) });
        if (token !== scopeEpoch.current) return;
        setNote("镜头生成器已保存；旧首尾帧及其他 Recipe 的正式输入仍保留，不会自动生成。");
        onChanged();
      } catch (cause) { if (token === scopeEpoch.current) setPendingSelection(undefined); throw cause; }
    });
  };

  // Writer sections of the H3 prompt (风格/摘要/环境声/配乐); empty uses the software fallback.
  const [sections, setSections] = useState<ShotPromptSections>(EMPTY_SECTIONS);
  const savedSections = useRef<ShotPromptSections>(EMPTY_SECTIONS);
  const sectionsEpoch = useRef(0);
  const [sectionsReady, setSectionsReady] = useState(false);
  const [sectionsError, setSectionsError] = useState<string>();
  const editedSections = useRef(new Set<keyof ShotPromptSections>());
  useEffect(() => {
    const token = ++sectionsEpoch.current;
    setSectionsReady(false); setSectionsError(undefined);
    editedSections.current.clear();
    void productClient.storyEntities.promptSections(projectId, item.id).then(next => {
      if (token !== sectionsEpoch.current) return;
      savedSections.current = next;
      setSections(current => {
        const merged = { ...next, ...useStudioStore.getState().storyboardFields[draftKey]?.sections };
        for (const [key] of SECTION_FIELDS) if (editedSections.current.has(key)) merged[key] = current[key];
        return merged;
      });
      setSectionsReady(true);
    }).catch(cause => {
      if (token === sectionsEpoch.current) setSectionsError(`提示词分段读取失败：${normalizeProductError(cause).message}`);
    });
    return () => { ++sectionsEpoch.current; };
  }, [projectId, item.id,draftKey]);
  const persistSections = async () => {
    const next = sections;
    const token = ++sectionsEpoch.current;
    const submittedDraft=useStudioStore.getState().storyboardFields[draftKey]?.sections;
    const saved = await productClient.storyEntities.setPromptSections(projectId, item.id, next);
    clearField("sections",submittedDraft);
    if (token !== sectionsEpoch.current) return;
    const clean = { ...EMPTY_SECTIONS, ...saved };
    savedSections.current = clean; setSections(clean);
    setNote("提示词分段已保存");
  };
  const saveSections = () => {
    if (bindingsDisabled || !sectionsReady || JSON.stringify(sections) === JSON.stringify(savedSections.current)) return;
    void run(persistSections);
  };
  const referenceText = [prompt, savedSections.current.summary ?? ""].join("\n");
  const mentions = explicitEntityMentions(referenceText, entitiesReady ? entities : []);
  const hasMentions = mentions.entities.length > 0 || Boolean(mentions.error);
  const referenceField = generator?.fields.find(f => f.key === "reference_images" && f.type === "images");
  const referenceMode = generator?.mode.toUpperCase() === "REF2VA" && Boolean(referenceField);
  const referenceScope = JSON.stringify([projectId, item.id, selectionRef]);
  const [referenceState, setReferenceState] = useState<{ scope: string; view: VideoInputView }>();
  const [referenceError, setReferenceError] = useState<string>();
  const [referenceRev, setReferenceRev] = useState(0);
  const referenceEpoch = useRef(0);
  const notifyingInputs = useRef(false);
  const referenceView = referenceState?.scope === referenceScope ? referenceState.view : undefined;
  useEffect(() => subscribeVideoInputInvalidation(changed => {
    if (changed === projectId && !notifyingInputs.current) setReferenceRev(v => v + 1);
  }), [projectId]);
  useEffect(() => {
    const token = ++referenceEpoch.current;
    setReferenceState(undefined); setReferenceError(undefined);
    if (hasMentions && referenceMode && selectionRef) {
      void productClient.creation.inputsGet({ projectId, shotId: item.id, selectionRef }).then(view => {
        if (token !== referenceEpoch.current) return;
        if (view.selectionRef !== selectionRef) { setReferenceError("参考输入身份已变化，请重新读取。"); return; }
        setReferenceState({ scope: referenceScope, view });
      }).catch(cause => { if (token === referenceEpoch.current) setReferenceError(normalizeProductError(cause).message); });
    }
    return () => { ++referenceEpoch.current; };
  }, [referenceScope, hasMentions, referenceMode, referenceRev]);
  const referenceIds = referenceView?.inputs.filter(i => i.inputKey === "reference_images").sort((a, b) => a.ordinal - b.ordinal).map(i => i.assetId) ?? [];
  const entityIds = mentions.entities.map(entityAvatarAssetId);
  const combinedIds = [...new Set([...referenceIds, ...entityIds.filter((id): id is string => Boolean(id))])];
  const overReferenceLimit = referenceField && "maxItems" in referenceField && referenceField.maxItems != null && combinedIds.length > referenceField.maxItems;
  const entityIssue = !hasMentions ? undefined
    : !entitiesReady ? entitiesFailed ? "角色与场景读取失败，请点击上方重试。" : "正在读取当前项目角色与场景…"
    : generatorsFailed ? "生成器读取失败，请点击上方重试。"
    : mentions.error ?? (!referenceMode ? `当前镜头仍使用 ${generator?.mode ?? "未设置"}；@角色/场景需要 REF2VA。请在本行明确切换生成器，修改项目默认不会替换已有镜头。`
    : entityIds.some(id => !id) ? "引用的角色或场景尚未关联图片，请先在素材库添加图片。"
    : referenceError ?? (!referenceView ? "正在读取当前 Recipe 的正式参考输入…"
    : overReferenceLimit ? "角色与场景参考图超过当前 Recipe 上限，请调整引用或已有参考。"
    : entityIds.some(id => !referenceIds.includes(id!)) ? "正在自动应用角色与场景参考图…" : undefined));
  const canApplyReferences = hasMentions && entitiesReady && !mentions.error && referenceMode && referenceView && !referenceError && !overReferenceLimit && entityIds.length > 0 && entityIds.every(Boolean);
  const applyReferences = () => {
    if (disabled || !canApplyReferences || !referenceView || !selectionRef) return;
    const token = scopeEpoch.current, epoch = referenceEpoch.current;
    void run(async () => {
      try {
        const next = await productClient.creation.inputsSave({ selection: { projectId, shotId: item.id, selectionRef }, expected: referenceView.token,
          inputs: [...referenceView.inputs.filter(i => i.inputKey !== "reference_images"), ...combinedIds.map((assetId, ordinal) => ({ inputKey: "reference_images" as const, ordinal, assetId }))] });
        if (token !== scopeEpoch.current || epoch !== referenceEpoch.current) return;
        if (next.selectionRef !== selectionRef) throw new Error("Reference selection changed");
        setReferenceState({ scope: referenceScope, view: next });
        notifyingInputs.current = true; try { invalidateVideoInputs(projectId); } finally { notifyingInputs.current = false; }
        setNote("角色与场景参考图已保存；尚未创建生成任务。");
      } catch (cause) { if (token === scopeEpoch.current && epoch === referenceEpoch.current) setReferenceError(normalizeProductError(cause).message); throw cause; }
    });
  };
  // Reuse the formal OCC write, not entity bindings or a generation side effect.
  // Only saved row prompts are eligible; typing/IME must not persist half a name.
  const referenceApplyKey = JSON.stringify([referenceScope, referenceText, referenceView?.token, combinedIds]);
  const referenceAttempt = useRef<string | null>(null);
  useEffect(() => {
    if (disabled || !canApplyReferences || !entityIds.some(id => !referenceIds.includes(id!))
        || prompt.trim() !== (item.shot?.prompt ?? "").trim() || referenceAttempt.current === referenceApplyKey) return;
    const timer = setTimeout(() => {
      referenceAttempt.current = referenceApplyKey;
      applyReferences();
    }, 250);
    return () => clearTimeout(timer);
  }, [disabled, canApplyReferences, referenceApplyKey, item.shot?.prompt]);
  const [undo, setUndo] = useState<{ values?: Scalars; boundIds?: string[] }>();

  const preview = useMemo(() => recognize(prompt, entities, bound, generator, current, item.shot?.prompt ?? ""), [prompt, entities, bound, generator, current, item.shot?.prompt]);
  /** Saves the prompt and applies recognized fields; the note lists exactly what was filled, with undo. */
  const saveRow = async (patch: Omit<import("../../product/types").CreationShotRowSave, "shotId" | "stage">) => {
    const scope = scopeEpoch.current;
    ++bindingEpoch.current;
    const result = await productClient.creation.saveShotRow(projectId, { shotId: item.id, stage: "video", ...patch });
    if (scope !== scopeEpoch.current) return false;
    ++bindingEpoch.current;
    setBound(result.boundEntities.filter(e => e.projectId === projectId)); setBindingsReady(true);
    acknowledgedShot.current = { base: shotIdentity(item.shot), shot: result.shot };
    renderAcknowledgement(v => v + 1);
    return result.shot;
  };
  const persistPrompt = async () => {
    const text = prompt.trim();
    const promptChanged = text !== (item.shot?.prompt ?? "").trim();
    const r = recognize(text, entities, bound, generator, current, item.shot?.prompt ?? "");
    if (!promptChanged && !r.values && !r.addEntityIds.length) return item.shot;
    const before = { values: r.values ? current : undefined, boundIds: r.addEntityIds.length ? bound.map(e => e.id) : undefined };
    const saved = await saveRow({ ...(promptChanged ? { prompt: text } : {}), ...(r.values && generator ? { values: r.values, selectionRef: generator.selectionRef } : {}), ...(r.addEntityIds.length ? { entityIds: [...bound.map(e => e.id), ...r.addEntityIds] } : {}) });
    if (!saved) return;
    if (useStudioStore.getState().storyboardPrompts[draftKey] === prompt) useStudioStore.getState().setStoryboardPrompt(draftKey, undefined);
    const applied = r.labels.filter(l => !l.includes("（"));
    if (applied.length) { setUndo(before); setNote(`已识别并填入：${applied.join(" · ")}`); } else { setUndo(undefined); setNote("提示词已保存"); }
    onChanged();
    return saved;
  };
  const savePrompt = () => { if (!bindingsDisabled) void run(persistPrompt); };
  const undoRecognized = () => undo && !bindingsDisabled && void run(async () => {
    if (!await saveRow({ ...(undo.values && generator ? { values: undo.values, selectionRef: generator.selectionRef } : {}), ...(undo.boundIds ? { entityIds: undo.boundIds } : {}) })) return;
    setUndo(undefined); setNote("已撤销自动填入"); onChanged();
  });
  const saveValues = (next: Scalars, afterSave?: () => void) => void run(async () => {
    await productClient.creation.updateShot(projectId, { shotId: item.id, name: savedName(), stage: "video", values: next, selectionRef: selectionRef ?? generator?.selectionRef });
    const saved = savedProjection();
    if (saved) { acknowledgedShot.current = { base: shotIdentity(item.shot), shot: { ...saved, values: next } }; renderAcknowledgement(v => v + 1); }
    afterSave?.(); onChanged();
  });
  const durationField = generator?.fields.find(f => f.key === "duration_seconds" && (f.type === "integer" || f.type === "number"));
  const presets = generator?.resolutionPresets ?? [];
  const curW = numberOf(current.width), curH = numberOf(current.height);
  const currentPreset = presets.find(p => p.width === curW && p.height === curH);
  const aspects = [...new Set(presets.map(aspectKey))];
  const currentAspect = currentPreset ? aspectKey(currentPreset) : undefined;
  const sizeList = currentAspect ? presets.filter(p => aspectKey(p) === currentAspect) : presets;
  const choosePreset = (p?: ResolutionPresetLike) => p && saveValues({ ...current, width: { type: "integer", value: p.width }, height: { type: "integer", value: p.height } });
  const chooseAspect = (a: string) => choosePreset(resolvePreset({ aspect: a }, presets, curW && curH ? { width: curW, height: curH } : undefined));
  const savedDuration = numberOf(current.duration_seconds);
  const [duration, setDuration] = useState<string>(() => useStudioStore.getState().storyboardFields[draftKey]?.duration??(savedDuration === undefined ? "" : String(savedDuration)));
  const [durationBadInput, setDurationBadInput] = useState(false);
  const durationDirty = useRef(useStudioStore.getState().storyboardFields[draftKey]?.duration!==undefined);
  const durationScope = `${projectId}:${item.id}:${selectionRef ?? ""}`;
  const previousDurationScope = useRef(durationScope);
  useEffect(() => {
    if (previousDurationScope.current !== durationScope) { durationDirty.current = useStudioStore.getState().storyboardFields[draftKey]?.duration!==undefined; previousDurationScope.current = durationScope; setDurationBadInput(false); setDuration(useStudioStore.getState().storyboardFields[draftKey]?.duration??(savedDuration===undefined?"":String(savedDuration))); }
    if (!durationDirty.current) { setDuration(savedDuration === undefined ? "" : String(savedDuration)); setDurationBadInput(false); }
  }, [savedDuration, durationScope]);
  const saveDuration = () => {
    if (!durationField) return;
    const prev = numberOf(current.duration_seconds);
    const issue = editableDurationIssue(durationBadInput ? NaN : duration === "" ? undefined : Number(duration), durationField);
    if (issue) return; // The current draft error is already visible beside the field.
    if (duration === "" ) { if (prev !== undefined) { const { duration_seconds: _, ...rest } = current; saveValues(rest, () => { durationDirty.current = false; clearField("duration",duration); }); } else {durationDirty.current = false;clearField("duration",duration);} return; }
    const n = Number(duration); if (n === prev) { durationDirty.current = false; clearField("duration",duration); setDuration(String(prev)); setError(undefined); return; }
    const value = n;
    saveValues({ ...current, duration_seconds: { type: durationField.type as "integer", value } }, () => { durationDirty.current = false; clearField("duration",duration); setDuration(String(value)); });
  };
  const noGen = generatorsFailed ? "生成器读取失败，请点击上方重试。" : !generator ? "请先在详情中选择生成器" : undefined;
  const durationIssue = editableDurationIssue(durationBadInput ? NaN : duration === "" ? undefined : Number(duration), durationField);
  const changeDuration = (input: HTMLInputElement) => {
    const text = input.value, badInput = input.validity.badInput;
    const reverted = !badInput && (text === "" ? savedDuration === undefined : Number.isFinite(Number(text)) && Number(text) === savedDuration);
    durationDirty.current = !reverted;
    setDuration(text); setDurationBadInput(badInput);
    setField(draftKey, "duration", reverted ? undefined : text);
  };
  const cover = coverAsset(item);
  const percent = item.status === "GENERATING" ? runPercent(item.run) : null;
  // 构图用途: which bound composition governs the opening frame and which the final frame.
  const [usage, setUsage] = useState<ShotCompositionUsage>({ openingEntityId: null, endingEntityId: null });
  const usageEpoch = useRef(0);
  const [usageReady, setUsageReady] = useState(false);
  const boundKey = bound.map(e => e.id).join(",");
  useEffect(() => {
    const token = ++usageEpoch.current;
    setUsageReady(false);
    setUsage({ openingEntityId: null, endingEntityId: null });
    const read = productClient.storyEntities?.compositionUsage;
    if (typeof read === "function" && bindingsReady) {
      void Promise.resolve().then(() => read(projectId, item.id)).then(next => {
        if (token === usageEpoch.current && next) { setUsage({ openingEntityId: next.openingEntityId ?? null, endingEntityId: next.endingEntityId ?? null }); setUsageReady(true); }
      }).catch(cause => { if (token === usageEpoch.current) setError(normalizeProductError(cause).message); });
    }
    return () => { ++usageEpoch.current; };
  }, [projectId, item.id, boundKey, bindingsReady]);
  const chooseUsage = (slot: "openingEntityId" | "endingEntityId", entityId: string) => {
    if (bindingsDisabled || !usageReady) return;
    const next = { ...usage, [slot]: entityId || null };
    void run(async () => {
      const token = ++usageEpoch.current;
      const saved = await productClient.storyEntities.setCompositionUsage(projectId, item.id, next);
      if (token !== usageEpoch.current) return;
      setUsage({ openingEntityId: saved.openingEntityId ?? null, endingEntityId: saved.endingEntityId ?? null });
      setNote("构图用途已保存；生成时开场构图只决定开头画面，结尾构图只决定最后画面。");
    });
  };
  // Local evidence fences reads in flight; only authoritative semantic evidence
  // below owns retry identity (a notification alone must not renew a lost ACK).
  const generationLocal = { projectId, shotId: item.id, selectionRef, prompt, values: item.shot?.values, referenceRev, inputToken: referenceView?.token, sectionsReady, sections: savedSections.current, usage };
  const generationDraft = semanticJson(generationLocal);
  const generationAttempt = useRef<{ draft: string; key: string } | null>(null);
  const latestGenerationDraft = useRef(generationDraft);
  latestGenerationDraft.current = generationDraft;
  const generating = ["GENERATING", "QUEUED", "PAUSED"].includes(item.status) || Boolean(item.error);
  const generate = () => !generating && !bindingsDisabled && !entityIssue && !durationIssue && selectionRef && item.shot && void run(async () => {
    // Validate the local draft before any prompt/name write or preflight.
    if (durationDirty.current) {
      const issue = editableDurationIssue(duration === "" ? undefined : Number(duration), durationField);
      if (issue) { setError(issue); return; }
    }
    deferredPromptBlur.current = false;
    deferredFieldBlur.current = undefined;
    const token = scopeEpoch.current;
    // A blur into this submit button is owned by this one transaction instead
    // of a competing autosave. Persist first; a failed/stale save never generates.
    const changed = prompt.trim() !== (item.shot!.prompt ?? "").trim();
    const otherEdits = name.trim() !== savedName() || durationDirty.current || JSON.stringify(sections) !== JSON.stringify(savedSections.current);
    let saved = changed ? await persistPrompt() : savedProjection()!;
    if (!saved || token !== scopeEpoch.current) return;
    if (name.trim() !== savedName()) {
      if (!name.trim()) throw new Error("镜头名称不能为空");
      await productClient.creation.updateShot(projectId, { shotId: item.id, name: name.trim() });
      acknowledgedName.current = { base: item.name, value: name.trim() };
      clearField("name",name);
      if (token !== scopeEpoch.current) return;
    }
    if (durationDirty.current) {
      const n = duration === "" ? undefined : Number(duration);
      const value = n;
      const issue = editableDurationIssue(value, durationField);
      if (issue) { setError(issue); return; }
      const { duration_seconds: _previous, ...rest } = scalarValues(saved.values);
      const next = await saveRow({ values: value === undefined ? rest : { ...rest, duration_seconds: { type: durationField?.type === "number" ? "number" : "integer", value } }, selectionRef });
      if (!next || token !== scopeEpoch.current) return;
      saved = next; durationDirty.current = false; clearField("duration",duration);
    }
    if (JSON.stringify(sections) !== JSON.stringify(savedSections.current)) {
      if (!sectionsReady) throw new Error("请先完成提示词分段读取后再生成");
      await persistSections();
      if (token !== scopeEpoch.current) return;
    }
    if (saved.summary.id !== item.id || saved.selectionRef !== selectionRef) throw new Error("Saved shot identity changed");
    if (otherEdits) onChanged();
    const persistedDraft = semanticJson({ ...generationLocal, prompt: changed ? saved.prompt : prompt, values: saved.values, sections: savedSections.current });
    const isCurrent = () => token === scopeEpoch.current && [generationDraft, persistedDraft].includes(latestGenerationDraft.current);
    if (!isCurrent()) return;
    const values = { ...saved.values, prompt: { type: "string" as const, value: changed ? saved.prompt : prompt } };
    // Read on explicit submission, not for every row/poll. All persistent modes
    // need their own media revision, even without an @mention (I2V/FIRST_LAST).
    const evidence = generator?.persistentInputs ? await Promise.all([
      productClient.creation.inputsGet({ projectId, shotId: item.id, selectionRef }),
      productClient.storyEntities.promptSections(projectId, item.id),
      productClient.storyEntities.compositionUsage(projectId, item.id),
    ]) : undefined;
    if (!isCurrent()) return;
    if (evidence && evidence[0].selectionRef !== selectionRef) throw new Error("Reference selection changed");
    const fingerprint = semanticJson([projectId, item.id, selectionRef, values, evidence?.[0].token, evidence?.[1], evidence?.[2]]);
    const base = { projectId, shotId: item.id, stage: "video" as const, selectionRef, values, expectedVideoInputs: evidence?.[0].token };
    const readiness = await productClient.creation.readinessGet({ ...base, submissionIdempotencyKey: "readiness-only" });
    if (!isCurrent()) return;
    if (!readiness.ready) { setError(readiness.issues.map(i => i.message).join("；") || "尚未就绪，请在详情中完成设置"); return; }
    const attempt = generationAttempt.current?.draft === fingerprint ? generationAttempt.current : { draft: fingerprint, key: newKey() };
    generationAttempt.current = attempt;
    const ack = await productClient.creation.generate({ ...base, submissionIdempotencyKey: attempt.key });
    if (ack.accepted) {
      if (generationAttempt.current === attempt) generationAttempt.current = null;
      invalidateRuns(projectId, { library: false });
    }
    if (token !== scopeEpoch.current) return; // Accepted Queue work remains owned by the backend.
    if (ack.accepted) setAcceptedRun(ack.runRef);
    if (!isCurrent()) { onChanged(); return; }
    if (ack.accepted && ack.startOutcome === "FAILED_TO_START") {
      setNote("运行已保存，启动失败");
      setError(ack.startIssue ? normalizeProductError(ack.startIssue).message : "请查看运行详情，检查环境后手动启动。");
    } else setNote(!ack.accepted ? "未被接受" : ack.startOutcome === "STARTED" ? "已启动生成" : ack.startOutcome === "ALREADY_ACCEPTED" ? "已定位原运行，未重复提交" : "已写入生产队列");
    onChanged();
  });
  const promptHints = h3PromptHints({
    description: prompt,
    durationSeconds: savedDuration,
    referenceCount: referenceIds.length,
    unmentionedNames: bound.filter(e => entityAvatarAssetId(e) && !mentions.entities.some(m => m.id === e.id)).map(e => e.name),
  });
  const byKind = useMemo(() => Object.fromEntries(KINDS.map(k => [k, bound.filter(e => e.kind === k)])) as Record<StoryEntityKind, StoryEntity[]>, [bound]);
  const chips = (list: StoryEntity[]) => list.length ? list.map(e => <span key={e.id} className="shot-row-inline-chip"><Avatar entity={e} url={(entityAvatarAssetId(e) && urls[entityAvatarAssetId(e)!]) || undefined} />{e.name}</span>) : <span className="muted">未绑定</span>;
  const content = renderPrompt(prompt, entities, urls);
  const atMatches = useMemo(() => {
    if (!atMention || !entities.length) return [];
    const q = atMention.query.toLowerCase();
    return entities.filter(e => !q || e.name.toLowerCase().includes(q));
  }, [atMention, entities]);
  const updateAtState = (text: string, caretPos: number | null) => {
    if (caretPos === null || !entities.length) { setAtMention(null); return; }
    const prefix = text.slice(0, caretPos);
    const match = /(?:^|\s)@([^\s@]*)$/.exec(prefix);
    if (!match) { setAtMention(null); return; }
    const start = caretPos - match[1].length - 1;
    setAtMention({ start, end: caretPos, query: match[1] });
    setAtIdx(0);
  };
  const applyAtEntity = (entity: StoryEntity) => {
    if (!atMention) return;
    const token = `@${entity.name} `;
    const next = `${prompt.slice(0, atMention.start)}${token}${prompt.slice(atMention.end)}`;
    setPrompt(next);
    setAtMention(null);
    const nextPos = atMention.start + token.length;
    setTimeout(() => { if (promptRef.current) { promptRef.current.focus(); promptRef.current.setSelectionRange(nextPos, nextPos); } }, 0);
  };
  const moreMenuRef = useRef<HTMLDetailsElement>(null);
  const entityMenuRef = useRef<HTMLDetailsElement>(null);
  useEffect(() => {
    const closeOutside = (e: MouseEvent) => {
      if (!(e.target instanceof Node)) return;
      if (moreMenuRef.current?.open && !moreMenuRef.current.contains(e.target)) moreMenuRef.current.open = false;
      if (entityMenuRef.current?.open && !entityMenuRef.current.contains(e.target)) entityMenuRef.current.open = false;
    };
    const closeEsc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (moreMenuRef.current?.open) moreMenuRef.current.open = false;
      if (entityMenuRef.current?.open) entityMenuRef.current.open = false;
    };
    document.addEventListener("mousedown", closeOutside);
    window.addEventListener("keydown", closeEsc);
    return () => { document.removeEventListener("mousedown", closeOutside); window.removeEventListener("keydown", closeEsc); };
  }, []);
  const shotNumber = (position ?? item.ordinal) + 1;
  const statusClass = item.error ? "failed" : item.status.toLowerCase();
  const visibleEntities = entities.filter(e => bound.some(b => b.id === e.id) || (entityQuery.trim() && e.name.toLowerCase().includes(entityQuery.trim().toLowerCase())));
  return <article id={`storyboard-shot-${item.id}`} data-focused={focused||undefined} data-drag-over={dragOver||undefined} className="shot-row-card" aria-label={`分镜 ${shotNumber} ${item.name}`} data-status={item.status}
    onDragOver={e => { if (disabled || !onMoveTo || !e.dataTransfer.types.includes("application/x-aistudio-shot")) return; e.preventDefault(); e.dataTransfer.dropEffect = "move"; if (!dragOver) setDragOver(true); }}
    onDragLeave={() => { if (dragOver) setDragOver(false); }}
    onDrop={e => {
      setDragOver(false);
      if (disabled || !onMoveTo) return;
      const raw = e.dataTransfer.getData("application/x-aistudio-shot");
      if (!raw) return;
      e.preventDefault();
      try {
        const payload = JSON.parse(raw) as { projectId?: string; shotId?: string };
        if (payload.projectId === projectId && payload.shotId && payload.shotId !== item.id) onMoveTo(payload.shotId, position ?? item.ordinal);
      } catch { /* ignore malformed drag payload */ }
    }}>
    <div className="shot-row-index-col">
      {selectable && <input type="checkbox" aria-label={`选择分镜 ${item.name}`} checked={selected} onChange={onToggleSelect} />}
      <div className="shot-row-index">{String(shotNumber).padStart(2, "0")}</div>
      {onMoveTo && totalCount > 1 && <span className="shot-row-drag" draggable={!disabled} title="按住拖拽调整分镜顺序" aria-hidden="true" onDragStart={e => { e.dataTransfer.setData("application/x-aistudio-shot", JSON.stringify({ projectId, shotId: item.id })); e.dataTransfer.effectAllowed = "move"; }}>⋮⋮</span>}
    </div>
    <div className="shot-row-media">
      <div className="shot-row-preview">{cover ? <CandidateThumbnail asset={cover} playable /> : <span className="storyboard-cover-empty">暂无预览</span>}
        {percent !== null && <span className="storyboard-ring" style={{ ["--p" as string]: `${percent}` }} title="任务完成比例，不是视频推理百分比" aria-label={runProgressText(item.run)}>{item.run ? `${item.run.progress.succeeded+item.run.progress.failed+item.run.progress.cancelled}/${item.run.progress.total}` : "—"}</span>}
        <span className="shot-row-aspect-pill" title="当前画幅与分辨率">{shotResolution(item.shot)}</span>
      </div>
      {item.candidates.length > 0 && <div className="shot-row-strip" aria-label="候选结果">{item.candidates.map(asset => <div key={asset.id}>
        <button type="button" title={`预览：${asset.name}`} aria-label={`预览候选 ${asset.name}`} onClick={() => lightbox?.open({kind:"video",projectId,asset})}><CandidateThumbnail asset={asset} playable={false} /></button>
        <button type="button" title={asset.reviewState==="REJECTED"?"此视频已退回，请先重新审核后再选用。":undefined} disabled={disabled || asset.reviewState==="REJECTED" || item.shot?.selectedResultId === asset.id} onClick={() => void run(async () => { await productClient.creation.selectResult(projectId, item.id, "video", asset.id); invalidateRuns(projectId, { library: false }); onChanged(); })}>{item.shot?.selectedResultId === asset.id ? asset.reviewState === "REJECTED" ? "已选用（已退回）" : "已选用" : `选用 ${asset.name}`}</button>
        <small>{reviewLabel(asset.reviewState)}</small>
      </div>)}</div>}
    </div>
    <div className="shot-row-prompt">
      <div className="shot-row-head">
        <input className="shot-row-name-input" aria-label={`${item.name} 名称`} value={name} disabled={disabled} onChange={e => {setName(e.target.value);setField(draftKey,"name",e.target.value===item.name?undefined:e.target.value);}} onBlur={e => { if(e.relatedTarget instanceof HTMLElement&&e.relatedTarget.closest("[data-discard-fields]"))return; if (e.relatedTarget === generateButton.current) deferredFieldBlur.current = "name"; else saveName(); }} onKeyDown={e => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); }} />
        <span className={`storyboard-badge ${statusClass}`}>{item.error ? "读取失败" : storyboardStatusText(item)}</span>
        {item.candidates.length > 0 && <small className="shot-row-review-meta">{candidateReviewSummary(item.candidates)}</small>}
        {item.shot?.selectedResultId && selectedResultRejected(item) && <small className="shot-row-review-meta">已选用（已退回）</small>}
      </div>
      <div className="shot-row-prompt-box">
        <textarea ref={promptRef} aria-label={`${item.name} 提示词`} placeholder="描述画面动作与镜头语言…（输入 @ 引用角色/场景，支持 5秒 / 16:9 自动识别）" value={prompt} disabled={bindingsDisabled}
          onChange={e => { setPrompt(e.target.value); updateAtState(e.target.value, e.target.selectionStart); }}
          onClick={e => updateAtState(e.currentTarget.value, e.currentTarget.selectionStart)}
          onBlur={e => { setAtMention(null); deferredPromptBlur.current = e.relatedTarget === generateButton.current; if (!deferredPromptBlur.current && !(e.relatedTarget instanceof HTMLElement && e.relatedTarget.closest("[data-discard-prompt]"))) savePrompt(); }}
          onKeyDown={e => {
            if (atMatches.length > 0 && !e.ctrlKey && !e.metaKey && !e.altKey) {
              if (e.key === "ArrowDown") { e.preventDefault(); setAtIdx(i => (i + 1) % atMatches.length); return; }
              if (e.key === "ArrowUp") { e.preventDefault(); setAtIdx(i => (i - 1 + atMatches.length) % atMatches.length); return; }
              if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); applyAtEntity(atMatches[atIdx] ?? atMatches[0]); return; }
              if (e.key === "Escape") { e.preventDefault(); setAtMention(null); return; }
            }
            if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); setAtMention(null); savePrompt(); }
          }} title="输入 @ 自动补全角色/场景；失焦或 Ctrl+Enter 保存；时长、画幅、分辨率会被自动识别并填入" />
        {atMatches.length > 0 && <ul className="shot-row-at-menu" role="listbox" aria-label={`${item.name} 插入实体`}>
          {atMatches.map((entity, idx) => <li key={entity.id}><button type="button" role="option" aria-selected={idx === atIdx} className={idx === atIdx ? "shot-row-at-active" : undefined} onMouseDown={e => e.preventDefault()} onMouseEnter={() => setAtIdx(idx)} onClick={() => applyAtEntity(entity)}><Avatar entity={entity} url={(entityAvatarAssetId(entity) && urls[entityAvatarAssetId(entity)!]) || undefined} /><span>@{entity.name}</span><small className="muted">{KIND_LABEL[entity.kind]}</small></button></li>)}
        </ul>}
      </div>
      <div className="shot-row-entity-bar">
        {bound.map(e => { const aid = entityAvatarAssetId(e); return <span key={e.id} className="shot-row-inline-chip" title={`${KIND_LABEL[e.kind]} · ${e.name}`}><Avatar entity={e} url={aid ? urls[aid] : undefined} /><span>{e.name}</span></span>; })}
        <details ref={entityMenuRef} className="shot-row-entity-popover">
          <summary>{bound.length ? "+ 实体" : "+ 绑定角色/场景"}</summary>
          <div className="shot-row-entity-popover-body">
            <label className="shot-row-entity-search"><input type="search" value={entityQuery} onChange={e => setEntityQuery(e.target.value)} placeholder="搜索角色、场景、道具或构图…" aria-label={`${item.name} 搜索引用`} /></label>
            <ul className="shot-row-entities" aria-label="项目角色与场景" aria-busy={!bindingsReady}>{entities.length ? visibleEntities.map(e => { const aid = entityAvatarAssetId(e); const on = bound.some(b => b.id === e.id); return <li key={e.id}><button type="button" className={on ? "bound" : undefined} aria-pressed={on} disabled={bindingsDisabled} title={(on ? "解除绑定 " : "绑定 ") + `${KIND_LABEL[e.kind]} · ${e.name}`} onClick={() => toggle(e.id)}><Avatar entity={e} url={aid ? urls[aid] : undefined} /><small>{e.name}</small></button><button type="button" disabled={bindingsDisabled} aria-label={`插入 @${e.name}`} onClick={() => { const next = `${prompt}${prompt && !/\s$/.test(prompt) ? " " : ""}@${e.name}`; setPrompt(next); useStudioStore.getState().setStoryboardPrompt(draftKey, next); }}>插入 @{e.name}</button></li>; }) : <li className="muted">{entitiesFailed ? "角色与场景读取失败，请点击上方重试。" : !entitiesReady ? "正在读取当前项目角色与场景…" : "素材库中还没有角色与场景"}</li>}</ul>
          </div>
        </details>
        {byKind.composition.length > 0 && <div className="shot-row-composition-usage">
          {([["openingEntityId", "开场构图", "endingEntityId"], ["endingEntityId", "结尾构图", "openingEntityId"]] as const).map(([slot, label, other]) => <label key={slot}><span>{label}</span>
            <select aria-label={`${item.name} ${label}`} value={usage[slot] ?? ""} disabled={bindingsDisabled || !usageReady} onChange={e => chooseUsage(slot, e.target.value)}>
              <option value="">不指定</option>
              {byKind.composition.map(e => <option key={e.id} value={e.id} disabled={usage[other] === e.id}>{e.name}</option>)}
            </select></label>)}
        </div>}
      </div>
      {fieldsDraft && <section className="shot-row-draft-bar" aria-label="未保存的镜头字段"><span role="status">字段未保存</span>
        {fieldsDraft.name!==undefined&&<button type="button" disabled={bindingsDisabled} onClick={saveName}>重试保存名称</button>}
        {fieldsDraft.duration!==undefined&&<button type="button" disabled={bindingsDisabled} onClick={saveDuration}>重试保存时长</button>}
        {fieldsDraft.sections!==undefined&&<button type="button" disabled={bindingsDisabled||!sectionsReady} onClick={saveSections}>重试保存分段</button>}
        <button type="button" data-discard-fields disabled={bindingsDisabled} onClick={()=>{void requestConfirm({ title: "放弃未保存字段", message: "放弃此镜头尚未保存的名称、时长和提示词分段？", confirmLabel: "放弃修改", tone: "danger" }).then(ok=>{if(!ok)return;setField(draftKey,"name",undefined);setField(draftKey,"duration",undefined);setField(draftKey,"sections",undefined);setName(item.name);durationDirty.current=false;setDurationBadInput(false);setDuration(savedDuration===undefined?"":String(savedDuration));setSections(savedSections.current);});}}>放弃未保存字段</button></section>}
      {preview.labels.length > 0 && <p className="shot-row-recognized" aria-label="识别结果">识别到：{preview.labels.join(" · ")}</p>}
      {preview.warnings.length > 0 && <p role="status" className="shot-row-inline-note" aria-label="提示词识别提示">{preview.warnings.join(" ")}</p>}
      {prompt !== (item.shot?.prompt ?? "") && <p role="status" className="shot-row-draft-bar"><span>提示词尚未保存</span><button type="button" disabled={bindingsDisabled} onClick={savePrompt}>保存提示词</button><button type="button" disabled={bindingsDisabled} data-discard-prompt onClick={() => { void requestConfirm({ title: "放弃未保存提示词", message: "放弃本镜头未保存的提示词？", confirmLabel: "放弃修改", tone: "danger" }).then(ok => { if (ok) { useStudioStore.getState().setStoryboardPrompt(draftKey, undefined); setPromptLocal(item.shot?.prompt ?? ""); } }); }}>放弃未保存提示词</button></p>}
      {promptHints.length > 0 && <ul className="shot-row-hints muted" aria-label="提示词写作建议">{promptHints.map(h => <li key={h}>{h}</li>)}</ul>}
      {hasMentions && <section aria-label="角色与场景生成引用" className="composer-entity-references">
        <p>{entityIssue ?? "角色与场景已进入正式参考输入，生成时按顺序引用。"}</p>
        {mentions.entities.map(entity => { const id = entityAvatarAssetId(entity); const index = id ? referenceIds.indexOf(id) : -1; return <small key={entity.id}>@{entity.name} → {index >= 0 ? `<Picture ${index + 1}>` : "等待自动应用"}</small>; })}
        <button type="button" disabled={disabled || !canApplyReferences || !entityIssue} onClick={applyReferences}>应用角色与场景参考图</button>
        {referenceMode && <button type="button" disabled={disabled} onClick={() => setReferenceRev(v => v + 1)}>重新读取参考输入</button>}
      </section>}
      <div className="shot-row-disclosures">
        <details className="shot-row-sections" aria-label="提示词分段">
          <summary>风格 / 声效分段</summary>
          {!sectionsReady && !sectionsError && <p role="status">正在读取提示词分段…</p>}
          {sectionsError && <p role="alert" className="storyboard-error">{sectionsError}</p>}
          {SECTION_FIELDS.map(([key, label, hint]) => <label key={key}><span>{label}</span>
            <textarea aria-label={`${item.name} ${label}`} placeholder={hint} value={sections[key] ?? ""} disabled={bindingsDisabled}
              onChange={e => { editedSections.current.add(key); const next={...sections,[key]:e.target.value};setSections(next);const patch={...useStudioStore.getState().storyboardFields[draftKey]?.sections};if(next[key]===savedSections.current[key])delete patch[key];else patch[key]=next[key];setField(draftKey,"sections",Object.keys(patch).length?patch:undefined); }} onBlur={e => { if (e.relatedTarget === generateButton.current) deferredFieldBlur.current = "sections"; else if(!(e.relatedTarget instanceof HTMLElement&&e.relatedTarget.closest("[data-discard-fields]")))saveSections(); }} /></label>)}
        </details>
        <details className="shot-row-details">
          <summary>分镜结构</summary>
          <dl className="shot-row-structured" aria-label="分镜描述">
            <div><dt>时长</dt><dd>{shotDuration(item.shot)}</dd></div>
            <div><dt>场景</dt><dd>{chips(byKind.scene)}</dd></div>
            <div><dt>角色</dt><dd>{chips(byKind.character)}</dd></div>
            <div><dt>物品</dt><dd>{chips(byKind.prop)}</dd></div>
            <div><dt>构图</dt><dd>{chips(byKind.composition)}</dd></div>
            <div><dt>画面内容</dt><dd>{content}</dd></div>
          </dl>
        </details>
      </div>
      {error && <p role="alert" className="storyboard-error">{error}</p>}
      {item.error && <p role="alert" className="storyboard-error">{item.error}</p>}
      {note && <p role="status" className="shot-row-inline-note">{note}{undo && <button type="button" className="shot-row-undo" disabled={bindingsDisabled} onClick={undoRecognized}>撤销</button>}</p>}
      {acceptedRun && <button type="button" className="shot-row-run-link" onClick={() => onRun(acceptedRun)}>查看已保存运行</button>}
    </div>
    <div className="shot-row-fields">
      <label><span>生成器</span><select aria-label={`${item.name} 生成器`} value={pendingSelection ?? selectionRef ?? ""} disabled={disabled} onChange={e => chooseGenerator(e.target.value)}>
        {(!selectionRef || !generators.some(g => g.selectionRef === selectionRef)) && <option value={selectionRef ?? ""} disabled>{selectionRef ? "当前生成器不可用" : "请选择生成器"}</option>}
        {generators.map(g => <option key={g.selectionRef} value={g.selectionRef} disabled={!g.availability}>{g.mode.toUpperCase()} · {g.name}</option>)}
      </select></label>
      {pendingSelection && !working && <button type="button" onClick={onChanged}>刷新已保存的镜头设置</button>}
      {durationField
        ? <label><span>时长</span><input type="number" aria-label={`${item.name} 时长（秒）`} min={"min" in durationField ? durationField.min : undefined} max={shotDurationMax("max" in durationField ? durationField.max : undefined)} step={durationField.type === "integer" ? 1 : "any"} value={duration} disabled={disabled} aria-invalid={Boolean(durationIssue)} aria-describedby={durationIssue ? `duration-issue-${projectId}-${item.id}` : undefined} onChange={e => changeDuration(e.currentTarget)} onBlur={e => { if (e.relatedTarget === generateButton.current) deferredFieldBlur.current = "duration"; else if(!(e.relatedTarget instanceof HTMLElement&&e.relatedTarget.closest("[data-discard-fields]")))saveDuration(); }} onKeyDown={e => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); }} /><small>秒</small></label>
        : <label><span>时长</span><output title={noGen ?? "当前生成器没有时长参数"}>{shotDuration(item.shot)}</output></label>}
      {durationIssue && <small id={`duration-issue-${projectId}-${item.id}`} className="shot-row-duration-issue" role="alert">{durationIssue}</small>}
      {presets.length > 0
        ? <><label><span>画幅</span><select aria-label={`${item.name} 画幅`} value={currentAspect ?? ""} disabled={disabled} onChange={e => chooseAspect(e.target.value)}>{!currentAspect && <option value="" disabled>未设置</option>}{aspects.map(a => <option key={a} value={a}>{a}</option>)}</select></label>
          <label><span>分辨率</span><select aria-label={`${item.name} 分辨率`} value={currentPreset?.id ?? ""} disabled={disabled} onChange={e => choosePreset(presets.find(p => p.id === e.target.value))}>{!currentPreset && <option value="" disabled>{curW && curH ? `${curW}×${curH}` : "未设置"}</option>}{sizeList.map(p => <option key={p.id} value={p.id}>{p.label || `${p.width}×${p.height}`}</option>)}</select></label></>
        : <label><span>画幅</span><output title={noGen ?? "当前生成器没有分辨率预设"}>{shotResolution(item.shot)}</output></label>}
    </div>
    <div className="shot-row-actions">
      <button ref={generateButton} type="button" className="primary" disabled={generating || bindingsDisabled || !selectionRef || Boolean(entityIssue) || Boolean(durationIssue)} title={entityIssue ?? durationIssue ?? (selectionRef ? "写入生产队列并生成" : "请先选择本镜头的生成器")} onClick={generate} onBlur={() => { if (deferredPromptBlur.current) { deferredPromptBlur.current = false; savePrompt(); } const field = deferredFieldBlur.current; deferredFieldBlur.current = undefined; if (field === "name") saveName(); if (field === "duration") saveDuration(); if (field === "sections") saveSections(); }}>{item.candidates.length ? "按当前设置再生成" : "生成视频"}</button>
      <button type="button" onClick={onOpen}>编辑与详情</button>
      {onReview && item.candidates.length > 0 && item.run && <button type="button" disabled={disabled} onClick={onReview}>审核与选用</button>}
      {item.status === "GENERATING" && item.run?.availableActions.includes("CANCEL") && <button type="button" className="shot-row-danger" disabled={busy} onClick={cancelGeneration}>取消生成</button>}
      <details ref={moreMenuRef} className="shot-row-more">
        <summary aria-label={`${item.name} 更多操作`} title="排序、插入、复制与删除">⋯ 更多</summary>
        <div className="shot-row-more-menu">
          {onMove && <><button type="button" disabled={disabled || isFirst} onClick={() => { if (moreMenuRef.current) moreMenuRef.current.open = false; onMove(-1); }}>上移</button><button type="button" disabled={disabled || isLast} onClick={() => { if (moreMenuRef.current) moreMenuRef.current.open = false; onMove(1); }}>下移</button></>}
          {onMoveTo && totalCount > 1 && <>
            <button type="button" aria-expanded={movePickerOpen} disabled={disabled} onClick={() => onMovePickerChange(!movePickerOpen)}>移至镜号</button>
            {movePickerOpen && <label className="shot-row-jump">
              <select aria-label={`${item.name} 移至镜号`} value={position ?? item.ordinal} disabled={disabled} onChange={event => {
                const target = Number(event.currentTarget.value);
                onMovePickerChange(false);
                if (moreMenuRef.current) moreMenuRef.current.open = false;
                onMoveTo(item.id, target);
              }}>
                {Array.from({ length: totalCount }, (_, idx) => <option key={idx} value={idx}>第 {idx + 1} 镜</option>)}
              </select>
            </label>}
          </>}
          {onInsert && <button type="button" disabled={disabled} onClick={() => { if (moreMenuRef.current) moreMenuRef.current.open = false; onInsert(); }}>在此后插入</button>}
          {onClone && <button type="button" disabled={disabled} title="在此镜头后插入副本（不复制生成结果）" onClick={() => { if (moreMenuRef.current) moreMenuRef.current.open = false; onClone(); }}>复制此镜</button>}
          <button type="button" className="shot-row-danger" disabled={disabled} onClick={() => { if (moreMenuRef.current) moreMenuRef.current.open = false; remove(); }}>删除分镜</button>
        </div>
      </details>
    </div>
  </article>;
}

/** Highlights @EntityName tokens of real project entities as avatar chips. */
function renderPrompt(text: string, entities: StoryEntity[], urls: Record<string, string>) {
  if (!text.trim()) return <span className="muted">尚未填写提示词</span>;
  const names = [...entities].sort((a, b) => b.name.length - a.name.length);
  const out: (string | ReactElement)[] = [];
  let rest = text; let key = 0;
  while (rest) {
    const at = rest.indexOf("@");
    if (at < 0) { out.push(rest); break; }
    out.push(rest.slice(0, at));
    const hit = names.find(e => rest.startsWith(`@${e.name}`, at));
    if (hit) { out.push(<span key={key++} className="shot-row-inline-chip"><Avatar entity={hit} url={(entityAvatarAssetId(hit) && urls[entityAvatarAssetId(hit)!]) || undefined} />{hit.name}</span>); rest = rest.slice(at + 1 + hit.name.length); }
    else { out.push("@"); rest = rest.slice(at + 1); }
  }
  return <>{out}</>;
}
