// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { invalidateRuns } from "../../product/runInvalidation";
import { afterEach, expect, it, vi, beforeEach } from "vitest";
import type { CreationContext, ProductRun } from "../../product/types";
import { ShotReviewDialog } from "./ShotReviewDialog";
import { StoryboardWorkbench } from "./StoryboardWorkbench";
import { FolderBatchImportDialog } from "../shots/FolderBatchImportPanel";
import { deriveStoryboardStatus, runPercent, storyboardStats } from "./storyboardModel";
import { useStudioStore } from "../../stores/studioStore";
import { STORY_ENTITIES_CHANGED } from "../../types/storyEntity";

const api = vi.hoisted(() => ({ get: vi.fn(), workbench: vi.fn(), createShot: vi.fn(), cloneShot: vi.fn(), updateShot: vi.fn(), inputsGet: vi.fn(), inputsSave: vi.fn(), runGet: vi.fn(), generate: vi.fn(), resultsGet: vi.fn(), resultReview: vi.fn(), selectResult: vi.fn(), runList: vi.fn(), shotStates: vi.fn(), generatorsList: vi.fn(), readinessGet: vi.fn(), shotsList: vi.fn(), shotsReorder: vi.fn(), exportSelected:vi.fn(), folderPick:vi.fn(), folderCommit:vi.fn(), folderDiscard:vi.fn() }));
vi.mock("../../product/client", () => ({ productClient: { folderImport: { pick: api.folderPick, commit: api.folderCommit, discard: api.folderDiscard }, creation: { exportSelected:api.exportSelected,shotsList:api.shotsList,shotsReorder:api.shotsReorder,mediaUrl: (p: string, id: string) => `media://${p}/${id}`, get: api.get, workbench: api.workbench, createShot: api.createShot, cloneShot: api.cloneShot, updateShot: api.updateShot, inputsGet: api.inputsGet, inputsSave: api.inputsSave, generate: api.generate, selectResult: api.selectResult, generatorsList: api.generatorsList, readinessGet: api.readinessGet }, run: { list: api.runList, shotStates: api.shotStates, get: api.runGet, resultsGet: api.resultsGet, resultReview: api.resultReview }, storyEntities: { promptSections: vi.fn(async () => ({ style: null, summary: null, soundscape: null, music: null })), list: vi.fn(async () => []), listForShot: vi.fn(async () => []), bindShot: vi.fn(async () => []) } } }));
afterEach(() => { cleanup(); vi.useRealTimers(); vi.clearAllMocks(); window.localStorage.clear(); });
// Legacy card/list tests pin the grid view; the default shot-row view has its own test below.
beforeEach(() => {
  useStudioStore.setState({storyboardPrompts:{},storyboardFields:{}});
  sessionStorage.clear();
  window.localStorage.setItem("ai-studio.storyboard.view", "grid");
  HTMLDialogElement.prototype.showModal = function () { this.setAttribute("open", ""); };
  api.runList.mockResolvedValue({ items: [], nextCursor: null, coverage: "" });
  api.shotStates.mockReset().mockImplementation(createShotStatesFixture());
  api.workbench.mockImplementation(async () => workbenchFromContexts());
  api.get.mockImplementation(async (_p: string, shotId: string | null) => context(shotId));
});

const shots = [{ id: "s1", name: "镜头01", ordinal: 1 }, { id: "s2", name: "镜头02", ordinal: 2 }, { id: "s3", name: "镜头03", ordinal: 3 }];
const run = (status: ProductRun["status"], succeeded: number, total: number) => ({ ref: { source: "production-run", id: `r-${status}` }, projectId: "p", title: "run", status, phase: "", createdAt: "", updatedAt: "", progress: { total, succeeded, failed: 0, cancelled: 0 }, recoverability: { retryItemIds: [], reviewRequired: 0 }, resultsSummary: [], errorSummary: null, preferredParent: null, availableActions: [] }) as ProductRun;
function context(shotId: string | null): CreationContext {
  const shot = shots.find(s => s.id === shotId);
  return { projectId: "p", projectName: "P", stage: "video", shots, promptChoices: [], mediaInputs: [],
    selectedShot: shot ? { summary: shot, prompt: `${shot.name} prompt`, selectionRef: null, values: { duration_seconds: { type: "integer", value: 5 } }, referenceAssetIds: [], selectedResultId: shot.id === "s1" ? "a1" : null, recentRun: shot.id === "s2" ? { source: "production-run", id: "r" } : null } : null,
    candidates: shot?.id === "s1" ? [{ id: "a1", name: "a1", mediaKind: "video", selected: true }] : [] };
}

function workbenchFrom(shotFn: (id: string | null) => CreationContext = context, projectId = "p") {
  const base = shotFn(null);
  const items = (base.shots.length ? base.shots : shots).map(s => {
    const ctx = shotFn(s.id);
    return { shot: ctx.selectedShot!, candidates: ctx.candidates };
  }).filter(item => item.shot);
  return { projectId, projectName: "P", stage: "video" as const, shots: base.shots, items, truncated: 0 };
}
function workbenchFromContexts() { return workbenchFrom(context); }
// Translate the legacy fixture facts into one bounded IPC response. The
// runtime must not ask for Run detail to construct it; the direct R06 test
// below overrides this fixture to assert both legacy readers have zero calls.
function createShotStatesFixture() {
  const priorOwners = new Map<string,string[]>();
  const unavailable = new Set<string>();
  const zero = { total: 0, succeeded: 0, failed: 0, cancelled: 0 };
  return async (projectId: string, ids: string[]) => {
    const reads = api.workbench.mock.results;
    const workbench = await reads[reads.length-1]?.value;
    const active = await api.runList(projectId, "active", null);
    const candidates = new Map<string,{ ref: ProductRun["ref"]; shots: string[]; active: boolean }>();
    const rows = new Map<string,import("../../product/types").ShotRunState>(ids.map(shotId => [shotId,{shotId,runRef:null,taskId:null,state:null,resultRevision:"",title:"",progress:zero}]));
    for (const id of ids) {
      const row = workbench?.items?.find((i: { shot: { summary: { id: string } } }) => i.shot.summary.id===id);
      const ref = row?.shot.recentRun;
      if (!ref) continue;
      const key = ref.source+":"+ref.id;
      const prev = candidates.get(key);
      candidates.set(key,{ref,shots:[...(prev?.shots??[]), id],active:false});
    }
    for (const run of active?.items ?? []) {
      const key = run.ref.source+":"+run.ref.id;
      candidates.set(key,{ref:run.ref,shots:candidates.get(key)?.shots??[],active:true});
    }
    let unlocatedActiveCount = 0;
    for (const [key,data] of candidates) {
      try {
        if (unavailable.has(key)) throw {code:"RUN_NOT_FOUND"};
        const observed: ProductRun = await api.runGet(projectId,data.ref);
        if (!observed || observed.projectId!==projectId) throw {code:"PROJECT_READ_FAILED"};
        const pending = (observed.detail?.inputs??[]).filter(input => input.shotId && !input.taskId && ["PENDING","DISPATCHING"].includes(input.executionStatus??""));
        const owned = new Set([...data.shots, ...pending.flatMap(input=>input.shotId ? [input.shotId] : [])]);
        priorOwners.set(key,[...owned]);
        for (const shotId of owned) {
          if (!rows.has(shotId)) continue;
          const state = pending.some(input=>input.shotId===shotId) ? observed.status==="PAUSED" ? "PAUSED" : "QUEUED" : observed.status;
          rows.set(shotId,{shotId,runRef:data.ref,taskId:null,state,resultRevision:JSON.stringify(observed.resultsSummary),title:observed.title,progress:observed.progress});
        }
      } catch (error) {
        if ((error as {code?:string})?.code==="RUN_NOT_FOUND") unavailable.add(key);
        const owned=priorOwners.get(key)??data.shots;
        for(const id of owned) if(rows.has(id)) rows.set(id,{...rows.get(id)!,state:"UNKNOWN"});
        if(data.active && !owned.length) unlocatedActiveCount++;
      }
    }
    return {projectId,items:[...rows.values()],unlocatedActiveCount};
  };
}

it("R06 reads one formal status response per page, never list/detail for status", async () => {
  const board = workbenchFrom(id=>idleContext(id,false));
  api.workbench.mockResolvedValue(board);
  api.shotStates.mockImplementation(async (projectId: string, ids: string[]) => ({
    projectId, unlocatedActiveCount: 0,
    items: ids.map(shotId => ({ shotId, runRef: shotId==="s3" ? {source:"queue-batch",id:"waiting"} : null, taskId:null,
      state: shotId==="s3" ? "QUEUED" : null, resultRevision:"", title:"排队批次", progress:{total:1,succeeded:0,failed:0,cancelled:0} }))
  }));
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  expect((await screen.findByRole("article",{name:"镜头03"})).textContent).toContain("排队中");
  expect(api.shotStates).toHaveBeenCalledExactlyOnceWith("p",["s1","s2","s3"]);
  expect(api.runGet).not.toHaveBeenCalled();
  expect(api.runList).not.toHaveBeenCalled();
  act(() => invalidateRuns("p", {kind:"progress"}));
  expect(api.shotStates).toHaveBeenCalledTimes(1);
});

const route = { kind: "create" as const, projectId: "p", stage: "video" as const };

