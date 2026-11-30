import { emitToast } from "../../services/appEvents";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { shotDurationIssue, shotDurationMax } from "../../product/shotDuration";
import type { RecipeField } from "../../types/generation";
import type { CreateController } from "./CreateController";
import { assetIds, fieldLabel, mediaKind, mediaValue } from "./createModel";
import { modeLabel, packageOptionLabel, packageVariantHint } from "../../product/generatorPresentation";
import { AssetImageThumb, CandidateThumbnail, loadLibraryImageUrl, retainLibraryImage, useMediaLightbox } from "./CreateMediaPreview";
import { useShotEntityBindings } from "./ShotEntityChips";
import { ImageAssetPicker } from "../../components/ImageAssetPicker";
import { ParamField, PromptPickerDialog, ReferencePanel, ResolutionPicker, presetAspectKey } from "./CreateInputs";
import { ReadinessStatus } from "./CreateResults";
import { useStudioStore } from "../../stores/studioStore";
import { productClient } from "../../product/client";
import type { StoryEntity } from "../../types/storyEntity";
import { entityAvatarAssetId } from "../../types/storyEntity";
import { onStoryEntitiesChanged } from "../../services/appEvents";
import { withConfirm } from "../../services/confirmDialog";
import { explicitEntityMentions, parseShotPrompt, resolvePromptSettings } from "./shotPromptParser";

type Kind = "image" | "video" | "audio";
type Asset = { id: string; name: string; mediaKind: string; thumbnailBytes?: number[] | null };
/** One bound media input. Images are numbered "Image N" in submit order (field order, then item order). */
export interface ComposerReference { n: number; label: string; field: RecipeField; fieldKey: string; index: number; kind: Kind; assetId: string; asset?: Asset }
const TOKEN = /Image (\d+)/g;
const AUTOSAVE_MS = 250;
const KIND_PREFIX: Record<Kind, string> = { image: "图片", video: "Video", audio: "Audio" };
/** Resolution presets come from backend h3_resolution.rs (megapixel ladder, multiple of 32). */

export function composerReferences(fields: RecipeField[], values: CreateController["values"], choices: Asset[]): ComposerReference[] {
  const out: ComposerReference[] = []; const counters: Record<Kind, number> = { image: 0, video: 0, audio: 0 };
  for (const field of fields) {
    const kind = mediaKind(field) as Kind | null; if (!kind) continue;
    assetIds(values[field.key]).forEach((id, index) => { const n = ++counters[kind]; out.push({ n, label: `${KIND_PREFIX[kind]} ${n}`, field, fieldKey: field.key, index, kind, assetId: id, asset: choices.find(a => a.id === id) }); });
  }
  return out;
}
function gcd(a: number, b: number): number { return b ? gcd(b, a % b) : a; }
export function aspectOf(w: number, h: number) { const g = gcd(w, h) || 1; const r = `${w / g}:${h / g}`; const known = ["16:9", "9:16", "1:1", "4:3", "3:4", "21:9"]; if (known.includes(r)) return r; const q = w / h; return known.find(k => { const [a, b] = k.split(":").map(Number); return Math.abs(a / b - q) < 0.03; }) ?? r; }
/** Image thumbs use loadLibraryImageUrl (library imageGet). */
function chipNode(ref: ComposerReference, url?: string) {
  const chip = document.createElement("span");
  chip.className = "composer-chip"; chip.contentEditable = "false"; chip.dataset.ref = String(ref.n);
  if (url) { const img = document.createElement("img"); img.src = url; img.alt = ""; chip.appendChild(img); }
  const label = document.createElement("span"); label.textContent = ref.label; chip.appendChild(label);
  return chip;
}
function entityChipNode(entity: StoryEntity, url?: string) {
  const chip = document.createElement("span");
  chip.className = "composer-chip"; chip.contentEditable = "false"; chip.dataset.entity = entity.id; chip.dataset.entityName = entity.name;
  if (url) { const img = document.createElement("img"); img.src = url; img.alt = ""; chip.appendChild(img); }
  const label = document.createElement("span"); label.textContent = `@${entity.name}`; chip.appendChild(label);
  return chip;
}
function build(root: HTMLElement, value: string, images: ComposerReference[], url: (r: ComposerReference) => string | undefined) {
  root.replaceChildren(); let last = 0;
  for (const m of value.matchAll(TOKEN)) {
    const ref = images.find(r => r.n === Number(m[1])); if (!ref) continue;
    if (m.index! > last) root.appendChild(document.createTextNode(value.slice(last, m.index)));
    root.appendChild(chipNode(ref, url(ref))); last = m.index! + m[0].length;
  }
  if (last < value.length) root.appendChild(document.createTextNode(value.slice(last)));
}
export function serializePrompt(node: Node): string {
  let out = "";
  node.childNodes.forEach(child => {
    if (child.nodeType === Node.TEXT_NODE) out += child.textContent ?? "";
    else if (child instanceof HTMLElement) {
      if (child.dataset.ref) out += `Image ${child.dataset.ref}`;
      else if (child.tagName === "BR") out += "\n";
      else { if (child.tagName === "DIV" && out && !out.endsWith("\n")) out += "\n"; out += serializePrompt(child); }
    }
  });
  return out;
}
function capacity(field: RecipeField, ids: string[]) { return ["images", "videos", "audios"].includes(field.type) ? ids.length < ("maxItems" in field && field.maxItems ? field.maxItems : Infinity) : !ids.length; }

/** The create page's single input surface: media inputs, prompt with Image N chips, parameters, readiness and submit.
 *  It edits the existing draft, persists media through the existing OCC save, and submits through the existing generate path. */
