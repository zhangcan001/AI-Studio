// @vitest-environment jsdom
import { useState } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { readFileSync, readdirSync } from "node:fs";
import { RunsPage } from "./RunsPage";
import { CreatePage } from "../create/CreatePage";
import { setPrompt } from "../create/composerTestUtils";
import { normalRuns } from "./runsModel";
import { overviewAction } from "../../app/v3/ProjectOverviewPage";
import { resolveResume } from "../../app/routes/resumeAdapter";
import { publishProductChange } from "../../product/productChanges";
import { invalidateRuns } from "../../product/runInvalidation";
import { useStudioStore } from "../../stores/studioStore";
import type { AppRoute } from "../../app/routes/types";
import type { ProductRun, GeneratorOption, CreationContext, RunResult } from "../../product/types";
const api = vi.hoisted(() => ({ list: vi.fn(), get: vi.fn(), resultsGet: vi.fn(), start: vi.fn(), pause: vi.fn(), cancel: vi.fn(), retry: vi.fn(), resultReview: vi.fn(), selectResult: vi.fn(), creationGet: vi.fn(), generatorsList: vi.fn(), readinessGet: vi.fn(), generate: vi.fn(), delete: vi.fn() }));
vi.mock("../../product/client", () => ({ productClient: { run: { ...api, page: async (request: import("../../product/types").RunPageRequest) => {
  const page = await api.list(request.projectId, request.filter, request.cursor);
  const keyword = (request.keyword ?? "").trim().toLowerCase();
  return { ...page, items: page.items.filter((r: ProductRun) => !keyword || (r.title + " " + (r.errorSummary ?? "")).toLowerCase().includes(keyword)).map((r: ProductRun) =>
    ({ ...r, resultCount: r.resultsSummary.length, startDisposition: r.availableActions.includes("START") ? "ready" : null, integrity: "ok" })) };
}, resultReview: async (projectId: string, request: import("../../product/types").RunResultReviewRequest) => { const result = await api.resultReview(projectId, request); publishProductChange("product_run_result_review", {projectId, request}, result); return result; } }, creation: { get: api.creationGet, selectResult: api.selectResult, generatorsList: api.generatorsList, readinessGet: api.readinessGet, generate: api.generate, mediaUrl: () => "http://fixture.invalid/video" } } }));
const ref = { source: "task", id: "task-secret" } as const;
const run: ProductRun = { ref, projectId: "project-a", title: "生成视频", status: "FAILED", phase: "FAILED", createdAt: "2026-10-02T00:00:00Z", updatedAt: "2026-10-02T00:00:00Z", progress: { total: 1, succeeded: 0, failed: 1, cancelled: 0 }, recoverability: { retryItemIds: [], reviewRequired: 1 }, resultsSummary: [], errorSummary: "请修改输入", preferredParent: null, availableActions: ["EDIT_INPUT"], detail: { sources: [{ id: "shot-a", name: "镜头一", stage: "video" }], inputs: [{ taskId: "task-secret", generatorName: "H3 高质量", selectionRef: "exact-pair", values: { prompt: { type: "string", value: "原始提示词" }, duration_seconds: { type: "integer", value: 5 } }, errorMessage: "时长超出范围", reuseUnavailableReason: null }] } };
const generator: GeneratorOption = { selectionRef: "exact-pair", name: "H3 高质量", mode: "T2V", mediaKind: "video", version: "1", availability: true, availabilityReason: null, recommended: true, fields: [{ key: "prompt", type: "textarea", label: "提示词", default: "", required: true }, { key: "duration_seconds", type: "integer", label: "时长（秒）", default: 1, required: true }] };
const context: CreationContext = { projectId: "project-a", projectName: "Project A", stage: "video", shots: [{ id: "shot-a", name: "镜头一", ordinal: 1 }], selectedShot: { summary: { id: "shot-a", name: "镜头一", ordinal: 1 }, prompt: "默认", selectionRef: "exact-pair", values: {}, referenceAssetIds: [], selectedResultId: null, recentRun: null }, candidates: [], mediaInputs: [], promptChoices: [] };
const result: RunResult = { assetId: "asset-secret", name: "视频结果", mediaKind: "video", assetExists: true, availability: "available", reviewState: "PENDING", reviewRevision: 0, sourceShotIds: ["shot-a"], selectedShotIds: [], thumbnailBytes: null };
beforeEach(() => {
  for (const mock of Object.values(api)) mock.mockReset();
  api.list.mockResolvedValue({ items: [run], nextCursor: null, coverage: "FINITE" }); api.get.mockResolvedValue(run); api.resultsGet.mockResolvedValue([result]);
  api.generatorsList.mockImplementation((_p, stage) => Promise.resolve(stage === "video" ? [generator] : [])); api.creationGet.mockResolvedValue(context); api.readinessGet.mockResolvedValue({ ready: true, issues: [], fieldErrors: [], actions: [] });
  useStudioStore.getState().resetDraft();useStudioStore.setState({reviewComments:{}});
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

it("R06 paginates without re-reading selected detail and retains older pages when dirty", async () => {
  const overview = { ...run, ref: { source: "task", id: "page-one" }, title: "第一页" };
  const last = { ...run, ref: { source: "task", id: "page-two" }, title: "第二页" };
  api.list.mockImplementation(async (_project, _filter, cursor) => cursor
    ? { items: [overview, last], nextCursor: null, coverage: "RECENT_50_TASKS_AND_PRODUCTION_WITH_UNARCHIVED_QUEUES_V1" }
    : { items: [overview], nextCursor: "fixture-next", coverage: "RECENT_50_TASKS_AND_PRODUCTION_WITH_UNARCHIVED_QUEUES_V1" });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  await screen.findByRole("heading", { name: "生成视频" }); // not in the list
  fireEvent.click(await screen.findByRole("button", { name: "加载更多运行" }));
  await screen.findByRole("button", { name: /第二页/ });
  expect(screen.getAllByRole("button", { name: /第一页/ })).toHaveLength(1);
  expect(api.get).toHaveBeenCalledOnce();
  act(() => invalidateRuns("project-a", { kind: "progress" }));
  expect(screen.queryByText(/列表有变动/)).toBeNull();
  act(() => invalidateRuns("project-a", { kind: "membership" }));
  await screen.findByText(/列表有变动/);
  expect(screen.getByRole("button", { name: /第二页/ })).toBeTruthy();
  expect(api.list).toHaveBeenCalledTimes(2);
});

it("phase4_target_9 edit input creates only a scoped Create intent", async () => {
  const navigate = vi.fn(); render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }));
  await waitFor(() => expect(navigate).toHaveBeenCalledWith({ kind: "create", projectId: "project-a", stage: "video", shotId: "shot-a" }));
  expect(useStudioStore.getState().pendingRunIntent?.selectionRef).toBe("exact-pair"); expect(api.retry).not.toHaveBeenCalled(); expect(api.generate).not.toHaveBeenCalled();
  cleanup(); navigate.mockClear();
  api.get.mockResolvedValue({ ...run, detail: { ...run.detail, inputs: [{ ...run.detail!.inputs[0], values: {}, reuseUnavailableReason: "历史输入不完整，将使用默认值重新编辑。" }] } });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }));
  await waitFor(() => expect(navigate).toHaveBeenCalled());
  expect(useStudioStore.getState().pendingRunIntent?.values).toEqual({});
  expect(api.generate).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled();
});
it("phase4_target_12 invalidates task queue and review projections without changing facts", async () => {
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  await screen.findByRole("button", { name: "审核通过" });
  const reads = api.get.mock.calls.length; invalidateRuns("project-b"); expect(api.get.mock.calls.length).toBe(reads);
  api.get.mockResolvedValue({ ...run, status: "PARTIAL" }); invalidateRuns("project-a");
  await screen.findByText("部分完成");
  api.resultReview.mockResolvedValue(undefined); api.resultsGet.mockResolvedValue([{ ...result, reviewState: "APPROVED" }]);
  fireEvent.click(screen.getByRole("button", { name: "审核通过" })); await screen.findByText(/已通过/);
  expect(api.resultReview).toHaveBeenCalledWith("project-a", expect.objectContaining({ runRef: ref, expectedRevision: 0, decision: "APPROVED" }));
  expect(api.cancel).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled();
});
it("phase4_target_13 route filters missing locator transport failures and project switch stay separate", async () => {
  for (const filter of ["all", "completed"]) {
    const route = { kind: "runs", projectId: "project-a", run: ref, filter } as const;
    expect(resolveResume({ version: 2, route }, {}, ["project-a"])).toEqual(route);
  }
  const navigate = vi.fn(); const view = render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  await screen.findByRole("button", { name: "编辑这些输入并创建新运行" });
  expect(screen.getByText("高级技术详情").parentElement?.hasAttribute("open")).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "进行中" })); expect(navigate).toHaveBeenCalledWith(expect.objectContaining({ filter: "active" }));
  api.get.mockResolvedValue({ ...run, status: "QUEUED", availableActions: ["START"] });
  invalidateRuns("project-a");
  api.start.mockRejectedValue({ code: "RUN_START_BLOCKED" });
  // Prove background refresh cannot erase the denied action's reason.
  fireEvent.click(await screen.findByRole("button", { name: "启动运行" }));
  await screen.findByRole("alert");
  const before = api.get.mock.calls.length; invalidateRuns("project-a");
  await waitFor(() => expect(api.get.mock.calls.length).toBeGreaterThan(before));
  expect(screen.getByRole("alert").textContent).toContain("当前无法启动");
  api.get.mockRejectedValue({ code: "RUN_NOT_FOUND" }); view.rerender(<RunsPage route={{ kind: "runs", projectId: "project-a", run: { ...ref, id: "missing" } }} navigate={navigate} />);
  await screen.findByText(/运行已不存在或不可访问/);
  api.list.mockRejectedValue({ code: "INTERNAL_ERROR" }); view.rerender(<RunsPage key="project-b" route={{ kind: "runs", projectId: "project-b" }} navigate={navigate} />);
  await screen.findByRole("alert"); expect(screen.queryByText(/运行已不存在或不可访问/)).toBeNull(); expect(screen.queryByText("H3 高质量 · 输入 1")).toBeNull();
});
it("phase4_target_14 Runs to Create consumes exact input intent without immediate generation", async () => {
  const navigation = vi.fn();
  function Harness() { const [route, setRoute] = useState<AppRoute>({ kind: "runs", projectId: "project-a", run: ref }); const navigate = (next: AppRoute) => { navigation(next); setRoute(next); }; return route.kind === "create" ? <CreatePage runtime={{ status: "CONNECTED", endpoint: "http://fixture.invalid", devices: [], runtimeGeneration: 1 }} route={route} navigate={navigate} /> : route.kind === "runs" ? <RunsPage route={route} navigate={navigate} /> : null; }
  render(<Harness />); fireEvent.click(await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }));
  await screen.findByRole("button", { name: "生成" });
  await screen.findByText("可以入队生成");
  await waitFor(() => expect(screen.getByRole("button", { name: "生成" }).hasAttribute("disabled")).toBe(false));
  expect(useStudioStore.getState().values.prompt).toEqual({ type: "string", value: "原始提示词" }); expect(useStudioStore.getState().values.duration_seconds).toEqual({ type: "integer", value: 5 }); expect(useStudioStore.getState().pendingRunIntent).toBeUndefined(); expect(api.generate).not.toHaveBeenCalled();
  const acceptedRef = { source: "queue-batch", id: "accepted-owned-run" } as const;
  api.generate.mockResolvedValue({ accepted: true, runRef: acceptedRef, startOutcome: "STARTED", startIssue: null });
  fireEvent.click(screen.getByRole("button", { name: "生成" }));
  fireEvent.click(await screen.findByRole("button", { name: "查看运行详情" }));
  expect(navigation).toHaveBeenLastCalledWith({ kind: "runs", projectId: "project-a", run: acceptedRef });
  expect(api.generate).toHaveBeenCalledTimes(1);
  expect(api.generate).toHaveBeenCalledWith(expect.objectContaining({ projectId: "project-a", selectionRef: "exact-pair", values: expect.objectContaining({ prompt: { type: "string", value: "原始提示词" } }) }));
  // The second scenario still proves that reuse itself never submits.
  api.generate.mockClear();
  cleanup(); useStudioStore.getState().resetDraft();
  api.creationGet.mockResolvedValue({ ...context, selectedShot: null });
  api.get.mockResolvedValue({ ...run, detail: { ...run.detail, sources: [] } });
  render(<Harness />); fireEvent.click(await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }));
  await screen.findByText("选择一个镜头开始创作。");
  expect(useStudioStore.getState().pendingRunIntent?.values.prompt).toEqual({ type: "string", value: "原始提示词" });
  api.creationGet.mockResolvedValue(context);
  fireEvent.change(screen.getByRole("combobox", { name: "镜头" }), { target: { value: "shot-a" } });
  await screen.findByRole("button", { name: "生成" });
  await waitFor(() => expect(useStudioStore.getState().values.prompt).toEqual({ type: "string", value: "原始提示词" }));
  expect(useStudioStore.getState().pendingRunIntent).toBeUndefined();
  expect(api.generate).not.toHaveBeenCalled();
});
it("phase4_target_15 Runs boundary and registered typed commands are guarded", async () => {
  for (const file of readdirSync("src/features/runs").filter((file: string) => !file.includes(".test.") && /\.tsx?$/.test(file))) {
    const code = readFileSync(`src/features/runs/${file}`, "utf8"); expect(code).not.toMatch(/services\/(tauriClient|ipc)|@tauri-apps\/api|create\(.*zustand/);
  }
}, 15_000);
it("phase4_target_16 ordinary Runs entry converges with explicit legacy bridges preserved", () => {
  for (const kind of ["ACTIVE_PRODUCTION", "REVIEW_REQUIRED", "AUTO_RESUMABLE"]) {
    const action = overviewAction("p", { kind, priority: 1, reasonCode: "", reason: "", shotId: null, batchId: "b", taskId: null, assetId: null });
    expect(normalRuns(action.route)).toBe(true);
  }
  expect(normalRuns({ kind: "runs", projectId: "p", run: ref })).toBe(true);
  for (const filter of ["tasks", "production", "review"]) expect(normalRuns({ kind: "runs", projectId: "p", filter })).toBe(true);
  expect(normalRuns({ kind: "runs", projectId: "p" })).toBe(true);
  const app = readFileSync("src/app/App.tsx", "utf8"); // Phase10: retain the normal-route proof at its actual composition owner.
    const pages = readFileSync("src/app/NormalProductPages.tsx", "utf8");
    expect(app).toContain("<NormalProductPages project={activeProject} runtime={comfy} route={route} navigate={navigate} onDirtyChange={setShotDraftDirty} />");
    expect(pages).toContain("<RunsPage"); expect(app).toContain('route.section === "advanced-tasks"'); expect(app).toContain("<TaskHistory"); expect(app).not.toContain("<ShotWorkspace");
});

it("m2_retry uses only authoritative original snapshot item ids, never the current draft", async () => {
  const ids = ["item-1", "item-2"];
  api.get.mockResolvedValue({ ...run, availableActions: ["RETRY"], recoverability: { retryItemIds: ids, reviewRequired: 0 } });
  api.retry.mockResolvedValue(run);
  useStudioStore.getState().setValue("prompt", { type: "string", value: "unsubmitted different prompt" });
  const before = useStudioStore.getState().values; const navigate = vi.fn();
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  expect(await screen.findByText("可恢复失败项：2 项")).toBeTruthy();
  expect(screen.getByText(/不会采用当前 Create 中尚未提交的修改/)).toBeTruthy();
  expect(screen.getByText(/仍需再点「启动运行」后才会开始生成/)).toBeTruthy();
  const confirmRetry = vi.spyOn(window, "confirm").mockReturnValue(true);
  fireEvent.click(screen.getByRole("button", { name: "重试原运行的可恢复失败项" }));
  await waitFor(() => expect(api.retry).toHaveBeenCalledTimes(1));
  expect(confirmRetry).toHaveBeenCalled();
  confirmRetry.mockRestore();
  expect(api.retry).toHaveBeenCalledWith("project-a", { ref, selectedItemIds: ids });
  expect(useStudioStore.getState().values).toEqual(before); expect(useStudioStore.getState().pendingRunIntent).toBeUndefined();
  expect(navigate).not.toHaveBeenCalled(); expect(api.generate).not.toHaveBeenCalled(); expect(api.start).not.toHaveBeenCalled(); expect(api.resultReview).not.toHaveBeenCalled();
});
it("m2_mixed failure retains both typed recovery routes and already completed results", async () => {
  api.get.mockResolvedValue({ ...run, status: "PARTIAL", availableActions: ["RETRY", "EDIT_INPUT"], recoverability: { retryItemIds: ["item-1"], reviewRequired: 1 }, progress: { total: 3, succeeded: 1, failed: 2, cancelled: 0 } });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  expect(await screen.findByText(/部分失败项可以按原快照重试/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "重试原运行的可恢复失败项" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "编辑这些输入并创建新运行" })).toBeTruthy();
  expect(screen.getByText(/已完成的结果会保留/)).toBeTruthy(); expect(screen.getByText("视频结果")).toBeTruthy();
  expect(screen.getByText(/执行成功、素材存在、审核通过与镜头选用是四个独立事实/)).toBeTruthy();
  expect(api.retry).not.toHaveBeenCalled(); expect(api.resultReview).not.toHaveBeenCalled();
});
it.each([{ availableActions: [] }, { availableActions: ["RETRY"] }])("m2_empty retry ids never produce a fake retry, even with capability %j", async ({ availableActions }) => {
  api.get.mockResolvedValue({ ...run, availableActions, recoverability: { retryItemIds: [], reviewRequired: 0 }, errorSummary: "RETRY EDIT_INPUT START 自动恢复", detail: { ...run.detail, inputs: [{ ...run.detail!.inputs[0], errorMessage: "RETRY 连接失败" }] } });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  expect(await screen.findByText(/当前没有可自动重试的失败项。原因暂未分类/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "重试原运行的可恢复失败项" })).toBeNull();
  expect(screen.queryByText(/有失败项需要修改输入/)).toBeNull(); expect(screen.queryByRole("button", { name: "启动运行" })).toBeNull();
  expect(screen.getByText("视频结果")).toBeTruthy(); expect(screen.getByText(/已完成的结果会保留/)).toBeTruthy();
});
it("m2_paused start is continue, not retry or automatic start", async () => {
  api.get.mockResolvedValue({ ...run, status: "PAUSED", availableActions: ["START"], recoverability: { retryItemIds: [], reviewRequired: 0 }, progress: { total: 1, succeeded: 0, failed: 0, cancelled: 0 }, errorSummary: null });
  api.start.mockResolvedValue(run);
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  expect(await screen.findByText(/运行已暂停，不代表已完成或失败/)).toBeTruthy();
  expect(api.start).not.toHaveBeenCalled(); expect(screen.queryByRole("button", { name: /重试原运行/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "继续运行" })); await waitFor(() => expect(api.start).toHaveBeenCalledWith("project-a", ref));
  expect(api.retry).not.toHaveBeenCalled(); expect(api.generate).not.toHaveBeenCalled();
});
it.each(["SUCCEEDED", "QUEUED", "RUNNING"] as const)("m2_%s does not force recovery warnings even with stale display-only error text", async status => {
  api.get.mockResolvedValue({ ...run, status, availableActions: [], recoverability: { retryItemIds: [], reviewRequired: 0 } });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  await screen.findByRole("button", { name: "编辑这些输入并创建新运行" });
  expect(screen.queryByRole("status", { name: "运行恢复说明" })).toBeNull(); expect(api.retry).not.toHaveBeenCalled();
});
it.each([false, true])("m2_cancelled retry requires backend capability: %s", async allowed => {
  api.get.mockResolvedValue({ ...run, status: "CANCELLED", availableActions: allowed ? ["RETRY"] : [], recoverability: { retryItemIds: ["item-1"], reviewRequired: 0 } });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  await screen.findByRole("button", { name: "编辑这些输入并创建新运行" });
  expect(Boolean(screen.queryByRole("button", { name: "重试原运行的可恢复失败项" }))).toBe(allowed);
});
it("m2_incomplete input is labelled and does not claim a complete snapshot", async () => {
  api.get.mockResolvedValue({ ...run, detail: { ...run.detail, inputs: [{ ...run.detail!.inputs[0], values: {}, reuseUnavailableReason: "部分历史输入无法安全恢复，将使用生成器默认值重新编辑。" }] } });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  expect(await screen.findByText(/部分历史输入无法安全恢复/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "编辑这些输入并创建新运行" }).hasAttribute("disabled")).toBe(false);
  expect(screen.getByText(/只有再次确认生成后/)).toBeTruthy();
});
it("m2_unavailable exact generator never switches to a recommended alternative", async () => {
  api.generatorsList.mockResolvedValue([{ ...generator, selectionRef: "different-pair" }]); const navigate = vi.fn();
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }));
  expect((await screen.findByRole("alert")).textContent).toContain("生成器当前不可用");
  expect(navigate).not.toHaveBeenCalled(); expect(useStudioStore.getState().pendingRunIntent).toBeUndefined();
  expect(api.generate).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled();
});
it("m2_project switch rejects delayed A reuse completion without writing B's intent", async () => {
  let resolve!: (value: GeneratorOption[]) => void;
  const deferred = new Promise<GeneratorOption[]>(r => { resolve = r; });
  api.generatorsList.mockImplementation((_p, stage) => stage === "video" ? deferred : Promise.resolve([]));
  const navigate = vi.fn(); const view = render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }));
  await waitFor(() => expect(api.generatorsList).toHaveBeenCalled());
  view.rerender(<RunsPage route={{ kind: "runs", projectId: "project-b", run: { source: "task", id: "b" } }} navigate={navigate} />);
  await act(async () => resolve([generator]));
  expect(navigate).not.toHaveBeenCalled(); expect(useStudioStore.getState().pendingRunIntent).toBeUndefined();
  expect(api.retry).not.toHaveBeenCalled(); expect(api.generate).not.toHaveBeenCalled();
});
it("m2_background refresh rereads recovery facts without choosing a recovery or overwriting draft", async () => {
  const navigate = vi.fn(); useStudioStore.getState().setValue("prompt", { type: "string", value: "keep draft" });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }); const before = useStudioStore.getState().values;
  api.get.mockResolvedValue({ ...run, availableActions: ["RETRY"], recoverability: { retryItemIds: ["item-2"], reviewRequired: 0 } });
  invalidateRuns("project-a"); await screen.findByText("可恢复失败项：1 项");
  expect(useStudioStore.getState().values).toEqual(before); expect(useStudioStore.getState().pendingRunIntent).toBeUndefined();
  expect(navigate).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled(); expect(api.generate).not.toHaveBeenCalled(); expect(api.start).not.toHaveBeenCalled();
});