it("never opens saved detail over an undiscarded row draft",async()=>{
 const key=JSON.stringify(["p","s3",null]);useStudioStore.getState().setStoryboardPrompt(key,"new unsaved script");
 const confirm=vi.spyOn(window,"confirm").mockReturnValue(false),navigate=vi.fn();
 api.runGet.mockResolvedValue(run("SUCCEEDED",1,1));
 render(<StoryboardWorkbench route={route} navigate={navigate}/>);
 const card=await screen.findByRole("article",{name:"镜头03"});
 fireEvent.click(within(card).getByRole("button",{name:"设置与生成"}));
 expect(confirm).toHaveBeenCalled();expect(navigate).not.toHaveBeenCalled();
 expect(useStudioStore.getState().storyboardPrompts[key]).toBe("new unsaved script");confirm.mockRestore();
});
it("excludes failed shots from the to-make count",()=>{
 expect(storyboardStats([{id:"failed",status:"FAILED",candidates:[],shot:null,run:null,name:"failed",ordinal:0}]).todo).toBe(0);
});
it.each([false,true])("clears only confirmed, unchanged row drafts after accepted navigation=%s",async(accepted)=>{
 const key=JSON.stringify(["p","s3",null]),other=JSON.stringify(["p","s1",null]);
 useStudioStore.setState({storyboardPrompts:{[key]:"old draft",[other]:"other shot"},storyboardFields:{}});
 const confirm=vi.spyOn(window,"confirm").mockReturnValue(true);
 let resolve!: (ok:boolean)=>void;const navigate=vi.fn(()=>new Promise<boolean>(done=>{resolve=done;}));
 api.runGet.mockResolvedValue(run("SUCCEEDED",1,1));
 render(<StoryboardWorkbench route={route} navigate={navigate}/>);
 const card=await screen.findByRole("article",{name:"镜头03"});fireEvent.click(within(card).getByRole("button",{name:"设置与生成"}));
 if(accepted)useStudioStore.getState().setStoryboardPrompt(key,"newer edit");
 await act(async()=>{resolve(accepted);});
 expect(useStudioStore.getState().storyboardPrompts[key]).toBe(accepted?"newer edit":"old draft");
 expect(useStudioStore.getState().storyboardPrompts[other]).toBe("other shot");expect(api.generate).not.toHaveBeenCalled();confirm.mockRestore();
});
it("finds prompt and review matches outside the loaded detail page without loading their thumbnails",async()=>{
 localStorage.setItem("ai-studio.storyboard.view","shots");
 const board=workbenchFrom(id=>idleContext(id,false));
 const far={...board.items[2],shot:{...board.items[2].shot,summary:{id:"far",name:"远处镜头",ordinal:61},prompt:"off-page unique word",recentRun:null},candidates:[{id:"far-video",name:"far-video",mediaKind:"video",selected:false,reviewState:"PENDING"}]};
 api.workbench.mockResolvedValue({...board,shots:[...board.shots,far.shot.summary],overview:[...board.items,far],truncated:1});
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 const search=await screen.findByRole("searchbox",{name:"搜索分镜"});
 fireEvent.change(search,{target:{value:"off-page unique"}});
 expect(await screen.findByRole("button",{name:/定位远处镜头/})).toBeTruthy();
 fireEvent.click(screen.getByRole("button",{name:"待审核"}));
 expect(screen.getByRole("button",{name:/定位远处镜头/})).toBeTruthy();
 expect(api.generate).not.toHaveBeenCalled();expect(api.workbench).toHaveBeenCalledTimes(1);
});

it("scopes a missing historical Run to its Shot instead of disabling all generation",async()=>{
 vi.useFakeTimers({toFake:["setInterval","clearInterval"]});
 localStorage.setItem("ai-studio.storyboard.view","shots");
 const board=workbenchFromContexts();board.items=board.items.map(i=>({...i,shot:{...i.shot,selectionRef:"sel"}}));
 api.workbench.mockResolvedValue(board);api.generatorsList.mockResolvedValue([{selectionRef:"sel",name:"H3",mode:"T2V",version:"1",availability:true,fields:[]}]);
 api.runGet.mockRejectedValue({code:"RUN_NOT_FOUND"});
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 const failed=await screen.findByRole("article",{name:/分镜 .* 镜头02/});
 expect(failed.textContent).toContain("读取失败");
 const healthy=screen.getByRole("article",{name:/分镜 .* 镜头03/});
 await waitFor(()=>expect(within(healthy).getByRole("button",{name:"生成视频"}).hasAttribute("disabled")).toBe(false));
 expect(within(failed).getByRole("button",{name:"生成视频"}).hasAttribute("disabled")).toBe(true);
 expect(within(screen.getByLabelText("镜头统计")).getByText("待制作").nextSibling?.textContent).toBe("1");
 expect(screen.getByText("执行状态统计不包含读取失败的镜头；已选用数量不代表审核通过。")).toBeTruthy();
 expect(api.generate).not.toHaveBeenCalled();
 await act(async()=>{await vi.advanceTimersByTimeAsync(24000);});expect(api.runGet).toHaveBeenCalledTimes(1);
});
it("retains a failed pending Run's last owned Shot association without blocking unrelated Shots",async()=>{
 vi.useFakeTimers();localStorage.setItem("ai-studio.storyboard.view","shots");
 const board=workbenchFrom(id=>idleContext(id,false));board.items=board.items.map(i=>({...i,shot:{...i.shot,selectionRef:"sel"}}));
 api.workbench.mockResolvedValue(board);api.generatorsList.mockResolvedValue([{selectionRef:"sel",name:"H3",mode:"T2V",version:"1",availability:true,fields:[]}]);
 const queue={...run("QUEUED",0,1),detail:{sources:[],inputs:[{shotId:"s2",taskId:null,itemId:"pending",executionStatus:"PENDING"}]}};
 api.runList.mockResolvedValue({items:[queue],nextCursor:null,coverage:""});api.runGet.mockResolvedValueOnce(queue).mockRejectedValue({code:"PROJECT_READ_FAILED"});
 await act(async()=>{render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);});
 await act(async()=>{await vi.advanceTimersByTimeAsync(8000);});
 const failed=screen.getByRole("article",{name:/分镜 .* 镜头02/}),healthy=screen.getByRole("article",{name:/分镜 .* 镜头03/});
 expect(failed.textContent).toContain("读取失败");expect(failed.textContent).toContain("排队中");
 expect(within(failed).getByRole("button",{name:"生成视频"}).hasAttribute("disabled")).toBe(true);
 expect(within(healthy).getByRole("button",{name:"生成视频"}).hasAttribute("disabled")).toBe(false);
 expect(api.workbench).toHaveBeenCalledTimes(1);expect(api.generate).not.toHaveBeenCalled();
});
it("does not guess Shot ownership when an active Queue detail has never been readable",async()=>{
 localStorage.setItem("ai-studio.storyboard.view","shots");
 const board=workbenchFrom(id=>idleContext(id,false));board.items=board.items.map(i=>({...i,shot:{...i.shot,selectionRef:"sel"}}));
 api.workbench.mockResolvedValue(board);api.generatorsList.mockResolvedValue([{selectionRef:"sel",name:"H3",mode:"T2V",version:"1",availability:true,fields:[]}]);
 api.runList.mockResolvedValue({items:[{...run("QUEUED",0,1),ref:{source:"queue-batch",id:"unknown-queue"}}],nextCursor:null,coverage:""});
 api.runGet.mockRejectedValue({code:"PROJECT_READ_FAILED"});
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 expect((await screen.findAllByRole("alert"))[0].textContent).toContain("无法确认所属镜头");
 expect(screen.getAllByRole("button",{name:"生成视频"}).every(button=>button.hasAttribute("disabled"))).toBe(true);
 expect(api.generate).not.toHaveBeenCalled();
});

it("reports failed Run reads instead of inventing idle state, and retries without user action", async () => {
  api.runGet.mockRejectedValueOnce(new Error("run read unavailable")).mockResolvedValue(run("RUNNING", 0, 1));
  vi.useFakeTimers();
  await act(async()=>{render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);});
  expect(screen.getByRole("alert")).toBeTruthy();
  expect(screen.getByRole("article", {name:"镜头02"}).textContent).toContain("读取失败");
  expect(screen.getByRole("article",{name:"镜头03"}).textContent).not.toContain("读取失败");
  await act(async()=>{await vi.advanceTimersByTimeAsync(8000);});
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("article",{name:"镜头02"}).textContent).toContain("生成中");
});