export function CreateComposer({ controller: c }: { controller: CreateController }) {
  const vi = c.videoInputs; const projectId = c.context?.projectId;
  const lightbox = useMediaLightbox();
  const fields = c.generator?.fields ?? [];
  const promptField = fields.find(f => f.type === "textarea" && f.key === "prompt");
  const negativeField = fields.find(f => f.type === "textarea" && f.key === "negative_prompt");
  const mediaFields = fields.filter(f => mediaKind(f));
  const allChoices: Asset[] = (vi.enabled ? vi.view?.assets : c.context?.mediaInputs) ?? [];
  const refs = composerReferences(fields, c.values, allChoices);
  const images = refs.filter(r => r.kind === "image");
  const [imgUrls, setImgUrls] = useState<Record<string, string>>({});
  const url = (r: ComposerReference) => r.kind === "image" ? imgUrls[r.assetId] : undefined;
  const prompt = c.values.prompt?.type === "string" ? c.values.prompt.value : "";
  const editor = useRef<HTMLDivElement>(null);
  const emitted = useRef<string | null>(null);
  const editScope = JSON.stringify([projectId, c.context?.selectedShot?.summary.id, c.selection]);
  const carryRevision = useRef(0);
  useLayoutEffect(() => {
    const unsubscribe = useStudioStore.subscribe((state, previous) => {
      if (state.values.first_frame !== previous.values.first_frame) carryRevision.current++;
    });
    return () => { carryRevision.current++; unsubscribe(); };
  }, [editScope]);
  const promptEdit = useRef<{ before: string; after: string; scope: string } | null>(null);
  const [recognitionNote, setRecognitionNote] = useState<string>();
  const caret = useRef<Range | null>(null);
  const [picker, setPicker] = useState<"insert" | "add" | null>(null);
  const [imagePick, setImagePick] = useState<{ field: RecipeField; title: string } | null>(null);
  const [allEntities, setAllEntities] = useState<StoryEntity[]>([]);
  const [entitiesOwner, setEntitiesOwner] = useState<string>();
  const [entityRev, setEntityRev] = useState(0);
  const [entityPicker, setEntityPicker] = useState(false);
  const [entityFilter, setEntityFilter] = useState("");
  const [entityActiveIdx, setEntityActiveIdx] = useState(0);
  const entityFilterRef = useRef<HTMLInputElement>(null);
  const composerRef = useRef<HTMLElement>(null);
  const [dropSlot, setDropSlot] = useState<string | null>(null);
  const [entityUrls, setEntityUrls] = useState<Record<string, string>>({});
  const [promptPicker, setPromptPicker] = useState(false);
  const locked = c.busy || vi.busy || vi.loading || (vi.enabled && !vi.view);
  const targets = mediaFields.filter(f => capacity(f, assetIds(c.values[f.key])));
  const [targetKey, setTargetKey] = useState<string>();
  const target = targets.find(f => f.key === targetKey) ?? targets[0];
  // Structure only: a late thumbnail must not rebuild the editor (it would drop the caret / IME state).
  const imageKey = images.map(r => `${r.n}:${r.assetId}`).join("|") + `@${projectId ?? ""}`;
  const urlKey = images.map(r => imgUrls[r.assetId] ?? "").join("|");
  const composing = useRef(false);
  const [compositionRevision, setCompositionRevision] = useState(0);
  const imageIds = images.map(r => r.assetId).join("|");
  useEffect(() => {
    if (!projectId) return; let alive = true;
    const ids = [...new Set(imageIds.split("|").filter(Boolean))];
    const release = ids.map(id => retainLibraryImage(projectId, id));
    setImgUrls({});
    for (const id of ids) void loadLibraryImageUrl(projectId, id).then(u => { if (alive && u) setImgUrls(m => m[id] === u ? m : { ...m, [id]: u }); });
    return () => { alive = false; release.forEach(fn => fn()); };
  }, [projectId, imageIds]);

  // All project entities (not only bound ones); refetched when the Library saves one or the window regains focus.
  useEffect(() => {
    const bump = () => setEntityRev(v => v + 1);
    const offEntities = onStoryEntitiesChanged(bump);
    window.addEventListener("focus", bump);
    return () => { offEntities(); window.removeEventListener("focus", bump); };
  }, []);
  useEffect(() => {
    const list = productClient.storyEntities?.list;
    setAllEntities([]); setEntitiesOwner(undefined);
    if (!projectId || typeof list !== "function") { setAllEntities([]); return; }
    let alive = true;
    void Promise.resolve().then(() => list(projectId, null)).then(next => next ?? []).then(next => { if (alive) { setAllEntities(next.filter(e => e.projectId === projectId)); setEntitiesOwner(projectId); } }).catch(() => { if (alive) setAllEntities([]); });
    return () => { alive = false; };
  }, [projectId, entityRev]);
  const shotId = c.context?.selectedShot?.summary.id;
  const binding = useShotEntityBindings(projectId, shotId, entityRev);
  const { entities, busy: bindBusy } = binding;
  const isBound = (id: string) => entities.some(e => e.id === id);
  const toggleBound = (id: string) => void binding.replace(isBound(id) ? entities.filter(e => e.id !== id).map(e => e.id) : [...entities.map(e => e.id), id]);

  useEffect(() => {
    if (!projectId) return;
    let alive = true;
    const ids = [...new Set([...entities, ...allEntities].map(entityAvatarAssetId).filter((id): id is string => Boolean(id)))];
    const release = ids.map(id => retainLibraryImage(projectId, id));
    setEntityUrls({});
    for (const id of ids) {
      void loadLibraryImageUrl(projectId, id).then(u => { if (alive && u) setEntityUrls(m => m[id] === u ? m : { ...m, [id]: u }); });
    }
    return () => { alive = false; release.forEach(fn => fn()); };
  }, [projectId, [...entities, ...allEntities].map(e => entityAvatarAssetId(e) ?? "").join("|")]);


  // Media edits persist through the existing OCC save (no separate "save inputs" step). A failed save is not retried until the draft changes.
  const inputsKey = JSON.stringify(mediaFields.map(f => [f.key, assetIds(c.values[f.key])]));
  const failedKey = useRef<string | null>(null);
  // Only edits made here autosave; a restored (e.g. Library/Settings return) unsaved draft waits for an explicit save.
  const pendingSave = useRef(false);
  useEffect(() => { pendingSave.current = false; failedKey.current = null; }, [editScope]);
  const saveRef = useRef(vi.save); saveRef.current = vi.save;
  useEffect(() => {
    if (!pendingSave.current || !vi.enabled || !vi.dirty || !vi.view || vi.loading || vi.busy) return;
    if (vi.error && failedKey.current === inputsKey) return;
    // Short debounce so consecutive slot edits land in one OCC save.
    const timer = setTimeout(() => { failedKey.current = inputsKey; pendingSave.current = false; void saveRef.current(); }, AUTOSAVE_MS);
    return () => clearTimeout(timer);
  }, [inputsKey, vi.enabled, vi.dirty, vi.view, vi.loading, vi.busy, vi.error]);
  const inputsState = !vi.enabled ? "draft" : vi.loading || !vi.view ? "loading" : vi.busy ? "saving" : vi.error ? "error" : vi.dirty ? "dirty" : "saved";

  useLayoutEffect(() => {
    const root = editor.current; if (!root) return;
    if (emitted.current === prompt && root.dataset.scope === editScope
        && (root.dataset.refs === imageKey || !/Image \d+/.test(prompt))) {
      // Plain @mentions don't need Image chips rebuilt when automatic refs arrive.
      // Patch thumbnails in place, preserving text nodes, IME and the caret.
      root.dataset.refs = imageKey;
      root.querySelectorAll<HTMLElement>(".composer-chip").forEach(chip => {
        const ref = images.find(r => String(r.n) === chip.dataset.ref); const u = ref ? url(ref) : undefined;
        if (!u) return; const img = chip.querySelector("img");
        if (!img) { const el = document.createElement("img"); el.src = u; el.alt = ""; chip.prepend(el); }
        else if (img.getAttribute("src") !== u) img.src = u;
      });
      return;
    }
    if (composing.current) return; // never rebuild mid IME composition; compositionend re-emits
    build(root, prompt, images, url); root.dataset.refs = imageKey; root.dataset.scope = editScope; emitted.current = prompt;
  }, [prompt, imageKey, urlKey, editScope]); // eslint-disable-line react-hooks/exhaustive-deps

  const emit = () => {
    const root = editor.current; if (!root || !promptField) return;
    const next = serializePrompt(root);
    if (next !== prompt) { promptEdit.current = { before: promptEdit.current?.scope === editScope ? promptEdit.current.before : prompt, after: next, scope: editScope }; setRecognitionNote(undefined); }
    emitted.current = next; c.setValue("prompt", { type: "string", value: next });
  };
  const applyPromptSettings = () => {
    const edit = promptEdit.current;
    promptEdit.current = null;
    if (!edit || composing.current || c.busy || edit.scope !== editScope || edit.after !== prompt) return;
    const before = parseShotPrompt(edit.before), after = parseShotPrompt(edit.after);
    // Rewording a prompt must not undo parameters the user explicitly picked afterwards.
    const changed = { ...after,
      durationSeconds: before.durationSeconds !== after.durationSeconds ? after.durationSeconds : undefined,
      aspect: before.aspect !== after.aspect ? after.aspect : undefined,
      resolution: JSON.stringify(before.resolution) !== JSON.stringify(after.resolution) ? after.resolution : undefined,
    };
    const settings = resolvePromptSettings(changed, c.generator, c.values);
    const labels: string[] = [];
    if (settings.duration) { c.setValue("duration_seconds", settings.duration); labels.push(`时长 ${settings.duration.value} 秒`); }
    if (settings.preset) { c.chooseResolution(settings.preset.id); labels.push(`画幅 ${presetAspectKey(settings.preset) ?? aspectOf(settings.preset.width, settings.preset.height)} · ${settings.preset.width}×${settings.preset.height}${changed.resolution?.kind === "pixels" ? ` · ${settings.preset.width * settings.preset.height} 像素` : ""}`); }
    if (labels.length) setRecognitionNote(`已同步生成参数：${labels.join(" · ")}`);
  };
  const saveCaret = () => { const sel = window.getSelection(); if (sel?.rangeCount && editor.current?.contains(sel.anchorNode)) caret.current = sel.getRangeAt(0).cloneRange(); };
  const insert = (ref: ComposerReference) => {
    const root = editor.current; if (!root || !promptField) return;
    const chip = chipNode(ref, url(ref)); const space = document.createTextNode(" ");
    const range = caret.current && root.contains(caret.current.startContainer) ? caret.current : null;
    if (range) { range.deleteContents(); range.insertNode(space); range.insertNode(chip); } else root.append(chip, space);
    root.focus(); // focus first: focusing may reset the selection, the caret must land after the new chip
    const sel = window.getSelection(); const r = document.createRange(); r.setStartAfter(space); r.collapse(true); if (sel) { sel.removeAllRanges(); sel.addRange(r); } caret.current = r.cloneRange();
    setPicker(null); emit();
  };
  const setField = (field: RecipeField, ids: string[]) => { pendingSave.current = true; if (ids.length) c.setValue(field.key, mediaValue(field, ids)); else c.removeValue(field.key); };
  const plural = (f: RecipeField) => ["images", "videos", "audios"].includes(f.type);
  const add = (field: RecipeField, id: string) => { const ids = assetIds(c.values[field.key]); setField(field, plural(field) ? [...ids.filter(x => x !== id), id] : [id]); };
  const firstFrameField = mediaFields.find(f => f.key === "first_frame" && f.type === "image");
  const lastFrameField = mediaFields.find(f => f.key === "last_frame" && f.type === "image");
  const canSwapFrames = Boolean(firstFrameField && lastFrameField && (assetIds(c.values.first_frame).length > 0 || assetIds(c.values.last_frame).length > 0));
  const swapFirstLast = () => {
    if (!firstFrameField || !lastFrameField || locked) return;
    const firstIds = assetIds(c.values.first_frame);
    const lastIds = assetIds(c.values.last_frame);
    if (!firstIds.length && !lastIds.length) return;
    pendingSave.current = true;
    if (lastIds.length) c.setValue("first_frame", mediaValue(firstFrameField, lastIds)); else c.removeValue("first_frame");
    if (firstIds.length) c.setValue("last_frame", mediaValue(lastFrameField, firstIds)); else c.removeValue("last_frame");
    setRecognitionNote("已互换首帧与尾帧图片");
  };
  const currentShotIdx = (c.context?.shots ?? []).findIndex(s => s.id === shotId);
  const prevShotSummary = currentShotIdx > 0 ? c.context?.shots[currentShotIdx - 1] : undefined;
  const carryFromPreviousShot = async () => {
    if (!firstFrameField || !prevShotSummary || !projectId || locked) return;
    const revision = ++carryRevision.current;
    const currentLastFrameId = () => lastFrameField ? assetIds(useStudioStore.getState().values.last_frame)[0] : undefined;
    try {
      const prevCtx = await productClient.creation.get(projectId, prevShotSummary.id, "video");
      if (revision !== carryRevision.current) return;
      const prevRef = prevCtx.selectedShot?.selectionRef ?? c.selection;
      let pickedId: string | undefined;
      let skippedDuplicateLastFrame = false;
      let prevEligibleAssets: { id: string; mediaKind: string }[] | undefined;
      const rejectedPrevInputIds = new Set<string>();
      if (prevRef && typeof productClient.creation?.inputsGet === "function") {
        try {
          const prevView = await productClient.creation.inputsGet({ projectId, shotId: prevShotSummary.id, selectionRef: prevRef });
          if (revision !== carryRevision.current) return;
          prevEligibleAssets = prevView.assets ?? [];
          const orderedIds = (["last_frame", "first_frame", "reference_images"] as const).flatMap(key =>
            prevView.inputs
              .filter(i => i.inputKey === key)
              .sort((a, b) => a.ordinal - b.ordinal)
              .map(i => i.assetId),
          );
          for (const candidateId of orderedIds) {
            const candidateMeta = prevView.assets?.find(a => a.id === candidateId);
            if (candidateMeta?.mediaKind !== "image") {
              rejectedPrevInputIds.add(candidateId);
              continue;
            }
            if (candidateId === currentLastFrameId()) {
              skippedDuplicateLastFrame = true;
              continue;
            }
            pickedId = candidateId;
            break;
          }
        } catch {
          if (revision !== carryRevision.current) return;
        }
      }
      if (!pickedId && prevCtx.selectedShot?.referenceAssetIds?.length) {
        const fallbackAssets = prevEligibleAssets ?? prevCtx.mediaInputs ?? [];
        for (const id of prevCtx.selectedShot.referenceAssetIds) {
          if (rejectedPrevInputIds.has(id)) continue;
          const meta = fallbackAssets.find(a => a.id === id);
          if (meta?.mediaKind !== "image") continue;
          if (id === currentLastFrameId()) {
            skippedDuplicateLastFrame = true;
            continue;
          }
          pickedId = id;
          break;
        }
      }
      if (!pickedId) {
        setRecognitionNote(
          skippedDuplicateLastFrame
            ? `上一镜「${prevShotSummary.name}」的参考画面与当前尾帧相同，无法同时作为首帧，请手动选择图片`
            : `上一镜「${prevShotSummary.name}」尚未绑定首尾帧或参考图片`,
        );
        return;
      }
      setField(firstFrameField, [pickedId]);
      setRecognitionNote(`已沿用上一镜「${prevShotSummary.name}」的参考画面作为当前首帧`);
    } catch {
      if (revision === carryRevision.current) setRecognitionNote("读取上一镜参考画面失败，请手动选择图片");
    }
  };
  const importInto = async (field: RecipeField, folder: boolean) => {
    setPicker(null);
    const imported = await vi.importAssets(folder);
    const kind = mediaKind(field); const ids = assetIds(useStudioStore.getState().values[field.key]);
    const fresh = (imported ?? []).filter(a => a.mediaKind === kind).map(a => a.id).filter(id => !ids.includes(id));
    if (!fresh.length) return;
    const max = plural(field) && "maxItems" in field && field.maxItems ? field.maxItems : plural(field) ? Infinity : 1;
    setField(field, plural(field) ? [...ids, ...fresh].slice(0, max) : [fresh[0]]);
  };

  const currentMode = c.generator ? modeLabel(c.generator) : undefined;
  const modes = [...new Set(c.generators.filter(g => g.mediaKind === "video").map(g => modeLabel(g)))];
  const pickMode = (label: string) => {
    const options = c.generators.filter(g => g.mediaKind === "video" && modeLabel(g) === label);
    const next = options.find(g => g.selectionRef === c.selection) ?? options.find(g => g.availability && g.recommended) ?? options.find(g => g.availability);
    if (next && next.selectionRef !== c.selection) c.chooseGenerator(next.selectionRef);
  };
  const modeVariants = c.generators.filter(g => g.mediaKind === "video" && modeLabel(g) === currentMode);
  const packageHint = c.generator ? packageVariantHint(c.generator) : "";
  const presets = c.generator?.resolutionPresets ?? [];
  const pickerPresets = presets;
  const w = c.values.width, h = c.values.height;
  const current = presets.find(p => w?.type === "integer" && h?.type === "integer" && p.width === w.value && p.height === h.value);
  const aspectOfPreset = (p: { id: string; width: number; height: number }) => presetAspectKey(p) ?? aspectOf(p.width, p.height);
  const aspects = [...new Set(pickerPresets.map(aspectOfPreset))];
  const aspect = current ? aspectOfPreset(current) : undefined;
  const chooseAspect = (a: string) => {
    const curArea = current ? current.width * current.height : 1344 * 768;
    const candidates = pickerPresets.filter(p => aspectOfPreset(p) === a);
    const best = [...candidates].sort((x, y) => Math.abs(x.width * x.height - curArea) - Math.abs(y.width * y.height - curArea))[0];
    if (best) c.chooseResolution(best.id);
  };
  const durationField = fields.find(f => f.key === "duration_seconds" && (f.type === "integer" || f.type === "number"));
  const advancedFields = fields.filter(f => ["integer", "number", "seed"].includes(f.type) && f.key !== "duration_seconds" && !(presets.length && ["width", "height"].includes(f.key)));
  // USER recipes may declare additional text fields; never drop required/visible ones.
  const extraTextFields = fields.filter(f => f.type === "textarea" && f.key !== "prompt" && f.key !== "negative_prompt");
  const mentions = explicitEntityMentions(prompt, entitiesOwner === projectId ? allEntities : []);
  const entityField = fields.find(f => f.key === "reference_images" && f.type === "images");
  const entityIds = mentions.entities.map(entityAvatarAssetId);
  const referenceIds = assetIds(c.values.reference_images);
  const combinedIds = [...new Set([...referenceIds, ...entityIds.filter((id): id is string => Boolean(id))])];
  const entityIssue = !prompt.includes("@") ? undefined
    : entitiesOwner !== projectId ? "正在读取角色与场景；读取失败时请刷新后再试。"
    : mentions.error ?? (!entityField || c.generator?.mode?.toUpperCase() !== "REF2VA" ? "@角色/场景需要混合参考（REF2VA）生成器；不会覆盖已有首帧，请明确切换模式。"
    : entityIds.some(id => !id) ? "引用的角色或场景尚未关联图片，请先在素材库添加图片。"
    : "maxItems" in entityField && entityField.maxItems != null && combinedIds.length > entityField.maxItems ? "角色与场景参考图超过当前 Recipe 上限，请调整引用或已有参考。"
    : entityIds.some(id => !referenceIds.includes(id!)) ? "正在自动应用角色与场景参考图…" : undefined);
  const canApplyEntities = Boolean(entityField) && c.generator?.mode?.toUpperCase() === "REF2VA" && entitiesOwner === projectId && !mentions.error && entityIds.length > 0 && entityIds.every(Boolean)
    && !(entityField && "maxItems" in entityField && entityField.maxItems != null && combinedIds.length > entityField.maxItems);
  const entityApplyKey = JSON.stringify([editScope, prompt, combinedIds]);
  useEffect(() => {
    if (locked || vi.error || !canApplyEntities || !entityField || !entityIds.some(id => !referenceIds.includes(id!))) return;
    const timer = setTimeout(() => {
      if (!composing.current) setField(entityField, combinedIds);
    }, AUTOSAVE_MS);
    return () => clearTimeout(timer);
  }, [entityApplyKey, locked, vi.error, canApplyEntities, compositionRevision]);
  const durationIssue = shotDurationIssue((() => { const v = c.values.duration_seconds; return v?.type === "integer" || v?.type === "number" ? v.value : undefined; })());
  const canSubmit = !durationIssue && !c.busy && Boolean(c.generator?.availability) && vi.ready && c.readinessState === "READY" && !entityIssue;
  const promptWarnings = resolvePromptSettings(parseShotPrompt(prompt), c.generator, c.values).warnings;
  const filteredEntities = allEntities.filter(e => !entityFilter.trim() || e.name.toLowerCase().includes(entityFilter.trim().toLowerCase()));
  const insertEntity = (entity: StoryEntity) => {
    const root = editor.current; if (!root || !promptField) return;
    const aid = entityAvatarAssetId(entity); const cover = aid ? entityUrls[aid] : undefined;
    const chip = entityChipNode(entity, cover); const space = document.createTextNode(" ");
    const range = caret.current && root.contains(caret.current.startContainer) ? caret.current : null;
    if (range) { range.deleteContents(); range.insertNode(space); range.insertNode(chip); } else root.append(chip, space);
    root.focus(); const sel = window.getSelection(); const r = document.createRange(); r.setStartAfter(space); r.collapse(true); if (sel) { sel.removeAllRanges(); sel.addRange(r); } caret.current = r.cloneRange();
    setEntityPicker(false); setEntityFilter(""); emit(); if (shotId && !isBound(entity.id)) toggleBound(entity.id);
  };
  useEffect(() => { if (entityPicker) { setEntityFilter(""); setEntityActiveIdx(0); setTimeout(() => entityFilterRef.current?.focus(), 0); } }, [entityPicker]);
  useEffect(() => {
    if (!picker && !entityPicker) return;
    const onOutside = (e: MouseEvent) => {
      if (composerRef.current && e.target instanceof Node && !composerRef.current.contains(e.target)) {
        setPicker(null);
        setEntityPicker(false);
      }
    };
    document.addEventListener("mousedown", onOutside);
    return () => document.removeEventListener("mousedown", onOutside);
  }, [picker, entityPicker]);

  if (!c.generator) return null;
  return <div className="create-composer-wrap">
    <ReadinessStatus controller={c} />
    {prompt.includes("@") && <section aria-label="角色与场景生成引用" className="composer-entity-references">
      <span className="composer-entity-ref-status">{entityIssue ?? "角色与场景已进入正式参考输入"}</span>
      {mentions.entities.map(entity => { const id = entityAvatarAssetId(entity); const index = id ? referenceIds.indexOf(id) : -1; return <small key={entity.id} className="composer-entity-ref-tag">@{entity.name} → {index >= 0 ? `<Picture ${index + 1}>` : "等待自动应用"}</small>; })}
      <button type="button" className="composer-entity-apply-btn" disabled={locked || !canApplyEntities || !entityIssue} onClick={() => { if (entityField && canApplyEntities) setField(entityField, combinedIds); }}>应用角色与场景参考图</button>
      <details className="composer-quiet-help">
        <summary aria-label="引用规则说明">ⓘ</summary>
        <small>使用封面图（无封面时使用第一张关联图）；保留已有参考顺序，不修改首尾帧。仅绑定镜头不等于用于生成；后端将按实际顺序编译引用标签。</small>
      </details>
    </section>}
    {projectId && shotId && allEntities.length > 0 && <div className="composer-entity-strip" role="group" aria-label="镜头角色与场景">
      {allEntities.map(entity => { const aid = entityAvatarAssetId(entity); const cover = aid ? entityUrls[aid] : undefined; const bound = isBound(entity.id);
        return <button type="button" key={entity.id} className={"composer-entity" + (bound ? " bound" : "")} aria-pressed={bound} disabled={bindBusy || c.busy || !binding.ready}
          title={(bound ? "解除绑定 " : "绑定到镜头 ") + entity.name} aria-label={(bound ? "解除绑定 " : "绑定 ") + entity.name} onClick={() => toggleBound(entity.id)}>
          {cover ? <img src={cover} alt="" /> : <span className="composer-entity-glyph">{entity.name.slice(0, 1)}</span>}<small>{entity.name}</small></button>; })}
    </div>}
    {binding.error && allEntities.length > 0 && <p role="alert">{binding.error}<button type="button" disabled={bindBusy} onClick={binding.reload}>重试读取绑定</button></p>}
    <section ref={composerRef} className="create-composer" aria-label="创作输入框" data-inputs={inputsState}>
    {vi.enabled && !mediaFields.length && <small className="composer-hint">T2V 无需图片输入。</small>}
    {vi.enabled && vi.dirty && !vi.busy && !pendingSave.current && <p role="status" className="composer-unsaved">输入尚未保存。<button type="button" onClick={() => void vi.save()}>保存输入</button></p>}
    {mediaFields.length > 0 && <div className="composer-refs" aria-label="参考素材">
      {mediaFields.map(field => {
        const ids = assetIds(c.values[field.key]); const kind = mediaKind(field) as Kind; const label = fieldLabel(field);
        const choices = allChoices.filter(a => a.mediaKind === kind && (!plural(field) || !ids.includes(a.id)));
        const required = "required" in field && field.required;
        return <div key={field.key} className="composer-slot" data-drop={dropSlot === field.key ? "active" : undefined} aria-label={`${label}输入`}
          onDragOver={e => { if (locked || !e.dataTransfer.types.includes("application/x-aistudio-asset")) return; e.preventDefault(); e.dataTransfer.dropEffect = "copy"; if (dropSlot !== field.key) setDropSlot(field.key); }}
          onDragLeave={() => { if (dropSlot === field.key) setDropSlot(null); }}
          onDrop={e => {
            setDropSlot(null);
            if (locked || !projectId) return;
            const raw = e.dataTransfer.getData("application/x-aistudio-asset");
            if (!raw) return;
            e.preventDefault();
            try {
              const payload = JSON.parse(raw) as { projectId?: string; assetId?: string; mediaKind?: string; sourceOrigin?: string };
              if (payload.projectId !== projectId || payload.mediaKind !== kind || !payload.assetId) return;
              if (kind === "image") {
                if (payload.sourceOrigin === "generated") {
                  setRecognitionNote("历史生成图片不能作为首帧/尾帧或参考图，请使用外部导入图片");
                  return;
                }
                if (vi.enabled && vi.view && !allChoices.some(a => a.id === payload.assetId && a.mediaKind === "image")) {
                  setRecognitionNote("该图片不在当前可用的外部导入素材中，请从外部导入图片选择");
                  return;
                }
              }
              if (kind === "video" && payload.sourceOrigin === "generated") {
                withConfirm(
                  {
                    title: "添加生成视频参考",
                    message: "生成视频仅可作为视频参考绑定（不会抽帧作为首帧）。确定将其添加到当前参考视频槽？",
                    confirmLabel: "确定添加",
                  },
                  () => {
                    if (plural(field)) { if (capacity(field, ids)) add(field, payload.assetId!); }
                    else setField(field, [payload.assetId!]);
                  },
                );
                return;
              }
              if (plural(field)) { if (capacity(field, ids)) add(field, payload.assetId); }
              else setField(field, [payload.assetId]);
            } catch { /* ignore malformed drag payload */ }
          }}>
          {refs.filter(r => r.fieldKey === field.key).map(ref => <div key={ref.assetId} className="composer-ref" data-kind={ref.kind}>
            <button type="button" className="composer-ref-thumb" title={`${ref.kind === "image" ? `插入 ${ref.label}（Alt+点击放大）` : ref.label} · ${ref.asset?.name ?? "素材不可用"}`} aria-label={ref.kind === "image" ? `插入 ${ref.label}` : `${ref.label} ${ref.asset?.name ?? ""}`} disabled={ref.kind !== "image" || !promptField} onMouseDown={e => e.preventDefault()} onClick={e => { if ((e.altKey || e.metaKey) && projectId && ref.kind === "image") lightbox?.open({ kind: "image", projectId, assetId: ref.assetId, name: ref.asset?.name ?? ref.label }); else insert(ref); }}>
              {ref.kind === "image" && url(ref) ? <img src={url(ref)} alt={`${ref.asset?.name ?? ref.label}缩略图`} /> : ref.kind === "video" && ref.asset?.thumbnailBytes?.length ? <CandidateThumbnail asset={{ ...ref.asset, mediaKind: "video", selected: false }} projectId={projectId} /> : <span className="composer-ref-glyph">{ref.kind === "audio" ? "♪" : ref.kind === "video" ? "▶" : ref.n}</span>}
              <small>{ref.label}</small></button>
            <button type="button" className="composer-ref-remove" aria-label={`${label}移除第${ref.index + 1}项`} disabled={locked} onClick={() => setField(field, ids.filter(id => id !== ref.assetId))}>×</button>
            {plural(field) && ids.length > 1 && <span className="composer-ref-order">
              <button type="button" aria-label={`${label}上移第${ref.index + 1}项`} disabled={locked || ref.index === 0} onClick={() => { const next = [...ids]; [next[ref.index - 1], next[ref.index]] = [next[ref.index], next[ref.index - 1]]; setField(field, next); }}>‹</button>
              <button type="button" aria-label={`${label}下移第${ref.index + 1}项`} disabled={locked || ref.index === ids.length - 1} onClick={() => { const next = [...ids]; [next[ref.index], next[ref.index + 1]] = [next[ref.index + 1], next[ref.index]]; setField(field, next); }}>›</button></span>}
            {!ref.asset && <small role="status" className="composer-ref-missing">素材不可用，请重新选择</small>}
          </div>)}
          {kind === "image" && projectId ? <button type="button" id={`create-field-${field.key}`} className="composer-slot-add" aria-label={label} title={`选择${label}`} disabled={locked || (plural(field) && !capacity(field, ids))} onClick={() => setImagePick({ field, title: plural(field) || !ids.length ? `添加${label}` : `更换${label}` })}><span>{plural(field) || !ids.length ? "+" : "⇄"} {label}{required ? "*" : ""}</span></button>
          : <label className="composer-slot-add" title={`选择${label}`}><span>{plural(field) || !ids.length ? "+" : "⇄"} {label}{required ? "*" : ""}</span>
            <select id={`create-field-${field.key}`} aria-label={label} value={plural(field) ? "" : ids[0] ?? ""} disabled={locked || (plural(field) && !capacity(field, ids))} onChange={e => { const id = e.target.value; if (plural(field)) { if (id) add(field, id); } else setField(field, id ? [id] : []); }}>
              <option value="">{plural(field) ? "添加素材" : "未选择"}</option>{choices.map(a => <option key={a.id} value={a.id}>{a.name}</option>)}
            </select></label>}
          {field.key === "first_frame" && canSwapFrames && <button type="button" className="composer-slot-util" disabled={locked} title="调换首帧与尾帧图片" onClick={swapFirstLast}>⇄ 互换首尾帧</button>}
          {field.key === "first_frame" && prevShotSummary && typeof productClient.creation?.inputsGet === "function" && <button type="button" className="composer-slot-util" disabled={locked} title={`读取上一镜「${prevShotSummary.name}」的尾帧或首帧填入当前首帧`} onClick={() => void carryFromPreviousShot()}>沿用上一镜画面</button>}
        </div>;
      })}
    </div>}
    {promptField && <div className="composer-prompt">
      <div ref={editor} id="create-field-prompt" className="composer-editor" contentEditable={!c.busy} suppressContentEditableWarning tabIndex={0} role="textbox" aria-multiline="true" aria-label={fieldLabel(promptField)} title="支持 Ctrl+Enter 快速生成；输入 @ 插入角色/场景；可写 0.5MP、0.98MP、50万像素自动同步预设" data-placeholder={images.length ? "描述画面；输入 @ 插入角色/场景，或点击上方缩略图插入图片标签（Ctrl+Enter 生成）" : "描述画面；输入 @ 插入角色/场景，可写 0.98MP / 50万像素（Ctrl+Enter 生成）"}
        onInput={emit} onCompositionStart={() => { composing.current = true; }} onCompositionEnd={() => { composing.current = false; emit(); setCompositionRevision(v => v + 1); }} onKeyUp={saveCaret} onMouseUp={saveCaret} onBlur={() => { saveCaret(); applyPromptSettings(); }}
        onKeyDown={e => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); applyPromptSettings(); if (canSubmit) void c.generate(); return; }
          if (e.key === "@") { e.preventDefault(); saveCaret(); if (allEntities.length) setEntityPicker(true); else if (images.length) setPicker("insert"); }
          else if (e.key === "Escape") { setPicker(null); setEntityPicker(false); }
        }}
        onPaste={e => { e.preventDefault(); const text = e.clipboardData.getData("text/plain"); const sel = window.getSelection(); if (sel?.rangeCount) { const r = sel.getRangeAt(0); r.deleteContents(); const node = document.createTextNode(text); r.insertNode(node); r.setStartAfter(node); r.collapse(true); sel.removeAllRanges(); sel.addRange(r); } emit(); }} />
      <span className="composer-count">{prompt.length} 字{prompt.trim().length > 0 && <button type="button" className="composer-copy-btn" onClick={() => { void Promise.resolve().then(() => navigator.clipboard.writeText(prompt)).then(() => { setRecognitionNote("提示词已复制"); emitToast("提示词已复制", "success"); }); }}>复制提示词</button>}</span>
    </div>}
    {promptWarnings.length > 0 && <p role="status" aria-label="提示词识别提示">{promptWarnings.join(" ")}</p>}
    {recognitionNote && <p role="status">{recognitionNote}</p>}
    {picker === "insert" && <div className="composer-picker" role="listbox" aria-label="插入参考图">
      {images.map(ref => <button type="button" role="option" aria-selected="false" key={ref.n} onMouseDown={e => e.preventDefault()} onClick={() => insert(ref)} className="composer-picker-option">{url(ref) ? <img src={url(ref)} alt="" /> : <span className="composer-picker-glyph">{ref.n}</span>}<span>{ref.label}{ref.asset ? ` · ${ref.asset.name}` : ""}</span></button>)}
      <button type="button" className="composer-picker-close" onClick={() => setPicker(null)}>关闭</button></div>}
    {imagePick && projectId && <ImageAssetPicker
      projectId={projectId}
      open
      title={imagePick.title}
      excludeIds={plural(imagePick.field) ? assetIds(c.values[imagePick.field.key]) : []}
      localChoices={allChoices}
      onSelect={id => { if (plural(imagePick.field)) add(imagePick.field, id); else setField(imagePick.field, [id]); setImagePick(null); }}
      onClose={() => setImagePick(null)}
      onImportFile={vi.enabled ? () => void importInto(imagePick.field, false) : undefined}
      onImportFolder={vi.enabled ? () => void importInto(imagePick.field, true) : undefined}
      onOpenLibrary={() => c.openLibrary("images")}
    />}
    {picker === "add" && target && <div className="composer-picker" role="dialog" aria-label="添加参考素材">
      {targets.length > 1 && <label className="composer-picker-target">添加到<select aria-label="添加到输入" value={target.key} onChange={e => setTargetKey(e.target.value)}>{targets.map(f => <option key={f.key} value={f.key}>{fieldLabel(f)}</option>)}</select></label>}
      {allChoices.filter(a => a.mediaKind === mediaKind(target) && !assetIds(c.values[target.key]).includes(a.id)).map(a => <button type="button" key={a.id} className="composer-picker-option" onClick={() => { add(target, a.id); setPicker(null); }}>{a.mediaKind === "image" && projectId ? <span aria-hidden="true"><AssetImageThumb projectId={projectId} assetId={a.id} name={a.name} size="md" interactive={false} /></span> : null}<span>{a.name}</span></button>)}
      {vi.enabled && <button type="button" onClick={() => void importInto(target, false)}>从电脑导入…</button>}
      {vi.enabled && mediaKind(target) === "image" && <button type="button" onClick={() => void importInto(target, true)}>导入图片文件夹…</button>}
      <button type="button" onClick={() => { setPicker(null); c.openLibrary(mediaKind(target) === "image" ? "images" : mediaKind(target) === "video" ? "videos" : "audio"); }}>在资源库查找</button>
      <button type="button" className="composer-picker-close" onClick={() => setPicker(null)}>关闭</button></div>}
    {entityPicker && <div className="composer-picker" role="listbox" aria-label="插入角色与场景">
      <input ref={entityFilterRef} className="composer-picker-filter" type="search" aria-label="筛选角色与场景" placeholder="输入名称筛选，↑↓回车插入…" value={entityFilter} onChange={e => { setEntityFilter(e.target.value); setEntityActiveIdx(0); }} onKeyDown={e => {
        if (e.key === "Escape") { e.preventDefault(); setEntityPicker(false); editor.current?.focus(); }
        else if (e.key === "ArrowDown") { e.preventDefault(); setEntityActiveIdx(i => filteredEntities.length ? (i + 1) % filteredEntities.length : 0); }
        else if (e.key === "ArrowUp") { e.preventDefault(); setEntityActiveIdx(i => filteredEntities.length ? (i - 1 + filteredEntities.length) % filteredEntities.length : 0); }
        else if (e.key === "Enter" && filteredEntities[entityActiveIdx] && binding.ready && !bindBusy && !locked) { e.preventDefault(); insertEntity(filteredEntities[entityActiveIdx]); }
      }} />
      {filteredEntities.map((entity, idx) => <button type="button" role="option" aria-selected={isBound(entity.id)} key={entity.id} disabled={!binding.ready || bindBusy || locked} onMouseDown={e => e.preventDefault()} onMouseEnter={() => setEntityActiveIdx(idx)} onClick={() => insertEntity(entity)} className={`composer-picker-option${idx === entityActiveIdx ? " composer-picker-active" : ""}`}>{(() => { const aid = entityAvatarAssetId(entity); const u = aid ? entityUrls[aid] : undefined; return u ? <img src={u} alt="" /> : <span className="composer-picker-glyph">@</span>; })()}<span>@{entity.name}</span></button>)}
      {images.length > 0 && <button type="button" onClick={() => { setEntityPicker(false); setPicker("insert"); }}>插入图片 N…</button>}
      <button type="button" className="composer-picker-close" onClick={() => setEntityPicker(false)}>关闭</button></div>}
    <div className="composer-toolbar">
      <button type="button" className="composer-icon" aria-label="添加参考素材" title={target ? `添加到${fieldLabel(target)}` : mediaFields.length ? "输入已满" : "当前模式不需要参考素材"} disabled={!target || locked} onClick={() => {
        if (!target) return;
        if (mediaKind(target) === "image" && projectId) setImagePick({ field: target, title: "添加参考素材" });
        else setPicker(picker === "add" ? null : "add");
      }}>+</button>
      <div className="composer-segment" role="group" aria-label="生成类型">
        <select aria-label="视频模式" value={currentMode ?? ""} disabled={c.busy || vi.busy} onChange={e => pickMode(e.target.value)}>
          {!modes.includes(currentMode ?? "") && <option value={currentMode ?? ""}>{currentMode ?? "选择模式"}</option>}
          {modes.map(m => <option key={m} value={m} disabled={!c.generators.some(g => g.mediaKind === "video" && g.availability && modeLabel(g) === m)}>{m}</option>)}
        </select>
      </div>
      {modeVariants.length > 1 && <label className="composer-pick composer-package" title={packageHint || "同模式下的工作流包"}>
        <select aria-label="包变体" value={c.selection} disabled={c.busy || vi.busy} onChange={e => c.chooseGenerator(e.target.value)}>
          {modeVariants.map((g, index) => <option key={g.selectionRef} value={g.selectionRef} disabled={!g.availability}>{packageOptionLabel(g, index)}{!g.availability ? "（不可用）" : ""}</option>)}
        </select>
      </label>}
      {packageHint && <small className="composer-package-hint" title={packageHint}>{packageHint}</small>}
      {promptField && <button type="button" className="composer-text" onClick={() => setPromptPicker(true)}>选择提示词</button>}
      <span className="composer-spacer" />
      {presets.length > 0 && <ResolutionPicker controller={c} presets={pickerPresets} current={current} />}
      {durationField && <label className="composer-pick" title="时长"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M12 6v6l4 2 M12 3a9 9 0 1 0 9 9a9 9 0 0 0-9-9z" /></svg><input id="create-field-duration_seconds" aria-label={fieldLabel(durationField)} type="number" min={"min" in durationField ? durationField.min : undefined} max={shotDurationMax("max" in durationField ? durationField.max : undefined)} step={("step" in durationField && durationField.step) || (durationField.type === "integer" ? 1 : "any")} disabled={c.busy} value={(() => { const v = c.values.duration_seconds; return v?.type === "integer" || v?.type === "number" ? v.value : ""; })()} onChange={e => e.target.value === "" ? c.removeValue("duration_seconds") : c.setValue("duration_seconds", { type: durationField.type as "integer", value: Number(e.target.value) })} />s</label>}
      {durationIssue && <small className="composer-duration-issue" role="alert">{durationIssue}</small>}
      {aspects.length > 0 && <label className="composer-pick" title="画面比例"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M3 6h18v12H3z" /></svg><select aria-label="画面比例" value={aspect ?? ""} disabled={c.busy} onChange={e => chooseAspect(e.target.value)}>{!aspect && <option value="" disabled>比例</option>}{aspects.map(a => <option key={a} value={a}>{a}</option>)}</select></label>}
      <button type="button" className="composer-submit" aria-label={c.busy ? "正在提交…" : "生成"} title={canSubmit ? "写入生产队列并生成（Ctrl+Enter）" : durationIssue ?? "请先完成准备检查"} disabled={!canSubmit} onClick={() => void c.generate()}>↑</button>
    </div>
    <details className="composer-advanced"><summary>高级设置</summary>
      {negativeField && <label>{fieldLabel(negativeField)}<textarea id="create-field-negative_prompt" aria-label={fieldLabel(negativeField)} rows={2} value={c.values.negative_prompt?.type === "string" ? c.values.negative_prompt.value : ""} onChange={e => c.setValue("negative_prompt", { type: "string", value: e.target.value })} /></label>}
      {extraTextFields.map(field => {
        const v = c.values[field.key];
        const text = v?.type === "string" ? v.value : "";
        return <label key={field.key}>{fieldLabel(field)}<textarea id={`create-field-${field.key}`} aria-label={fieldLabel(field)} rows={2} value={text} onChange={e => c.setValue(field.key, { type: "string", value: e.target.value })} /></label>;
      })}
      {advancedFields.length > 0 && <div className="create-parameters">{advancedFields.map(field => <ParamField key={field.key} field={field} controller={c} />)}</div>}
      {promptField && <button type="button" onClick={() => c.openLibrary("prompts")}>在资源库查找更多提示词</button>}
      {vi.enabled && <button type="button" disabled={c.busy || vi.busy} onClick={() => void vi.refresh()}>刷新已保存输入</button>}
      {!vi.enabled && mediaFields.length > 0 && <small>下拉列表显示当前项目近期100项素材，并包含当前镜头明确关联的素材。更早的素材可从资源库查找；这些媒体输入只属于本次草稿，不会修改镜头长期参考图。</small>}
      {!vi.enabled && c.context && <ReferencePanel context={c.context} save={c.setReferences} busy={c.busy} />}
      {c.generator.mode?.toUpperCase() === "REF2VA" && <small>混合参考：图片最多9项、视频3项、音频3项，共12项。可仅用合法视频；纯音频不支持。</small>}
      <small>媒体输入修改后自动按当前 Recipe 保存；单镜「生成」写入生产队列并尝试启动，批量镜头请在生产队列点「开始生产」。</small>
    </details>
    {promptPicker && <PromptPickerDialog controller={c} onClose={() => setPromptPicker(false)} />}
  </section></div>;
}