it("ordinary Runs exposes recent coverage and project-scoped existing complete task history",async()=>{
 const navigate=vi.fn();render(<RunsPage route={{kind:"runs",projectId:"project-a"}} navigate={navigate}/>);
 expect(screen.getByRole("heading",{name:"近期运行"})).toBeTruthy();expect(screen.getByText(/当前覆盖最近 50 个任务/)).toBeTruthy();
 fireEvent.click(screen.getByRole("button",{name:"查看完整任务历史"}));expect(navigate).toHaveBeenCalledWith({kind:"project-settings",projectId:"project-a",section:"advanced-tasks"});
});

it("folder batch inputs edit only their linked Shot instead of reopening the whole package", async () => {
  const inputs = ["a", "b"].map(id => ({ ...run.detail!.inputs[0], taskId: `task-${id}`, itemId: `item-${id}`, shotId: `shot-${id}`, shotName: `镜头${id}`, values: { prompt: { type: "string" as const, value: `仅修改${id}` } } }));
  api.get.mockResolvedValue({ ...run, ref: { source: "queue-batch", id: "imported-batch" }, detail: { sources: ["a", "b"].map(id => ({ id: `shot-${id}`, name: `镜头${id}`, stage: "video" })), inputs } });
  const navigate = vi.fn(); render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: { source: "queue-batch", id: "imported-batch" } }} navigate={navigate} />);
  const buttons = await screen.findAllByRole("button", { name: "编辑这些输入并创建新运行" });
  fireEvent.click(buttons[1]);
  await waitFor(() => expect(navigate).toHaveBeenCalledWith({ kind: "create", projectId: "project-a", stage: "video", shotId: "shot-b" }));
  expect(useStudioStore.getState().pendingRunIntent?.values.prompt).toEqual({ type: "string", value: "仅修改b" });
  expect(api.retry).not.toHaveBeenCalled(); expect(api.start).not.toHaveBeenCalled(); expect(api.generate).not.toHaveBeenCalled();
});

