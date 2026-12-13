import type { RecipeField, RecipeViewModel } from "../../types/generation";
import { h3FamilyForWorkflowId } from "./productRuntimeScope";
import { MAX_SHOT_DURATION_SECONDS, shotDurationMax } from "../../product/shotDuration";

export const H3_PROMPT_KEY = "prompt" as const;
export const H3_REFERENCE_IMAGE_KEY = "reference_image" as const;
export const H3_REFERENCE_IMAGES_KEY = "reference_images" as const;
export const H3_REFERENCE_VIDEOS_KEY = "reference_videos" as const;
export const H3_REFERENCE_AUDIOS_KEY = "reference_audios" as const;
export const H3_FIRST_FRAME_KEY = "first_frame" as const;
export const H3_LAST_FRAME_KEY = "last_frame" as const;
export const H3_DURATION_KEY = "duration_seconds" as const;
export const H3_SEED_KEY = "seed" as const;

type H3PromptField = Extract<RecipeField, { type: "textarea" }>;
type H3ReferenceField = Extract<RecipeField, { type: "image" | "images" }>;
export type H3ImageField = Extract<RecipeField, { type: "image" }>;
export type H3ImagesField = Extract<RecipeField, { type: "images" }>;
export type H3VideosField = Extract<RecipeField, { type: "videos" }>;
export type H3AudiosField = Extract<RecipeField, { type: "audios" }>;
type H3DurationField = Extract<RecipeField, { type: "integer" }>;
type H3ResolutionField = Extract<RecipeField, { type: "integer" }>;
type H3SeedField = Extract<RecipeField, { type: "seed" }>;

export interface H3RecipeContract {
  promptField: H3PromptField;
  referenceField?: H3ReferenceField;
  firstFrameField?: H3ImageField;
  lastFrameField?: H3ImageField;
  referenceImagesField?: H3ImagesField;
  referenceVideosField?: H3VideosField;
  referenceAudiosField?: H3AudiosField;
  widthField: H3ResolutionField;
  heightField: H3ResolutionField;
  durationField: H3DurationField;
  seedField: H3SeedField;
  durationOptions: number[];
  family: "FL2VA" | "REF2VA";
}

export type H3GenerationMode =
  | "FL2VA_TEXT_TO_VIDEO"
  | "FL2VA_IMAGE_TO_VIDEO"
  | "FL2VA_FIRST_LAST"
  | "REF2VA_IMAGE"
  | "REF2VA_AUDIO"
  | "REF2VA_IMAGE_AUDIO"
  | "REF2VA_VIDEO_IMAGE";

export type H3RecipeContractResult =
  | { ok: true; contract: H3RecipeContract }
  | { ok: false; reason: string };

export function h3ModeSupported(contract: H3RecipeContract, mode: H3GenerationMode): boolean {
  switch (mode) {
    case "FL2VA_TEXT_TO_VIDEO":
      return contract.family === "FL2VA";
    case "FL2VA_IMAGE_TO_VIDEO":
      return contract.family === "FL2VA" && Boolean(contract.firstFrameField);
    case "FL2VA_FIRST_LAST":
      return contract.family === "FL2VA" && Boolean(contract.firstFrameField && contract.lastFrameField);
    case "REF2VA_IMAGE":
      return contract.family === "REF2VA" && Boolean(contract.referenceImagesField || contract.referenceField);
    case "REF2VA_AUDIO":
      return contract.family === "REF2VA" && Boolean(contract.referenceAudiosField);
    case "REF2VA_IMAGE_AUDIO":
      return contract.family === "REF2VA" && Boolean((contract.referenceImagesField || contract.referenceField) && contract.referenceAudiosField);
    case "REF2VA_VIDEO_IMAGE":
      return contract.family === "REF2VA" && Boolean(contract.referenceVideosField && (contract.referenceImagesField || contract.referenceField));
  }
}

export function h3PromptField(recipe: RecipeViewModel): RecipeField | undefined {
  const result = h3RecipeContract(recipe);
  return result.ok ? result.contract.promptField : undefined;
}

export function h3ReferenceField(recipe: RecipeViewModel): RecipeField | undefined {
  const result = h3RecipeContract(recipe);
  return result.ok ? result.contract.referenceField : undefined;
}

