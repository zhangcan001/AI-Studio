// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { publishProductChange } from "../../product/productChanges";
import { GeneratorSettingsPage } from "./GeneratorSettingsPage";
import { GENERATOR_BINDINGS_CHANGED, LAST_GENERATOR_SESSION_KEY, type GeneratorBindingSummary, type GeneratorOption } from "../../product/types";
const api = vi.hoisted(() => ({ overview: vi.fn(), list: vi.fn(), set: vi.fn() }));
vi.mock("../../product/client", () => ({ productClient: { project: { getOverview: api.overview, generatorBindingSet: async (projectId:string, request:import("../../product/types").GeneratorBindingSetRequest) => { const result = await api.set(projectId,request); publishProductChange("product_generator_binding_set", {projectId,request}, result); return result; } }, creation: { generatorsList: api.list } } }));
const native = vi.hoisted(() => ({
  listen: vi.fn(), query: vi.fn(), toggle: vi.fn(), importPath: vi.fn(), picker: vi.fn(),
  analyze: vi.fn(), reuse: vi.fn(), commit: vi.fn(), discard: vi.fn(),
  install: vi.fn(), recheck: vi.fn(), exportPackage: vi.fn(),
}));
vi.mock("@tauri-apps/api/webview", () => ({getCurrentWebview: () => ({onDragDropEvent: native.listen})}));
vi.mock("../../services/workflowClient", () => ({
 queryWorkflowWorkspace:native.query, setWorkflowEnabled:native.toggle, importWorkflowFromPath:native.importPath,
 commitWorkflowImport:native.commit, discardOnboarding:native.discard, pickApiWorkflow:native.picker,
 reanalyzeWorkflowImport:native.analyze, reuseWorkflowImport:native.reuse,
 exportWorkflowRecipePackage:native.exportPackage, installWorkflowPackage:native.install, recheckInstalledWorkflowPackage:native.recheck,
 removeWorkflow:vi.fn(), restoreWorkflow:vi.fn(), setOnboardingInputMapping:vi.fn(), setOnboardingMetadata:vi.fn(), setOnboardingOutputMapping:vi.fn(),
}));
const options: GeneratorOption[] = ["one", "two"].map(selectionRef => ({ selectionRef, name: "wfl_krea2_fixture.json", version: "2", mode: "T2V", mediaKind: "video", availability: true, availabilityReason: null, recommended: true, fields: [{ type: "textarea", key: "prompt", label: "Prompt", required: true, default: "" }] }));
let bindings: GeneratorBindingSummary[];
beforeEach(() => { vi.clearAllMocks(); for (const mock of Object.values(native)) mock.mockReset(); bindings = [{ stage: "VIDEO", mode: "DEFAULT", selectionRef: "one", bindingInstanceId: "instance-A", revision: 3 }]; api.overview.mockImplementation(async () => ({ generatorBindings: bindings })); api.list.mockImplementation(async (_project, stage) => stage === "video" ? options : []); api.set.mockResolvedValue([]); });
afterEach(() => { cleanup(); Reflect.deleteProperty(window, "__TAURI_INTERNALS__"); });
it("phase6_target1 friendly normal projection hides raw identities and requirements use semantic labels", async () => {
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  await screen.findByText("输入要求：提示词");
  expect(document.body.textContent).not.toMatch(/wfl_|instance-A|recipe_|workflowVersionId|nodeId|sha256/);
  expect(api.set).not.toHaveBeenCalled();
});
it("phase6_target2 default binding save uses exact opaque locator and both OCC tokens; environment has canonical return", async () => {
  api.list.mockImplementation(async (_project, stage) => stage === "video" ? [...options, { ...options[0], selectionRef: "video", mode: "fl2va_text_to_video" }] : []);
  const navigate = vi.fn(); render(<GeneratorSettingsPage projectId="p" navigate={navigate} />);
  const select = await screen.findByLabelText("默认视频生成器");
  fireEvent.change(select, { target: { value: "two" } });
  fireEvent.click(screen.getAllByRole("button", { name: "保存设置" })[0]);
  await waitFor(() => expect(api.set).toHaveBeenCalledWith("p", { stage: "VIDEO", mode: "DEFAULT", selectionRef: "two", expectedRevision: 3, expectedBindingInstanceId: "instance-A" }));
  await waitFor(() => expect(screen.getByLabelText("文生视频生成器")).toBeTruthy());
  const mode = screen.getByLabelText("文生视频生成器");
  fireEvent.change(mode, { target: { value: "video" } });
  await waitFor(() => expect(mode.closest("article")?.querySelector("button")?.disabled).toBe(false));
  fireEvent.click(mode.closest("article")!.querySelector("button")!);
  await waitFor(() => expect(api.set).toHaveBeenLastCalledWith("p", { stage: "VIDEO", mode: "FL2VA_TEXT_TO_VIDEO", selectionRef: "video", expectedRevision: null, expectedBindingInstanceId: null }));
  expect(screen.queryByRole("button", { name: /高级工作流/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "检查本地运行环境" }));
  expect(navigate).toHaveBeenCalledWith({ kind: "system-settings", section: "general", returnTo: { kind: "project-settings", projectId: "p", section: "generators" } });
});
it("phase6_target3 stale and ABA conflicts refresh read projection without retry or overwrite", async () => {
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const select = await screen.findByLabelText("默认视频生成器");
  for (const [instance, revision] of [["instance-A", 4], ["instance-B", 1]] as const) {
    api.set.mockRejectedValueOnce({ code: "GENERATOR_BINDING_CONFLICT", message: "technical recipe_unsafe" });
    fireEvent.change(select, { target: { value: "two" } });
    bindings = [{ stage: "VIDEO", mode: "DEFAULT", selectionRef: "one", bindingInstanceId: instance, revision }];
    fireEvent.click(screen.getAllByRole("button", { name: "保存设置" })[0]);
    await screen.findByRole("alert"); await waitFor(() => expect((select as HTMLSelectElement).value).toBe("one"));
    expect(document.body.textContent).not.toContain("recipe_unsafe");
    fireEvent.click(screen.getByRole("button", { name: "刷新设置" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  }
  expect(api.set).toHaveBeenCalledTimes(2);
  expect(api.set.mock.calls[1][1]).toMatchObject({ expectedRevision: 4, expectedBindingInstanceId: "instance-A" });
});
it("retired image generators are not offered; IMAGE binding data is untouched", async () => {
  const image = { ...options[0], selectionRef: "img", mode: "T2I", mediaKind: "image" as const };
  api.list.mockImplementation(async (_project, stage) => stage === "video" ? options : [image]);
  bindings = [...bindings, { stage: "IMAGE", mode: "DEFAULT", selectionRef: "img", bindingInstanceId: "i", revision: 1 }];
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  await screen.findByLabelText("默认视频生成器");
  expect(screen.queryByLabelText("默认图片生成器")).toBeNull();
  expect(api.list).not.toHaveBeenCalledWith("p", "image");
  expect(api.set).not.toHaveBeenCalled();
});
it("empty video catalog directs users to builtin updates/environment, never import", async () => {
  api.list.mockImplementation(async () => []);
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const empty = (await screen.findByTestId("no-video-generators")).textContent;
  expect(empty).toContain("内置生成器");
  expect(empty).not.toMatch(/高级工作流|导入并验证/);
});
it("imported user video generators are selectable; stray image options never reach the video slot", async () => {
  const user = { ...options[0], selectionRef: "user-i2v", name: "My I2V", mode: "image_to_video" };
  const stray = { ...options[0], selectionRef: "stray-img", mode: "T2I", mediaKind: "image" as const };
  api.list.mockImplementation(async (_project, stage) => stage === "video" ? [user, stray] : []);
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const select = await screen.findByLabelText("默认视频生成器") as HTMLSelectElement;
  const values = [...select.options].map(o => o.value);
  expect(values).toContain("user-i2v"); expect(values).not.toContain("stray-img");
});

it("marks dirty generator slots and batch-saves all modified bindings with exact OCC tokens", async () => {
  api.list.mockImplementation(async (_project, stage) => stage === "video" ? [...options, { ...options[0], selectionRef: "video-t2v", mode: "fl2va_text_to_video" }] : []);
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const def = await screen.findByLabelText("默认视频生成器");
  const t2v = await screen.findByLabelText("文生视频生成器");
  fireEvent.change(def, { target: { value: "two" } });
  fireEvent.change(t2v, { target: { value: "video-t2v" } });
  expect(screen.getAllByText("未保存修改")).toHaveLength(2);
  fireEvent.click(screen.getByRole("button", { name: "保存全部修改（2）" }));
  await waitFor(() => expect(api.set).toHaveBeenCalledTimes(2));
  expect(api.set).toHaveBeenNthCalledWith(1, "p", { stage: "VIDEO", mode: "DEFAULT", selectionRef: "two", expectedRevision: 3, expectedBindingInstanceId: "instance-A" });
  expect(api.set).toHaveBeenNthCalledWith(2, "p", { stage: "VIDEO", mode: "FL2VA_TEXT_TO_VIDEO", selectionRef: "video-t2v", expectedRevision: null, expectedBindingInstanceId: null });
});

it("retains the failed and untouched generator choices and retries only those slots", async () => {
  api.list.mockResolvedValue([...options,
    { ...options[0], selectionRef: "video-t2v", mode: "fl2va_text_to_video" },
    { ...options[0], selectionRef: "video-i2v", mode: "fl2va_image_to_video" },
  ]);
  api.set.mockImplementationOnce(async () => {
    bindings = [{ ...bindings[0], selectionRef: "two", revision: 4 }];
  }).mockRejectedValueOnce({ code: "GENERATOR_BINDING_CONFLICT", message: "revision" });
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const defaultSlot = await screen.findByLabelText("默认视频生成器") as HTMLSelectElement;
  const textSlot = await screen.findByLabelText("文生视频生成器") as HTMLSelectElement;
  const imageSlot = await screen.findByLabelText("图生视频生成器") as HTMLSelectElement;
  fireEvent.change(defaultSlot, { target: { value: "two" } });
  fireEvent.change(textSlot, { target: { value: "video-t2v" } });
  fireEvent.change(imageSlot, { target: { value: "video-i2v" } });
  fireEvent.click(screen.getByRole("button", { name: "保存全部修改（3）" }));
  expect((await screen.findByRole("alert")).textContent).toContain("已保存 1 项");
  const retry = await screen.findByRole("button", { name: "保存全部修改（2）" });
  expect(textSlot.value).toBe("video-t2v");
  expect(imageSlot.value).toBe("video-i2v");
  await waitFor(() => expect((retry as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(retry);
  await waitFor(() => expect(api.set).toHaveBeenCalledTimes(4));
  expect(api.set.mock.calls.slice(2).map(([, request]) => request.selectionRef)).toEqual(["video-t2v", "video-i2v"]);
});

it("stops saveAll remaining writes when switching projects mid-batch", async () => {
  api.list.mockResolvedValue([...options,
    { ...options[0], selectionRef: "video-t2v", mode: "fl2va_text_to_video" },
  ]);
  let resolveFirst!: () => void;
  api.set.mockImplementationOnce(() => new Promise<void>(resolve => { resolveFirst = resolve; }));
  const view = render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.change(await screen.findByLabelText("默认视频生成器"), { target: { value: "two" } });
  fireEvent.change(screen.getByLabelText("文生视频生成器"), { target: { value: "video-t2v" } });
  fireEvent.click(screen.getByRole("button", { name: "保存全部修改（2）" }));
  await waitFor(() => expect(api.set).toHaveBeenCalledTimes(1));
  view.rerender(<GeneratorSettingsPage projectId="p2" navigate={vi.fn()} />);
  await waitFor(() => expect(api.overview).toHaveBeenCalledWith("p2"));
  resolveFirst();
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(api.set).toHaveBeenCalledTimes(1);
});

it("preserves remaining unsaved choices across consecutive single-slot conflicts and refreshes", async () => {
  api.list.mockResolvedValue([
    ...options,
    { ...options[0], selectionRef: "video-t2v", mode: "fl2va_text_to_video" },
    { ...options[0], selectionRef: "video-i2v", mode: "fl2va_image_to_video" },
  ]);
  api.set
    .mockImplementationOnce(async () => {
      bindings = [{ ...bindings[0], selectionRef: "two", revision: 4 }];
    })
    .mockRejectedValueOnce({ code: "GENERATOR_BINDING_CONFLICT", message: "conflict 1" })
    .mockRejectedValueOnce({ code: "GENERATOR_BINDING_CONFLICT", message: "conflict 2" })
    .mockRejectedValueOnce({ code: "GENERATOR_BINDING_CONFLICT", message: "conflict 3" })
    .mockResolvedValueOnce([]);
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const defaultSlot = await screen.findByLabelText("默认视频生成器") as HTMLSelectElement;
  const textSlot = await screen.findByLabelText("文生视频生成器") as HTMLSelectElement;
  const imageSlot = await screen.findByLabelText("图生视频生成器") as HTMLSelectElement;
  fireEvent.change(defaultSlot, { target: { value: "two" } });
  fireEvent.change(textSlot, { target: { value: "video-t2v" } });
  fireEvent.change(imageSlot, { target: { value: "video-i2v" } });
  fireEvent.click(screen.getByRole("button", { name: "保存全部修改（3）" }));
  expect((await screen.findByRole("alert")).textContent).toContain("已保存 1 项");

  const textSaveBtn = textSlot.closest("article")!.querySelector("button")!;
  expect(textSaveBtn.disabled).toBe(false);
  fireEvent.click(textSaveBtn);
  await screen.findByRole("alert");
  expect(textSaveBtn.disabled).toBe(true);
  expect(textSlot.value).toBe("video-t2v");
  expect(imageSlot.value).toBe("video-i2v");

  fireEvent.click(screen.getByRole("button", { name: "刷新设置" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(textSlot.value).toBe("video-t2v");
  expect(imageSlot.value).toBe("video-i2v");

  fireEvent.click(textSaveBtn);
  await screen.findByRole("alert");
  expect(textSlot.value).toBe("video-t2v");
  expect(imageSlot.value).toBe("video-i2v");

  fireEvent.click(screen.getByRole("button", { name: "刷新设置" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  fireEvent.click(textSaveBtn);
  await waitFor(() => expect(api.set).toHaveBeenCalledTimes(5));
  expect(imageSlot.value).toBe("video-i2v");
});

it("locks controls while manual refresh is in flight to avoid racing with saves", async () => {
  api.overview.mockResolvedValue({ generators: [{ selectionRef: "video-t2v", name: "Wan 2.2", mode: "T2V", mediaKind: "video", version: "1", availability: true, fields: [] }] });
  api.list.mockResolvedValue([]);
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const refreshBtn = await screen.findByRole("button", { name: "刷新设置" });

  let resolveOverview!: (v: unknown) => void;
  api.overview.mockReturnValueOnce(new Promise(resolve => { resolveOverview = resolve; }));
  fireEvent.click(refreshBtn);
  expect(refreshBtn.hasAttribute("disabled")).toBe(true);
  fireEvent.click(refreshBtn);
  expect(api.overview).toHaveBeenCalledTimes(2);

  resolveOverview({ generators: [{ selectionRef: "video-t2v", name: "Wan 2.2", mode: "T2V", mediaKind: "video", version: "1", availability: true, fields: [] }] });
  await waitFor(() => expect(refreshBtn.hasAttribute("disabled")).toBe(false));
});

it("disables manual refresh during initial load and ignores a stale initial response", async () => {
  type OverviewResult = { generatorBindings: GeneratorBindingSummary[] };
  let resolveStale!: (v: OverviewResult) => void;
  api.overview.mockImplementationOnce(() => new Promise<OverviewResult>(resolve => { resolveStale = resolve; }));

  const ui = render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const refreshBtn = await screen.findByRole("button", { name: "刷新设置" }) as HTMLButtonElement;
  expect(refreshBtn.disabled).toBe(true);
  fireEvent.click(refreshBtn);
  expect(api.overview).toHaveBeenCalledTimes(1);

  api.overview.mockResolvedValue({
    generatorBindings: [{ stage: "VIDEO", mode: "DEFAULT", selectionRef: "one", bindingInstanceId: "instance-A", revision: 4 }],
  });
  ui.rerender(<GeneratorSettingsPage projectId="p2" navigate={vi.fn()} />);
  await screen.findByLabelText("默认视频生成器");
  ui.rerender(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const select = await screen.findByLabelText("默认视频生成器");

  resolveStale({
    generatorBindings: [{ stage: "VIDEO", mode: "DEFAULT", selectionRef: "one", bindingInstanceId: "instance-A", revision: 3 }],
  });
  await waitFor(() => expect((screen.getByRole("button", { name: "刷新设置" }) as HTMLButtonElement).disabled).toBe(false));

  fireEvent.change(select, { target: { value: "two" } });
  fireEvent.click(screen.getAllByRole("button", { name: "保存设置" })[0]);
  await waitFor(() => expect(api.set).toHaveBeenCalledWith("p", expect.objectContaining({ expectedRevision: 4 })));
});

it("treats committed save as saved even if post-save refresh fails, clears stale session key and notifies listeners", async () => {
  api.list.mockResolvedValue([
    ...options,
    { ...options[0], selectionRef: "video-t2v", mode: "fl2va_text_to_video" },
  ]);
  sessionStorage.setItem(`${LAST_GENERATOR_SESSION_KEY}:p:video`, "one");
  const listener = vi.fn();
  window.addEventListener(GENERATOR_BINDINGS_CHANGED, listener);
  try {
    api.set
      .mockImplementationOnce(async () => {
        bindings = [{ ...bindings[0], selectionRef: "two", revision: 4 }];
      })
      .mockRejectedValueOnce({ code: "GENERATOR_BINDING_CONFLICT", message: "conflict" })
      .mockResolvedValueOnce([]);
    render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
    const defaultSlot = await screen.findByLabelText("默认视频生成器") as HTMLSelectElement;
    const textSlot = await screen.findByLabelText("文生视频生成器") as HTMLSelectElement;

    // Partial saveAll retains VIDEO:FL2VA_TEXT_TO_VIDEO in retainedConflictKeysRef
    fireEvent.change(defaultSlot, { target: { value: "two" } });
    fireEvent.change(textSlot, { target: { value: "video-t2v" } });
    fireEvent.click(screen.getByRole("button", { name: "保存全部修改（2）" }));
    expect((await screen.findByRole("alert")).textContent).toContain("已保存 1 项");

    // Retrying single save commits, then follow-up refresh fails
    api.overview.mockRejectedValueOnce(new Error("temporary refresh failure"));
    const textSaveBtn = textSlot.closest("article")!.querySelector("button")!;
    fireEvent.click(textSaveBtn);

    expect(await screen.findByText("生成器设置已保存，但读取最新设置失败；请点击刷新设置。")).toBeTruthy();
    expect(screen.queryByText("未保存修改")).toBeNull();
    expect(sessionStorage.getItem(`${LAST_GENERATOR_SESSION_KEY}:p:video`)).toBeNull();
    expect(listener).toHaveBeenCalled();
  } finally {
    window.removeEventListener(GENERATOR_BINDINGS_CHANGED, listener);
    sessionStorage.clear();
  }
});

it("reports unsaved dirty state via onDirtyChange and clears it after saving", async () => {
  const onDirtyChange = vi.fn();
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} onDirtyChange={onDirtyChange} />);
  const select = await screen.findByLabelText("默认视频生成器");
  expect(onDirtyChange).toHaveBeenLastCalledWith(false);

  fireEvent.change(select, { target: { value: "two" } });
  await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true));

  fireEvent.click(screen.getByRole("button", { name: "保存设置" }));
  await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false));
});

it("uses the exact current version and recipe for lifecycle status and action", async () => {
 Object.defineProperty(window,"__TAURI_INTERNALS__",{value:{},configurable:true});
 native.listen.mockResolvedValue(()=>{});
 native.query.mockResolvedValue({items:[{registry:{workflowId:"w",name:"Multi-version custom",sourceKind:"USER",currentVersionId:"v2",currentRecipe:{recipeId:"r2"}},runtime:[{workflowVersionId:"v1",recipeId:"r1",enabled:false},{workflowVersionId:"v2",recipeId:"r-old",enabled:false},{workflowVersionId:"v2",recipeId:"r2",enabled:true}]}]});
 native.toggle.mockResolvedValue(undefined);
 render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()}/>);
 await screen.findByText("Multi-version custom");
 fireEvent.click(screen.getByRole("button",{name:/^停用$/}));
 await waitFor(()=>expect(native.toggle).toHaveBeenCalledWith("v2",false));
});
it("serializes native drops while a workflow import is still unresolved", async () => {
 Object.defineProperty(window,"__TAURI_INTERNALS__",{value:{},configurable:true});
 native.listen.mockResolvedValue(()=>{}); native.query.mockResolvedValue({items:[]});
 native.importPath.mockImplementation(()=>new Promise(()=>{}));
 render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()}/>);
 await waitFor(()=>expect(native.listen).toHaveBeenCalledTimes(1));
 const callback=native.listen.mock.calls[0][0];
 await act(async()=>{callback({payload:{type:"drop",paths:["C:/one.json"]}});});
 await act(async()=>{callback({payload:{type:"drop",paths:["C:/two.json"]}});});
 expect(native.importPath).toHaveBeenCalledTimes(1);
});


const pika = {
  workflowId: "pika", workflowVersionId: "pika-v", recipeId: "pika-r1",
  name: "Pika Flex 6 步", workflowVersion: "1.3.0", recipeVersion: "1.0.0", category: "video", mode: "REF2VA",
};
const pikaSecond = { ...pika, recipeId: "pika-r2", recipeVersion: "1.0.1" };
function mockWorkflowDesktop(items: unknown[] = []) {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  native.listen.mockResolvedValue(() => {});
  native.query.mockResolvedValue({ items });
  native.discard.mockResolvedValue(undefined);
}

it("reuses the only exact API recipe without running recognition or changing bindings", async () => {
  mockWorkflowDesktop();
  native.picker.mockResolvedValueOnce({ draftId: "direct", originalFilename: "another-name.json", reuseCandidates: [pika] });
  native.reuse.mockResolvedValueOnce({ candidate: pika, runnable: true, capability: { state: "READY", issues: [] } });
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "导入自定义工作流（JSON）" }));
  await screen.findByText("已找到相同的 API 工作流");
  fireEvent.click(screen.getByRole("button", { name: "使用已有配方" }));
  expect(await screen.findByText(/已复用.*Pika Flex.*没有新建配方/)).toBeTruthy();
  expect(native.reuse).toHaveBeenCalledExactlyOnceWith("direct", "pika-v", "pika-r1");
  expect(native.discard).toHaveBeenCalledExactlyOnceWith("direct");
  expect(native.analyze).not.toHaveBeenCalled();
  expect(native.commit).not.toHaveBeenCalled();
  expect(api.set).not.toHaveBeenCalled();
});