it("folder batch retries only the explicitly chosen eligible item and preserves siblings", async () => {
  const batchRef = { source: "queue-batch", id: "imported-batch" } as const;
  api.get.mockResolvedValue({ ...run, ref: batchRef, availableActions: ["RETRY"], recoverability: { retryItemIds: ["item-a", "item-b"], reviewRequired: 0 }, detail: { sources: [], inputs: ["a", "b"].map(id => ({ ...run.detail!.inputs[0], itemId: `item-${id}`, taskId: `task-${id}` })) } });
  api.retry.mockResolvedValue(run);
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: batchRef }} navigate={vi.fn()} />);
  await screen.findAllByRole("button", { name: "编辑这些输入并创建新运行" });
  const articles = document.querySelectorAll<HTMLElement>(".run-input");
  const confirmItem = vi.spyOn(window, "confirm").mockReturnValue(true);
  fireEvent.click(within(articles[1]).getByRole("button", { name: "仅重试此镜头" }));
  await waitFor(() => expect(api.retry).toHaveBeenCalledWith("project-a", { ref: batchRef, selectedItemIds: ["item-b"] }));
  expect(confirmItem).toHaveBeenCalled();
  confirmItem.mockRestore();
  expect(api.retry).toHaveBeenCalledTimes(1); expect(api.start).not.toHaveBeenCalled(); expect(api.generate).not.toHaveBeenCalled();
});

