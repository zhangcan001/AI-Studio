import type { GeneratorOption } from "../../product/types";
import type { DraftValue } from "../../types/generation";
import type { StoryEntity, StoryEntityKind } from "../../types/storyEntity";
import { parseShotPrompt, resolvePromptSettings, type ParsedShotPrompt, type ResolutionPresetLike } from "./shotPromptParser";

export const KIND_LABEL: Record<StoryEntityKind, string> = { character: "角色", scene: "场景", prop: "物品", composition: "构图" };

export function semanticJson(value: unknown) {
  return JSON.stringify(value, (_key, item) => item && typeof item === "object" && !Array.isArray(item)
    ? Object.fromEntries(Object.keys(item).sort().map(key => [key, item[key]])) : item) ?? "undefined";
}

type Scalar = Extract<DraftValue, {type: "string" | "integer" | "number" | "seed_random" | "seed_fixed"}>;
export type Scalars = Record<string, Scalar>;
const SCALAR_TYPES = new Set(["integer", "number", "seed_random", "seed_fixed"]);
/** Only generator scalars are persisted in stage configs; prompt/assets are owned elsewhere. */
export function scalarValues(values: Record<string, DraftValue> | undefined): Scalars {
  return Object.fromEntries(Object.entries(values ?? {}).filter((entry): entry is [string, Scalar] => SCALAR_TYPES.has(entry[1].type)));
}
export function numberOf(v: DraftValue | undefined) { return v?.type === "integer" || v?.type === "number" ? v.value : undefined; }
export function aspectKey(p: ResolutionPresetLike) { const m = /-(\d+)x(\d+)$/.exec(p.id); return m ? `${m[1]}:${m[2]}` : `${p.width}:${p.height}`; }

interface Recognized { parsed: ParsedShotPrompt; values?: Scalars; addEntityIds: string[]; labels: string[]; warnings: string[] }

/** Turns parser output into concrete writes for this shot + generator; labels describe them. */
export function recognize(text: string, entities: StoryEntity[], bound: StoryEntity[], generator: GeneratorOption | undefined, current: Scalars, previousText: string): Recognized {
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