it("requires explicit selection when an exact API graph has two recipes", async () => {
  mockWorkflowDesktop();
  native.picker.mockResolvedValueOnce({ draftId: "multiple", originalFilename: "pika.json", reuseCandidates: [pika, pikaSecond] });
  native.reuse.mockResolvedValueOnce({ candidate: pikaSecond, runnable: true, capability: { state: "READY", issues: [] } });
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "导入自定义工作流（JSON）" }));
  const use = await screen.findByRole<HTMLButtonElement>("button", { name: "使用已有配方" });
  expect(use.disabled).toBe(true);
  const choices = screen.getByLabelText<HTMLSelectElement>("已有配方");
  const second = within(choices).getByRole<HTMLOptionElement>("option", { name: /配方 1\.0\.1/ });
  fireEvent.change(choices, { target: { value: second.value } });
  fireEvent.click(use);
  await screen.findByText(/已复用.*配方 1\.0\.1/);
  expect(native.reuse).toHaveBeenCalledExactlyOnceWith("multiple", "pika-v", "pika-r2");
  expect(native.analyze).not.toHaveBeenCalled();
  expect(native.commit).not.toHaveBeenCalled();
});

it("runs recognition only after requesting a new recipe and explicitly commits it", async () => {
  mockWorkflowDesktop();
  native.picker.mockResolvedValueOnce({ draftId: "different-map", originalFilename: "pika.json", reuseCandidates: [pika] });
  native.analyze.mockResolvedValueOnce({
    draftId: "different-map", state: "ALREADY_EXISTS", existingWorkflowId: "pika",
    metadata: { name: pika.name, category: "video", mode: "reference_video" },
    capability: { issues: [] }, inferences: [], issues: [],
  });
  native.commit.mockResolvedValueOnce({});
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "导入自定义工作流（JSON）" }));
  fireEvent.click(await screen.findByRole("button", { name: "重新识别参数，另建配方" }));
  expect(native.analyze).toHaveBeenCalledExactlyOnceWith("different-map");
  expect(native.commit).not.toHaveBeenCalled();
  fireEvent.click(await screen.findByRole("button", { name: "确认另建配方" }));
  await waitFor(() => expect(native.commit).toHaveBeenCalledExactlyOnceWith({ draftId: "different-map", action: "NEW_RECIPE", workflowId: "pika", setCurrent: true }));
});