it("per-input current editing keeps current draft authority and never starts the imported batch", async () => {
  const navigate = vi.fn();
  api.get.mockResolvedValue({ ...run, detail: { sources: run.detail!.sources, inputs: [{ ...run.detail!.inputs[0], shotId: "shot-a", shotName: "镜头一" }] } });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "编辑此镜头" }));
  expect(navigate).toHaveBeenCalledWith({ kind: "create", projectId: "project-a", stage: "video", shotId: "shot-a" });
  expect(useStudioStore.getState().pendingRunIntent).toBeUndefined(); expect(api.retry).not.toHaveBeenCalled(); expect(api.start).not.toHaveBeenCalled(); expect(api.generate).not.toHaveBeenCalled();
});

it("explicit unresolved Shot never falls back to another batch input's sole source", async () => {
  api.get.mockResolvedValue({ ...run, detail: { ...run.detail, inputs: [{ ...run.detail!.inputs[0], shotId: null }] } });
  const navigate = vi.fn(); render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }));
  await waitFor(() => expect(navigate).toHaveBeenCalledWith({ kind: "create", projectId: "project-a", stage: "video", shotId: undefined }));
  expect(useStudioStore.getState().pendingRunIntent?.target?.shotId).toBeNull(); expect(api.generate).not.toHaveBeenCalled();
});