it("deduplicates recent/active RunRef reads and avoids full media reads on unchanged progress",async()=>{
 vi.useFakeTimers(); const running={...run("RUNNING",0,1),ref:{source:"production-run" as const,id:"r"}};
 api.runList.mockResolvedValue({items:[running],nextCursor:null,coverage:""});api.runGet.mockResolvedValue(running);
 await act(async()=>{render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);});
 expect(api.runGet).toHaveBeenCalledTimes(1);expect(api.workbench).toHaveBeenCalledTimes(1);
 await act(async()=>{await vi.advanceTimersByTimeAsync(8000*5);});
 expect(api.runGet).toHaveBeenCalledTimes(6);expect(api.workbench).toHaveBeenCalledTimes(1);
 api.runGet.mockResolvedValue({...running,status:"SUCCEEDED"});
 await act(async()=>{await vi.advanceTimersByTimeAsync(8000);});
 expect(api.workbench).toHaveBeenCalledTimes(2);expect(api.generate).not.toHaveBeenCalled();
});
it("retains known running facts on list failure, polls again and never marks it idle",async()=>{
 vi.useFakeTimers();api.runGet.mockResolvedValue(run("RUNNING",0,1));
 await act(async()=>{render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);});
 api.runList.mockRejectedValueOnce(new Error("list unavailable"));
 await act(async()=>{await vi.advanceTimersByTimeAsync(8000);});
 expect(screen.getByRole("alert")).toBeTruthy();expect(screen.getByRole("article",{name:"镜头02"}).textContent).toContain("生成中");
 await act(async()=>{await vi.advanceTimersByTimeAsync(8000);});expect(screen.queryByRole("alert")).toBeNull();
});
it("continues status polling for a known QUEUED shot even during an empty active-list read",async()=>{
 vi.useFakeTimers();api.runGet.mockResolvedValue(run("QUEUED",0,1));
 await act(async()=>{render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);});
 await act(async()=>{await vi.advanceTimersByTimeAsync(8000);});
 expect(api.runGet).toHaveBeenCalledTimes(2);expect(api.workbench).toHaveBeenCalledTimes(1);
 expect(api.generate).not.toHaveBeenCalled();
});
it.each([false,true])("requires explicit confirmation before exporting rejected selected videos (confirm=%s)",async confirmed=>{
 api.runGet.mockResolvedValue(run("SUCCEEDED",1,1));
 api.exportSelected.mockReset().mockRejectedValueOnce({code:"EXPORT_REJECTED_CONFIRMATION_REQUIRED",details:{rejectedAssetIds:["rejected"]}}).mockResolvedValue(null);
 const confirm=vi.spyOn(window,"confirm").mockReturnValue(confirmed);
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);await screen.findByRole("article",{name:"镜头01"});
 fireEvent.click(screen.getByRole("button",{name:"导出全项目已选用视频"}));await waitFor(()=>expect(confirm).toHaveBeenCalledWith(expect.stringContaining("已退回")));
 await waitFor(()=>expect(screen.getByRole("button",{name:"导出全项目已选用视频"}).hasAttribute("disabled")).toBe(false));
 expect(api.exportSelected).toHaveBeenCalledTimes(confirmed?2:1);
 if(confirmed)expect(api.exportSelected).toHaveBeenLastCalledWith("p",false,["rejected"]);
 expect(api.generate).not.toHaveBeenCalled();confirm.mockRestore();
});

it("UI restore: workbench derives real shot status/stats from the product facade and never generates", async () => {
  api.workbench.mockResolvedValue(workbenchFromContexts());
  api.get.mockImplementation(async (_p: string, shotId: string | null) => context(shotId));
  api.runGet.mockResolvedValue(run("RUNNING", 17, 25));
  const navigate = vi.fn();
  render(<StoryboardWorkbench route={route} navigate={navigate} renderBatch={()=> <dialog open aria-label="批量准备视频"/>} />);
  const stats = await screen.findByLabelText("镜头统计");
  await waitFor(()=>expect(within(stats).getByText("镜头总数").nextSibling?.textContent).toBe("3"));
  expect(within(stats).getByText("已选用").nextSibling?.textContent).toBe("1");
  expect(within(stats).getByText("生成中").nextSibling?.textContent).toBe("1");
  expect(within(stats).getByText("待制作").nextSibling?.textContent).toBe("1");
  expect(screen.getAllByText("生成中 · 已处理 17/25 项").length).toBeGreaterThan(0);
  fireEvent.click(within(screen.getByRole("article", { name: "镜头03" })).getByRole("button", { name: "设置与生成" }));
  expect(navigate).toHaveBeenCalledWith({ kind: "create", projectId: "p", stage: "video", shotId: "s3" });
  fireEvent.click(screen.getByRole("button", { name: "批量准备视频" }));
  expect(await screen.findByRole("dialog", { name: "批量准备视频" })).toBeTruthy();
  expect(navigate).not.toHaveBeenCalledWith({ kind: "project-settings", projectId: "p", section: "advanced-shots" });
  expect(api.generate).not.toHaveBeenCalled();
});

it("UI restore: empty project shows honest empty state without demo data", async () => {
  api.workbench.mockResolvedValue({ projectId: "p", projectName: "P", stage: "video", shots: [], items: [], truncated: 0 });
  api.get.mockResolvedValue({ ...context(null), shots: [] });
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  expect(await screen.findByText("开始你的第一个镜头")).toBeTruthy();
  expect(screen.queryByRole("article")).toBeNull();
});

it("UI restore: status precedence keeps active runs ahead of selection", () => {
  expect(deriveStoryboardStatus(null, [], run("QUEUED", 0, 1))).toBe("QUEUED");
  expect(deriveStoryboardStatus(null, [{ id: "a", name: "a", mediaKind: "video", selected: false }], null)).toBe("REVIEW");
  expect(deriveStoryboardStatus(null, [], run("FAILED", 0, 1))).toBe("FAILED");
  expect(deriveStoryboardStatus(null, [], null)).toBe("TODO");
  expect(runPercent(run("RUNNING", 17, 25))).toBe(68);
  expect(runPercent(null)).toBeNull();
});

function reviewContext(shotId: string | null): CreationContext {
  const base = context(shotId);
  if (shotId !== "s2" || !base.selectedShot) return base;
  return { ...base, candidates: [{ id: "v1", name: "v1", mediaKind: "video", selected: false }] };
}

it("UI restore: grid and list modes render distinct layouts and the choice persists", async () => {
  api.get.mockImplementation(async (_p: string, shotId: string | null) => context(shotId));
  api.runGet.mockResolvedValue(run("SUCCEEDED", 1, 1));
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  await screen.findByRole("article", { name: "镜头01" });
  expect(document.querySelector('[data-view="grid"]')).toBeTruthy();
  expect(screen.queryByRole("table")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "列表模式" }));
  const table = screen.getByRole("table", { name: "镜头列表（列表模式）" });
  expect(within(table).getAllByRole("columnheader").map(h => h.textContent)).toEqual(["缩略图", "镜头", "状态", "时长", "分辨率", "候选", "操作"]);
  expect(within(table).getByRole("row", { name: "镜头01" })).toBeTruthy();
  expect(screen.queryByRole("article")).toBeNull();
  expect(window.localStorage.getItem("ai-studio.storyboard.view")).toBe("list");
  cleanup();
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  expect(await screen.findByRole("table")).toBeTruthy();
});

