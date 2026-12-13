import { emitToast } from "../../services/appEvents";
import { requestConfirm } from "../../services/confirmDialog";
import { useEffect, useMemo, useRef, useState } from "react";
import type { AppRoute } from "../../app/routes/types";
import { productClient } from "../../product/client";
import { normalizeProductError } from "../../product/errors";
import { useRunReads } from "./useRunReads";
import { runRecoveryPresentation } from "./runRecoveryPresentation";
import type { RunInput, RunResult } from "../../product/types";
import { useStudioStore } from "../../stores/studioStore";
import { filterFor, type RunsRoute } from "./runsModel";
export interface RunsProps { route: RunsRoute; navigate: (route: AppRoute) => unknown }
export function useRunsController({ route, navigate }: RunsProps, keyword = "") {
  const [actionError, setActionError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const actionLock = useRef(false);
  const mounted = useRef(false);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const filter = filterFor(route);
  const scope = useMemo(() => ({}), [route.projectId, route.run?.source, route.run?.id]);
  const liveScope = useRef(scope); liveScope.current = scope;
  useEffect(() => setActionError(undefined), [scope]);
  const reads = useRunReads(route.projectId, filter, keyword, route.run);
  const { detail, results, refresh } = reads;
  async function mutate(action: () => Promise<unknown>) {
    if (actionLock.current) return false;
    actionLock.current = true; setBusy(true); setActionError(undefined); const owner = scope;
    try { await action(); return true; }
    catch (error) { if (owner === liveScope.current) setActionError(normalizeProductError(error).message); return false; }
    finally { actionLock.current = false; setBusy(false); }
  }
  const action = (kind: "START" | "PAUSE" | "CANCEL" | "RETRY") => mutate(async () => {
    if (!detail?.availableActions.includes(kind)) return;
    if (kind === "CANCEL" && detail.status === "RUNNING" && !(await requestConfirm({ title: "取消运行", message: "确定取消这个运行吗？正在生成的视频会被中断，未开始的镜头不会再生成；已生成的视频和素材会保留。", confirmLabel: "取消运行", tone: "danger" }))) return;
    if (kind === "RETRY") {
      const confirm = runRecoveryPresentation(detail).retry?.confirm;
      if (confirm && !(await requestConfirm({ title: "重试失败项", message: confirm, confirmLabel: "确认重试" }))) return;
      const prepared = await productClient.run.retry(route.projectId, { ref: detail.ref, selectedItemIds: detail.recoverability.retryItemIds });
      emitToast("已将可恢复失败项重新放入队列", "success");
      if (mounted.current && scope === liveScope.current && prepared.projectId === route.projectId
        && (prepared.ref.source !== detail.ref.source || prepared.ref.id !== detail.ref.id)) {
        await navigate({ ...route, run: prepared.ref });
      }
    } else {
      const updated = await productClient.run[kind === "START" ? "start" : kind === "PAUSE" ? "pause" : "cancel"](route.projectId, detail.ref);
      if (kind === "START") emitToast(updated?.status === "QUEUED" && !updated.availableActions.includes("START") ? "已加入生产队列，等待前序任务完成" : detail.status === "PAUSED" ? "已继续运行" : "已启动运行", "success");
      else if (kind === "PAUSE") emitToast("已请求暂停（当前推理完成后生效）", "info");
      else emitToast("已取消运行", "info");
    }
  });
  const remove = () => mutate(async () => {
    if (!detail || !["SUCCEEDED", "FAILED", "PARTIAL", "CANCELLED"].includes(detail.status) || detail.ref.source === "production-run") return;
    if (!(await requestConfirm({ title: "从运行列表移除", message: "仅从列表移除。任务、审核记录和已生成的素材都会保留。", confirmLabel: "确认移除" }))) return;
    try {
      await productClient.run.delete(route.projectId, detail.ref);
    } catch (cause) {
      if (["RUN_DELETE_ACTIVE", "RUN_DELETE_CONFLICT"].includes(normalizeProductError(cause).code)
        && scope === liveScope.current) void refresh();
      throw cause;
    }
    emitToast("已从运行列表移除", "info");
    if (mounted.current && scope === liveScope.current) navigate({ ...route, run: undefined });
  });
  const retryAndStart = () => mutate(async () => {
    if (!detail?.availableActions.includes("RETRY") || detail.ref.source === "production-run" || !detail.recoverability.retryItemIds.length) return;
    let scopeRun = detail;
    let isParentBatch = false;
    if (detail.ref.source === "task" && detail.preferredParent?.source === "queue-batch") {
      const parentRun = await productClient.run.get(route.projectId, detail.preferredParent);
      if (!mounted.current || scope !== liveScope.current) return;
      scopeRun = parentRun;
      isParentBatch = true;
    }
    const retryIds = new Set(detail.recoverability.retryItemIds);
    const pendingCount = (scopeRun.detail?.inputs ?? []).filter(
      item => (item.itemId ? !retryIds.has(item.itemId) : true) && (item.executionStatus === "PENDING" || item.executionStatus === "DISPATCHING"),
    ).length;
    const msg = pendingCount > 0
      ? `将按原快照重新准备失败项并立即启动${isParentBatch ? "所属批次" : "当前批次"}（批次内其余 ${pendingCount} 个待执行项也会继续派发），已完成结果会保留。确定重试并立即启动？`
      : scopeRun.status === "PAUSED"
        ? `将按原快照重新准备失败项并恢复启动${isParentBatch ? "所属批次" : "当前批次"}（批次内如有其他待执行项也会继续派发），已完成结果会保留。确定重试并立即启动？`
        : "将按原快照重新准备失败项并立即启动生产队列，已完成结果会保留。确定重试并立即启动？";
    if (!(await requestConfirm({ title: "重试并启动", message: msg, confirmLabel: "重试并启动" }))) return;
    const prepared = await productClient.run.retry(route.projectId, { ref: detail.ref, selectedItemIds: detail.recoverability.retryItemIds });
    if (!mounted.current || scope !== liveScope.current || prepared.projectId !== route.projectId) return;
    if (prepared.ref.source !== detail.ref.source || prepared.ref.id !== detail.ref.id) {
      await navigate({ ...route, run: prepared.ref });
    }
    await productClient.run.start(route.projectId, prepared.ref);
    emitToast("已重试失败项并启动运行", "success");
  });
  const retryInput = (input: RunInput) => mutate(async () => {
    if (!detail || detail.projectId !== route.projectId || detail.ref.source !== "queue-batch"
      || detail.ref.id !== route.run?.id || route.run?.source !== "queue-batch"
      || !detail.availableActions.includes("RETRY") || !input.itemId
      || !detail.recoverability.retryItemIds.includes(input.itemId)
      || !detail.detail?.inputs.some(item => item.itemId === input.itemId && item.taskId === input.taskId)) return;
    const confirm = runRecoveryPresentation(detail).retry?.confirm;
    if (confirm && !(await requestConfirm({ title: "重试镜头", message: confirm, confirmLabel: "确认重试" }))) return;
    await productClient.run.retry(route.projectId, { ref: detail.ref, selectedItemIds: [input.itemId] });
    emitToast("已将该镜头重新放入待启动队列", "success");
  });
  const retryInputAndStart = (input: RunInput) => mutate(async () => {
    if (!detail || detail.projectId !== route.projectId || detail.ref.source !== "queue-batch"
      || detail.ref.id !== route.run?.id || route.run?.source !== "queue-batch"
      || !detail.availableActions.includes("RETRY") || !input.itemId
      || !detail.recoverability.retryItemIds.includes(input.itemId)
      || !detail.detail?.inputs.some(item => item.itemId === input.itemId && item.taskId === input.taskId)) return;
    const pendingSiblings = (detail.detail?.inputs ?? []).filter(item => item.itemId !== input.itemId && (item.executionStatus === "PENDING" || item.executionStatus === "DISPATCHING")).length;
    const confirmMessage = pendingSiblings > 0
      ? `将准备此镜头的原快照重试并启动整个队列批次；当前批次中其余 ${pendingSiblings} 个未开始的待执行镜头也会按顺序继续生成，已完成结果保持不变。若只想准备此镜头而不启动其余待执行项，请取消并点「仅重试此镜头」。确定继续？`
      : detail.status === "PAUSED"
        ? "将准备此镜头的原快照重试并恢复启动当前队列批次（批次内如有其他待执行项也会继续派发），已完成结果保持不变。确定继续？"
        : "将准备此镜头的原快照重试并立即启动当前队列批次，已完成结果保持不变。确定继续？";
    if (!(await requestConfirm({ title: "重试并启动批次", message: confirmMessage, confirmLabel: "确定继续" }))) return;
    const prepared = await productClient.run.retry(route.projectId, { ref: detail.ref, selectedItemIds: [input.itemId] });
    if (!mounted.current || scope !== liveScope.current || prepared.projectId !== route.projectId) return;
    await productClient.run.start(route.projectId, prepared.ref);
    emitToast("已重试该镜头并启动批次", "success");
  });
  const openShot = (input: RunInput) => {
    if (!input.shotId || detail?.projectId !== route.projectId || detail.ref.id !== route.run?.id || detail.ref.source !== route.run?.source
      || !detail.detail?.sources.some(source => source.id === input.shotId && source.stage === "video")) return;
    return navigate({ kind: "create", projectId: route.projectId, stage: "video", shotId: input.shotId });
  };
  const reuse = (input: RunInput) => mutate(async () => {
    if (!input.selectionRef || detail?.projectId !== route.projectId || detail.ref.id !== route.run?.id || detail.ref.source !== route.run?.source) return;
    // Video-only product: reuse never opens the legacy image/studio stage.
    const video = await productClient.creation.generatorsList(route.projectId, "video");
    if (!mounted.current || scope !== liveScope.current) return;
    const option = video.find(option => option.selectionRef === input.selectionRef);
    if (!option || option.mediaKind !== "video" || !option.availability) throw { code: "GENERATOR_UNAVAILABLE" };
    const sources = detail?.detail?.sources.filter(source => source.stage === "video") ?? [];
    // New readers provide a formal per-input locator. Explicit null means
    // unresolved; only older readers without this field retain the single-source fallback.
    if (input.shotId && !sources.some(source => source.id === input.shotId)) throw { code: "PROJECT_SCOPE_VIOLATION" };
    const shotId = input.shotId !== undefined ? input.shotId : sources.length === 1 ? sources[0].id : null;
    const requestId = crypto.randomUUID();
    const store = useStudioStore.getState();
    store.setPendingRunIntent({ projectId: route.projectId, stage: "video", selectionRef: input.selectionRef, values: input.values,
      target: { shotId, requestId, approved: false } });
    let approved = false;
    try {
      approved = await navigate({ kind: "create", projectId: route.projectId, stage: "video", shotId: shotId ?? undefined }) !== false;
    } finally {
      // Never clear/approve a newer operation, including a different Run chosen
      // while a navigation confirmation was pending.
      const pending = useStudioStore.getState().pendingRunIntent;
      if (pending?.target?.requestId === requestId) {
        useStudioStore.getState().setPendingRunIntent(approved ? { ...pending, target: { ...pending.target, approved: true } } : undefined);
      }
    }
  });
  const selectForShot = (shotId: string, assetId: string) => mutate(async () => {
    if (!detail || detail.projectId !== route.projectId || detail.ref.id !== route.run?.id || detail.ref.source !== route.run?.source) return;
    if (!detail.detail?.sources.some(source => source.id === shotId && source.stage === "video")) return;
    const target = results.find(r => r.assetId === assetId);
    if (!target || !isSelectableShotResult(target, shotId)) return;
    await productClient.creation.selectResult(route.projectId, shotId, "video", assetId);
    emitToast("已选为镜头正式结果", "success");
  });
  const selectBatchResults = (pairs: { shotId: string; assetId: string }[]) => mutate(async () => {
    if (!detail || detail.projectId !== route.projectId || detail.ref.id !== route.run?.id || detail.ref.source !== route.run?.source) return;
    const validSources = new Set((detail.detail?.sources ?? []).filter(source => source.stage === "video").map(source => source.id));
    let count = 0;
    for (const { shotId, assetId } of pairs) {
      if (!validSources.has(shotId)) continue;
      const target = results.find(r => r.assetId === assetId);
      if (!target || !isSelectableShotResult(target, shotId) || target.selectedShotIds.includes(shotId)) continue;
      await productClient.creation.selectResult(route.projectId, shotId, "video", assetId);
      count += 1;
    }
    if (count > 0) emitToast(`已批量选用 ${count} 个镜头结果，可在分镜工作台一键导出`, "success");
  });
  const approveAndSelectForShot = async (result: RunResult, shotId: string, comment = "", onReviewed?: () => void) => {
    if (!detail || result.reviewRevision === null || result.reviewState !== "PENDING" || !isSelectableShotResult(result, shotId)) return false;
    if (detail.projectId !== route.projectId || detail.ref.id !== route.run?.id || detail.ref.source !== route.run?.source
      || !detail.detail?.sources.some(source => source.id === shotId && source.stage === "video")) return false;
    const expectedRevision = result.reviewRevision;
    return mutate(async () => {
      await productClient.run.resultReview(route.projectId, { runRef: detail.ref, assetId: result.assetId, decision: "APPROVED", comment, expectedRevision });
      onReviewed?.();
      await productClient.creation.selectResult(route.projectId, shotId, "video", result.assetId);
      emitToast("已审核通过并选为镜头结果", "success");
    });
  };
  const review = async (result: RunResult, decision: "APPROVED" | "REJECTED", comment = "") => {
    if (!detail || result.reviewRevision === null) return false;
    const expectedRevision=result.reviewRevision;
    return mutate(async () => {
      await productClient.run.resultReview(route.projectId, { runRef: detail.ref, assetId: result.assetId, decision, comment, expectedRevision });
      emitToast(decision === "APPROVED" ? "已审核通过" : "已退回审核", decision === "APPROVED" ? "success" : "info");
    });
  };
  const reopenReview = (result: RunResult) => mutate(async () => {
    if (!detail || result.reviewRevision === null || !(await requestConfirm({ title: "重新打开审核", message: "重新打开审核？原审核记录保留。", confirmLabel: "重新审核" }))) return;
    await productClient.run.resultReviewReset(route.projectId, detail.ref, result.assetId, result.reviewRevision);
    emitToast("已重新打开审核", "info");
  });
  return { ...reads, reopenReview, list: reads.page, error: actionError, busy, filter, action, retryAndStart, remove, retryInput, retryInputAndStart, openShot, reuse, review, selectForShot, selectBatchResults, approveAndSelectForShot, refresh };
}
export type RunsController = ReturnType<typeof useRunsController>;

function isSelectableShotResult(result: RunResult, shotId: string) {
  return result.sourceShotIds?.length === 1 && result.sourceShotIds[0] === shotId
    && result.mediaKind === "video" && result.assetExists && result.availability !== "missing"
    && result.availability !== "unavailable" && result.reviewState !== "REJECTED";
}