it("rejects an input's forged Shot locator rather than binding it across sources", async () => {
  api.get.mockResolvedValue({ ...run, detail: { ...run.detail, inputs: [{ ...run.detail!.inputs[0], shotId: "foreign-shot" }] } });
  const navigate = vi.fn(); render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "编辑这些输入并创建新运行" }));
  await screen.findByRole("alert"); expect(navigate).not.toHaveBeenCalled(); expect(useStudioStore.getState().pendingRunIntent).toBeUndefined(); expect(api.generate).not.toHaveBeenCalled();
});

it("never offers original-snapshot retry for a completed or ineligible sibling", async () => {
  const batchRef = { source: "queue-batch", id: "imported-batch" } as const;
  api.get.mockResolvedValue({ ...run, ref: batchRef, availableActions: ["RETRY"], recoverability: { retryItemIds: ["item-b"], reviewRequired: 0 }, detail: { sources: [], inputs: ["a", "b"].map(id => ({ ...run.detail!.inputs[0], itemId: `item-${id}`, taskId: `task-${id}` })) } });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: batchRef }} navigate={vi.fn()} />);
  await screen.findAllByRole("button", { name: "编辑这些输入并创建新运行" });
  expect(within(document.querySelectorAll<HTMLElement>(".run-input")[0]).queryByRole("button", { name: "仅重试此镜头" })).toBeNull();
  expect(screen.getAllByRole("button", { name: "仅重试此镜头" })).toHaveLength(1); expect(api.retry).not.toHaveBeenCalled();
});

it("editing the second imported input generates one new Shot run and never restarts the original batch", async () => {
  const batchRef = { source: "queue-batch", id: "imported-batch" } as const;
  api.get.mockResolvedValue({ ...run, ref: batchRef, detail: { sources: [{ id: "shot-a", name: "镜头一", stage: "video" }, { id: "shot-b", name: "镜头二", stage: "video" }], inputs: ["a", "b"].map(id => ({ ...run.detail!.inputs[0], itemId: `item-${id}`, taskId: `task-${id}`, shotId: `shot-${id}`, values: { prompt: { type: "string" as const, value: `原输入${id}` } } })) } });
  api.creationGet.mockResolvedValue({ ...context, shots: [...context.shots, { id: "shot-b", name: "镜头二", ordinal: 2 }], selectedShot: { ...context.selectedShot!, summary: { id: "shot-b", name: "镜头二", ordinal: 2 } } });
  api.generate.mockResolvedValue({ accepted: true, runRef: { source: "queue-batch", id: "new-single-shot-run" }, startOutcome: "QUEUED", startIssue: null });
  function Harness() { const [route,setRoute]=useState<AppRoute>({kind:"runs",projectId:"project-a",run:batchRef}); return route.kind==="create"?<CreatePage runtime={{status:"CONNECTED",endpoint:"http://fixture.invalid",devices:[],runtimeGeneration:1}} route={route} navigate={setRoute}/>:route.kind==="runs"?<RunsPage route={route} navigate={setRoute}/>:null; }
  render(<Harness/>);fireEvent.click((await screen.findAllByRole("button",{name:"编辑这些输入并创建新运行"}))[1]);
  await waitFor(() => {
    expect(useStudioStore.getState().pendingRunIntent).toBeUndefined();
    expect(screen.getByRole("textbox", { name: "提示词" }).textContent).toBe("原输入b");
  });
  setPrompt("只重做镜头二的新提示词");
  await waitFor(()=>expect(screen.getByRole("button",{name:"生成"}).hasAttribute("disabled")).toBe(false));fireEvent.click(screen.getByRole("button",{name:"生成"}));
  await waitFor(()=>expect(api.generate).toHaveBeenCalledTimes(1));
  expect(api.generate).toHaveBeenCalledWith(expect.objectContaining({projectId:"project-a",shotId:"shot-b",selectionRef:"exact-pair",values:expect.objectContaining({prompt:{type:"string",value:"只重做镜头二的新提示词"}})}));
  expect(api.start).not.toHaveBeenCalled();expect(api.retry).not.toHaveBeenCalled();expect(api.cancel).not.toHaveBeenCalled();
});