it("UI restore: review panel approves, rejects with comment and selects via existing run/creation IPC", async () => {
  api.workbench.mockResolvedValue(workbenchFrom(reviewContext));
  api.get.mockImplementation(async (_p: string, shotId: string | null) => reviewContext(shotId));
  api.runGet.mockResolvedValue(run("SUCCEEDED", 1, 1));
  api.resultsGet.mockResolvedValue([{ assetId: "v1", name: "v1", mediaKind: "video", assetExists: true, availability: "available", reviewState: "PENDING", reviewRevision: 3, selectedShotIds: [], thumbnailBytes: null }]);
  api.resultReview.mockResolvedValue({}); api.selectResult.mockResolvedValue({});
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  const card = await screen.findByRole("article", { name: "镜头02" });
  expect(within(screen.getByRole("article", { name: "镜头03" })).queryByRole("button", { name: "审核" })).toBeNull();
  fireEvent.click(within(card).getByRole("button", { name: "审核" }));
  const dialog = await screen.findByRole("dialog", { name: "审核 镜头02" });
  const item = await within(dialog).findByRole("listitem", { name: "候选 v1" });
  expect((within(item).getByRole("button", { name: "退回" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(within(item).getByRole("button", { name: "通过" }));
  await vi.waitFor(() => expect(api.resultReview).toHaveBeenCalledWith("p", { runRef: { source: "production-run", id: "r" }, assetId: "v1", decision: "APPROVED", comment: "", expectedRevision: 3 }));
  fireEvent.change(within(dialog).getByLabelText("审核说明"), { target: { value: "构图不对" } });
  await vi.waitFor(() => expect((within(item).getByRole("button", { name: "退回" }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(within(item).getByRole("button", { name: "退回" }));
  await vi.waitFor(() => expect(api.resultReview).toHaveBeenLastCalledWith("p", expect.objectContaining({ decision: "REJECTED", comment: "构图不对" })));
  await vi.waitFor(() => expect((within(item).getByRole("button", { name: "选为结果" }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(within(item).getByRole("button", { name: "选为结果" }));
  await vi.waitFor(() => expect(api.selectResult).toHaveBeenCalledWith("p", "s2", "video", "v1"));
  expect(api.generate).not.toHaveBeenCalled();
});

function idleContext(shotId: string | null, withTask: boolean): CreationContext {
  const base = context(shotId);
  if (!base.selectedShot) return base;
  return { ...base, candidates: [], selectedShot: { ...base.selectedShot, selectedResultId: null, recentRun: withTask && shotId === "s3" ? { source: "production-run", id: "t1" } : null } };
}

it("D3: a waiting queue item without a Task keeps a bounded poll until the Task appears", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const interval = vi.spyOn(window, "setInterval");
  try {
    let task = false;
    api.workbench.mockImplementation(async () => workbenchFrom(id => idleContext(id, task)));
    api.runList.mockResolvedValue({ items: [run("QUEUED", 0, 1)], nextCursor: null, coverage: "" });
    api.runGet.mockImplementation(async (_p, ref) => ref.id === "r-QUEUED" ? { ...run("QUEUED",0,1),detail:{sources:[],inputs:task?[]:[{shotId:"s3",taskId:null,itemId:"pending",executionStatus:"PENDING"}]}} : run("RUNNING",0,1));
    await act(async () => { render(<StoryboardWorkbench route={route} navigate={vi.fn()} />); });
    expect(screen.getByRole("article", { name: "镜头03" })).toBeTruthy();
    expect(interval).toHaveBeenCalledWith(expect.any(Function), 8000);
    expect(api.runGet).toHaveBeenCalledWith("p",{source:"production-run",id:"r-QUEUED"});
    expect(within(screen.getByRole("article",{name:"镜头03"})).getByText("排队中")).toBeTruthy();
    task = true;
    // The formal status endpoint sees the transition independently of cached media.
    api.shotStates.mockImplementation(async (projectId:string, ids:string[]) => ({
      projectId, unlocatedActiveCount:0, items: ids.map(shotId=>({shotId,
        runRef: shotId==="s3" ? {source:"production-run",id:"t1"} : null,
        state: shotId==="s3" ? "RUNNING" : null, taskId:shotId==="s3"?"t1":null,
        resultRevision:"changed",title:"运行",progress:{total:1,succeeded:0,failed:0,cancelled:0}}))
    }));
    const before = api.workbench.mock.calls.length;
    await act(async () => { await vi.advanceTimersByTimeAsync(7999); });
    expect(api.workbench.mock.calls.length).toBe(before);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    expect(api.workbench.mock.calls.length).toBeGreaterThan(before);
    expect(api.shotStates).toHaveBeenLastCalledWith("p", ["s1","s2","s3"]);
    expect(api.generate).not.toHaveBeenCalled();
  } finally { interval.mockRestore(); }
});

it("D3: run invalidation for this project refreshes the workbench without any GENERATING shot", async () => {
  let task = false;
  api.workbench.mockImplementation(async () => workbenchFrom(id => idleContext(id, task)));
  api.runList.mockResolvedValue({ items: [], nextCursor: null, coverage: "" });
  api.runGet.mockResolvedValue(run("RUNNING", 0, 1));
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  await screen.findByRole("article", { name: "镜头03" });
  task = true;
  act(() => { invalidateRuns("other"); });
  expect(api.runGet).not.toHaveBeenCalled();
  act(() => { invalidateRuns("p"); });
  await waitFor(() => expect(api.runGet).toHaveBeenCalled());
});

it("D4: a late createShot reply never navigates after the workbench unmounted", async () => {
  api.workbench.mockResolvedValue(workbenchFrom(id => idleContext(id, false)));
  api.runList.mockResolvedValue({ items: [], nextCursor: null, coverage: "" });
  let resolve!: (value: { id: string }) => void;
  api.createShot.mockReturnValue(new Promise(r => { resolve = r; }));
  const navigate = vi.fn();
  const view = render(<StoryboardWorkbench route={route} navigate={navigate} />);
  fireEvent.click(await screen.findByRole("button", { name: "+ 新建镜头" }));
  view.unmount();
  await act(async () => { resolve({ id: "s-new" }); });
  expect(api.createShot).toHaveBeenCalledTimes(1);
  expect(navigate).not.toHaveBeenCalled();
});

it("defaults to the shot-row editing view with search, status filters and task queue entry", async () => {
  window.localStorage.clear();
  api.workbench.mockResolvedValue(workbenchFromContexts());
  api.runGet.mockResolvedValue(run("SUCCEEDED", 1, 1));
  const navigate = vi.fn();
  render(<StoryboardWorkbench route={route} navigate={navigate} renderRuns={() => <p>runs</p>} />);
  const rows = await screen.findByRole("region", { name: "分镜编辑" });
  expect(within(rows).getByRole("article", { name: /镜头01/ })).toBeTruthy();
  expect(within(rows).getByLabelText("搜索分镜")).toBeTruthy();
  expect(within(rows).getByRole("group", { name: "状态筛选" })).toBeTruthy();
  fireEvent.click(within(rows).getByRole("button", { name: "任务队列" }));
  expect(await screen.findByRole("dialog", { name: "任务队列与运行记录" })).toBeTruthy();
  expect(navigate).not.toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "分镜模式" }).getAttribute("aria-pressed")).toBe("true");
});

it("background polling preserves existing buttons while manual refresh still locks them", async () => {
  window.localStorage.setItem("ai-studio.storyboard.view", "shots");
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const current = (id: string | null) => { const c = context(id); return c.selectedShot ? { ...c, selectedShot: { ...c.selectedShot, selectionRef: "video-selection" } } : c; };
  const board = () => workbenchFrom(current);
  api.workbench.mockResolvedValue(board());
  api.runList.mockResolvedValue({ items: [run("RUNNING", 0, 1)], nextCursor: null, coverage: "" });
  api.runGet.mockResolvedValue(run("RUNNING", 0, 1));
  await act(async () => { render(<StoryboardWorkbench route={route} navigate={vi.fn()} />); });
  const idleRow = screen.getByRole("article", {name:/镜头03/});
  expect(within(screen.getByRole("article",{name:/镜头02/})).getByRole<HTMLButtonElement>("button",{name:"生成视频"}).disabled).toBe(true);
  const button = within(idleRow).getByRole<HTMLButtonElement>("button", {name:"生成视频"});
  const create = screen.getByRole<HTMLButtonElement>("button", { name: "+ 新建镜头" });
  expect(button.disabled).toBe(false);
  let release!: (value: ReturnType<typeof board>) => void;
  const hold = () => { const pending = new Promise<ReturnType<typeof board>>(r => { release = r; }); api.workbench.mockReturnValue(pending); };
  const reads = api.workbench.mock.calls.length;
  await act(async () => { await vi.advanceTimersByTimeAsync(8000); });
  expect(api.workbench).toHaveBeenCalledTimes(reads);
  expect(button.disabled).toBe(false); expect(create.disabled).toBe(false);
  expect(button).toBe(within(idleRow).getByRole("button", { name: "生成视频" }));
  hold(); fireEvent.click(screen.getByRole("button", { name: "刷新" }));
  expect(button.disabled).toBe(true); expect(create.disabled).toBe(true);
  await act(async () => { release(board()); });
  expect(button.disabled).toBe(false);
  expect(api.generate).not.toHaveBeenCalled();
});

it("coalesces progress reads, retains invalidation during slow IPC, and disposes pending reads on unmount", async () => {
  vi.useFakeTimers();
  api.workbench.mockResolvedValue(workbenchFrom(id => idleContext(id, false)));
  await act(async () => { render(<StoryboardWorkbench route={route} navigate={vi.fn()} />); });
  const reads = () => api.workbench.mock.calls.length;
  const create = screen.getByRole<HTMLButtonElement>("button", { name: "+ 新建镜头" });
  let release!: (value: ReturnType<typeof workbenchFrom>) => void;
  api.workbench.mockImplementation(() => new Promise(r => { release = r; }));
  act(() => { invalidateRuns("other"); for (let i = 0; i < 20; i++) invalidateRuns("p"); });
  expect(reads()).toBe(1);
  await act(async () => { await vi.advanceTimersByTimeAsync(500); });
  expect(reads()).toBe(2); expect(create.disabled).toBe(false);
  act(() => { for (let i = 0; i < 20; i++) invalidateRuns("p"); });
  await act(async () => { await vi.advanceTimersByTimeAsync(2000); });
  expect(reads()).toBe(2);
  api.workbench.mockResolvedValue(workbenchFrom(id => idleContext(id, false)));
  await act(async () => { release(workbenchFrom(id => idleContext(id, false))); await vi.advanceTimersByTimeAsync(500); });
  expect(reads()).toBe(3);
  act(() => { invalidateRuns("p"); });
  cleanup();
  await act(async () => { await vi.advanceTimersByTimeAsync(10000); invalidateRuns("p"); });
  expect(reads()).toBe(3); expect(vi.getTimerCount()).toBe(0);
  expect(api.generate).not.toHaveBeenCalled();
});

it("old-project completion cannot release the new project's read lock or overwrite its shots", async () => {
  vi.useFakeTimers();
  let oldRelease!: (value: ReturnType<typeof workbenchFrom>) => void;
  let nextRelease!: (value: ReturnType<typeof workbenchFrom>) => void;
  api.workbench.mockImplementation((projectId: string) => new Promise(r => { if (projectId === "p") oldRelease = r; else nextRelease = r; }));
  // workbench(projectId, stage, limit) — match client signature via mockImplementation args
  api.workbench.mockImplementation((projectId: string) => new Promise(r => { if (projectId === "p") oldRelease = r; else nextRelease = r; }) as any);
  api.runGet.mockImplementation(async (projectId: string) => ({...run("SUCCEEDED",1,1),projectId}));
  const view = render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  view.rerender(<StoryboardWorkbench route={{ ...route, projectId: "next" }} navigate={vi.fn()} />);
  act(() => invalidateRuns("next"));
  await act(async () => { oldRelease(workbenchFrom(context, "p")); await vi.advanceTimersByTimeAsync(1000); });
  expect(api.workbench.mock.calls.filter(([p]) => p === "next")).toHaveLength(1);
  api.workbench.mockImplementation(async (projectId: string) => workbenchFrom(context, projectId));
  await act(async () => { nextRelease(workbenchFrom(context, "next")); await vi.advanceTimersByTimeAsync(500); });
  expect(screen.getByRole("article", { name: "镜头01" })).toBeTruthy();
  expect(api.workbench.mock.calls.filter(([p]) => p === "next")).toHaveLength(2);
  expect(api.generate).not.toHaveBeenCalled();
});

it("folder import opens in the workbench, preserves navigation and reuses the existing queue route", async () => {
  api.get.mockImplementation(async (_p:string,id:string|null)=>context(id));api.runGet.mockResolvedValue(run("SUCCEEDED",1,1));
  const navigate=vi.fn();const renderFolderImport=vi.fn((props:{onCancel:()=>void;onOpenQueue:(id:string)=>void;onImported:(shotIds:readonly string[])=>unknown})=><section aria-label="folder pane"><button onClick={()=>props.onOpenQueue("prepared")}>查看新批次</button><button onClick={props.onCancel}>返回分镜</button></section>);
  render(<StoryboardWorkbench route={route} navigate={navigate} renderFolderImport={renderFolderImport} renderRuns={r=><p>{r.run?.id}</p>}/>);
  await screen.findByRole("article",{name:"镜头01"});fireEvent.click(screen.getByRole("button",{name:"导入分镜脚本"}));expect(screen.getByRole("region",{name:"folder pane"})).toBeTruthy();expect(navigate).not.toHaveBeenCalled();
  expect(renderFolderImport.mock.calls[0][0]).toMatchObject({projectId:"p"});fireEvent.click(screen.getByRole("button",{name:"查看新批次"}));expect(screen.getByText("prepared")).toBeTruthy();expect(screen.queryByRole("region",{name:"folder pane"})).toBeNull();expect(api.generate).not.toHaveBeenCalled();
});


it("shows newly imported shots in Create when the new batch is on a later page", async () => {
  const shotSummaries = Array.from({ length: 60 }, (_, ordinal) => ({
    id: `old-${ordinal}`, projectId: "p", name: `旧镜头 ${ordinal + 1}`, ordinal,
  }));
  const imported = [0, 1].map(i => ({
    id: `imported-${i}`, projectId: "p", name: `新导入镜头 ${i + 1}`, ordinal: 60 + i,
  }));
  api.generatorsList.mockResolvedValue([]);
  api.workbench.mockImplementation(async (_project: string, _stage: string, limit: number, offset = 0) => {
    const overview = shotSummaries.map(summary => ({
      shot: { summary, prompt: "保留提示词", selectionRef: null, values: {}, referenceAssetIds: [], selectedResultId: null, recentRun: null },
      candidates: [],
    }));
    return { projectId: "p", projectName: "P", stage: "video", shots: [...shotSummaries], overview, items: overview.slice(offset, offset + limit), truncated: Math.max(0, overview.length - offset - limit) };
  });
  api.shotsList.mockImplementation(async () => [...shotSummaries]);
  api.folderPick.mockResolvedValue({
    sessionId: "import-preview", previewVersion: 1, nameSuffix: null, displayRootName: "fixture", manifestSha256: "test",
    formatSource: "manifest", shotCount: 2, validCount: 2, errorCount: 0, warningCount: 0, maxQueueItems: 100,
    createQueueDefault: true, characters: [], errors: [], warnings: [],
    rows: imported.map((s, i) => ({
      rowKey: s.id, rowNumber: i + 1, name: s.name, mode: "text", prompt: "保留提示词",
      promptPreview: "保留提示词", promptSections: {}, referencePreview: [], durationSeconds: 5,
      width: 1280, height: 720, referenceCount: 0, entityNames: [], errors: [], warnings: [],
    })),
  });
  api.folderDiscard.mockResolvedValue(undefined);
  api.folderCommit.mockImplementation(async () => {
    shotSummaries.push(...imported);
    return {
      outcome: "completed", createdShotIds: imported.map(s => s.id), createdRows: imported.map(s => ({ rowKey: s.id, shotId: s.id, name: s.name })),
      createdEntityIds: [], importedAssetIds: [], batchId: null, itemCount: 0, autoStarted: false,
      residual: { shotIds: [], entityIds: [], assetIds: [], batchId: null }, warnings: [], compensationErrors: [],
    };
  });

  render(<StoryboardWorkbench route={route} navigate={vi.fn()} renderFolderImport={props => <FolderBatchImportDialog {...props} />} />);
  await screen.findByRole("article", { name: "旧镜头 1" });
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "旧镜头" } });
  fireEvent.click(screen.getByRole("button", { name: "待选用" }));
  fireEvent.click(screen.getByRole("button", { name: "导入分镜脚本" }));
  fireEvent.click(screen.getByRole("button", { name: "选择文件夹" }));
  await screen.findByText("fixture");
  fireEvent.click(screen.getByRole("checkbox", { name: "创建待启动批次" }));
  fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
  await screen.findByRole("heading", { name: "导入完成" });
  await waitFor(() => expect(screen.getByRole("button", { name: "关闭" })).toHaveProperty("disabled", false));
  fireEvent.click(screen.getByRole("button", { name: "返回分镜逐镜编辑" }));

  expect(await screen.findByRole("article", { name: "新导入镜头 1" })).toBeTruthy();
  expect(screen.getByRole("article", { name: "新导入镜头 2" })).toBeTruthy();
  expect(screen.getByRole("searchbox")).toHaveProperty("value", "");
  expect(screen.getByRole("button", { name: "全部" }).getAttribute("aria-pressed")).toBe("true");
  expect(api.workbench).toHaveBeenCalledWith("p", "video", 60, 60);
  expect(api.folderCommit).toHaveBeenCalledTimes(1);
  expect(api.generate).not.toHaveBeenCalled();
});

it.each([true,false])("import receipt opens the exact Shot through guarded navigation (allowed=%s)", async allowed => {
  api.get.mockImplementation(async (_p:string,id:string|null)=>context(id));api.runGet.mockResolvedValue(run("SUCCEEDED",1,1));
  const navigate=vi.fn(()=>allowed);
  const renderFolderImport=(props:{onOpenShot:(id:string)=>unknown})=><section aria-label="per-shot receipt"><button onClick={()=>void props.onOpenShot("s2")}>编辑导入镜头</button></section>;
  render(<StoryboardWorkbench route={route} navigate={navigate} renderFolderImport={renderFolderImport}/>);
  await screen.findByRole("article",{name:"镜头01"});fireEvent.click(screen.getByRole("button",{name:"导入分镜脚本"}));
  fireEvent.click(screen.getByRole("button",{name:"编辑导入镜头"}));
  expect(navigate).toHaveBeenCalledWith({kind:"create",projectId:"p",stage:"video",shotId:"s2"});
  await waitFor(()=>expect(Boolean(screen.queryByRole("region",{name:"per-shot receipt"}))).toBe(!allowed));
  expect(api.generate).not.toHaveBeenCalled();
});

it("a failed import receipt Shot navigation keeps the receipt open and shows a Chinese error", async () => {
  api.get.mockImplementation(async (_p:string,id:string|null)=>context(id));api.runGet.mockResolvedValue(run("SUCCEEDED",1,1));
  const navigate=vi.fn(async()=>{throw {code:"PROJECT_SCOPE_VIOLATION",message:"镜头不属于当前项目"};});
  const renderFolderImport=(props:{onOpenShot:(id:string)=>unknown})=><section aria-label="per-shot receipt"><button onClick={()=>void props.onOpenShot("s2")}>编辑导入镜头</button></section>;
  render(<StoryboardWorkbench route={route} navigate={navigate} renderFolderImport={renderFolderImport}/>);
  await screen.findByRole("article",{name:"镜头01"});fireEvent.click(screen.getByRole("button",{name:"导入分镜脚本"}));
  fireEvent.click(screen.getByRole("button",{name:"编辑导入镜头"}));
  expect((await screen.findByRole("alert")).textContent).toMatch(/^无法打开镜头：/);
  expect(screen.getByRole("region",{name:"per-shot receipt"})).toBeTruthy();expect(api.generate).not.toHaveBeenCalled();
});

it("opens the exact saved failed-start batch from its real storyboard row, without retry or external navigation", async () => {
  window.localStorage.setItem("ai-studio.storyboard.view", "shots");
  const summary = { id: "s1", name: "镜头01", ordinal: 0 };
  const ref = { source: "queue-batch", id: "saved-start-failed" } as const;
  api.workbench.mockResolvedValue({ projectId: "p", projectName: "P", stage: "video", shots: [summary], truncated: 0, items: [{ shot: { summary, prompt: "Walk slowly", selectionRef: "row-gen", values: {}, referenceAssetIds: [], selectedResultId: null, recentRun: null }, candidates: [] }] });
  api.generatorsList.mockResolvedValue([{ selectionRef: "row-gen", name: "T2V", mode: "T2V", mediaKind: "video", availability: true, fields: [] }]);
  api.readinessGet.mockResolvedValue({ ready: true, issues: [], fieldErrors: [], actions: [] });
  api.generate.mockResolvedValueOnce({ accepted: true, runRef: ref, startOutcome: "FAILED_TO_START", startIssue: { code: "RUNTIME_BLOCKED", message: "blocked", details: {} } });
  const navigate = vi.fn(), renderRuns = vi.fn((r: {run?: {id:string}}) => <p>运行 {r.run?.id}</p>);
  render(<StoryboardWorkbench route={route} navigate={navigate} renderRuns={renderRuns} />);
  const generate = await screen.findByRole("button", { name: "生成视频" });
  await waitFor(() => expect(generate.hasAttribute("disabled")).toBe(false));
  fireEvent.click(generate);
  await screen.findByText("运行已保存，启动失败");
  fireEvent.click(screen.getByRole("button", { name: "查看已保存运行" }));
  expect(renderRuns.mock.calls[0][0]).toEqual({ kind: "runs", projectId: "p", run: ref });
  expect(navigate).not.toHaveBeenCalled();
  expect(api.generate).toHaveBeenCalledTimes(1);
});
it("locates a global metadata match on its detail page without navigating into the editor",async()=>{
 window.localStorage.setItem('ai-studio.storyboard.view','shots');
 const all=Array.from({length:65},(_,i)=>({id:`all-${i}`,name:`分镜${i+1}`,ordinal:i}));
 const overview=all.map(summary=>({shot:{...context("s3").selectedShot!,summary,recentRun:null,prompt:`script ${summary.name}`},candidates:[]}));
 api.workbench.mockImplementation(async(_p,_s,_l,offset=0)=>({...workbenchFrom(context,'p'),shots:all,items:overview.slice(offset,offset+60),overview,truncated:Math.max(0,65-offset-60)}));
 const navigate=vi.fn();render(<StoryboardWorkbench route={route} navigate={navigate}/>);
 const search=await screen.findByLabelText('搜索分镜');
 expect(screen.queryAllByLabelText(/移至镜号$/)).toHaveLength(0);
 fireEvent.change(search,{target:{value:'分镜65'}});
 fireEvent.click(screen.getByRole('button',{name:/定位分镜65/}));
 await waitFor(()=>expect(api.workbench).toHaveBeenCalledWith('p','video',60,60));
 const located = await screen.findByRole('article',{name:/分镜 65 分镜65/});
 fireEvent.click(within(located).getByRole('button',{name:'移至镜号'}));
 expect(screen.getAllByLabelText(/移至镜号$/)).toHaveLength(1);
 expect(within(screen.getByLabelText('分镜65 移至镜号')).getAllByRole('option')).toHaveLength(65);
 expect(navigate).not.toHaveBeenCalled();expect(api.generate).not.toHaveBeenCalled();
});

it('AUDIT-R03 A successful new-Shot refresh must survive an already in-flight background read',async()=>{
 window.localStorage.setItem('ai-studio.storyboard.view','shots');api.generatorsList.mockResolvedValue([]);api.runGet.mockResolvedValue(run('SUCCEEDED',1,1));
 const initial=workbenchFromContexts(),summary={id:'new-s4',name:'新镜头04',ordinal:4};
 const updated={...initial,shots:[...initial.shots,summary],items:[...initial.items,{shot:{...initial.items[0].shot,summary,prompt:'',recentRun:null,selectedResultId:null},candidates:[]}]};
 let release!:(value:typeof initial)=>void;const old=new Promise<typeof initial>(r=>release=r);
 api.workbench.mockReset().mockResolvedValueOnce(initial).mockReturnValueOnce(old).mockResolvedValue(updated);api.createShot.mockResolvedValue(summary);
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 const add=await screen.findAllByRole('button',{name:'末尾新建分镜'});await waitFor(()=>expect(add[0].hasAttribute('disabled')).toBe(false));
 act(()=>invalidateRuns('p'));await waitFor(()=>expect(api.workbench).toHaveBeenCalledTimes(2));
 fireEvent.click(add[0]);await waitFor(()=>expect(api.createShot).toHaveBeenCalledTimes(1));
 await act(async()=>{release(initial);await old;});
 // Allow a legitimate deferred UI refresh (the existing event debounce is 500ms).
 try { await screen.findByLabelText('新镜头04 名称'); } catch { /* record stale view below; final assertions remain RED */ }
 const beforeManual={reads:api.workbench.mock.calls.length,newShotVisible:!!screen.queryByLabelText('新镜头04 名称')};
 fireEvent.click(screen.getByRole('button',{name:'刷新'}));await screen.findByLabelText('新镜头04 名称');
 console.log('R03 '+JSON.stringify({beforeManual,manualRefreshRestored:true,totalReads:api.workbench.mock.calls.length}));expect(api.generate).not.toHaveBeenCalled();
 expect(beforeManual.reads,'mutation refresh must be queued, not silently dropped by the read lock').toBe(3);
 expect(beforeManual.newShotVisible).toBe(true);
});
it('CONTROL explicit manual refresh displays newly created read-model data',async()=>{
 const initial=workbenchFromContexts(),summary={id:'manual-s4',name:'手动刷新镜头',ordinal:4};api.runGet.mockResolvedValue(run('SUCCEEDED',1,1));
 const updated={...initial,shots:[...initial.shots,summary],items:[...initial.items,{shot:{...initial.items[0].shot,summary,prompt:'',recentRun:null,selectedResultId:null},candidates:[]}]};
 api.workbench.mockReset().mockResolvedValueOnce(initial).mockResolvedValue(updated);
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);await screen.findByRole('article',{name:'镜头01'});fireEvent.click(screen.getByRole('button',{name:'刷新'}));await screen.findByRole('article',{name:'手动刷新镜头'});expect(api.workbench).toHaveBeenCalledTimes(2);expect(api.generate).not.toHaveBeenCalled();
});

it("pages bounded Shot details without generating and preserves the full name index", async()=>{
 const all=Array.from({length:61},(_,i)=>({id:`page-${i}`,name:`分页镜头${i}`,ordinal:i}));
 api.workbench.mockImplementation(async(_p,_stage,_limit,offset=0)=>({projectId:"p",projectName:"P",stage:"video",shots:all,items:all.slice(offset,offset+60).map(summary=>({shot:{summary,prompt:"",selectionRef:null,values:{},referenceAssetIds:[],selectedResultId:null,recentRun:null},candidates:[]})),truncated:Math.max(0,all.length-offset-60)}));
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 const next=await screen.findByRole("button",{name:"下一页镜头"});await waitFor(()=>expect(next.hasAttribute("disabled")).toBe(false));fireEvent.click(next);
 await waitFor(()=>expect(api.workbench).toHaveBeenCalledWith("p","video",60,60));expect(await screen.findByRole("article",{name:"分页镜头60"})).toBeTruthy();expect(api.generate).not.toHaveBeenCalled();
});

it("moves only through the authoritative complete Shot ordering, not local display order",async()=>{
 localStorage.setItem("ai-studio.storyboard.view","shots");
 api.shotsList.mockResolvedValue(shots.map(s=>({...s,projectId:"p"})));api.shotsReorder.mockResolvedValue([]);
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 const row=await screen.findByRole("article",{name:"分镜 2 镜头02"});fireEvent.click(within(row).getByRole("button",{name:"上移"}));
 await waitFor(()=>expect(api.shotsReorder).toHaveBeenCalledWith("p",["s2","s1","s3"]));expect(api.generate).not.toHaveBeenCalled();
});
it("inserts after the requested Shot using a fresh full order and never starts production",async()=>{
 localStorage.setItem("ai-studio.storyboard.view","shots");api.createShot.mockResolvedValue({id:"inserted",name:"新镜头",ordinal:4});
 api.shotsList.mockResolvedValue([...shots.map(s=>({...s,projectId:"p"})),{id:"inserted",projectId:"p",ordinal:4}]);api.shotsReorder.mockResolvedValue([]);
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 const row=await screen.findByRole("article",{name:"分镜 2 镜头02"});fireEvent.click(within(row).getByRole("button",{name:"在此后插入"}));
 await waitFor(()=>expect(api.shotsReorder).toHaveBeenCalledWith("p",["s1","s2","inserted","s3"]));expect(api.generate).not.toHaveBeenCalled();
});

it("retains the insert failure receipt even after the automatic successful list refresh",async()=>{
 localStorage.setItem("ai-studio.storyboard.view","shots");api.createShot.mockResolvedValue({id:"retained",name:"已创建",ordinal:4});api.shotsList.mockRejectedValue({code:"PROJECT_READ_FAILED"});
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);const row=await screen.findByRole("article",{name:"分镜 2 镜头02"});
 const reads=api.workbench.mock.calls.length;fireEvent.click(within(row).getByRole("button",{name:"在此后插入"}));
 await waitFor(()=>expect(api.workbench.mock.calls.length).toBeGreaterThan(reads));
 expect((await screen.findByRole("alert")).textContent).toContain("新镜头已创建；排序未完成");expect(api.generate).not.toHaveBeenCalled();
});

it("advances A to B to C using real pending-review facts, including an already selected B",async()=>{
 const board=workbenchFromContexts();board.items=board.items.map((it,i)=>({...it,shot:{...it.shot,recentRun:{source:"task" as const,id:`review-${i}`},selectedResultId:i===1?`review-video-${i}`:null},candidates:[{id:`review-video-${i}`,name:`候选${i}`,mediaKind:"video" as const,selected:i===1}]}));
 api.workbench.mockResolvedValue(board);api.runGet.mockImplementation(async(_p,ref)=>({...run("SUCCEEDED",1,1),ref}));api.resultsGet.mockImplementation(async(_p,ref)=>[{assetId:`review-video-${ref.id.split("-").pop()}`,name:"video",mediaKind:"video",assetExists:true,reviewState:"PENDING",reviewRevision:0,selectedShotIds:[]}]);
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);const card=await screen.findByRole("article",{name:"镜头01"});fireEvent.click(within(card).getByRole("button",{name:"审核"}));
 let dialog=await screen.findByRole("dialog",{name:"审核 镜头01"});fireEvent.click(within(dialog).getByRole("button",{name:"下一个待审核镜头"}));
 dialog=await screen.findByRole("dialog",{name:"审核 镜头02"});fireEvent.click(within(dialog).getByRole("button",{name:"下一个待审核镜头"}));
 dialog=await screen.findByRole("dialog",{name:"审核 镜头03"});fireEvent.click(within(dialog).getByRole("button",{name:"下一个待审核镜头"}));expect(await within(dialog).findByText(/已到本页末尾/)).toBeTruthy();expect(api.resultReview).not.toHaveBeenCalled();expect(api.selectResult).not.toHaveBeenCalled();expect(api.generate).not.toHaveBeenCalled();
});
it.each(["insert","move"] as const)("locates the acknowledged %s target beyond page60 and shows a success receipt",async(action)=>{
 localStorage.setItem("ai-studio.storyboard.view","shots");let ordered=Array.from({length:61},(_,i)=>({id:`boundary-${i}`,projectId:"p",name:`边界镜头${i}`,ordinal:i}));
 api.shotsList.mockImplementation(async()=>ordered);api.shotsReorder.mockImplementation(async(_p,ids:string[])=>{ordered=ids.map((id,i)=>({...ordered.find(s=>s.id===id)!,ordinal:i}));return ordered;});
 api.createShot.mockImplementation(async()=>{const item={id:"inserted-boundary",projectId:"p",name:"新镜头",ordinal:ordered.length};ordered.push(item);return item;});
 api.workbench.mockImplementation(async(_p,_stage,_limit,offset=0)=>({projectId:"p",projectName:"P",stage:"video",shots:ordered,items:ordered.slice(offset,offset+60).map(summary=>({shot:{summary,prompt:"",selectionRef:null,values:{},referenceAssetIds:[],selectedResultId:null,recentRun:null},candidates:[]})),truncated:Math.max(0,ordered.length-offset-60)}));
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);const row=await screen.findByRole("article",{name:"分镜 60 边界镜头59"});fireEvent.click(within(row).getByRole("button",{name:action==="insert"?"在此后插入":"下移"}));
 await waitFor(()=>expect(api.workbench).toHaveBeenCalledWith("p","video",60,60));expect(await screen.findByText(new RegExp(`${action==="insert"?"新镜头已插入":"镜头已移动"}：第 61 镜，第 2 页`))).toBeTruthy();const target=document.getElementById(`storyboard-shot-${action==="insert"?"inserted-boundary":"boundary-59"}`);expect(target?.getAttribute("data-focused")).toBe("true");expect(api.generate).not.toHaveBeenCalled();
});
it("labels running one-video work as processed items rather than a misleading inference 0 percent",async()=>{
 api.workbench.mockResolvedValue(workbenchFromContexts());api.runGet.mockResolvedValue(run("RUNNING",0,1));render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 expect((await screen.findAllByLabelText("已处理 0/1 项")).length).toBeGreaterThan(0);expect(screen.queryByText("0%")).toBeNull();expect(api.generate).not.toHaveBeenCalled();
});

it("shows per-shot export failures, keeps the mapping receipt and can copy the destination",async()=>{
 api.exportSelected.mockResolvedValue({exported:1,failed:1,directory:"D:/owned-export",entries:[{ordinal:1,shotId:"s2",shotName:"Second",assetId:"a2",fileName:null,error:"source missing"}],manifestError:null,openError:"Explorer unavailable"});const copy=vi.fn().mockResolvedValue(undefined);Object.defineProperty(navigator,"clipboard",{configurable:true,value:{writeText:copy}});render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);await screen.findByLabelText("镜头统计");fireEvent.click(screen.getByRole("checkbox",{name:"导出后打开目录"}));fireEvent.click(screen.getByRole("button",{name:"导出全项目已选用视频"}));expect(await screen.findByText(/Second：source missing/)).toBeTruthy();expect(screen.getByText("Explorer unavailable")).toBeTruthy();expect(api.exportSelected).toHaveBeenCalledWith("p",true);fireEvent.click(screen.getByRole("button",{name:"复制导出路径"}));await waitFor(()=>expect(copy).toHaveBeenCalledWith("D:/owned-export"));expect(api.generate).not.toHaveBeenCalled();
});