export function h3RecipeContract(recipe: RecipeViewModel): H3RecipeContractResult {
  const family = h3FamilyForWorkflowId(recipe.workflowId);
  if (!family) {
    return { ok: false, reason: "运行目录中的配方不是 H3。" };
  }
  if (!recipe.outputTypes?.includes("video")) {
    return { ok: false, reason: "H3 配方未声明视频输出。" };
  }
  const promptField = exactField(recipe, H3_PROMPT_KEY, "textarea");
  if (!promptField) {
    return { ok: false, reason: "H3 配方缺少键为 `prompt` 的文本输入字段。" };
  }
  const referenceField = exactField(recipe, H3_REFERENCE_IMAGE_KEY, "image")
    ?? exactField(recipe, H3_REFERENCE_IMAGE_KEY, "images");
  const firstFrameField = exactField(recipe, H3_FIRST_FRAME_KEY, "image");
  const lastFrameField = exactField(recipe, H3_LAST_FRAME_KEY, "image");
  const referenceImagesField = exactField(recipe, H3_REFERENCE_IMAGES_KEY, "images");
  const referenceVideosField = exactField(recipe, H3_REFERENCE_VIDEOS_KEY, "videos");
  const referenceAudiosField = exactField(recipe, H3_REFERENCE_AUDIOS_KEY, "audios");
  if (
    family === "REF2VA"
    && !referenceField
    && !referenceImagesField
    && !referenceVideosField
    && !referenceAudiosField
  ) {
    return { ok: false, reason: "H3 配方缺少键为 `reference_image` 或全能参考媒体字段。" };
  }
  const recipeDuration = exactField(recipe, H3_DURATION_KEY, "integer");
  if (!recipeDuration) {
    return { ok: false, reason: "H3 配方缺少键为 `duration_seconds` 的整数输入字段。" };
  }
  // Frozen Recipes describe model capability; new production uses the tighter
  // product policy. Never mutate the original Recipe or reject max=15 wholesale.
  const durationField = { ...recipeDuration, max: shotDurationMax(recipeDuration.max) };
  const widthField = exactField(recipe, "width", "integer");
  if (!widthField) {
    return { ok: false, reason: "H3 配方缺少键为 `width` 的整数输入字段。" };
  }
  const heightField = exactField(recipe, "height", "integer");
  if (!heightField) {
    return { ok: false, reason: "H3 配方缺少键为 `height` 的整数输入字段。" };
  }
  if (
    !widthField.required
    || !heightField.required
    || widthField.default === undefined
    || heightField.default === undefined
  ) {
    return { ok: false, reason: "H3 配方的 width、height 必须是带默认值的必填字段。" };
  }
  if (
    durationField.min === undefined
    || durationField.max === undefined
    || durationField.default === undefined
    || !Number.isInteger(durationField.min)
    || !Number.isInteger(durationField.max)
    || !Number.isInteger(durationField.default)
    || durationField.step !== 1
    || durationField.min < 1
    || !Number.isInteger(recipeDuration.max)
    || durationField.max > MAX_SHOT_DURATION_SECONDS
    || durationField.min > durationField.max
    || durationField.default < durationField.min
    || durationField.default > durationField.max
  ) {
    return { ok: false, reason: `H3 配方的 duration_seconds 必须在产品允许的 1–${MAX_SHOT_DURATION_SECONDS} 秒内、步长 1 且包含合法默认值。` };
  }
  const minDuration = durationField.min;
  const maxDuration = durationField.max;
  const seedField = exactField(recipe, H3_SEED_KEY, "seed");
  if (!seedField) {
    return { ok: false, reason: "H3 配方缺少键为 `seed` 的 Seed 输入字段。" };
  }
  return {
    ok: true,
    contract: {
      promptField,
      referenceField,
      firstFrameField,
      lastFrameField,
      referenceImagesField,
      referenceVideosField,
      referenceAudiosField,
      widthField,
      heightField,
      durationField,
      seedField,
      durationOptions: Array.from(
        { length: Math.floor((maxDuration - minDuration) / durationField.step!) + 1 },
        (_, index) => minDuration + index * durationField.step!,
      ),
      family,
    },
  };
}

function exactField<T extends RecipeField["type"]>(
  recipe: RecipeViewModel,
  key: string,
  type: T,
): Extract<RecipeField, { type: T }> | undefined {
  return recipe.fields.find((field) => field.key === key && field.type === type) as
    | Extract<RecipeField, { type: T }>
    | undefined;
}