it("a delayed deletion does not navigate away from the next Run in the same project", async () => {
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  try {
    const a = { ...run, ref: { source: "queue-batch" as const, id: "a" }, title: "运行A", status: "SUCCEEDED" as const, availableActions: [] };
    const b = { ...a, ref: { ...a.ref, id: "b" }, title: "运行B" };
    api.list.mockResolvedValue({ items: [a, b], nextCursor: null, coverage: "FINITE" });
    api.get.mockImplementation((_p, ref) => Promise.resolve(ref.id === "a" ? a : b));
    let finish!: () => void;
    api.delete.mockImplementation(() => new Promise<void>(resolve => { finish = resolve; }));
    const navigate = vi.fn();
    const page = render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: a.ref }} navigate={navigate} />);
    fireEvent.click(await screen.findByRole("button", { name: "从列表移除" }));
    await waitFor(() => expect(api.delete).toHaveBeenCalledWith("project-a", a.ref));
    page.rerender(<RunsPage route={{ kind: "runs", projectId: "project-a", run: b.ref }} navigate={navigate} />);
    await screen.findByRole("heading", { name: "运行B" });
    await act(async () => { finish(); });
    expect(navigate).not.toHaveBeenCalled();
  } finally { confirm.mockRestore(); }
});

it("a delayed deletion does not navigate after leaving Runs", async () => {
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  try {
    let finish!: () => void;
    api.delete.mockImplementation(() => new Promise<void>(resolve => { finish = resolve; }));
    api.get.mockResolvedValue({ ...run, status: "SUCCEEDED", availableActions: [] });
    const navigate = vi.fn();
    const page = render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
    fireEvent.click(await screen.findByRole("button", { name: "从列表移除" }));
    await waitFor(() => expect(api.delete).toHaveBeenCalledTimes(1));
    page.unmount();
    await act(async () => { finish(); });
    expect(navigate).not.toHaveBeenCalled();
  } finally { confirm.mockRestore(); }
});

it("a confirmed deletion still navigates to the list when its scope is current", async () => {
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  try {
    api.delete.mockResolvedValue(undefined);
    api.get.mockResolvedValue({ ...run, status: "SUCCEEDED", availableActions: [] });
    const navigate = vi.fn();
    render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
    fireEvent.click(await screen.findByRole("button", { name: "从列表移除" }));
    await waitFor(() => expect(navigate).toHaveBeenCalledWith({ kind: "runs", projectId: "project-a", run: undefined }));
    expect(api.delete).toHaveBeenCalledWith("project-a", ref);
  } finally { confirm.mockRestore(); }
});

it("usage polish restores unsubmitted review comments by project RunRef and asset and clears only a successful submission",async()=>{
 const navigate=vi.fn(),route={kind:"runs" as const,projectId:"project-a",run:ref};const view=render(<RunsPage route={route} navigate={navigate}/>);fireEvent.change(await screen.findByLabelText("审核说明"),{target:{value:"A unsent"}});const b={source:"task" as const,id:"other-run"};api.get.mockResolvedValue({...run,ref:b});view.rerender(<RunsPage route={{...route,run:b}} navigate={navigate}/>);await waitFor(()=>expect((screen.getByLabelText("审核说明") as HTMLInputElement).value).toBe(""));fireEvent.change(screen.getByLabelText("审核说明"),{target:{value:"B unsent"}});api.get.mockResolvedValue(run);view.rerender(<RunsPage route={route} navigate={navigate}/>);await waitFor(()=>expect((screen.getByLabelText("审核说明") as HTMLInputElement).value).toBe("A unsent"));api.resultReview.mockRejectedValueOnce({code:"INVALID_INPUT"});fireEvent.click(screen.getByRole("button",{name:"审核退回"}));await screen.findByRole("alert");expect((screen.getByLabelText("审核说明") as HTMLInputElement).value).toBe("A unsent");api.resultReview.mockResolvedValue(undefined);fireEvent.click(screen.getByRole("button",{name:"审核退回"}));await waitFor(()=>expect((screen.getByLabelText("审核说明") as HTMLInputElement).value).toBe(""));expect(useStudioStore.getState().reviewComments[JSON.stringify(["project-a",b.source,b.id,result.assetId])]).toBe("B unsent");expect(api.generate).not.toHaveBeenCalled();
});

it("retry confirm cancellation does not re-queue failed items", async () => {
  api.get.mockResolvedValue({ ...run, availableActions: ["RETRY"], recoverability: { retryItemIds: ["item-1"], reviewRequired: 0 } });
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  try {
    render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "重试原运行的可恢复失败项" }));
    await waitFor(() => expect(confirm).toHaveBeenCalled());
    expect(api.retry).not.toHaveBeenCalled();
    expect(api.start).not.toHaveBeenCalled();
  } finally { confirm.mockRestore(); }
});