it("returns to the remaining page after the last shot on page two is removed", async () => {
  const summaries = Array.from({ length: 61 }, (_, i) => ({ id: `page-shot-${i}`, name: `分页镜头${i + 1}`, ordinal: i + 1 }));
  let current = summaries;
  const item = (summary: (typeof summaries)[number]) => ({
    shot: { summary, prompt: "A robot walks.", selectionRef: null, values: {}, referenceAssetIds: [], selectedResultId: null, recentRun: null },
    candidates: [],
  });
  api.workbench.mockImplementation(async (_project: string, _stage: string, limit: number, offset = 0) => ({
    projectId: "p", projectName: "P", stage: "video", shots: current,
    overview: current.map(item), items: current.slice(offset, offset + limit).map(item),
    truncated: Math.max(0, current.length - offset - limit),
  }));
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  await screen.findByRole("article", { name: "分页镜头1" });
  fireEvent.click(screen.getByRole("button", { name: "下一页镜头" }));
  await screen.findByRole("article", { name: "分页镜头61" });

  current = summaries.slice(0, 60);
  fireEvent.click(screen.getByRole("button", { name: "刷新" }));
  expect(await screen.findByRole("article", { name: "分页镜头1" })).toBeTruthy();
  expect(screen.queryByText("开始你的第一个镜头")).toBeNull();
  expect(screen.queryByRole("button", { name: "上一页镜头" })).toBeNull();
});

