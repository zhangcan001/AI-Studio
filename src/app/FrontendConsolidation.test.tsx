// @vitest-environment jsdom
import { Suspense } from "react";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useProjectTaskRecovery } from "../features/tasks/useProjectTaskRecovery";
import { useProjectStore } from "../stores/projectStore";
import { useTaskStore } from "../stores/taskStore";
import type { TaskView } from "../types/task";
import { NormalProductPages } from "./NormalProductPages";
import type { ProjectView } from "../types/project";
import type { AppRoute } from "./routes/types";
import { fieldLabel, generatorLabel } from "../product/generatorPresentation";
import type { GeneratorOption } from "../product/types";

const api=vi.hoisted(()=>({ listRecentTasks:vi.fn(),reconcileActiveTasks:vi.fn() }));
vi.mock("../services/tauriClient",()=>api);
vi.mock("../features/create/CreatePage",()=>({CreatePage:({onDirtyChange}:{onDirtyChange:(dirty:boolean)=>void})=><button onClick={()=>onDirtyChange(true)}>create-owned-draft</button>}));
vi.mock("../features/create/StoryboardWorkbench",()=>({StoryboardWorkbench:({onDirtyChange}:{onDirtyChange:(dirty:boolean)=>void})=> <button onClick={()=>onDirtyChange(true)}>storyboard-workbench</button>}));
vi.mock("../features/runs/RunsPage",()=>({RunsPage:()=> <p>normal-runs</p>}));
vi.mock("../features/library/LibraryPage",()=>({LibraryPage:()=> <p>normal-library</p>}));
const reportError=vi.fn();
const tasks=(id:string)=>[{id,projectId:id}] as TaskView[];
function deferred<T>() { let resolve!:(value:T)=>void;const promise=new Promise<T>(r=>{resolve=r;});return {promise,resolve}; }
beforeEach(()=>{
  vi.clearAllMocks();useProjectStore.setState({activeProjectId:'a'});useTaskStore.getState().clear();
  api.listRecentTasks.mockResolvedValue([]);api.reconcileActiveTasks.mockResolvedValue({examined:2,succeeded:1,failed:0,deferred:1,unresolved:0});
});
afterEach(()=>cleanup());