it("reuses the usual Pika recipe or exports an explicitly selected exact package", async () => {
  mockWorkflowDesktop([{
    registry: { workflowId: "pika", name: pika.name, sourceKind: "PRODUCT", libraryState: "ACTIVE" },
    runtime: [pika, pikaSecond].map(row => ({ ...row, artifactStatus: "REGISTERED" })),
  }]);
  native.exportPackage.mockResolvedValueOnce(null).mockResolvedValueOnce({ fileName: "Pika.aistudio-workflow.zip" });
  const result = {
    ...pika, status: "ALREADY_INSTALLED", capability: "READY", runnable: true, enabled: true, isCurrent: true, canRecheck: true, issues: [],
  };
  native.install.mockResolvedValueOnce(result);
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  const choices = await screen.findByLabelText<HTMLSelectElement>("要导出的配方");
  const exact = within(choices).getByRole<HTMLOptionElement>("option", { name: /配方 1\.0\.1/ });
  fireEvent.change(choices, { target: { value: exact.value } });
  const exportButton = screen.getByRole<HTMLButtonElement>("button", { name: "导出所选配方为工作流包" });
  fireEvent.click(exportButton);
  await waitFor(() => expect(exportButton.disabled).toBe(false));
  expect(screen.queryByText("已导出所选配方的工作流包。")).toBeNull();
  fireEvent.click(exportButton);
  await screen.findByText("已导出所选配方的工作流包。");
  expect(native.exportPackage.mock.calls).toEqual([["pika-v", "pika-r2"], ["pika-v", "pika-r2"]]);
  fireEvent.click(screen.getByRole("button", { name: "安装工作流包（ZIP）" }));
  const receipt = await screen.findByRole("article", { name: "工作流包安装结果" });
  expect(within(receipt).getByText(/工作流包已存在.*Pika Flex/)).toBeTruthy();
  expect(within(receipt).getByText(/未改动项目绑定，也未启动生成/)).toBeTruthy();
  expect(native.analyze).not.toHaveBeenCalled();
  expect(api.set).not.toHaveBeenCalled();
});