it("R13: an unbound DISPATCHING queue item is queued, not available for generation", async () => {
  localStorage.setItem("ai-studio.storyboard.view", "shots");
  const board = workbenchFrom(id => idleContext(id, false));
  board.items = board.items.map(item => ({ ...item, shot: { ...item.shot, selectionRef: "sel" } }));
  api.workbench.mockResolvedValue(board);
  api.generatorsList.mockResolvedValue([{ selectionRef: "sel", name: "H3", mode: "T2V", version: "1", availability: true, fields: [] }]);
  const queue = { ...run("RUNNING", 0, 1), detail: { sources: [], inputs: [{ shotId: "s3", taskId: null, itemId: "dispatching", executionStatus: "DISPATCHING" }] } };
  api.runList.mockResolvedValue({ items: [queue], nextCursor: null, coverage: "FINITE" });
  api.runGet.mockResolvedValue(queue);
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  const card = await screen.findByRole("article", { name: /分镜 .* 镜头03/ });
  expect(card.getAttribute("data-status")).toBe("QUEUED");
  expect(within(card).getByRole("button", { name: "生成视频" }).hasAttribute("disabled")).toBe(true);
  expect(api.generate).not.toHaveBeenCalled();
});

it("R20: next review finds an older pending Task when the latest run failed without outputs",async()=>{
 const board=workbenchFromContexts();board.items=board.items.map((item,i)=>({...item,shot:{...item.shot,recentRun:{source:"task" as const,id:`latest-${i}`}},candidates:[{id:`candidate-${i}`,name:`video-${i}`,mediaKind:"video" as const,selected:false}]}));
 api.workbench.mockResolvedValue(board);api.runGet.mockImplementation(async(_p,ref)=>({...run(ref.id==="latest-1"?"FAILED":"SUCCEEDED",1,1),ref}));
 api.resultsGet.mockImplementation(async(_p,ref)=>ref.id==="latest-1"?[]:[{assetId:ref.id==="older-b"?"candidate-1":"candidate-0",name:ref.id==="older-b"?"旧待审结果":"首镜结果",mediaKind:"video",assetExists:true,availability:"available",reviewState:"PENDING",reviewRevision:0,selectedShotIds:[]}]);
 api.shotsList.mockResolvedValue([{id:"s2",projectId:"p",generationLinks:[{id:"link-old",stage:"video",taskId:"older-b",createdAt:"2026-01-01"}]}]);
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);
 fireEvent.click(within(await screen.findByRole("article",{name:"镜头01"})).getByRole("button",{name:"审核"}));
 fireEvent.click(within(await screen.findByRole("dialog",{name:"审核 镜头01"})).getByRole("button",{name:"下一个待审核镜头"}));
 const dialog=await screen.findByRole("dialog",{name:"审核 镜头02"});expect(await within(dialog).findByText("旧待审结果")).toBeTruthy();
 expect(api.runGet).toHaveBeenCalledWith("p",{source:"task",id:"older-b"});expect(api.resultReview).not.toHaveBeenCalled();expect(api.selectResult).not.toHaveBeenCalled();
});
it("R21: same RunRef reloads candidates without retaining the previous candidate set",async()=>{
 const makeItem=(id:string)=>({id:"s2",name:"镜头02",ordinal:2,status:"REVIEW" as const,shot:context("s2").selectedShot,run:run("SUCCEEDED",1,1),candidates:[{id,name:id,mediaKind:"video" as const,selected:false}]});
 api.resultsGet.mockImplementation(async()=>["old","new"].map(id=>({assetId:id,name:`result-${id}`,mediaKind:"video",assetExists:true,reviewState:"PENDING",reviewRevision:0,selectedShotIds:[]})));
 const props={projectId:"p",onClose:vi.fn(),onChanged:vi.fn(),onEdit:vi.fn()};
 const {rerender}=render(<ShotReviewDialog {...props} item={makeItem("old")}/>);await screen.findByText("result-old");
 rerender(<ShotReviewDialog {...props} item={makeItem("new")}/>);await screen.findByText("result-new");expect(screen.queryByText("result-old")).toBeNull();expect(api.resultsGet).toHaveBeenCalledTimes(2);
});
it.each(["missing","unavailable"])("R22: %s candidate has no approval or selection action",async availability=>{
 const item={id:"s2",name:"镜头02",ordinal:2,status:"REVIEW" as const,shot:context("s2").selectedShot,run:run("SUCCEEDED",1,1),candidates:[{id:"bad",name:"bad",mediaKind:"video" as const,selected:false}]};
 api.resultsGet.mockResolvedValue([{assetId:"bad",name:"missing-video",mediaKind:"video",assetExists:true,availability,reviewState:"PENDING",reviewRevision:0,selectedShotIds:[]}]);
 render(<ShotReviewDialog projectId="p" item={item} onClose={vi.fn()} onChanged={vi.fn()} onEdit={vi.fn()}/>);await screen.findByText("missing-video");
 expect(screen.queryByRole("button",{name:"通过"})).toBeNull();expect(screen.getByRole("button",{name:"选为结果"}).hasAttribute("disabled")).toBe(true);expect(api.selectResult).not.toHaveBeenCalled();
});
it("R51: pending reorder disables insertion rather than silently dropping a second operation",async()=>{
 localStorage.setItem("ai-studio.storyboard.view","shots");api.shotsList.mockResolvedValue(shots.map(s=>({...s,projectId:"p"})));
 let resolve!:(v:unknown)=>void;api.shotsReorder.mockReturnValueOnce(new Promise(r=>{resolve=r;}));
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);const row=await screen.findByRole("article",{name:"分镜 2 镜头02"});fireEvent.click(within(row).getByRole("button",{name:"上移"}));
 await waitFor(()=>expect(api.shotsReorder).toHaveBeenCalled());expect(within(row).getByRole("button",{name:"在此后插入"}).hasAttribute("disabled")).toBe(true);expect(api.createShot).not.toHaveBeenCalled();await act(async()=>resolve([]));
});
it("R61: a successful export clears the preceding failed export error",async()=>{
 api.exportSelected.mockRejectedValueOnce({code:"INVALID_INPUT",message:"选用结果已变化，请重新导出。"}).mockResolvedValue({exported:1,failed:0,directory:"owned-export",entries:[],manifestError:null,openError:null});
 render(<StoryboardWorkbench route={route} navigate={vi.fn()}/>);await screen.findByLabelText("镜头统计");const button=screen.getByRole("button",{name:"导出全项目已选用视频"});fireEvent.click(button);
 await screen.findByText("选用结果已变化，请重新导出。");fireEvent.click(button);await waitFor(()=>expect(api.exportSelected).toHaveBeenCalledTimes(2));await waitFor(()=>expect(screen.queryByText("选用结果已变化，请重新导出。")).toBeNull());
});

