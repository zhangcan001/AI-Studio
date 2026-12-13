import { normalizeProductError } from "./errors";
import type { GeneratorOption } from "./types";
import type { RecipeField } from "../types/generation";

// Shared presentation vocabulary used by creation and project generator settings.
export function modeLabel(generator: GeneratorOption): string {
  if (generator.mediaKind === "image") return generator.fields.some(f => f.type === "image" || f.type === "images") ? "参考图生图" : "文生图";
  const official = ({ T2V: "文生视频", I2V: "图生视频", FIRST_LAST: "首尾帧", REF2VA: "混合参考" } as Record<string, string>)[generator.mode?.toUpperCase() ?? ""];
  if (official) return official;
  if (generator.fields.some(f => ["reference_images", "reference_videos", "reference_audios"].includes(f.key))) return "混合参考";
  if (generator.fields.some(f => f.type === "video" || f.type === "videos")) return "参考视频";
  if (generator.fields.some(f => f.key === "first_frame") && generator.fields.some(f => f.key === "last_frame")) return "首尾帧";
  if (generator.fields.some(f => f.type === "image" || f.type === "images")) return "图生视频";
  return "文生视频";
}
export function generatorLabel(generator: GeneratorOption, index: number) {
  const technical = /(?:^wfl_|^wfv_|\.json$|\.yaml$|[\\/]|[0-9a-f]{32})/i.test(generator.name);
  const name = technical
    ? /veda/i.test(generator.name) ? "H3 Veda"
      : /pika/i.test(generator.name) ? "H3 Pika"
      : /h3|minimax/i.test(generator.name) ? "H3 高质量"
      : /krea/i.test(generator.name) ? "Krea 图片"
      : `生成器 ${index + 1}`
    : generator.name;
  return `${name} · ${modeLabel(generator)} · 版本 ${generator.version}`;
}

/** Product package family for Create UI copy; never drives selectionRef identity. */
export type PackageKind = "pika" | "veda" | "standard" | "other";
export function packageKind(generator: Pick<GeneratorOption, "name">): PackageKind {
  const name = generator.name;
  if (/veda/i.test(name)) return "veda";
  if (/pika|8\s*步/i.test(name)) return "pika";
  if (/standard|标准|20\s*步/i.test(name)) return "standard";
  return "other";
}
/** Short Chinese hint shown next to a package option. */
export function packageVariantHint(generator: Pick<GeneratorOption, "name">): string {
  switch (packageKind(generator)) {
    case "pika": return /\bflex\s+6\s*步/i.test(generator.name) ? "Pika Flex · 6步混合参考" : "Pika · 8步加速参考";
    case "veda": return "Veda · 易白闪，成片慎用";
    case "standard": return "Standard · 20步高质量";
    default: return "";
  }
}
export function packageOptionLabel(generator: GeneratorOption, index: number): string {
  const hint = packageVariantHint(generator);
  const base = generatorLabel(generator, index);
  return hint ? `${base}（${hint}）` : base;
}

export function fieldLabel(field: RecipeField) {
  return ({ prompt: "提示词", negative_prompt: "负向提示词", first_frame: "首帧", last_frame: "尾帧", reference_images: "参考图片", reference_audios: "参考音频", reference_video: "参考视频", reference_videos: "参考视频", duration_seconds: "时长（秒）", width: "宽度", height: "高度" } as Record<string, string>)[field.key] ?? field.label;
}

/** Resolve only the registry's exact current version + recipe; ordering is not identity. */
export function currentWorkflowRuntime(item: import("../features/workflows/workflowWorkspaceAdapters").WorkflowWorkspaceQueryItem) {
  const versionId = item.registry.currentVersionId;
  const recipeId = item.registry.currentRecipe?.recipeId;
  return item.runtime.find(row => row.workflowVersionId === versionId && row.recipeId === recipeId);
}

export function workflowActionError(cause: unknown): string {
  const code = cause instanceof Error ? cause.message.match(/^([A-Z][A-Z_0-9]+):/)?.[1] ?? "" : "";
  if (code === "WORKFLOW_REUSE_STALE") return "所选配方已变更或停用，请重新导入原 JSON 后选择。";
  if (code === "PACKAGE_ID_CONFLICT" || code === "RECIPE_VERSION_CONFLICT") return "库里有同版本但内容不同的工作流或配方，未覆盖。请核对来源，或用新版本重新导出。";
  if (code === "RECIPE_DEPENDENCIES_NOT_READY") return "新配方依赖检查未通过，现有版本未改动。请确认 ComfyUI 在线并补齐依赖后重新安装。";
  if (code === "PACKAGE_HASH_MISMATCH") return "工作流包内容与校验值不一致，请从原软件重新导出。";
  if (code.startsWith("PACKAGE_ARCHIVE_") || ["WORKFLOW_PACKAGE_INVALID", "MANIFEST_INVALID", "RECIPE_INVALID", "BINDING_INVALID", "WORKFLOW_NOT_API_FORMAT"].includes(code)) {
    return "无法读取有效的 AI Studio 工作流包，请选择软件导出的 .aistudio-workflow.zip 文件。";
  }
  if (["WORKFLOW_VERSION_NOT_FOUND", "RECIPE_NOT_FOUND", "RUNTIME_PACKAGE_MISSING", "RUNTIME_ARTIFACT_HASH_MISMATCH", "WORKFLOW_RUNTIME_HASH_MISMATCH", "RECIPE_RUNTIME_HASH_MISMATCH"].includes(code)) {
    return "所选配方的本地文件缺失或已变更。请刷新列表，必要时用原始工作流包修复。";
  }
  return normalizeProductError(cause).message;
}