it("keeps unavailable ZIP installed but not usable until a successful explicit recheck", async () => {
  mockWorkflowDesktop();
  const result = {
    ...pika, status: "INSTALLED", capability: "MISSING_NODES", runnable: false, enabled: false, isCurrent: true, canRecheck: true,
    issues: [{ code: "MISSING_NODE", message: "缺少 PikaSampler 节点。" }],
  };
  native.install.mockResolvedValueOnce(result);
  native.recheck.mockResolvedValueOnce({ ...result, status: "ALREADY_INSTALLED", capability: "READY", runnable: true, enabled: true, issues: [] });
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "安装工作流包（ZIP）" }));
  await screen.findByText("缺少 PikaSampler 节点。");
  expect(screen.queryByText(/可从生成器下拉框选用/)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "重新检测并启用此版本" }));
  await screen.findByText(/可从生成器下拉框选用/);
  expect(native.recheck).toHaveBeenCalledExactlyOnceWith("pika-v", "pika-r1");
  expect(native.analyze).not.toHaveBeenCalled();
  expect(api.set).not.toHaveBeenCalled();
});

it("explains same-version conflicts without exposing filesystem paths or recording success", async () => {
  mockWorkflowDesktop();
  native.install.mockRejectedValueOnce(new Error("RECIPE_VERSION_CONFLICT: C:/private/staging"));
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "安装工作流包（ZIP）" }));
  expect((await screen.findByRole("alert")).textContent).toContain("未覆盖");
  expect(document.body.textContent).not.toContain("C:/private/");
  expect(screen.queryByRole("article", { name: "工作流包安装结果" })).toBeNull();
});