it("clones a shot using one authoritative operation and focuses the inserted shot", async () => {
  localStorage.setItem("ai-studio.storyboard.view", "shots");
  api.cloneShot.mockResolvedValue({ id: "s-clone", name: "镜头01 副本", ordinal: 1 });
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  const card = await screen.findByRole("article", { name: /分镜 .* 镜头01/ });
  fireEvent.click(within(card).getByRole("button", { name: "复制此镜" }));
  await screen.findByText(/镜头已复制插入：第 2 镜/);
  expect(api.cloneShot).toHaveBeenCalledWith("p", "s1");
  expect(api.createShot).not.toHaveBeenCalled();
  expect(api.shotsReorder).not.toHaveBeenCalled();
  expect(api.updateShot).not.toHaveBeenCalled();
  expect(api.inputsSave).not.toHaveBeenCalled();
  expect(api.generate).not.toHaveBeenCalled();
});

it("shares search and status filters across grid and list views and offers prev/next shot buttons when editing", async () => {
  const navigate = vi.fn().mockResolvedValue(true);
  const { rerender } = render(<StoryboardWorkbench route={route} navigate={navigate} />);
  await screen.findByRole("article", { name: "镜头01" });
  fireEvent.change(screen.getByLabelText("搜索分镜"), { target: { value: "镜头02" } });
  expect(screen.queryByRole("article", { name: "镜头01" })).toBeNull();
  expect(screen.getByRole("article", { name: "镜头02" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "列表模式" }));
  expect(screen.queryByRole("row", { name: "镜头01" })).toBeNull();
  expect(screen.getByRole("row", { name: "镜头02" })).toBeTruthy();

  rerender(<StoryboardWorkbench route={{ ...route, shotId: "s2" }} navigate={navigate} />);
  expect(await screen.findByLabelText("当前镜号进度")).toHaveProperty("textContent", "第 2 / 3 镜");
  fireEvent.click(screen.getByRole("button", { name: "下一镜" }));
  await waitFor(() => expect(navigate).toHaveBeenCalledWith({ kind: "create", projectId: "p", stage: "video", shotId: "s3" }));
});

