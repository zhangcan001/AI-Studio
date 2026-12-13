import type { CreationAsset, CreationContext, CreationShot, ProductRun } from "../../product/types";

/** Read model for the storyboard workbench. Derived only from product facade state; never invents shots. */
export type StoryboardShotStatus = "COMPLETED" | "GENERATING" | "QUEUED" | "PAUSED" | "REVIEW" | "FAILED" | "TODO";
export type StoryboardRun = Pick<ProductRun, "ref" | "title" | "progress"> & { status: ProductRun["status"] | null };
export interface StoryboardShot {
  id: string;
  name: string;
  ordinal: number;
  shot: CreationShot | null;
  candidates: CreationAsset[];
  run: StoryboardRun | null;
  status: StoryboardShotStatus;
  startBlocked?: boolean;
  error?: string;
}
export const storyboardStatusLabels: Record<StoryboardShotStatus, string> = { COMPLETED: "已选用", GENERATING: "生成中", QUEUED: "排队中", PAUSED: "已暂停", REVIEW: "待选用", FAILED: "失败", TODO: "待制作" };
export function selectedResultRejected(item: Pick<StoryboardShot, "shot" | "candidates">) {
  const selectedId = item.shot?.selectedResultId;
  return (selectedId ? item.candidates.find(a => a.id === selectedId) : item.candidates.find(a => a.selected))?.reviewState === "REJECTED";
}
export function storyboardStatusText(item: StoryboardShot) {
  if (item.error) return "读取失败";
  if (item.status === "PAUSED" && item.startBlocked) return "已暂停（请检查启动原因）";
  return item.status === "COMPLETED" && selectedResultRejected(item) ? "已选用（已退回）" : storyboardStatusLabels[item.status];
}
export function deriveStoryboardStatus(shot: CreationShot | null, candidates: CreationAsset[], run: StoryboardRun | null, taskStatus?: string|null): StoryboardShotStatus {
  if (run?.status === "QUEUED") return "QUEUED";
  if (run?.status === "PAUSED") return "PAUSED";
  if (run?.status === "RUNNING") return "GENERATING";
  if (run?.status === "FAILED") return "FAILED";
  if (!run?.status) {
    if (taskStatus === "FAILED") return "FAILED";
    if (["RUNNING","CANCEL_REQUESTED","COLLECTING"].includes(taskStatus ?? "")) return "GENERATING";
    if (["CREATED","VALIDATING","PREPARING","QUEUED"].includes(taskStatus ?? "")) return "QUEUED";
  }
  if (shot?.selectedResultId || candidates.some(asset => asset.selected)) return "COMPLETED";
  if (candidates.length) return "REVIEW";
  return "TODO";
}
export function runPercent(run: StoryboardRun | null): number | null {
  if (!run || !run.progress.total) return null;
  return Math.round(((run.progress.succeeded + run.progress.failed + run.progress.cancelled) / run.progress.total) * 100);
}
export function runProgressText(run: StoryboardRun | null) { return run ? `已处理 ${run.progress.succeeded+run.progress.failed+run.progress.cancelled}/${run.progress.total} 项` : "暂无任务进度"; }
export function coverAsset(item: Pick<StoryboardShot, "candidates">): CreationAsset | undefined {
  return item.candidates.find(asset => asset.selected) ?? item.candidates.find(asset => asset.thumbnailBytes?.length) ?? item.candidates[0];
}
function intValue(shot: CreationShot | null, key: string): number | undefined {
  const value = shot?.values[key];
  return value?.type === "integer" ? value.value : value?.type === "number" ? value.value : undefined;
}
export function shotDuration(shot: CreationShot | null) { const seconds = intValue(shot, "duration_seconds"); return seconds ? `${seconds} 秒` : "未设置"; }
export function shotResolution(shot: CreationShot | null) { const w = intValue(shot, "width"), h = intValue(shot, "height"); return w && h ? `${w} × ${h}` : "未设置"; }
export function storyboardStats(items: readonly StoryboardShot[]) {
  return { total: items.length, completed: items.filter(i => i.shot?.selectedResultId || i.candidates.some(a=>a.selected)).length, generating: items.filter(i => !i.error && i.status === "GENERATING").length, todo: items.filter(i => !i.error && i.status === "TODO").length, review: items.filter(hasPendingReview).length };
}
export function videoCandidates(context: CreationContext) { return context.candidates.filter(asset => asset.mediaKind === "video"); }

export function reviewLabel(state: string|null|undefined) { return state === "PENDING" ? "待审核" : state === "APPROVED" ? "审核通过" : state === "REJECTED" ? "已退回" : "无审核信息"; }
export function hasPendingReview(item: Pick<StoryboardShot,"candidates">) { return item.candidates.some(a=>a.reviewState==="PENDING"); }
export function candidateReviewSummary(candidates: CreationAsset[]) {
  const pending=candidates.filter(a=>a.reviewState==="PENDING").length,approved=candidates.filter(a=>a.reviewState==="APPROVED").length,rejected=candidates.filter(a=>a.reviewState==="REJECTED").length;
  return [pending?`待审核 ${pending} 项`:undefined,approved?`已通过 ${approved} 项`:undefined,rejected?`已退回 ${rejected} 项`:undefined, candidates.some(a=>!a.reviewState)?"含无审核信息候选":undefined].filter(Boolean).join(" · ")||"暂无审核候选";
}
