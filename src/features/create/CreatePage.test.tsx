import { renderHook } from "@testing-library/react";
import { useCreateController } from "./CreateController";
// @vitest-environment jsdom
import { StrictMode, useState } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync, readdirSync } from "node:fs";
import { CreatePage } from "./CreatePage";
import { ReferencePanel } from "./CreateInputs";
import { StoryboardWorkbench } from "./StoryboardWorkbench";
import { RunsPage } from "../runs/RunsPage";
import { useStudioStore } from "../../stores/studioStore";
import type { CreationAccepted, CreationContext, GeneratorOption, ProductRun, CreationAsset } from "../../product/types";
import type { AppRoute } from "../../app/routes/types";
import { normalCreate, mediaValue, modeLabel, draftFor, defaultGenerator } from "./createModel";
import { fromLegacyLocation, toLegacyLocation } from "../../app/routes/legacyAdapter";
import { resolveCreateReadinessAction, focusCreateInput } from "./createReadinessAction";
import { promptText, setPrompt } from "./composerTestUtils";
const api = vi.hoisted(() => ({ get: vi.fn(), workbench: vi.fn(), generatorsList: vi.fn(), createShot: vi.fn(), referencesSet: vi.fn(), selectResult: vi.fn(), readinessGet: vi.fn(), generate: vi.fn(), runGet: vi.fn(), retry: vi.fn(), libraryGet: vi.fn(), bindingSet: vi.fn(), runList: vi.fn(), resultsGet: vi.fn() }));
vi.mock("../../product/client", () => ({ productClient: {storyEntities:{list:vi.fn(async()=>[]),listForShot:vi.fn(async()=>[]),bindShot:vi.fn(async()=>[]),create:vi.fn(),update:vi.fn(),delete:vi.fn(),get:vi.fn()}, creation: { ...api, mediaUrl: (_p: string, _id: string) => "http://fixture.invalid/video" }, run: { get: api.runGet, retry: api.retry, list: api.runList, resultsGet: api.resultsGet,
  page: async (request: import("../../product/types").RunPageRequest) => {
    const page = await api.runList(request.projectId,request.filter,request.cursor);
    return {...page,items:page.items.map((item:ProductRun)=>({...item,resultCount:item.resultsSummary.length,startDisposition:null,integrity:"ok"}))};
  },
  shotStates: async (projectId:string, ids:string[]) => ({projectId,unlocatedActiveCount:0,items:ids.map(shotId=>({
    shotId, runRef:null,taskId:null,state:null,resultRevision:"fixture",title:"",progress:{total:0,succeeded:0,failed:0,cancelled:0}
  }))})
}, library: {get: api.libraryGet, imageGet: vi.fn(async () => [137, 80, 78, 71]), list: vi.fn(async () => ({ items: [], nextCursor: null, coverage: "complete-category", coverageMessage: "" })), tagsList: vi.fn(async () => [])}, project: { generatorBindingSet: api.bindingSet } } }));
const prompt = { type: "textarea", key: "prompt", label: "Prompt", required: true, default: "" } as const;
const negative = { ...prompt, key: "negative_prompt", label: "Negative prompt", required: false };
const params = [{ type: "integer", key: "width", label: "Width", required: true, default: 640, min: 64, max: 1920, step: 8 }, { type: "integer", key: "height", label: "Height", required: true, default: 480 }, { type: "integer", key: "duration_seconds", label: "Duration", required: true, default: 5, min: 1, max: 10 }, { type: "number", key: "cfg", label: "CFG", required: false, default: 1.5 }, { type: "seed", key: "seed", label: "Seed", defaultMode: "random" }] satisfies GeneratorOption["fields"];
function option(ref: string, fields: GeneratorOption["fields"], mediaKind: "image" | "video" = "video"): GeneratorOption { return { selectionRef: ref, name: mediaKind === "image" ? "wfl_krea2_fixture" : "wfl_minimax_h3_fixture", version: "1", mode: ref, mediaKind, availability: true, availabilityReason: null, recommended: true, fields }; }
const image = option("image-opaque", [prompt, negative, ...params.filter(f => f.key !== "duration_seconds")], "image");
const videos = [option("t2v-opaque", [prompt, ...params]), option("i2v-opaque", [prompt, ...params, { type: "image", key: "first_frame", label: "First frame", required: true }]), option("fl-opaque", [prompt, ...params, { type: "image", key: "first_frame", label: "First", required: true }, { type: "image", key: "last_frame", label: "Last", required: true }]), option("ref-opaque", [prompt, ...params, { type: "video", key: "reference_video", label: "Reference video", required: true }])];
const inputs: CreationAsset[] = [{ id: "img1", name: "首帧素材", mediaKind: "image", selected: false }, { id: "img2", name: "尾帧素材", mediaKind: "image", selected: false }, { id: "vid1", name: "参考视频素材", mediaKind: "video", selected: false }];
let candidates: CreationAsset[];
function context(stage: "image" | "video", shotId: string | null = "shot1"): CreationContext {
  const shots = [{ id: "shot1", name: "镜头一", ordinal: 0 }, { id: "shot2", name: "镜头二", ordinal: 1 }];
  const summary = shotId ? shots.find(s => s.id === shotId) ?? { id: shotId, name: "镜头", ordinal: 0 } : null;
  return { projectId: "project", projectName: "Project", stage, shots, selectedShot: summary ? { summary, prompt: `${stage} prompt`, selectionRef: null, values: {}, referenceAssetIds: [], selectedResultId: null, recentRun: null } : null, candidates: [...candidates], mediaInputs: inputs, promptChoices: [{ promptId: "prm-choice", promptVersionId: "prv-choice", name: "我的提示词", text: "chosen prompt", version: 2 }] };
}
function workbenchFrom(stage: "image" | "video" = "video", limit = 60) {
  const base = context(stage, null);
  const all = base.shots.map(s => {
    const ctx = context(stage, s.id);
    return { shot: ctx.selectedShot!, candidates: ctx.candidates };
  }).filter(item => item.shot);
  const truncated = Math.max(0, all.length - limit);
  return { projectId: "project", projectName: "Project", stage, shots: base.shots, items: all.slice(0, limit), truncated };
}
function run(status: ProductRun["status"] = "QUEUED", actions: string[] = []): ProductRun { return { ref: { source: "queue-batch", id: "run" }, projectId: "project", title: "run", status, phase: status, createdAt: "", updatedAt: "", progress: { total: 1, succeeded: status === "SUCCEEDED" ? 1 : 0, failed: status === "FAILED" ? 1 : 0, cancelled: 0 }, recoverability: { retryItemIds: ["old-item"], reviewRequired: 0 }, resultsSummary: [], errorSummary: null, preferredParent: null, availableActions: actions }; }
const navigations = vi.fn(); const dirty = vi.fn();

async function pickImage(label: string, name: string) {
  fireEvent.click(screen.getByLabelText(label));
  const dialog = await screen.findByRole("dialog");
  fireEvent.click(within(dialog).getByRole("option", { name: new RegExp(name) }));
}