it("preserves ordinary recognition for a new JSON without exact matches", async () => {
  mockWorkflowDesktop();
  native.picker.mockResolvedValueOnce({ draftId: "unknown", originalFilename: "other.json" });
  native.analyze.mockResolvedValueOnce({
    draftId: "unknown", state: "NEEDS_REVIEW", metadata: { name: "Other graph", category: "video", mode: "image_to_video" },
    capability: { issues: [] }, inferences: [], issues: [],
  });
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "导入自定义工作流（JSON）" }));
  await screen.findByText("识别结果预览");
  expect(native.analyze).toHaveBeenCalledExactlyOnceWith("unknown");
  expect(native.reuse).not.toHaveBeenCalled();
  expect(native.commit).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", {name: "取消"}));
  await waitFor(() => expect(native.discard).toHaveBeenCalledExactlyOnceWith("unknown"));
});

it("shows a clear stale-selection error without falling back to an inferred recipe", async () => {
  mockWorkflowDesktop();
  native.picker.mockResolvedValueOnce({ draftId: "stale", originalFilename: "pika.json", reuseCandidates: [pika] });
  native.reuse.mockRejectedValueOnce(new Error("WORKFLOW_REUSE_STALE: unavailable"));
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "导入自定义工作流（JSON）" }));
  fireEvent.click(await screen.findByRole("button", { name: "使用已有配方" }));
  expect((await screen.findByRole("alert")).textContent).toContain("所选配方已变更或停用");
  expect(native.analyze).not.toHaveBeenCalled();
  expect(native.commit).not.toHaveBeenCalled();
});