it('phase10_target1 loads once per project and rejects stale task results',async()=>{
  const old=deferred<TaskView[]>();api.listRecentTasks.mockImplementation((id:string)=>id==='a'?old.promise:Promise.resolve(tasks('b')));
  const error=vi.fn();const h=renderHook(({id})=>useProjectTaskRecovery(id,error,api),{initialProps:{id:'a'}});
  useProjectStore.setState({activeProjectId:'b'});h.rerender({id:'b'});
  await waitFor(()=>expect(useTaskStore.getState().recentTasks[0]?.id).toBe('b'));
  await act(async()=>old.resolve(tasks('a')));expect(useTaskStore.getState().recentTasks[0].id).toBe('b');
  expect(api.listRecentTasks.mock.calls).toEqual([['a',10],['b',10]]);expect(error).not.toHaveBeenCalled();
});
it('phase10_target2 reconciles through the original authority and abandons former project callbacks',async()=>{
  const h=renderHook(({id})=>useProjectTaskRecovery(id,reportError,api),{initialProps:{id:'a'}});
  await waitFor(()=>expect(h.result.current.projectContextLoading).toBe(false));
  api.listRecentTasks.mockResolvedValue(tasks('a'));
  await act(async()=>h.result.current.reconcileTasks());expect(h.result.current.recoveryNotice).toContain('已检查 2 个任务');
  const old=deferred<{examined:number,succeeded:number,failed:number,deferred:number,unresolved:number}>();api.reconcileActiveTasks.mockReturnValue(old.promise);
  let request!:Promise<void>;act(()=>{request=h.result.current.reconcileTasks();});
  useProjectStore.setState({activeProjectId:'b'});api.listRecentTasks.mockResolvedValue(tasks('b'));h.rerender({id:'b'});
  await waitFor(()=>expect(useTaskStore.getState().recentTasks[0]?.id).toBe('b'));
  await act(async()=>{old.resolve({examined:99,succeeded:0,failed:0,deferred:0,unresolved:0});await request;});
  expect(useTaskStore.getState().recentTasks[0].id).toBe('b');expect(h.result.current.recoveryNotice).toBeNull();expect(h.result.current.reconciling).toBe(false);
});
it('phase10_target3 cancels pending task-store writes on unmount',async()=>{
  const pending=deferred<TaskView[]>();api.listRecentTasks.mockReturnValue(pending.promise);
  const h=renderHook(()=>useProjectTaskRecovery('a',reportError,api));h.unmount();
  await act(async()=>pending.resolve(tasks('a')));expect(useTaskStore.getState().recentTasks).toEqual([]);
});
it('phase10_target7 preserves normal route composition draft handoff and graceful legacy fallbacks',async()=>{
  const project={id:'a'} as ProjectView,dirty=vi.fn(),navigate=vi.fn();let route:AppRoute={kind:'create',projectId:'a',stage:'video'};
  const view=(r:AppRoute)=><Suspense fallback={<p>loading</p>}><NormalProductPages project={project} route={r} navigate={navigate} onDirtyChange={dirty}/></Suspense>;
  // Exact Shot links stay in the same workbench and retain the application's draft guard.
  const h=render(view(route));expect(await screen.findByText('storyboard-workbench')).toBeTruthy();expect(screen.queryByText('create-owned-draft')).toBeNull();
  h.rerender(view({...route,shotId:'s1'}));fireEvent.click(await screen.findByText('storyboard-workbench'));expect(dirty).toHaveBeenCalledWith(true);expect(screen.queryByText('create-owned-draft')).toBeNull();
  h.rerender(view({...route,surface:'batch'}));expect(await screen.findByText('storyboard-workbench')).toBeTruthy();expect(screen.queryByText('create-owned-draft')).toBeNull();
  h.rerender(view({...route,stage:'image',surface:'batch'}));expect(await screen.findByText('create-owned-draft')).toBeTruthy();expect(screen.queryByText('storyboard-workbench')).toBeNull();
  route={kind:'runs',projectId:'a'};h.rerender(view(route));expect(await screen.findByText('normal-runs')).toBeTruthy();
  h.rerender(view({kind:'library',projectId:'a',filter:'all'}));expect(await screen.findByText('normal-library')).toBeTruthy();
  h.rerender(view({kind:'library',projectId:'a',filter:'advanced-assets'}));expect(await screen.findByText('normal-library')).toBeTruthy();
});
it('phase10_target8 shares generator presentation without inventing identity or changing labels',()=>{
  const option={name:'wfl_minimax_h3_fixture',mediaKind:'video',version:'1',fields:[{type:'image',key:'first_frame'},{type:'image',key:'last_frame'}]} as GeneratorOption;
  expect(generatorLabel(option,0)).toBe('H3 高质量 · 首尾帧 · 版本 1');
  expect(fieldLabel({type:'integer',key:'duration_seconds',label:'Duration',required:true,default:1})).toBe('时长（秒）');
});

it("R03: manual synchronization reports failed tasks rather than three misleading zeros", async () => {
  api.reconcileActiveTasks.mockResolvedValue({ examined: 1, succeeded: 0, failed: 1, deferred: 0, unresolved: 0 });
  const h = renderHook(() => useProjectTaskRecovery("a", reportError, api));
  await waitFor(() => expect(h.result.current.projectContextLoading).toBe(false));
  await act(async () => h.result.current.reconcileTasks());
  expect(h.result.current.recoveryNotice).toBe("已检查 1 个任务：0 个已更新，1 个失败，0 个等待后续同步，0 个状态未确定。");
});

it("old history cannot rewind a task completed while history was loading", async () => {
  const pending = deferred<TaskView[]>();
  const running: TaskView = {
    id: "same-attempt", projectId: "a", status: "RUNNING", progress: { mode: "step", current: 1, total: 4 },
    createdAt: "2026-12-12T00:00:00Z", outputAssetIds: [],
  };
  api.listRecentTasks.mockReturnValue(pending.promise);
  renderHook(() => useProjectTaskRecovery("a", reportError, api));
  const completed: TaskView = { ...running, status: "SUCCEEDED", finishedAt: "2026-12-12T00:01:00Z", outputAssetIds: ["asset"] };
  act(() => useTaskStore.getState().upsertTask(completed));
  await act(async () => pending.resolve([running]));
  expect(useTaskStore.getState().recentTasks).toEqual([completed]);
  expect(useTaskStore.getState().currentTask).toBe(completed);
});