const runtime = { status: "CONNECTED", endpoint: "http://fixture.invalid", devices: [], runtimeGeneration: 1 } as const;
function Host({ initialStage = "video", initialShot = "shot1" }: { initialStage?: "image" | "video"; initialShot?: string }) {
  const [route, setRoute] = useState<AppRoute>({ kind: "create", projectId: "project", shotId: initialShot || undefined, stage: initialStage });
  if (route.kind !== "create") return <p>离开创作</p>;
  return <CreatePage runtime={{ ...runtime, devices: [] }} route={route} onDirtyChange={dirty} navigate={next => { navigations(next); setRoute(next); }} />;
}
beforeEach(() => {
  vi.clearAllMocks(); useStudioStore.getState().resetDraft(); candidates = [];
  api.get.mockImplementation((_p: string, shot: string | null, stage: "image" | "video") => Promise.resolve(context(stage, shot)));
  api.workbench.mockImplementation(async (_p: string, stage: "image" | "video" = "video", limit = 60) => workbenchFrom(stage, limit));
  api.generatorsList.mockImplementation((_p: string, stage: string) => Promise.resolve(stage === "image" ? [image] : videos));
  api.readinessGet.mockResolvedValue({ ready: true, issues: [], fieldErrors: [], actions: [] });
  api.generate.mockResolvedValue({ accepted: true, runRef: { source: "queue-batch", id: "run" }, startOutcome: "STARTED", startIssue: null });
  api.runGet.mockResolvedValue(run()); api.retry.mockResolvedValue(run("RUNNING")); api.createShot.mockResolvedValue({ id: "shot1", name: "镜头一", ordinal: 0 });
  api.runList.mockResolvedValue({ items: [], nextCursor: null, coverage: "" }); api.resultsGet.mockResolvedValue([]);
  api.referencesSet.mockResolvedValue(undefined); api.selectResult.mockImplementation(async (_p: string, _s: string, _stage: string, id: string) => { candidates = candidates.map(item => ({ ...item, selected: item.id === id })); });
  HTMLDialogElement.prototype.showModal = function () { this.setAttribute("open", ""); };
  URL.createObjectURL = vi.fn(() => "blob:fixture"); URL.revokeObjectURL = vi.fn();
});
describe("new Shot reference-mode default", () => {
  const firstLast: GeneratorOption = { ...videos[2], mode: "FIRST_LAST", name: "Same display name", recommended: true };
  const reference: GeneratorOption = { ...videos[0], selectionRef: "exact-reference", mode: "REF2VA", name: "Same display name", recommended: false };
  it("defaults an unconfigured Shot to available REF2VA instead of the first recommended mode or recent FIRST_LAST", async () => {
    sessionStorage.setItem("aistudio.create.lastGenerator.v1:project:video", firstLast.selectionRef);
    api.generatorsList.mockResolvedValue([firstLast, reference]);
    render(<Host />); await loaded();
    expect(screen.getByLabelText("选择生成器")).toHaveProperty("value", reference.selectionRef);
    expect(api.generate).not.toHaveBeenCalled();
  });
  it("preserves an existing Shot's exact FIRST_LAST selection and saved inputs", async () => {
    api.generatorsList.mockResolvedValue([firstLast, reference]);
    api.get.mockImplementation((_p: string, id: string | null, stage: "image" | "video") => {
      const view = context(stage, id);
      view.selectedShot = { ...view.selectedShot!, selectionRef: firstLast.selectionRef, values: { first_frame: { type: "image_asset", assetId: "img1" }, last_frame: { type: "image_asset", assetId: "img2" } } };
      return Promise.resolve(view);
    });
    render(<Host />); await loaded();
    expect(screen.getByLabelText("选择生成器")).toHaveProperty("value", firstLast.selectionRef);
    expect(useStudioStore.getState().values.first_frame).toEqual({ type: "image_asset", assetId: "img1" });
    expect(useStudioStore.getState().values.last_frame).toEqual({ type: "image_asset", assetId: "img2" });
    expect(useStudioStore.getState().values.reference_images).toBeUndefined();
    expect(api.generate).not.toHaveBeenCalled();
  });
  it("does not select an unavailable reference generator", async () => {
    api.generatorsList.mockResolvedValue([firstLast, { ...reference, availability: false }]);
    render(<Host />); await loaded();
    expect(screen.getByLabelText("选择生成器")).toHaveProperty("value", firstLast.selectionRef);
  });
  it("does not replace a missing existing generator with the new default", async () => {
    api.generatorsList.mockResolvedValue([reference]);
    api.get.mockImplementation((_p: string, id: string | null, stage: "image" | "video") => {
      const view = context(stage, id); view.selectedShot = { ...view.selectedShot!, selectionRef: "missing-existing-pair" }; return Promise.resolve(view);
    });
    render(<Host />); await loaded();
    expect(screen.getByLabelText("选择生成器")).toHaveProperty("value", "");
    expect(await screen.findByText("原生成器当前不可用，请明确选择其他生成器；未自动替换。")).toBeTruthy();
    expect(api.generate).not.toHaveBeenCalled();
  });
  it("uses formal mode instead of names and retains the exact selected object", () => {
    const renamed = { ...reference, name: "Unrelated display name" };
    expect(defaultGenerator([{ ...firstLast, name: "全能参考" }, renamed])).toBe(renamed);
    expect(defaultGenerator([firstLast, { ...renamed, availability: false }])).toBe(firstLast);
    expect(defaultGenerator([])).toBeUndefined();
    expect(defaultGenerator([{ ...renamed, availability: false }])).toBeUndefined();
  });
  it("prefers a recommended available reference variant without changing image-stage defaults", () => {
    const preferred = { ...reference, selectionRef: "another-exact-reference", recommended: true };
    expect(defaultGenerator([reference, preferred])).toBe(preferred);
    expect(defaultGenerator([image])).toBe(image);
    expect(defaultGenerator([firstLast], firstLast.selectionRef)).toBe(firstLast);
  });
});