it("offers an explicit switch from JSON to ZIP without silently discarding the user's JSON draft", async () => {
  mockWorkflowDesktop();
  native.picker.mockResolvedValueOnce({ draftId: "draft", originalFilename: "pika.json", reuseCandidates: [pika] });
  native.install.mockResolvedValueOnce(null);
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "导入自定义工作流（JSON）" }));
  await screen.findByText("已找到相同的 API 工作流");
  const zip = screen.getByRole("button", { name: "安装工作流包（ZIP）" });
  expect(zip).toHaveProperty("disabled", false);
  fireEvent.click(zip);
  const confirm = await screen.findByRole("dialog", { name: "切换到工作流包安装" });
  fireEvent.click(within(confirm).getByRole("button", { name: "保留 JSON 预览" }));
  expect(native.discard).not.toHaveBeenCalled();
  expect(native.install).not.toHaveBeenCalled();
  expect(screen.getByText("已找到相同的 API 工作流")).toBeTruthy();
  fireEvent.click(zip);
  fireEvent.click(await screen.findByRole("button", { name: "放弃预览并选择 ZIP" }));
  await waitFor(() => expect(native.install).toHaveBeenCalledOnce());
  expect(native.discard).toHaveBeenCalledExactlyOnceWith("draft");
  expect(native.commit).not.toHaveBeenCalled();
  expect(api.set).not.toHaveBeenCalled();
  expect(screen.queryByText("已找到相同的 API 工作流")).toBeNull();
});