it("disconnect pause explains that continue will not retry the failed item", async () => {
  api.get.mockResolvedValue({
    ...run,
    status: "PAUSED",
    availableActions: ["START", "REVIEW_RECOVERY", "DISCONNECT_PAUSE", "RETRY"],
    recoverability: { retryItemIds: ["item-1"], reviewRequired: 0 },
    progress: { total: 2, succeeded: 0, failed: 1, cancelled: 0 },
    errorSummary: "与 ComfyUI 的连接已断开，批次已暂停。失败的镜头不会被「继续运行」覆盖，请先重试失败项，再启动运行。",
  });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  expect(await screen.findByRole("heading", { name: "连接中断后的暂停" })).toBeTruthy();
  expect(screen.getByText(/失败的镜头不会被「继续运行」覆盖/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "继续运行" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "重试原运行的可恢复失败项" })).toBeTruthy();
  expect(api.start).not.toHaveBeenCalled();
  expect(api.retry).not.toHaveBeenCalled();
});

it("hides a zero failure count on the run list", async () => {
  const succeeded = { ...run, status: "SUCCEEDED" as const, progress: { total: 1, succeeded: 1, failed: 0, cancelled: 0 }, availableActions: [], recoverability: { retryItemIds: [], reviewRequired: 0 } };
  api.list.mockResolvedValue({ items: [succeeded], nextCursor: null, coverage: "FINITE" });
  api.get.mockResolvedValue(succeeded);
  render(<RunsPage route={{ kind: "runs", projectId: "project-a" }} navigate={vi.fn()} />);
  expect(await screen.findByText((_, node) => node?.tagName === "SPAN" && node.textContent === "0 个结果")).toBeTruthy();
  expect(screen.queryByText(/0 项失败/)).toBeNull();
});

it("R54: a list failure does not suppress a selected Run detail read", async () => {
  api.list.mockRejectedValue({ code: "PROJECT_READ_FAILED", message: "列表读取失败" });
  api.get.mockResolvedValue({ ...run, title: "独立运行详情" });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  expect(await screen.findByRole("heading", { name: "独立运行详情" })).toBeTruthy();
  expect(api.resultsGet).toHaveBeenCalledWith("project-a", ref);
});
it("R55: a failed result refresh retains newly observed RUNNING rather than stale READY actions", async () => {
  api.get.mockResolvedValueOnce({ ...run, status: "QUEUED", availableActions: ["START"] });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  expect(await screen.findByRole("button", { name: "启动运行" })).toBeTruthy();
  api.get.mockResolvedValue({ ...run, status: "RUNNING", availableActions: ["CANCEL"] });
  api.resultsGet.mockRejectedValue({ code: "PROJECT_READ_FAILED", message: "结果读取失败" });
  act(() => invalidateRuns("project-a"));
  await waitFor(() => expect(screen.queryByRole("button", { name: "启动运行" })).toBeNull());
  expect(screen.getByRole("button", { name: "取消运行（中断正在生成的任务）" })).toBeTruthy();
  expect(api.start).not.toHaveBeenCalled();
});

it("R56: historical Task retry navigates to the prepared queue without starting it", async () => {
  api.get.mockResolvedValue({ ...run, availableActions: ["RETRY"], recoverability: { retryItemIds: ["failed-item"], reviewRequired: 0 } });
  const queueRef = { source: "queue-batch", id: "prepared-queue" } as const;
  api.retry.mockResolvedValue({ ...run, ref: queueRef, status: "PAUSED", availableActions: ["START"] });
  const navigate = vi.fn();
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "重试原运行的可恢复失败项" }));
  await waitFor(() => expect(navigate).toHaveBeenCalledWith({ kind: "runs", projectId: "project-a", run: queueRef }));
  expect(api.start).not.toHaveBeenCalled();
  confirm.mockRestore();
});
it("R19: legacy production retry explicitly confirms immediate generation", async () => {
  api.get.mockResolvedValue({ ...run, ref: { source: "production-run", id: "legacy" }, availableActions: ["RETRY"], recoverability: { retryItemIds: ["failed-item"], reviewRequired: 0 } });
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: { source: "production-run", id: "legacy" } }} navigate={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重试原运行的可恢复失败项" }));
  expect(confirm).toHaveBeenCalledWith("将按原快照重试失败项并立即启动生成。历史尝试与已完成结果会保留。确定重试并启动？");
  expect(screen.queryByText(/重试只会把失败项重新放入待启动队列/)).toBeNull();
  expect(api.retry).not.toHaveBeenCalled();
  confirm.mockRestore();
});

it("1-click retryAndStart prepares the retry queue and immediately starts it", async () => {
  const queueRef = { source: "queue-batch", id: "prepared-queue" } as const;
  api.get.mockResolvedValue({ ...run, availableActions: ["RETRY"], recoverability: { retryItemIds: ["failed-item"], reviewRequired: 0 } });
  api.retry.mockResolvedValue({ ...run, ref: queueRef, status: "PAUSED", availableActions: ["START"] });
  api.start.mockResolvedValue({ ...run, ref: queueRef, status: "RUNNING", availableActions: ["CANCEL"] });
  const navigate = vi.fn();
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
  try {
    render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={navigate} />);
    fireEvent.click(await screen.findByRole("button", { name: "重试并立即启动" }));
    await waitFor(() => expect(api.start).toHaveBeenCalledWith("project-a", queueRef));
    expect(api.retry).toHaveBeenCalledWith("project-a", { ref, selectedItemIds: ["failed-item"] });
    expect(navigate).toHaveBeenCalledWith({ kind: "runs", projectId: "project-a", run: queueRef });
  } finally {
    confirm.mockRestore();
  }
});