it("queues a refresh when STORY_ENTITIES_CHANGED arrives while workbench load is in flight", async () => {
  let resolveFirst!: (v: ReturnType<typeof workbenchFromContexts>) => void;
  api.workbench
    .mockImplementationOnce(() => new Promise(resolve => { resolveFirst = resolve; }))
    .mockResolvedValueOnce(workbenchFrom(id => {
      const base = context(id);
      return {
        ...base,
        selectedShot: base.selectedShot ? { ...base.selectedShot, prompt: `${base.selectedShot.summary.name} synced prompt` } : null,
      };
    }));

  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  await waitFor(() => expect(api.workbench).toHaveBeenCalledTimes(1));

  act(() => {
    window.dispatchEvent(new CustomEvent(STORY_ENTITIES_CHANGED, { detail: { projectId: "p" } }));
  });
  await act(async () => { resolveFirst(workbenchFromContexts()); });

  expect((await screen.findAllByText("镜头01 synced prompt")).length).toBeGreaterThan(0);
  expect(api.workbench).toHaveBeenCalledTimes(2);
});

it("collapses and expands left/right storyboard panels and shows cancelable library-intent prompt without shotId", async () => {
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  await screen.findByRole("article", { name: "镜头01" });
  expect(screen.queryByRole("complementary", { name: "剧集与场景" })).toBeNull();
  expect(screen.queryByRole("complementary", { name: "镜头详情与序列" })).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "展开目录" }));
  expect(screen.getByRole("complementary", { name: "剧集与场景" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "收起目录" }));
  expect(screen.queryByRole("complementary", { name: "剧集与场景" })).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "展开详情" }));
  expect(screen.getByRole("complementary", { name: "镜头详情与序列" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "收起详情" }));
  expect(screen.queryByRole("complementary", { name: "镜头详情与序列" })).toBeNull();

  act(() => {
    useStudioStore.getState().setPendingLibraryIntent({ kind: "prompt", projectId: "p", promptId: "prm-1", promptVersionId: "prv-1", text: "复用提示词", modelVersionId: null });
  });
  expect(await screen.findByText(/请先从左侧镜头列表选择要应用资源的目标镜头/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "取消复用" }));
  await waitFor(() => expect(useStudioStore.getState().pendingLibraryIntent).toBeUndefined());
});

it("displays consecutive 1-based shot numbers on ShotRowCard and clones into position + 1 when ordinals have gaps", async () => {
  localStorage.setItem("ai-studio.storyboard.view", "shots");
  const gappedShots = [{ id: "s1", name: "镜头甲", ordinal: 5 }, { id: "s2", name: "镜头乙", ordinal: 10 }];
  const gappedBoard = workbenchFrom(id => {
    const s = gappedShots.find(item => item.id === id) ?? null;
    return {
      projectId: "p", projectName: "P", stage: "video", shots: gappedShots, promptChoices: [], mediaInputs: [],
      selectedShot: s ? { summary: s, prompt: "", selectionRef: null, values: {}, referenceAssetIds: [], selectedResultId: null, recentRun: null } : null,
      candidates: [],
    };
  });
  api.workbench.mockResolvedValue(gappedBoard);
  api.cloneShot.mockResolvedValue({ id: "s-clone", name: "镜头甲 副本", ordinal: 6 });

  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  const firstCard = await screen.findByRole("article", { name: "分镜 1 镜头甲" });
  expect(screen.getByRole("article", { name: "分镜 2 镜头乙" })).toBeTruthy();

  fireEvent.click(within(firstCard).getByRole("button", { name: "复制此镜" }));
  expect(await screen.findByText(/镜头已复制插入：第 2 镜/)).toBeTruthy();
});

it("clamps long prompts in ShotDetail with an expand/collapse toggle", async () => {
  const longPrompt = "A sweeping cinematic tracking shot through a neon-lit rain-drenched cyberpunk alleyway with reflections shimmering across wet cobblestones. ".repeat(3).trim();
  const board = workbenchFrom(id => {
    const base = context(id);
    return {
      ...base,
      selectedShot: base.selectedShot ? { ...base.selectedShot, prompt: id === "s1" ? longPrompt : "short" } : null,
    };
  });
  api.workbench.mockResolvedValue(board);
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  await screen.findByRole("article", { name: "镜头01" });
  fireEvent.click(screen.getByRole("button", { name: "展开详情" }));
  const detail = screen.getByRole("region", { name: "镜头详情" });
  const expandBtn = within(detail).getByRole("button", { name: "展开全文" });
  expect(expandBtn).toBeTruthy();
  fireEvent.click(expandBtn);
  expect(within(detail).getByRole("button", { name: "收起" })).toBeTruthy();
});

it("marks an owned blocked start as paused and shows the reason, even without a Task", async () => {
  api.workbench.mockResolvedValue(workbenchFrom(id => idleContext(id, false)));
  api.shotStates.mockImplementation(async (projectId: string, ids: string[]) => ({
    projectId, unlocatedActiveCount: 0,
    items: ids.map(shotId => ({
      shotId, runRef: shotId === "s3" ? { source: "queue-batch", id: "blocked" } : null,
      taskId: null, state: shotId === "s3" ? "PAUSED" : null, startBlocked: shotId === "s3",
      resultRevision: "", title: "批次", progress: { total: 1, succeeded: 0, failed: 0, cancelled: 0 },
    })),
  }));
  render(<StoryboardWorkbench route={route} navigate={vi.fn()} />);
  const shot = await screen.findByRole("article", { name: "镜头03" });
  expect(within(shot).getByText(/已暂停（请检查启动原因）/)).toBeTruthy();
  expect(within(shot).queryByText("排队中")).toBeNull();
  expect(api.runGet).not.toHaveBeenCalled();
});