describe("H3 native resolution presets", () => {
  const native = [{ id: "mp-0_98-16x9", label: "0.98MP · 1344×768", width: 1344, height: 768 }, { id: "mp-0_98-9x16", label: "0.98MP · 768×1344", width: 768, height: 1344 }];
  it("uses backend evidence rather than a generator name and updates both dimensions atomically", async () => {
    api.generatorsList.mockResolvedValue([{ ...videos[0], name: "Renamed generator", resolutionPresets: native }]);
    render(<Host initialStage="video" />); await loaded();
    expect(screen.queryByLabelText("宽度")).toBeNull();
    expect(screen.queryByLabelText("高度")).toBeNull();
    for (const field of ["width", "height"]) {
      focusCreateInput(field);
      expect(document.activeElement).toBe(screen.getByLabelText("视频分辨率"));
    }
    expect(useStudioStore.getState().values.width).toEqual({ type: "integer", value: 1344 });
    // Aspect control switches ratio; resolution control lists megapixel options within the current aspect.
    fireEvent.change(screen.getByLabelText("画面比例"), { target: { value: "9:16" } });
    expect(useStudioStore.getState().values.width).toEqual({ type: "integer", value: 768 });
    expect(useStudioStore.getState().values.height).toEqual({ type: "integer", value: 1344 });
    expect(useStudioStore.getState().values.prompt).toEqual({ type: "string", value: "video prompt" });
    expect(api.generate).not.toHaveBeenCalled();
    expect(screen.getAllByRole("option").some(o => o.textContent?.includes("2K"))).toBe(false);
  });
  it("does not silently rewrite reused dimensions or unrelated generator forms", async () => {
    const prior = { width: { type: "integer", value: 360 }, height: { type: "integer", value: 640 } } as const;
    const draft = draftFor({ ...videos[0], resolutionPresets: native }, null, prior);
    expect(draft.width).toEqual(prior.width); expect(draft.height).toEqual(prior.height);
    render(<Host initialStage="video" />); await loaded();
    expect(screen.queryByLabelText("视频分辨率")).toBeNull();
    expect(screen.getByLabelText("宽度")).toBeTruthy();
  });
  it("R29: a historical snapshot missing parameters uses the generator defaults, not a blank form", () => {
    const prior = { prompt: { type: "string", value: "历史提示" } } as const;
    const draft = draftFor(videos[0], null, prior);
    expect(draft.prompt).toEqual(prior.prompt);
    expect(draft.duration_seconds).toEqual({ type: "integer", value: 5 });
    expect(draft.seed).toEqual({ type: "seed_random" });
    expect(draft.width).toEqual({ type: "integer", value: 640 });
    expect(draft.height).toEqual({ type: "integer", value: 480 });
    expect(draftFor(videos[0], null, { ...prior, duration_seconds: { type: "integer", value: 8 } }).duration_seconds).toEqual({ type: "integer", value: 8 });
  });
});
describe("M1-1 readiness actions", () => {
  const blocked = (action: string, field?: string) => ({ ready: false, issues: [{ code: "RUNTIME_BLOCKED", message: "private backend detail", details: { action, field, retryable: false, technicalDetails: "private path" } }], fieldErrors: [], actions: [action] });
  async function show(action: string, field?: string) {
    api.readinessGet.mockResolvedValue(blocked(action, field));
    render(<Host />); await loaded();
  }
  it("focuses the generator without changing selection", async () => {
    await show("SELECT_GENERATOR");
    fireEvent.click(await screen.findByRole("button", { name: "重新选择生成器" }));
    expect(document.activeElement).toBe(screen.getByLabelText("选择生成器"));
    expect((screen.getByLabelText("选择生成器") as HTMLSelectElement).value).toBe("t2v-opaque");
    expect(api.generate).not.toHaveBeenCalled(); expect(navigations).not.toHaveBeenCalled();
  });
  it.each([undefined, "future_field"])("falls back to the actual input region for field %s", async field => {
    await show("EDIT_INPUT", field);
    fireEvent.click(await screen.findByRole("button", { name: field ? "修改此输入" : "检查输入" }));
    expect(document.activeElement).toBe(screen.getByRole("main", { name: "创作输入" }));
    expect(api.generate).not.toHaveBeenCalled();
    expect(screen.queryByText("private backend detail")).toBeNull(); expect(screen.queryByText("private path")).toBeNull();
  });
  it("rechecks with a read-only key without navigation or generation", async () => {
    await show("TRY_LATER");
    const button = await screen.findByRole("button", { name: "重新检查" });
    const before = api.readinessGet.mock.calls.length;
    api.readinessGet.mockResolvedValue({ ready: true, issues: [], fieldErrors: [], actions: [] });
    fireEvent.click(button);
    await screen.findByText("可以入队生成");
    expect(api.readinessGet.mock.calls.length).toBe(before + 1);
    expect(api.readinessGet).toHaveBeenLastCalledWith(expect.objectContaining({ submissionIdempotencyKey: "readiness-only", projectId: "project" }));
    expect(api.generate).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled(); expect(navigations).not.toHaveBeenCalled();
  });
  it("does not guess unknown actions or binding/run destinations", async () => {
    await show("FUTURE_ACTION");
    expect(await screen.findByText("无法自动定位，请根据提示检查当前输入或运行环境。")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "检查运行环境" })).toBeNull();
    expect(api.generate).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled(); expect(navigations).not.toHaveBeenCalled();
    expect(resolveCreateReadinessAction({ action: "OPEN_RUN", retryable: false }).kind).toBe("none");
    expect(resolveCreateReadinessAction({ action: "REVIEW_CURRENT_BINDING", retryable: false }).kind).toBe("none");
  });
  it("uses the existing project-list destination", async () => {
    await show("OPEN_PROJECTS");
    fireEvent.click(await screen.findByRole("button", { name: "返回项目列表" }));
    expect(navigations).toHaveBeenLastCalledWith({ kind: "project-list" }); expect(api.generate).not.toHaveBeenCalled();
  });
  it("preserves draft, exact generator, RunRef and accepted state across Settings return", async () => {
    const route = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
    const navigate = vi.fn();
    api.generate.mockResolvedValue({ accepted: true, runRef: { source: "queue-batch", id: "run" }, startOutcome: "FAILED_TO_START", startIssue: null });
    const view = render(<CreatePage runtime={{ ...runtime, devices: [] }} route={route} navigate={navigate} />); await loaded();
    fireEvent.change(screen.getByLabelText("选择生成器"), { target: { value: "fl-opaque" } });
    setPrompt("Settings return draft");
    await pickImage("首帧", "首帧素材");
    await pickImage("尾帧", "尾帧素材");
    fireEvent.change(screen.getByLabelText("宽度"), { target: { value: "1280" } });
    await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    await screen.findByText("已保存运行，启动失败");
    // Preserve accepted independently of dirty; editing removes accepted by existing contract.
    useStudioStore.getState().setValue("width", { type: "integer", value: 1280 });
    api.readinessGet.mockResolvedValue(blocked("OPEN_RUNTIME_SETTINGS"));
    fireEvent.click(await screen.findByRole("button", { name: "检查运行环境" }));
    expect(navigate).toHaveBeenLastCalledWith({ kind: "system-settings", section: "general", returnTo: route });
    const draft = useStudioStore.getState().values;
    view.unmount();
    expect(useStudioStore.getState().draftDirty).toBe(true);
    expect(useStudioStore.getState().creationLabReturn?.accepted?.startOutcome).toBe("FAILED_TO_START");
    render(<CreatePage runtime={{ ...runtime, devices: [] }} route={route} navigate={navigate} />); await loaded();
    expect(useStudioStore.getState().values).toEqual(draft);
    expect(useStudioStore.getState().draftDirty).toBe(true);
    expect((screen.getByLabelText("选择生成器") as HTMLSelectElement).value).toBe("fl-opaque");
    expect(promptText()).toBe("Settings return draft");
    await screen.findByText("已保存运行，启动失败");
    fireEvent.click(screen.getByRole("button", { name: "查看运行详情" }));
    expect(navigate).toHaveBeenLastCalledWith({ kind: "runs", projectId: "project", run: { source: "queue-batch", id: "run" } });
    expect(api.generate).toHaveBeenCalledTimes(1);
  });
  it.each(["resolve", "reject"])("ignores a manual recheck %s after switching project", async outcome => {
    let resolve!: (value: unknown) => void; let reject!: (error: unknown) => void;
    const a = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
    api.readinessGet.mockResolvedValue(blocked("TRY_LATER"));
    const view = render(<CreatePage runtime={{ ...runtime, devices: [] }} route={a} navigate={navigations} />); await loaded();
    const button = await screen.findByRole("button", { name: "重新检查" });
    api.readinessGet.mockImplementationOnce(() => new Promise((yes, no) => { resolve = yes; reject = no; }));
    fireEvent.click(button);
    api.readinessGet.mockResolvedValue({ ready: true, issues: [], fieldErrors: [], actions: [] });
    view.rerender(<CreatePage runtime={{ ...runtime, devices: [] }} route={{ ...a, projectId: "other" }} navigate={navigations} />);
    await loaded(); await screen.findByText("可以入队生成");
    setPrompt("B draft");
    await act(async () => { if (outcome === "resolve") resolve(blocked("OPEN_RUNTIME_SETTINGS")); else reject({ code: "ASSET_UNAVAILABLE" }); });
    expect(screen.queryByRole("button", { name: "检查运行环境" })).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(useStudioStore.getState().values.prompt).toEqual({ type: "string", value: "B draft" });
    expect(api.generate).not.toHaveBeenCalled();
  });
});
afterEach(() => { cleanup(); sessionStorage.clear(); });
const loaded = () => screen.findByLabelText("选择生成器");
const readyToGenerate = async () => {
  await screen.findByText("可以入队生成");
  await waitFor(() => expect(screen.getByRole("button", { name: "生成" }).hasAttribute("disabled")).toBe(false));
};
describe("Target11 controller", () => {
  it("preserves the video draft through historical image access without exposing new image generation", async () => {
    const video = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
    const view = render(<CreatePage route={video} runtime={{ ...runtime, devices: [] }} navigate={navigations} onDirtyChange={dirty} />); await loaded();
    setPrompt("video edit");
    view.rerender(<CreatePage route={{ ...video, stage: "image" }} navigate={navigations} />);
    await screen.findByRole("heading", { name: "历史图片" });
    expect(screen.queryByLabelText("选择生成器")).toBeNull();
    expect(screen.queryByRole("button", { name: "生成" })).toBeNull();
    expect(screen.queryByRole("button", { name: "新建镜头" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "视频创作" }));
    expect(navigations).toHaveBeenLastCalledWith({ ...video, surface: undefined });
    view.rerender(<CreatePage route={video} runtime={{ ...runtime, devices: [] }} navigate={navigations} onDirtyChange={dirty} />); await loaded();
    await waitFor(() => expect(promptText()).toBe("video edit"));
    expect(navigations.mock.calls.every(([r]) => r.kind === "create" && r.shotId === "shot1")).toBe(true); expect(dirty).toHaveBeenCalledWith(true);
    fireEvent.change(screen.getByLabelText("镜头"), { target: { value: "shot2" } }); await loaded(); expect(navigations).toHaveBeenLastCalledWith(expect.objectContaining({ shotId: "shot2", kind: "create" }));
  });
  it("has one empty-project primary CTA and navigates newly created Shot", async () => {
    api.get.mockResolvedValueOnce({ ...context("video", null), shots: [] }); render(<Host initialShot="" />);
    fireEvent.click(await screen.findByRole("button", { name: "创建第一个镜头" }));
    await waitFor(() => expect(navigations).toHaveBeenCalledWith(expect.objectContaining({ kind: "create", shotId: "shot1" })));
  });
});
describe("Target12 media", () => {
  it("retains Library intent across StrictMode and consumes only a compatible draft slot", async () => {
    useStudioStore.getState().setPendingAssetIntent({ projectId: "project", assetId: "vid1", assetType: "video" });
    render(<StrictMode><Host initialStage="video" /></StrictMode>); await loaded();
    expect(useStudioStore.getState().pendingAssetIntent?.assetId).toBe("vid1");
    fireEvent.change(screen.getByLabelText("选择生成器"), { target: { value: "ref-opaque" } });
    await waitFor(() => expect(useStudioStore.getState().values.reference_video).toEqual({ type: "video_asset", assetId: "vid1" }));
    expect(useStudioStore.getState().pendingAssetIntent).toBeUndefined(); expect(api.referencesSet).not.toHaveBeenCalled();
  });
  it("maps first/last by schema identity and video as draft-only input", async () => {
    render(<Host initialStage="video" />); await loaded();
    fireEvent.change(screen.getByLabelText("选择生成器"), { target: { value: "fl-opaque" } });
    await pickImage("首帧", "尾帧素材"); await pickImage("尾帧", "首帧素材");
    expect(useStudioStore.getState().values.first_frame).toEqual({ type: "image_asset", assetId: "img2" }); expect(useStudioStore.getState().values.last_frame).toEqual({ type: "image_asset", assetId: "img1" });
    fireEvent.change(screen.getByLabelText("选择生成器"), { target: { value: "ref-opaque" } }); fireEvent.change(screen.getByLabelText("参考视频"), { target: { value: "vid1" } });
    expect(within(screen.getByLabelText("参考视频")).queryByText("首帧素材")).toBeNull();
    await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    await waitFor(() => expect(api.generate).toHaveBeenCalled()); expect(api.generate.mock.calls[0][0].values.reference_video).toEqual({ type: "video_asset", assetId: "vid1" }); expect(api.referencesSet).not.toHaveBeenCalled();
    expect(mediaValue({ type: "videos", key: "references", label: "Videos", required: true, minItems: 1, maxItems: 3 }, ["v2", "v1"])).toEqual({ type: "video_assets", assetIds: ["v2", "v1"] });
  });
  it("persistent references use only image choices and keep backend scope checks", async () => {
    render(<Host />); await loaded(); fireEvent.click(screen.getByText("镜头长期参考图"));
    fireEvent.click(screen.getByRole("checkbox", { name: "首帧素材" })); fireEvent.click(screen.getByRole("button", { name: "保存长期参考图" }));
    await waitFor(() => expect(api.referencesSet).toHaveBeenCalledWith("project", "shot1", "video", ["img1"]));
    expect(screen.queryByRole("checkbox", { name: "参考视频素材" })).toBeNull();
  });
});
describe("Target13 inputs", () => {
  it("edits prompts, uses inline library, and presents friendly schema controls", async () => {
    render(<Host />); await loaded(); expect(screen.queryByLabelText("负向提示词")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "选择提示词" })); fireEvent.click(screen.getByRole("button", { name: "我的提示词 · 版本 2" }));
    expect(promptText()).toBe("chosen prompt");
    expect(screen.queryByText(/wfl_/)).toBeNull(); expect(api.bindingSet).not.toHaveBeenCalled();
    fireEvent.change(screen.getByLabelText("宽度"), { target: { value: "1280" } }); expect(useStudioStore.getState().values.width).toEqual({ type: "integer", value: 1280 });
    expect(screen.queryByRole("button", { name: "图片" })).toBeNull();
    expect(screen.getByLabelText("时长（秒）").getAttribute("max")).toBe("10"); expect(videos.map(modeLabel)).toEqual(["文生视频", "图生视频", "首尾帧", "参考视频"]);
  });
});
describe("Target14 run", () => {
  it("retains the committed RunRef when runtime evidence changes while the generation receipt is in flight", async () => {
    let acknowledge!: (value: CreationAccepted) => void;
    api.generate.mockImplementationOnce(() => new Promise<CreationAccepted>(resolve => { acknowledge = resolve; }));
    api.runGet.mockResolvedValue(run("RUNNING"));
    const route = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
    const view = render(<CreatePage route={route} runtime={{ ...runtime, devices: [] }} navigate={navigations} />);
    await loaded(); setPrompt("keep the current draft"); await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    await waitFor(() => expect(api.generate).toHaveBeenCalledTimes(1));
    view.rerender(<CreatePage route={route} runtime={{ ...runtime, devices: [], runtimeGeneration: 2 }} navigate={navigations} />);
    await act(async () => acknowledge({ accepted: true, runRef: { source: "queue-batch", id: "run" }, startOutcome: "STARTED", startIssue: null }));
    await waitFor(() => expect(api.runGet).toHaveBeenCalledWith("project", { source: "queue-batch", id: "run" }));
    expect(promptText()).toBe("keep the current draft");
    expect(useStudioStore.getState().draftDirty).toBe(true);
    expect(screen.getByRole("button", { name: "查看运行详情" })).toBeTruthy();
    expect(api.generate).toHaveBeenCalledTimes(1);
  });
  it("shows the running task in the empty video preview instead of waiting for generation", async () => {
    api.runGet.mockResolvedValue(run("RUNNING"));
    render(<Host />); await loaded(); await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    await waitFor(() => expect(api.runGet).toHaveBeenCalled());
    const preview = within(screen.getByRole("region", { name: "视频预览" }));
    expect(await preview.findByText("生成中")).toBeTruthy();
    expect(preview.queryByText("等待生成")).toBeNull();
    expect(preview.queryByRole("progressbar")).toBeNull();
    expect(api.generate).toHaveBeenCalledTimes(1);
    expect(api.retry).not.toHaveBeenCalled(); expect(api.selectResult).not.toHaveBeenCalled();
  });
  it.each([
    ["QUEUED", "排队中"], ["RUNNING", "生成中"], ["PAUSED", "暂停"],
    ["FAILED", "失败"], ["SUCCEEDED", "已完成"], ["PARTIAL", "部分完成"], ["CANCELLED", "已取消"],
  ] as const)("projects the actual %s run into the preview without submitting or inventing progress", async (status, label) => {
    api.get.mockImplementation((_p, shot, stage) => {
      const next = context(stage, shot);
      if (next.selectedShot) next.selectedShot.recentRun = { source: "queue-batch", id: "run" };
      return Promise.resolve(next);
    });
    api.runGet.mockResolvedValue(run(status));
    render(<Host />); await loaded();
    const preview = within(screen.getByRole("region", { name: "视频预览" }));
    expect(await preview.findByText(label)).toBeTruthy();
    expect(preview.queryByText("等待生成")).toBeNull();
    expect(preview.queryByRole("progressbar")).toBeNull();
    expect(api.generate).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled(); expect(api.selectResult).not.toHaveBeenCalled();
  });
  it("does not infer GPU execution from a receipt while the authoritative run read is pending", async () => {
    api.runGet.mockImplementationOnce(() => new Promise<ProductRun>(() => {}));
    render(<Host />); await loaded(); await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    const preview = within(screen.getByRole("region", { name: "视频预览" }));
    expect(await preview.findByText("已提交，正在读取运行状态")).toBeTruthy();
    expect(preview.queryByText("生成中")).toBeNull(); expect(preview.queryByText("已完成")).toBeNull();
    expect(api.generate).toHaveBeenCalledTimes(1);
  });
  it("shows a persisted RunRef as loading rather than idle before its first read resolves", async () => {
    api.get.mockImplementation((_p, shot, stage) => {
      const next = context(stage, shot);
      if (next.selectedShot) next.selectedShot.recentRun = { source: "queue-batch", id: "run" };
      return Promise.resolve(next);
    });
    api.runGet.mockImplementationOnce(() => new Promise<ProductRun>(() => {}));
    render(<Host />); await loaded();
    const preview = within(screen.getByRole("region", { name: "视频预览" }));
    expect(await preview.findByText("正在读取运行状态")).toBeTruthy();
    expect(preview.queryByText("等待生成")).toBeNull(); expect(preview.queryByText("生成中")).toBeNull();
    expect(api.generate).not.toHaveBeenCalled();
  });
  it("updates the running preview to a completed candidate through the existing poll without selecting it", async () => {
    api.runGet.mockResolvedValueOnce(run("RUNNING")).mockImplementationOnce(async () => {
      candidates = [{ id: "new-video", name: "新生成视频", mediaKind: "video", selected: false }];
      return run("SUCCEEDED");
    });
    render(<Host />); await loaded(); await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    const preview = within(screen.getByRole("region", { name: "视频预览" }));
    expect(await preview.findByText("生成中")).toBeTruthy();
    expect(await preview.findByText("新生成视频", {}, { timeout: 3000 })).toBeTruthy();
    expect(preview.getByText("候选预览")).toBeTruthy();
    expect(preview.getByRole("status", { name: "视频生成状态" }).textContent).toBe("已完成");
    expect(api.generate).toHaveBeenCalledTimes(1); expect(api.selectResult).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled();
  });
  it("still rejects stale runtime evidence before the formal generation submission", async () => {
    let finish!: (value: { ready: true; issues: []; fieldErrors: []; actions: [] }) => void;
    const route = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
    const view = render(<CreatePage route={route} runtime={{ ...runtime, devices: [] }} navigate={navigations} />);
    await loaded(); await readyToGenerate();
    api.readinessGet.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    view.rerender(<CreatePage route={route} runtime={{ ...runtime, devices: [], runtimeGeneration: 2 }} navigate={navigations} />);
    await act(async () => finish({ ready: true, issues: [], fieldErrors: [], actions: [] }));
    expect(api.generate).not.toHaveBeenCalled(); expect(api.runGet).not.toHaveBeenCalled();
  });
  it("keeps an existing selected video visible while a newer run is generating", async () => {
    candidates = [{ id: "older", name: "原选用视频", mediaKind: "video", selected: true }];
    api.runGet.mockResolvedValue(run("RUNNING"));
    render(<Host />); await loaded(); await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    const preview = within(screen.getByRole("region", { name: "视频预览" }));
    expect(await preview.findByText("生成中")).toBeTruthy();
    expect(preview.getByText("已选用结果")).toBeTruthy();
    expect(preview.getByText("原选用视频")).toBeTruthy();
    expect(preview.getByRole("button", { name: "选用此结果" }).hasAttribute("disabled")).toBe(true);
    expect(api.selectResult).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled();
  });
  it.each(["shot", "project"] as const)("ignores an old run read after switching %s", async change => {
    let finish!: (value: ProductRun) => void;
    api.runGet.mockImplementationOnce(() => new Promise<ProductRun>(resolve => { finish = resolve; }));
    api.get.mockImplementation((projectId, shot, stage) => {
      const next = { ...context(stage, shot), projectId };
      if (next.selectedShot && projectId === "project" && shot === "shot1") next.selectedShot.recentRun = { source: "queue-batch", id: "run" };
      return Promise.resolve(next);
    });
    const route = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
    const view = render(<CreatePage route={route} runtime={{ ...runtime, devices: [] }} navigate={navigations} />);
    await loaded(); await waitFor(() => expect(api.runGet).toHaveBeenCalledTimes(1));
    const nextRoute = { ...route, projectId: change === "project" ? "other" : "project", shotId: change === "shot" ? "shot2" : "shot1" };
    view.rerender(<CreatePage route={nextRoute} runtime={{ ...runtime, devices: [] }} navigate={navigations} />); await loaded();
    await act(async () => finish(run("RUNNING")));
    const preview = within(screen.getByRole("region", { name: "视频预览" }));
    expect(preview.getByText("等待生成")).toBeTruthy(); expect(preview.queryByText("生成中")).toBeNull();
    expect(api.generate).not.toHaveBeenCalled(); expect(api.retry).not.toHaveBeenCalled();
  });
  it("does not apply an accepted receipt to a different project", async () => {
    let acknowledge!: (value: CreationAccepted) => void;
    api.generate.mockImplementationOnce(() => new Promise<CreationAccepted>(resolve => { acknowledge = resolve; }));
    api.get.mockImplementation((projectId, shot, stage) => Promise.resolve({ ...context(stage, shot), projectId }));
    const route = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
    const view = render(<CreatePage route={route} runtime={{ ...runtime, devices: [] }} navigate={navigations} />);
    await loaded(); await readyToGenerate(); fireEvent.click(screen.getByRole("button", { name: "生成" }));
    await waitFor(() => expect(api.generate).toHaveBeenCalledTimes(1));
    view.rerender(<CreatePage route={{ ...route, projectId: "other" }} runtime={{ ...runtime, devices: [] }} navigate={navigations} />); await loaded();
    await act(async () => acknowledge({ accepted: true, runRef: { source: "queue-batch", id: "old-run" }, startOutcome: "STARTED", startIssue: null }));
    expect(api.runGet).not.toHaveBeenCalled();
    expect(within(screen.getByRole("region", { name: "视频预览" })).getByText("等待生成")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "查看运行详情" })).toBeNull();
  });
  it("preserves failed-start RunRef and accepted is not success", async () => {
    api.generate.mockResolvedValue({ accepted: true, runRef: { source: "queue-batch", id: "run" }, startOutcome: "FAILED_TO_START", startIssue: { code: "RUNTIME_BLOCKED" } });
    render(<Host />); await loaded(); await readyToGenerate(); fireEvent.click(screen.getByRole("button", { name: "生成" }));
    expect(await screen.findByText("已保存运行，启动失败")).toBeTruthy(); expect(screen.queryByText("已完成")).toBeNull();
    expect(await within(screen.getByRole("region", { name: "本次运行" })).findByText("排队中")).toBeTruthy(); fireEvent.click(screen.getByRole("button", { name: "查看运行详情" }));
    expect(navigations).toHaveBeenLastCalledWith({ kind: "runs", projectId: "project", run: { source: "queue-batch", id: "run" } });
  });
  it("field errors focus input, and retry only uses ProductRun actions/snapshot locator", async () => {
    api.readinessGet.mockResolvedValue({ ready: false, issues: [{ code: "INPUT_OUT_OF_RANGE", message: "secret", details: { field: "width", action: "EDIT_INPUT", retryable: false } }], fieldErrors: [], actions: ["EDIT_INPUT"] });
    render(<Host />); await loaded();
    fireEvent.click(await screen.findByRole("button", { name: "修改此输入" })); expect(document.activeElement).toBe(screen.getByLabelText("宽度")); expect(api.generate).not.toHaveBeenCalled(); expect(screen.queryByText("secret")).toBeNull();
  });
  it("shows retry only when allowed, preserving the old run locator", async () => {
    api.runGet.mockResolvedValue(run("FAILED", ["RETRY"])); render(<Host />); await loaded(); await readyToGenerate(); fireEvent.click(screen.getByRole("button", { name: "生成" }));
    fireEvent.click(await screen.findByRole("button", { name: "重试失败项（原输入）" })); await waitFor(() => expect(api.retry).toHaveBeenCalledWith("project", { ref: { source: "queue-batch", id: "run" }, selectedItemIds: ["old-item"] }));
  });
});
describe("Target15 candidates", () => {
  it("displays only stage candidates; selection keeps other candidates and separate review", async () => {
    candidates = [{ id: "c1", name: "候选一", mediaKind: "image", selected: false }, { id: "c2", name: "候选二", mediaKind: "image", selected: false }, { id: "old-video", name: "不属于当前阶段", mediaKind: "video", selected: false }];
    render(<Host initialStage="image" />); await screen.findByRole("heading", { name: "历史图片" }); expect(screen.queryByText("不属于当前阶段")).toBeNull(); fireEvent.click(screen.getAllByRole("button", { name: "选用此结果" })[1]);
    await waitFor(() => expect(api.selectResult).toHaveBeenCalledWith("project", "shot1", "image", "c2")); expect(await screen.findByText("已选用")).toBeTruthy(); expect(screen.getAllByText("候选一").length).toBeGreaterThan(0); expect(screen.getByText(/选用不等于审核/)).toBeTruthy();
  });
});
describe("Target16 architecture", () => {
  it("converges normal entry and preserves explicit advanced paths without a new owner", async () => {
    expect(normalCreate({ kind: "create", projectId: "p", stage: "image" })).toBe(true);
    expect(normalCreate({ kind: "create", projectId: "p", stage: "video", surface: "batch" })).toBe(false);
    expect(normalCreate({ kind: "create", projectId: "p", stage: "video" })).toBe(true);
    const app = readFileSync("src/app/App.tsx", "utf8"); // Phase10: retain the normal-route proof at its actual composition owner.
    const pages = readFileSync("src/app/NormalProductPages.tsx", "utf8");
    expect(app).toContain("<NormalProductPages project={activeProject} runtime={comfy} route={route} navigate={navigate} onDirtyChange={setShotDraftDirty} />");
    expect(pages).toContain('route.kind === "create"');
    expect(pages).toContain('runtime={runtime}');
    for (const path of readdirSync("src/features/create").filter((path: string) => /\.(tsx?|css)$/.test(path) && !path.includes("test"))) {
      const source = readFileSync(`src/features/create/${path}`, "utf8"); expect(source).not.toMatch(/tauriClient|@tauri-apps|services\/ipc|create\s*\(.*=>/); expect(source).not.toMatch(/<ShotWorkspace|<GenerationStudio|<DirectGenerationEntry/);
    }
    render(<Host />); await loaded(); fireEvent.click(screen.getByText("高级")); fireEvent.click(screen.getByRole("button", { name: "批量镜头 / 外部素材绑定" })); expect(navigations).toHaveBeenLastCalledWith(expect.objectContaining({ kind: "runs", filter: "production" }));
  }, 15000);
});
it("phase6_target4 generator settings and legacy deep links preserve Create draft without workflow import", async () => {
  const route = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
  const navigate = vi.fn();
  const view = render(<CreatePage runtime={{ ...runtime, devices: [] }} route={route} navigate={navigate} />); await loaded();
  setPrompt("Lab return draft");
  expect(screen.queryByRole("button", { name: "工作流 / Benchmark" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "项目生成器设置" }));
  expect(navigate).toHaveBeenCalledWith({ kind: "project-settings", projectId: route.projectId, section: "generators" });
  view.unmount();
  expect(useStudioStore.getState().values.prompt).toEqual({ type: "string", value: "Lab return draft" });
  render(<CreatePage runtime={{ ...runtime, devices: [] }} route={route} navigate={navigate} />); await loaded();
  expect(promptText()).toBe("Lab return draft");
  expect(api.generate).not.toHaveBeenCalled(); expect(api.bindingSet).not.toHaveBeenCalled();
  expect(toLegacyLocation({kind:"project-settings",projectId:"project",section:"generators"}).workspace).toBe("projects");
  expect(toLegacyLocation({kind:"project-settings",projectId:"project",section:"advanced-workflows"}).workspace).toBe("workflows");
  expect(fromLegacyLocation({projectId:"project",workspace:"workflows"})).toEqual({kind:"project-settings",projectId:"project",section:"advanced-workflows"});
});


describe("M2-2 precise library reuse", () => {
  it("sets exact recent provenance, sends it to readiness/generate, clears it on any manual edit", async () => {
    render(<Host />); await loaded();
    fireEvent.click(screen.getByRole("button", {name:"选择提示词"}));
    expect(screen.getByText("近期提示词")).toBeTruthy();
    expect(screen.getByText(/最多20个近期提示词/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", {name:"我的提示词 · 版本 2"}));
    expect(useStudioStore.getState().creationPromptProvenance).toEqual({promptId:"prm-choice",promptVersionId:"prv-choice"});
    await readyToGenerate();
    fireEvent.click(screen.getByRole("button", {name:"生成"}));
    await waitFor(()=>expect(api.generate).toHaveBeenCalledWith(expect.objectContaining({promptId:"prm-choice",promptVersionId:"prv-choice"})));
    expect(api.readinessGet).toHaveBeenLastCalledWith(expect.objectContaining({promptId:"prm-choice",promptVersionId:"prv-choice"}));
    setPrompt("chosen prompt!");
    expect(useStudioStore.getState().creationPromptProvenance).toBeUndefined();
    setPrompt("chosen prompt");
    await readyToGenerate();
    fireEvent.click(screen.getByRole("button", {name:"生成"}));
    await waitFor(()=>expect(api.generate).toHaveBeenCalledTimes(2));
    expect(api.generate.mock.calls[1][0].promptVersionId).toBeUndefined();
  });
  it("captures exact video/shot draft to Library and preserves provenance on return and stage switch", async () => {
    const route={kind:"create",projectId:"project",shotId:"shot2",stage:"video"} as const;
    const navigate=vi.fn(); const view=render(<CreatePage runtime={{ ...runtime, devices: [] }} route={route} navigate={navigate}/>); await loaded();
    fireEvent.change(screen.getByLabelText("选择生成器"),{target:{value:"fl-opaque"}});
    fireEvent.change(screen.getByLabelText("宽度"),{target:{value:"1280"}});
    fireEvent.click(screen.getByRole("button",{name:"选择提示词"}));
    fireEvent.click(screen.getByRole("button",{name:"我的提示词 · 版本 2"}));
    fireEvent.click(screen.getByRole("button",{name:"添加参考素材"}));fireEvent.click(within(screen.getByRole("dialog",{name:"添加参考素材"})).getByRole("button",{name:"在资源库查找"}));
    expect(navigate).toHaveBeenLastCalledWith({kind:"library",projectId:"project",filter:"images"});
    expect(useStudioStore.getState().creationLabReturn?.route).toEqual(route);
    const draft=useStudioStore.getState().values; view.unmount();
    render(<CreatePage runtime={{ ...runtime, devices: [] }} route={route} navigate={navigate}/>); await loaded();
    expect(useStudioStore.getState().values).toEqual(draft);
    expect(useStudioStore.getState().creationPromptProvenance?.promptVersionId).toBe("prv-choice");
    expect(useStudioStore.getState().draftDirty).toBe(true);
    expect((screen.getByLabelText("选择生成器") as HTMLSelectElement).value).toBe("fl-opaque");
    expect(screen.getByText(/近期100项素材/)).toBeTruthy();
    expect(screen.queryByText(/视频\/音频输入/)).toBeNull();
    expect(api.generate).not.toHaveBeenCalled();
  });
  it("does not inject a late non-recent asset into a different project", async () => {
    let finish!: (detail: unknown)=>void;
    api.libraryGet.mockImplementationOnce(()=>new Promise(resolve=>{finish=resolve;}));
    useStudioStore.getState().setPendingLibraryIntent({kind:"asset",projectId:"project",assetId:"old101",mediaKind:"image"});
    const route={kind:"create",projectId:"project",shotId:"shot1",stage:"video"} as const;
    const view=render(<CreatePage runtime={{ ...runtime, devices: [] }} route={route} navigate={navigations}/>); await loaded();
    await waitFor(()=>expect(api.libraryGet).toHaveBeenCalled());
    api.get.mockImplementation((_p,shot,stage)=>Promise.resolve({...context(stage,shot),projectId:"other"}));
    view.rerender(<CreatePage runtime={{ ...runtime, devices: [] }} route={{...route,projectId:"other"}} navigate={navigations}/>); await loaded();
    setPrompt("B draft");
    await act(async()=>finish({kind:"asset",asset:{id:"old101",name:"old101",projectId:"project",assetType:"image"}}));
    expect(useStudioStore.getState().values.prompt).toEqual({type:"string",value:"B draft"});
    expect(useStudioStore.getState().pendingLibraryIntent).toBeUndefined();
    expect(screen.queryByRole("option",{name:"old101"})).toBeNull();
    expect(api.generate).not.toHaveBeenCalled();
  });
  it("keeps incompatible prompt intent visible without changing generator", async () => {
    api.generatorsList.mockResolvedValue([option("no-prompt",params,"video")]);
    useStudioStore.getState().setPendingLibraryIntent({kind:"prompt",projectId:"project",promptId:"p",promptVersionId:"v",text:"old21",modelVersionId:null});
    render(<Host/>); await loaded();
    expect(screen.getByText(/当前生成器没有可应用提示词的输入/)).toBeTruthy();
    expect(useStudioStore.getState().pendingLibraryIntent?.kind).toBe("prompt");
    expect(useStudioStore.getState().creationPromptProvenance).toBeUndefined();
    expect(api.generate).not.toHaveBeenCalled();
  });
});

it("M2-2 video prompt provenance survives historical stage and Settings/Generator return snapshots", async()=>{
 const route = { kind:"create", projectId:"project", shotId:"shot1", stage:"video" } as const;
 const view = render(<CreatePage route={route} runtime={{...runtime,devices:[]}} navigate={navigations}/>); await loaded();
 fireEvent.click(screen.getByRole("button",{name:"选择提示词"}));fireEvent.click(screen.getByRole("button",{name:"我的提示词 · 版本 2"}));
 view.rerender(<CreatePage route={{...route,stage:"image"}} navigate={navigations}/>); await screen.findByRole("heading",{name:"历史图片"});
 expect(useStudioStore.getState().creationPromptProvenance).toBeUndefined();
 view.rerender(<CreatePage route={route} runtime={{...runtime,devices:[]}} navigate={navigations}/>); await loaded();
 expect(useStudioStore.getState().creationPromptProvenance).toEqual({promptId:"prm-choice",promptVersionId:"prv-choice"});
 fireEvent.click(screen.getByRole("button",{name:"项目生成器设置"}));
 expect(useStudioStore.getState().creationPromptProvenance?.promptVersionId).toBe("prv-choice");
 expect(useStudioStore.getState().creationLabReturn?.scope).toBe("project:shot1:video");
});

it.each(["STARTED", "QUEUED", "FAILED_TO_START", "ALREADY_ACCEPTED"] as const)("clearing a submission field invalidates %s acceptance and renews the attempt", async startOutcome => {
  api.generate.mockResolvedValue({ accepted: true, runRef: { source: "queue-batch", id: "run" }, startOutcome, startIssue: null });
  render(<Host />); await loaded();
  await readyToGenerate();
  fireEvent.click(screen.getByRole("button", { name: "生成" }));
  await waitFor(() => expect(api.generate).toHaveBeenCalledTimes(1));
  await waitFor(() => expect(useStudioStore.getState().draftDirty).toBe(false));
  expect(await screen.findByText(startOutcome === "FAILED_TO_START" ? "已保存运行，启动失败" : startOutcome === "QUEUED" ? "任务已排队，将在当前任务结束后自动启动" : "请求已接受")).toBeTruthy();
  const first = api.generate.mock.calls[0][0].submissionIdempotencyKey;
  fireEvent.change(screen.getByLabelText("宽度"), { target: { value: "" } });
  await waitFor(() => expect(screen.queryByText(/已保存运行|任务已排队|请求已接受/)).toBeNull());
  expect(useStudioStore.getState().values.width).toBeUndefined();
  expect(screen.getByRole("button", { name: "查看运行详情" })).toBeTruthy();
  // The historical RunRef remains available; it is not an accepted submission.
  api.readinessGet.mockResolvedValue({ ready: false, issues: [], fieldErrors: [], actions: [] });
  await waitFor(() => expect(screen.getByRole("button", { name: "生成" }).hasAttribute("disabled")).toBe(true));
  expect(api.generate).toHaveBeenCalledTimes(1);
  act(() => useStudioStore.getState().setValue("width", {type:"integer",value:640}));
  api.readinessGet.mockResolvedValue({ ready: true, issues: [], fieldErrors: [], actions: [] });
  await readyToGenerate();
  fireEvent.click(screen.getByRole("button", { name: "生成" }));
  await waitFor(() => expect(api.generate).toHaveBeenCalledTimes(2));
  expect(api.generate.mock.calls[1][0].submissionIdempotencyKey).not.toBe(first);
});

function WorkbenchHost({ denyNavigation = false }: { denyNavigation?: boolean }) {
  const [route, setRoute] = useState<AppRoute>({ kind: 'create', projectId: 'project', stage: 'video', shotId: 'shot1' });
  if (route.kind !== 'create') return <p>离开工作台</p>;
  return <StoryboardWorkbench route={route} runtime={{ ...runtime, devices: [] }} onDirtyChange={dirty} navigate={next => { navigations(next); if (denyNavigation) return false; setRoute(next); return true; }} renderRuns={(runRoute, navigate) => <RunsPage route={runRoute} navigate={navigate} />} />;
}

describe('single-page storyboard creation', () => {
  it('edits and generates through the existing Create controller without leaving the workbench', async () => {
    render(<WorkbenchHost />);
    await screen.findByRole('region', { name: '镜头操作' });
    const editor = await screen.findByRole('region', { name: '镜头内联创作' });
    await within(editor).findByRole('textbox', { name: '提示词' });
    expect(screen.queryByRole('button', { name: '← 分镜工作台' })).toBeNull();
    expect(screen.queryByRole('textbox', { name: '镜头一 提示词' })).toBeNull(); // no competing row writer
    setPrompt('本页直接编辑');
    await waitFor(() => expect(dirty).toHaveBeenCalledWith(true));
    await readyToGenerate();
    fireEvent.click(within(editor).getByRole('button', { name: '生成' }));
    await waitFor(() => expect(api.generate).toHaveBeenCalledTimes(1));
    expect(api.generate.mock.calls[0][0]).toMatchObject({ projectId: 'project', shotId: 'shot1', selectionRef: 't2v-opaque', values: { prompt: { type: 'string', value: '本页直接编辑' } } });
    expect(screen.getByLabelText('分镜工作台')).toBeTruthy();
    expect(navigations).not.toHaveBeenCalled();
  });

  it('opens queue and run details in-page while preserving the current Studio draft', async () => {
    api.runList.mockResolvedValue({ items: [run('SUCCEEDED')], nextCursor: null, coverage: '' });
    render(<WorkbenchHost />);
    await screen.findByRole('textbox', { name: '提示词' });
    setPrompt('保留的草稿');
    fireEvent.click(screen.getByRole('button', { name: '任务队列与运行记录' }));
    const panel = await screen.findByRole('dialog', { name: '任务队列与运行记录' });
    fireEvent.click(await within(panel).findByRole('button', { name: /run.*已完成/ }));
    await waitFor(() => expect(api.runGet).toHaveBeenCalledWith('project', { source: 'queue-batch', id: 'run' }));
    expect(useStudioStore.getState().values.prompt).toEqual({ type: 'string', value: '保留的草稿' });
    fireEvent.click(within(panel).getByRole('button', { name: '返回镜头操作' }));
    expect(promptText()).toBe('保留的草稿');
    expect(navigations).not.toHaveBeenCalled();
    expect(api.generate).not.toHaveBeenCalled();
    expect(api.selectResult).not.toHaveBeenCalled();
  });

  it('changes shots through canonical guarded navigation rather than a second local owner', async () => {
    render(<WorkbenchHost />);
    await screen.findByRole('textbox', { name: '提示词' });
    fireEvent.click(screen.getByRole('button', { name: '操作镜头二' }));
    await waitFor(() => expect(navigations).toHaveBeenCalledWith({ kind: 'create', projectId: 'project', stage: 'video', shotId: 'shot2' }));
    await waitFor(() => expect(api.generatorsList).toHaveBeenCalledWith('project', 'video', 'shot2'));
    expect(screen.getByLabelText('分镜工作台')).toBeTruthy();
    expect(api.generate).not.toHaveBeenCalled();
  });
});

it('single-page storyboard creation ignores a late prior-Shot refresh after an in-place switch', async () => {
  render(<WorkbenchHost />);
  await screen.findByRole('textbox', { name: '提示词' });
  await screen.findByRole('button', { name: '操作镜头二' });
  let resolve!: (value: CreationContext) => void;
  const pending = new Promise<CreationContext>(r => { resolve = r; });
  api.get.mockImplementation((_p: string, shot: string | null, stage: 'image' | 'video') => shot === 'shot1' ? pending : Promise.resolve({ ...context(stage, shot), selectedShot: { ...context(stage, shot).selectedShot!, prompt: '镜头二正式输入' } }));
  fireEvent.click(screen.getByRole('button', { name: '刷新结果' }));
  fireEvent.click(screen.getByRole('button', { name: '操作镜头二' }));
  await waitFor(() => expect(promptText()).toBe('镜头二正式输入'));
  await act(async () => { resolve(context('video', 'shot1')); });
  expect(promptText()).toBe('镜头二正式输入');
  expect(screen.getByRole('button', { name: '操作镜头二' }).getAttribute('aria-current')).toBe('true');
  expect(api.generate).not.toHaveBeenCalled();
});

it('single-page storyboard creation preserves the current draft when canonical navigation is refused', async () => {
  render(<WorkbenchHost denyNavigation />);
  await screen.findByRole('textbox', { name: '提示词' });
  await screen.findByRole('button', { name: '操作镜头二' });
  setPrompt('不能丢弃的草稿');
  fireEvent.click(screen.getByRole('button', { name: '操作镜头二' }));
  expect(navigations).toHaveBeenCalledWith(expect.objectContaining({ shotId: 'shot2' }));
  expect(promptText()).toBe('不能丢弃的草稿');
  expect(screen.getByRole('button', { name: '操作镜头一' }).getAttribute('aria-current')).toBe('true');
  expect(api.generate).not.toHaveBeenCalled();
});

describe("long-term reference draft ownership", () => {
  it("keeps checked images across equivalent background context refreshes", () => {
    const save=vi.fn(); const view=render(<ReferencePanel context={context("video")} save={save} busy={false}/>);
    fireEvent.click(screen.getByRole("checkbox", {name:"首帧素材"}));
    expect((screen.getByRole("checkbox", {name:"首帧素材"}) as HTMLInputElement).checked).toBe(true);
    // A fresh backend response has fresh object/array identities but identical persisted inputs.
    const refreshed={...context("video"),mediaInputs:[...inputs]};
    view.rerender(<ReferencePanel context={refreshed} save={save} busy={false}/>);
    expect((screen.getByRole("checkbox", {name:"首帧素材"}) as HTMLInputElement).checked).toBe(true);
    fireEvent.click(screen.getByRole("button",{name:"保存长期参考图"}));
    expect(save).toHaveBeenCalledWith(["img1"]);
  });
  it("resets draft ownership for a different shot, stage or project and does not revive old selections", () => {
    const save=vi.fn();const view=render(<ReferencePanel context={context("video")} save={save} busy={false}/>);
    fireEvent.click(screen.getByRole("checkbox",{name:"首帧素材"}));
    for(const next of [context("video","shot2"),context("image","shot2"),{...context("image","shot2"),projectId:"other"},context("video")]) {
      view.rerender(<ReferencePanel context={next} save={save} busy={false}/>);
      expect((screen.getByRole("checkbox",{name:"首帧素材"}) as HTMLInputElement).checked).toBe(false);
    }
    expect(save).not.toHaveBeenCalled();
  });
  it("adopts changed persisted references instead of retaining a superseded draft", () => {
    const save=vi.fn();const view=render(<ReferencePanel context={context("video")} save={save} busy={false}/>);
    fireEvent.click(screen.getByRole("checkbox",{name:"首帧素材"}));
    const next=context("video"); next.selectedShot!.referenceAssetIds=["img2"];
    view.rerender(<ReferencePanel context={next} save={save} busy={false}/>);
    expect((screen.getByRole("checkbox",{name:"首帧素材"}) as HTMLInputElement).checked).toBe(false);
    expect((screen.getByRole("checkbox",{name:"尾帧素材"}) as HTMLInputElement).checked).toBe(true);
    fireEvent.click(screen.getByRole("button",{name:"保存长期参考图"}));expect(save).toHaveBeenCalledWith(["img2"]);
  });
});

it("R15: a lost generation receipt retains semantic intent across stage navigation", async () => {
  api.generate.mockRejectedValue({ code: "IPC_TRANSPORT_FAILED", message: "lost receipt" });
  const video = { kind: "create", projectId: "project", shotId: "shot1", stage: "video" } as const;
  const h = renderHook(({ stage }: { stage: "video" | "image" }) => useCreateController({ route: { ...video, stage }, runtime: { ...runtime, devices: [] }, navigate: navigations }), { initialProps: { stage: "video" as "video" | "image" } });
  await waitFor(() => expect(h.result.current.loading).toBe(false));
  await act(async () => { await h.result.current.generate(); });
  expect(api.generate).toHaveBeenCalledTimes(1);
  const first = api.generate.mock.calls[0][0];
  h.rerender({ stage: "image" });
  await waitFor(() => expect(h.result.current.loading).toBe(false));
  h.rerender({ stage: "video" });
  await waitFor(() => expect(h.result.current.loading).toBe(false));
  await act(async () => { await h.result.current.generate(); });
  expect(api.generate).toHaveBeenCalledTimes(2);
  expect(api.generate.mock.calls[1][0].submissionIdempotencyKey).toBe(first.submissionIdempotencyKey);
});
it("R28: abandoning a no-Shot history picker clears only that pending intent", async () => {
  const intent = { projectId: "project", stage: "video" as const, selectionRef: "t2v-opaque", values: { prompt: { type: "string" as const, value: "abandoned history" } }, target: { shotId: null, requestId: "abandoned", approved: true } };
  useStudioStore.getState().setPendingRunIntent(intent);
  const h = renderHook(() => useCreateController({ route: { kind: "create", projectId: "project", stage: "video" }, runtime: { ...runtime, devices: [] }, navigate: navigations }));
  await waitFor(() => expect(h.result.current.loading).toBe(false));
  await act(async()=>h.unmount());
  expect(useStudioStore.getState().pendingRunIntent).toBeUndefined();
});

it.each(["existing","new"])("R28: StrictMode preserves picker intent until explicit %s Shot handoff",async kind=>{
 const intent={projectId:"project",stage:"video" as const,selectionRef:"t2v-opaque",values:{prompt:{type:"string" as const,value:"owned history"}},target:{shotId:null,requestId:`strict-picker-${kind}`,approved:true}};
 useStudioStore.getState().setPendingRunIntent(intent);api.createShot.mockResolvedValue({id:"new-shot",name:"新镜头",ordinal:3});const navigate=vi.fn();
 const h=renderHook(()=>useCreateController({route:{kind:"create",projectId:"project",stage:"video"},runtime:{...runtime,devices:[]},navigate}),{wrapper:StrictMode});await waitFor(()=>expect(h.result.current.loading).toBe(false));
 expect(useStudioStore.getState().pendingRunIntent?.target?.requestId).toBe(intent.target.requestId);
 await act(async()=>{if(kind==="existing")await h.result.current.selectShot("shot1");else await h.result.current.createShot();});
 const target=kind==="existing"?"shot1":"new-shot";expect(useStudioStore.getState().pendingRunIntent?.target?.shotId).toBe(target);expect(navigate).toHaveBeenCalledWith(expect.objectContaining({shotId:target}));
 await act(async()=>h.unmount());expect(useStudioStore.getState().pendingRunIntent?.target?.shotId).toBe(target);
});

describe("A1 · reopen the same shot after a storyboard save", () => {
  const alternate = option("alternate-opaque", [prompt, ...params]);
  const official = (text: string, duration: number, selectionRef: string) => {
    const next = context("video");
    Object.assign(next.selectedShot!, {
      prompt: text, selectionRef, values: { duration_seconds: { type: "integer", value: duration } },
    });
    api.get.mockResolvedValue(next);
    api.generatorsList.mockResolvedValue([videos[0], alternate]);
  };

  it("uses the current official prompt, duration and generator for display and the real Generate button", async () => {
    official("Formal A", 5, "t2v-opaque");
    const view = render(<Host />);
    await loaded();
    expect(promptText()).toBe("Formal A");
    view.unmount();
    official("Formal B", 8, "alternate-opaque");
    render(<Host />);
    await loaded();
    expect(promptText()).toBe("Formal B");
    expect(screen.getByLabelText("选择生成器")).toHaveProperty("value", "alternate-opaque");
    expect(useStudioStore.getState().values.duration_seconds).toEqual({ type: "integer", value: 8 });
    await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    await waitFor(() => expect(api.generate).toHaveBeenCalledWith(expect.objectContaining({
      selectionRef: "alternate-opaque", values: expect.objectContaining({
        prompt: { type: "string", value: "Formal B" }, duration_seconds: { type: "integer", value: 8 },
      }),
    })));
  });

  it("keeps a late acceptance as a receipt without replacing edits made on a subsequent visit", async () => {
    let finish!: (ack: CreationAccepted) => void;
    api.generate.mockImplementationOnce(() => new Promise<CreationAccepted>(resolve => { finish = resolve; }));
    official("Formal A", 5, "t2v-opaque");
    const first = render(<Host />);
    await readyToGenerate();
    fireEvent.click(screen.getByRole("button", { name: "生成" }));
    await waitFor(() => expect(api.generate).toHaveBeenCalledTimes(1));
    first.unmount();
    official("Formal B", 8, "alternate-opaque");
    render(<Host />);
    await loaded();
    expect(promptText()).toBe("Formal B");
    setPrompt("Unsent C");
    await act(async () => finish({ accepted: true, runRef: { source: "queue-batch", id: "original" }, startOutcome: "STARTED", startIssue: null }));
    expect(promptText()).toBe("Unsent C");
    expect(useStudioStore.getState().draftDirty).toBe(true);
    expect(useStudioStore.getState().creationReceipts[JSON.stringify(["project", "shot1", "video"])].runRef.id).toBe("original");
  });

  it("retains a real edit, exposes the changed official version and allows cancelling generation", async () => {
    official("Formal A", 5, "t2v-opaque");
    const first = render(<Host />);
    await loaded();
    setPrompt("Unsent draft");
    first.unmount();
    official("Formal B", 8, "alternate-opaque");
    render(<Host />);
    await loaded();
    expect(promptText()).toBe("Unsent draft");
    expect(screen.getByText(/正式分镜已更新/)).toBeTruthy();
    expect(screen.getByText("正式提示词：Formal B")).toBeTruthy();
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
    try {
      await readyToGenerate();
      fireEvent.click(screen.getByRole("button", { name: "生成" }));
      await waitFor(() => expect(confirm).toHaveBeenCalled());
      expect(api.generate).not.toHaveBeenCalled();
      expect(promptText()).toBe("Unsent draft");
      expect(useStudioStore.getState().draftDirty).toBe(true);
    } finally { confirm.mockRestore(); }
  });
});