it("U04: single-shot retryInputAndStart explicitly warns when a paused batch has pending siblings", async () => {
  const batchRef = { source: "queue-batch", id: "paused-batch" } as const;
  api.get.mockResolvedValue({
    ...run,
    ref: batchRef,
    status: "PAUSED",
    availableActions: ["START", "RETRY"],
    recoverability: { retryItemIds: ["item-a"], reviewRequired: 0 },
    detail: {
      sources: [],
      inputs: [
        { ...run.detail!.inputs[0], itemId: "item-a", taskId: "task-a", shotName: "镜头A", executionStatus: "DISPATCHED", errorMessage: "超时" },
        { ...run.detail!.inputs[0], itemId: "item-b", taskId: null, shotName: "镜头B", executionStatus: "PENDING", errorMessage: null },
      ],
    },
  });
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  try {
    render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: batchRef }} navigate={vi.fn()} />);
    const btn = await screen.findByRole("button", { name: "重试此镜头并启动批次" });
    fireEvent.click(btn);
    expect(confirm).toHaveBeenCalledWith(expect.stringContaining("其余 1 个未开始的待执行镜头也会按顺序继续生成"));
    expect(api.retry).not.toHaveBeenCalled();
    expect(api.start).not.toHaveBeenCalled();
  } finally {
    confirm.mockRestore();
  }
});

it("approves and selects a single-shot video result via explicit distinct review and select calls, and searches the server range", async () => {
  const b = { ...run, ref: { source: "task" as const, id: "task-b" }, title: "批次B特写", errorSummary: "显存不足" };
  api.list.mockResolvedValue({ items: [run, b], nextCursor: null, coverage: "FINITE" });
  api.resultReview.mockResolvedValue(undefined);
  api.selectResult.mockResolvedValue(undefined);
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "通过并选为「镜头一」结果" }));
  await waitFor(() => expect(api.selectResult).toHaveBeenCalledWith("project-a", "shot-a", "video", "asset-secret"));
  expect(api.resultReview).toHaveBeenCalledWith("project-a", {
    runRef: ref,
    assetId: "asset-secret",
    decision: "APPROVED",
    comment: "",
    expectedRevision: 0,
  });
  fireEvent.change(screen.getByLabelText("筛选运行记录"), { target: { value: "显存不足" } });
  expect(await screen.findByRole("button", { name: /批次B特写/ })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /生成视频/ })).toBeNull();
  expect(api.list).toHaveBeenLastCalledWith("project-a", "all", null);
});

it("offers shot selection only on the results formally linked to a shot in a mixed batch", async () => {
  const batchRef = { source: "queue-batch", id: "mixed" } as const;
  const mixed = { ...run, ref: batchRef, detail: { sources: run.detail!.sources, inputs: [
    { ...run.detail!.inputs[0], shotId: "shot-a" },
    { ...run.detail!.inputs[0], taskId: "unlinked-task", shotId: null },
  ] } };
  const unlinked = { ...result, assetId: "output-unlinked", name: "未绑定产物", sourceShotIds: [] };
  api.list.mockResolvedValue({ items: [mixed], nextCursor: null, coverage: "FINITE" });
  api.get.mockResolvedValue(mixed);
  api.resultsGet.mockResolvedValue([result, unlinked]);
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: batchRef }} navigate={vi.fn()} />);
  const unlinkedCard = within((await screen.findByText(unlinked.name)).closest("article")!);
  expect(unlinkedCard.queryByRole("button", { name: /选为.*结果/ })).toBeNull();
  expect(unlinkedCard.getByRole("button", { name: "审核通过" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "通过并选为「镜头一」结果" })).toBeTruthy();
  expect(api.resultReview).not.toHaveBeenCalled();
  expect(api.selectResult).not.toHaveBeenCalled();
});

it("clears submitted review comment when review succeeds even if selectResult fails", async () => {
  const key = JSON.stringify(["project-a", ref.source, ref.id, result.assetId]);
  api.resultReview.mockRejectedValueOnce({ code: "INTERNAL_ERROR", message: "审核失败" }).mockResolvedValueOnce(undefined);
  api.selectResult.mockRejectedValueOnce({ code: "INVALID_INPUT", message: "选用结果失败" });
  render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
  const input = await screen.findByLabelText("审核说明") as HTMLInputElement;
  fireEvent.change(input, { target: { value: "已提交审核说明" } });
  fireEvent.click(screen.getByRole("button", { name: "通过并选为「镜头一」结果" }));
  await screen.findByRole("alert");
  expect(useStudioStore.getState().reviewComments[key]).toBe("已提交审核说明");
  expect(input.value).toBe("已提交审核说明");

  fireEvent.click(screen.getByRole("button", { name: "通过并选为「镜头一」结果" }));
  await waitFor(() => expect(api.selectResult).toHaveBeenCalledTimes(1));
  await waitFor(() => expect(useStudioStore.getState().reviewComments[key]).toBeUndefined());
  expect(input.value).toBe("");
});

it("reads preferredParent batch pending siblings before confirming retryAndStart on a historical task", async () => {
  const parentBatch = { source: "queue-batch", id: "parent-batch" } as const;
  const taskRun: ProductRun = {
    ...run,
    status: "FAILED",
    preferredParent: parentBatch,
    availableActions: ["RETRY"],
    recoverability: { retryItemIds: ["item-a"], reviewRequired: 0 },
  };
  const batchRun: ProductRun = {
    ...run,
    ref: parentBatch,
    status: "PAUSED",
    preferredParent: null,
    availableActions: ["START", "RETRY"],
    recoverability: { retryItemIds: ["item-a"], reviewRequired: 0 },
    detail: {
      sources: [],
      inputs: [
        { ...run.detail!.inputs[0], itemId: "item-a", taskId: "task-secret", shotName: "镜头A", executionStatus: "DISPATCHED" },
        { ...run.detail!.inputs[0], itemId: "item-b", taskId: null, shotName: "镜头B", executionStatus: "PENDING" },
      ],
    },
  };
  api.list.mockResolvedValue({ items: [taskRun], nextCursor: null, coverage: "FINITE" });
  api.get.mockImplementation(async (_p, target) => (target.source === "queue-batch" ? batchRun : taskRun));
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  try {
    render(<RunsPage route={{ kind: "runs", projectId: "project-a", run: ref }} navigate={vi.fn()} />);
    fireEvent.click(await screen.findByRole("button", { name: "重试并立即启动" }));
    await waitFor(() => expect(confirm).toHaveBeenCalledWith(expect.stringContaining("其余 1 个待执行项")));
    expect(api.get).toHaveBeenCalledWith("project-a", parentBatch);
    expect(api.retry).not.toHaveBeenCalled();
    expect(api.start).not.toHaveBeenCalled();
  } finally {
    confirm.mockRestore();
  }
});