it("keeps the ZIP picker accessible offline while the initial generator read is pending, then clears loading", async () => {
  mockWorkflowDesktop();
  let resolve!: (v: GeneratorOption[]) => void;
  api.list.mockImplementationOnce(() => new Promise<GeneratorOption[]>(r => { resolve = r; }));
  native.install.mockResolvedValueOnce({ ...pika, status: "ALREADY_INSTALLED", capability: "COMFY_OFFLINE", runnable: false, enabled: true, isCurrent: true, canRecheck: true, issues: [] });
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "安装工作流包（ZIP）" }));
  await screen.findByText(/ComfyUI 当前离线/);
  await act(async () => resolve([]));
  expect(screen.queryByText("正在读取生成器…")).toBeNull();
  expect(screen.getByLabelText("默认视频生成器")).toBeTruthy();
  expect(native.install).toHaveBeenCalledOnce();
  expect(api.set).not.toHaveBeenCalled();
});

it("keeps ZIP usable after a failed catalog load and never attributes an older receipt to a rejected file", async () => {
  mockWorkflowDesktop();
  api.list.mockRejectedValueOnce(new Error("network error"));
  native.install.mockResolvedValueOnce({ ...pika, status: "ALREADY_INSTALLED", capability: "COMFY_OFFLINE", runnable: false, enabled: true, isCurrent: true, canRecheck: true, issues: [] })
    .mockRejectedValueOnce(new Error("PACKAGE_HASH_MISMATCH: C:/private/other.zip"));
  render(<GeneratorSettingsPage projectId="p" navigate={vi.fn()} />);
  await screen.findByRole("alert");
  const picker = screen.getByRole("button", { name: "安装工作流包（ZIP）" });
  expect(picker).toHaveProperty("disabled", false);
  fireEvent.click(picker);
  await screen.findByText(/工作流包已存在.*Pika Flex/);
  await waitFor(() => expect(picker).toHaveProperty("disabled", false));
  expect(screen.queryByRole("alert")).toBeNull();
  fireEvent.click(picker);
  await screen.findByText(/工作流包内容与校验值不一致/);
  expect(screen.queryByRole("article", { name:"工作流包安装结果" })).toBeNull();
  expect(document.body.textContent).not.toContain("C:/private");
  expect(native.install).toHaveBeenCalledTimes(2);
  expect(api.set).not.toHaveBeenCalled();
});
