// @vitest-environment jsdom
import { useLayoutEffect } from "react";
import { studioHasUnsavedDraft, useStudioStore } from "../../stores/studioStore";
import { useFolderBatchImportController } from "./useFolderBatchImportController";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FolderBatchImportPanel, FolderBatchImportDialog } from "./FolderBatchImportPanel";
import type { FolderImportPreview, FolderImportResult } from "../../types/folderBatchImport";
import { createBoardDraftSession, type BoardDraftSession } from "./boardDraftSession";
import { subscribeRunInvalidation } from "../../product/runInvalidation";
import { subscribeVideoInputInvalidation } from "../../product/videoInputInvalidation";
import { STORY_ENTITIES_CHANGED } from "../../types/storyEntity";
const api=vi.hoisted(()=>({pick:vi.fn(),rescan:vi.fn(),discard:vi.fn(),commit:vi.fn(),acknowledge:vi.fn(),unfinished:vi.fn(),generators:vi.fn(),assetsImport:vi.fn(),createShot:vi.fn(),deleteShot:vi.fn(),updateShot:vi.fn(),shotsConfigure:vi.fn(),inputsSave:vi.fn(),libraryList:vi.fn(),boardCommit:vi.fn(),boardReceipt:vi.fn(),boardReceipts:vi.fn(),boardCloseUncommitted:vi.fn()}));
vi.mock("../../product/client",()=>({productClient:{library:{list:api.libraryList,imageGet:vi.fn().mockRejectedValue(new Error("no-thumb"))},creation:{generatorsList:api.generators,assetsImport:api.assetsImport,createShot:api.createShot,deleteShot:api.deleteShot,updateShot:api.updateShot,shotsConfigure:api.shotsConfigure,inputsSave:api.inputsSave,boardCommit:api.boardCommit,boardReceipt:api.boardReceipt,boardReceipts:api.boardReceipts,boardCloseUncommitted:api.boardCloseUncommitted},folderImport:{pick:api.pick,rescan:api.rescan,discard:api.discard,commit:api.commit,acknowledge:api.acknowledge,unfinished:api.unfinished}}}));
function preview(id="session",bad=true):FolderImportPreview{return {sessionId:id,previewVersion:1,nameSuffix:null,displayRootName:"fixture",manifestSha256:"abc",formatSource:"manifest",shotCount:3,validCount:bad?2:3,errorCount:bad?1:0,warningCount:0,maxQueueItems:100,createQueueDefault:true,characters:[],errors:[],warnings:[],rows:[0,1,2].map(i=>({rowKey:`r${i}`,rowNumber:i+1,manifestId:null,mode:i===0?"firstLast":"reference",name:`镜头${i}`,prompt:"真实完整原文",promptSections:{style:null,summary:null,soundscape:null,music:null},referencePreview:["a.png","b.png"],promptPreview:"真实原文",durationSeconds:6,width:1280,height:768,generatorLabel:"Exact",firstFrame:i===0?"a.png":null,lastFrame:i===0?"b.png":null,referenceCount:2,entityNames:[],errors:i===2&&bad?[{code:"FILE_NOT_FOUND",message:"图片缺失"}]:[],warnings:[]}))};}
function result(outcome:FolderImportResult["outcome"]="completed"):FolderImportResult{return {outcome,failure:outcome==="completed"?null:{stage:"C3",code:"PROMPT_SAVE_FAILED",message:"写入失败"},compensationErrors:[],createdRows:[{rowKey:"r0",shotId:"s1",name:"镜头0"},{rowKey:"r1",shotId:"s2",name:"镜头1"}],createdShotIds:["s1","s2"],reusedEntityIds:[],createdEntityIds:[],importedAssetIds:["a","b"],batchId:"batch",itemCount:2,autoStarted:false,residual:{unverifiedFileCleanup:false,shotIds:[],entityIds:[],assetIds:[],batchId:null},warnings:[]};}
function deferred<T>(){let resolve!:(v:T)=>void;let reject!:(e:unknown)=>void;const promise=new Promise<T>((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};}
beforeEach(()=>{localStorage.clear();vi.resetAllMocks();api.unfinished.mockResolvedValue([]);api.generators.mockResolvedValue([]);api.pick.mockResolvedValue(preview());api.rescan.mockResolvedValue({...preview(),previewVersion:2});api.discard.mockResolvedValue(undefined);api.commit.mockResolvedValue(result());HTMLDialogElement.prototype.showModal=function(){this.setAttribute("open","");};});
afterEach(()=>{cleanup();localStorage.clear();});
async function pick(){fireEvent.click(screen.getByRole("button",{name:"选择文件夹"}));await screen.findByText("fixture");}
describe("folder import preview and authority",()=>{
 it("legacy defaults use an explicit catalog identity and require a server rescan",async()=>{
  const p=preview("legacy",false);p.formatSource="h3-batch";p.rows=p.rows.slice(0,1);p.shotCount=1;p.validCount=0;p.errorCount=1;p.rows[0].errors=[{code:"GENERATOR_UNAVAILABLE",message:"请选择生成器"}];
  api.pick.mockResolvedValue(p);api.generators.mockResolvedValue([{selectionRef:"exact-selection",name:"Installed",version:"1",mode:"I2V",mediaKind:"video",availability:true,recommended:false,availabilityReason:null,fields:[],resolutionPresets:[{id:"official-preset",label:"Official",width:1280,height:768}]}]);
  api.rescan.mockResolvedValue({...p,previewVersion:2,validCount:1,rows:[{...p.rows[0],errors:[]}]});
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();
  const select=await screen.findByRole("combobox",{name:"生成器"});await screen.findByRole("option",{name:/Installed/});fireEvent.change(select,{target:{value:"exact-selection"}});expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",true);
  fireEvent.click(screen.getByRole("button",{name:"重新校验"}));await waitFor(()=>expect(screen.getByRole("checkbox",{name:"导入 镜头0"})).toHaveProperty("disabled",false));expect(screen.getByRole("checkbox",{name:"导入 镜头0"})).toHaveProperty("checked",false);fireEvent.click(screen.getByRole("checkbox",{name:"导入 镜头0"}));await waitFor(()=>expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",false));expect(api.rescan).toHaveBeenCalledWith("legacy",{nameSuffix:null,legacy:{selectionRef:"exact-selection",durationSeconds:6,width:1280,height:768}});
  fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入完成");expect(api.commit.mock.calls[0][0]).toMatchObject({sessionId:"legacy",previewVersion:2,autoStart:false});
 });
 it("does not offer a queue which successful compensation already deleted",async()=>{
  api.commit.mockResolvedValue(result("compensated"));render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} onOpenQueue={vi.fn()}/>);await pick();fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入失败，本次新增的数据已撤回");expect(screen.queryByRole("button",{name:"查看生产队列"})).toBeNull();
 });
 it("fences project ownership before passive cleanup can clear the old preview",async()=>{
  const observations:Array<{visible:string|undefined;allowed:boolean}>=[];
  function Probe({project,submit}:{project:string;submit:boolean}) {const c=useFolderBatchImportController(project,vi.fn());useLayoutEffect(()=>{if(submit){observations.push({visible:c.preview?.sessionId,allowed:c.canCommit});void c.commit();}},[project,submit]);return <><button onClick={()=>void c.pick()}>选择文件夹</button><p>{c.preview?.displayRootName}</p></>;}
  const view=render(<Probe project="p" submit={false}/>);await pick();view.rerender(<Probe project="q" submit={true}/>);expect(observations).toEqual([{visible:undefined,allowed:false}]);expect(api.commit).not.toHaveBeenCalled();
 });
 it("labels prop and composition entities in the import plan",async()=>{
  const p=preview("kinds",false);p.characters=[{name:"调阅签",kind:"prop",action:"create",imageCount:1,existingEntityId:null},{name:"剧情01",kind:"composition",action:"create",imageCount:1,existingEntityId:null}];api.pick.mockResolvedValue(p);
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();
  expect(screen.getByText("调阅签 · 道具 · 新建，1 张图")).toBeTruthy();expect(screen.getByText("剧情01 · 构图 · 新建，1 张图")).toBeTruthy();
 });
 it("shows 构图用途 of each row in the preview",async()=>{
  const p=preview("usage",false);p.rows[1]={...p.rows[1],entityNames:["取账前过渡","取账尾"],openingComposition:"取账前过渡",endingComposition:"取账尾"};api.pick.mockResolvedValue(p);
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();
  expect(screen.getByText("开场构图：取账前过渡")).toBeTruthy();expect(screen.getByText("结尾构图：取账尾")).toBeTruthy();
 });
 it("commits exact valid row keys and starts nothing by default",async()=>{
  const imported=vi.fn();const queue=vi.fn();render(<FolderBatchImportPanel projectId="p" onImported={imported} onCancel={vi.fn()} onOpenQueue={queue}/>);await pick();
  expect(screen.getByRole("checkbox",{name:"导入 镜头2"})).toHaveProperty("disabled",true);expect(screen.getByText("图片缺失")).toBeTruthy();
  fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入完成");
  expect(api.commit).toHaveBeenCalledExactlyOnceWith({sessionId:"session",previewVersion:1,manifestSha256:"abc",includeRowKeys:["r0","r1"],createQueue:true,autoStart:false,nameSuffix:null});
  expect(imported).toHaveBeenCalledExactlyOnceWith(["s1","s2"]);fireEvent.click(screen.getByRole("button",{name:"查看生产队列"}));expect(queue).toHaveBeenCalledWith("batch");expect(screen.queryByRole("button",{name:"确认导入"})).toBeNull();
 });
 it("shows a successful import waiting for the active batch", async () => {
  api.commit.mockResolvedValue({...result(), autoQueued:true});
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);
  await pick();
  fireEvent.click(screen.getByRole("checkbox",{name:/导入后立即开始生产/}));
  fireEvent.click(screen.getByRole("button",{name:"导入并开始生产"}));
  await screen.findByText("导入完成");
  await screen.findByText(/已加入生产队列，等待前序任务完成/);
  expect(api.commit.mock.calls[0][0]).toMatchObject({createQueue:true,autoStart:true});
 });
 it("requires a new formal preview after editing suffix; never unlocks errors locally",async()=>{
  const scan=deferred<FolderImportPreview>();api.rescan.mockReturnValue(scan.promise);render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();
  fireEvent.change(screen.getByLabelText("镜头名称后缀"),{target:{value:" v2"}});expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",true);expect(screen.getByRole("checkbox",{name:"导入 镜头2"})).toHaveProperty("disabled",true);
  fireEvent.click(screen.getByRole("button",{name:"重新校验"}));expect(api.rescan).toHaveBeenCalledWith("session",{nameSuffix:" v2"});
  await act(async()=>scan.resolve({...preview("session",false),previewVersion:2,nameSuffix:" v2"}));expect(screen.getByRole("checkbox",{name:"导入 镜头2"})).toHaveProperty("disabled",false);expect(screen.getByRole("checkbox",{name:"导入 镜头2"})).toHaveProperty("checked",false);fireEvent.click(screen.getByRole("checkbox",{name:"导入 镜头2"}));fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入完成");expect(api.commit.mock.calls[0][0]).toMatchObject({previewVersion:2,nameSuffix:" v2",includeRowKeys:["r0","r1","r2"]});
 });
 it("reports partial cleanup and blocks double click/repeated writes",async()=>{
  const save=deferred<FolderImportResult>();api.commit.mockReturnValue(save.promise);render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();const b=screen.getByRole("button",{name:"确认导入"});fireEvent.click(b);fireEvent.click(b);expect(api.commit).toHaveBeenCalledOnce();expect(screen.getByRole("button",{name:"关闭"})).toHaveProperty("disabled",true);
  const r=result("partial");r.residual.assetIds=["retained"];r.compensationErrors=[{target:"asset",id:"retained",message:"仍被引用"}];await act(async()=>save.resolve(r));expect(screen.getByText("导入未完成，有部分数据未能撤回")).toBeTruthy();expect(screen.getByText("写入失败")).toBeTruthy();expect(screen.getByText("素材：仍被引用")).toBeTruthy();expect(screen.getByText(/未撤回：镜头 0 个、角色\/场景 0 个、素材 1 个/)).toBeTruthy();expect(screen.queryByRole("button",{name:"确认导入"})).toBeNull();
 });
 it("keeps completed result after list refresh error and never retries automatically",async()=>{
  render(<FolderBatchImportPanel projectId="p" onImported={()=>Promise.reject(Error("refresh"))} onCancel={vi.fn()}/>);await pick();fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入完成");await screen.findByText(/列表刷新失败/);expect(api.commit).toHaveBeenCalledOnce();
 });
 it("requires explicit GPU opt-in and honors the backend single-batch cap",async()=>{
  api.pick.mockResolvedValue({...preview("s",false),maxQueueItems:2});render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",true);fireEvent.click(screen.getByRole("checkbox",{name:"导入 镜头2"}));
  const start=screen.getByRole("checkbox",{name:/导入后立即开始生产/});expect(start).toHaveProperty("checked",false);fireEvent.click(start);expect(screen.getByRole("button",{name:"导入并开始生产"})).toHaveProperty("disabled",false);fireEvent.click(screen.getByRole("checkbox",{name:"创建待启动批次"}));expect(start).toHaveProperty("checked",false);expect(start).toHaveProperty("disabled",true);fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入完成");expect(api.commit.mock.calls[0][0]).toMatchObject({createQueue:false,autoStart:false});
 });
 it("discards a late pick after project switch and cannot overwrite current preview",async()=>{
  const old=deferred<FolderImportPreview>();api.pick.mockReturnValueOnce(old.promise).mockResolvedValueOnce(preview("new"));const props={onImported:vi.fn(),onCancel:vi.fn()};const view=render(<FolderBatchImportPanel projectId="p" {...props}/>);fireEvent.click(screen.getByRole("button",{name:"选择文件夹"}));view.rerender(<FolderBatchImportPanel projectId="q" {...props}/>);await pick();await act(async()=>old.resolve({...preview("old"),displayRootName:"OLD"}));expect(screen.queryByText("OLD")).toBeNull();expect(api.discard).toHaveBeenCalledWith("old");fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入完成");expect(api.commit.mock.calls[0][0].sessionId).toBe("new");
 });
 it("late rescan after unmount never calls imported or commit",async()=>{
  const scan=deferred<FolderImportPreview>();api.rescan.mockReturnValue(scan.promise);const imported=vi.fn();const view=render(<FolderBatchImportPanel projectId="p" onImported={imported} onCancel={vi.fn()}/>);await pick();fireEvent.click(screen.getByRole("button",{name:"重新校验"}));view.unmount();await act(async()=>scan.resolve({...preview(),previewVersion:2}));expect(api.discard).toHaveBeenCalledWith("session");expect(imported).not.toHaveBeenCalled();expect(api.commit).not.toHaveBeenCalled();
 });
 it("dialog uses real dialog semantics and Escape follows the enabled close action",async()=>{
  const cancel=vi.fn();render(<FolderBatchImportDialog projectId="p" onImported={vi.fn()} onCancel={cancel}/>);const d=screen.getByRole("dialog",{name:"文件夹批量导入"});expect(d).toHaveProperty("open",true);fireEvent(d,new Event("cancel",{bubbles:false,cancelable:true}));expect(cancel).toHaveBeenCalledOnce();
 });
});

it("offers each committed Shot as an independent edit target without restarting the package", async () => {
  const openShot=vi.fn(); const queue=vi.fn();
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} onOpenQueue={queue} onOpenShot={openShot}/>);
  await pick();fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入完成");
  fireEvent.click(screen.getByRole("button",{name:"编辑「镜头1」"}));
  expect(openShot).toHaveBeenCalledExactlyOnceWith("s2");expect(queue).not.toHaveBeenCalled();
  expect(api.commit).toHaveBeenCalledTimes(1);expect(api.commit.mock.calls[0][0].autoStart).toBe(false);
});

it("does not offer per-Shot controls for rolled-back imports", async () => {
  api.commit.mockResolvedValue(result("compensated"));
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} onOpenShot={vi.fn()}/>);
  await pick();fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入失败，本次新增的数据已撤回");
  expect(screen.queryByRole("region",{name:"逐镜控制"})).toBeNull();expect(screen.queryByRole("button",{name:/编辑「/})).toBeNull();
});

it("bounds committed Shot controls to 50 and preserves exact IDs when paging", async () => {
  const p=preview("large",false);p.rows=Array.from({length:101},(_,i)=>({...p.rows[1],rowKey:`r${i}`,rowNumber:i+1,name:`镜头${i}`}));p.shotCount=101;p.validCount=101;
  api.pick.mockResolvedValue(p);api.commit.mockResolvedValue({...result(),createdRows:p.rows.map((row,i)=>({rowKey:row.rowKey,shotId:`shot-${i}`,name:row.name})),createdShotIds:Array.from({length:101},(_,i)=>`shot-${i}`),batchId:null,itemCount:0});
  const openShot=vi.fn();render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} onOpenShot={openShot}/>);
  await pick();fireEvent.click(screen.getByRole("checkbox",{name:"创建待启动批次"}));fireEvent.click(screen.getByRole("button",{name:"确认导入"}));await screen.findByText("导入完成");
  await waitFor(() => expect(screen.getByRole("region",{name:"文件夹批量导入"}).getAttribute("aria-busy")).toBe("false"));
  expect(screen.getAllByRole("button",{name:/编辑「/})).toHaveLength(50);fireEvent.click(screen.getByRole("button",{name:"下一组镜头"}));
  await waitFor(() => expect(screen.getByRole("button",{name:"编辑「镜头50」"})).toBeTruthy());
  fireEvent.click(screen.getByRole("button",{name:"编辑「镜头50」"}));expect(openShot).toHaveBeenCalledExactlyOnceWith("shot-50");
  expect(screen.getAllByRole("button",{name:/编辑「/})).toHaveLength(50);
});

it('AUDIT-F13 rescan of identical valid rows must retain explicit exclusions and import-only intent',async()=>{
 api.rescan.mockResolvedValue({...preview(),previewVersion:2,nameSuffix:'-new'});
 render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();fireEvent.click(screen.getByRole("checkbox",{name:"导入 镜头1"}));fireEvent.click(screen.getByRole("checkbox",{name:"创建待启动批次"}));
 fireEvent.change(screen.getByLabelText('镜头名称后缀'),{target:{value:'-new'}});fireEvent.click(screen.getByRole('button',{name:'重新校验'}));
 await waitFor(()=>expect(screen.getByRole('button',{name:'确认导入'})).toHaveProperty('disabled',false));
 const observed={excludedRowChecked:(screen.getByRole('checkbox',{name:'导入 镜头1'}) as HTMLInputElement).checked,queueChecked:(screen.getByRole('checkbox',{name:'创建待启动批次'}) as HTMLInputElement).checked};
 fireEvent.click(screen.getByRole('button',{name:'确认导入'}));await screen.findByText('导入完成');console.log('F13 '+JSON.stringify({...observed,request:api.commit.mock.calls[0][0]}));
 expect(api.commit.mock.calls[0][0]).toMatchObject({includeRowKeys:['r0'],createQueue:false,autoStart:false});
});
it('CONTROL without rescan import preserves explicit exclusions and does not prepare Queue',async()=>{
 render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();fireEvent.click(screen.getByRole("checkbox",{name:"导入 镜头1"}));fireEvent.click(screen.getByRole("checkbox",{name:"创建待启动批次"}));fireEvent.click(screen.getByRole('button',{name:'确认导入'}));await screen.findByText('导入完成');expect(api.commit.mock.calls[0][0]).toMatchObject({includeRowKeys:['r0'],createQueue:false,autoStart:false});
});

it("R66/R69: new passing rows are offered explicitly without restoring a user's exclusion, and range shortcuts are bounded",async()=>{
 api.rescan.mockResolvedValue({...preview("session",false),previewVersion:2});
 render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);await pick();
 fireEvent.click(screen.getByRole("checkbox",{name:"导入 镜头1"}));
 fireEvent.click(screen.getByRole("button",{name:"重新校验"}));
 const apply=await screen.findByRole("button",{name:"勾选本次新通过镜头"});
 expect(screen.getByRole("checkbox",{name:"导入 镜头1"})).toHaveProperty("checked",false);
 expect(screen.getByRole("checkbox",{name:"导入 镜头2"})).toHaveProperty("checked",false);
 fireEvent.click(apply);expect(screen.getByRole("checkbox",{name:"导入 镜头2"})).toHaveProperty("checked",true);
 expect(screen.getByRole("checkbox",{name:"导入 镜头1"})).toHaveProperty("checked",false);
 fireEvent.click(screen.getByRole("button",{name:"清空全部选择"}));expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",true);
 fireEvent.click(screen.getByRole("button",{name:"仅选前 100 个可导入镜头"}));expect(screen.getByRole("checkbox",{name:"导入 镜头1"})).toHaveProperty("checked",true);
});
it("R49/R70: full prompt and Picture identities are inspectable and receipts never relabel IDs from current selection",async()=>{
 const p=preview();p.rows[0].prompt="完整正文末尾不可截断";p.rows[0].referencePreview=["z.png","a.png"];api.pick.mockResolvedValue(p);
 const receipt=result();receipt.createdRows=[{rowKey:"old",shotId:"s1",name:"原回执镜头名"}];receipt.createdShotIds=["s1"];api.commit.mockResolvedValue(receipt);
 render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} onOpenShot={vi.fn()}/>);await pick();
 expect(screen.getByText("完整正文末尾不可截断")).toBeTruthy();expect(screen.getByText("Picture 1 · z.png")).toBeTruthy();expect(screen.getByText("Picture 2 · a.png")).toBeTruthy();
 fireEvent.click(screen.getByRole("checkbox",{name:"导入 镜头0"}));fireEvent.click(screen.getByRole("button",{name:"确认导入"}));
 expect(await screen.findByRole("button",{name:"编辑「原回执镜头名」"})).toBeTruthy();
});

it("filters preview rows by errors/selected without altering the committed includeRowKeys", async () => {
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} />);
  await pick();
  fireEvent.click(screen.getByRole("button", { name: "仅看报错（1）" }));
  expect(screen.queryByRole("checkbox", { name: "导入 镜头0" })).toBeNull();
  expect(screen.getByRole("checkbox", { name: "导入 镜头2" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
  await screen.findByText("导入完成");
  expect(api.commit).toHaveBeenCalledWith(expect.objectContaining({ includeRowKeys: ["r0", "r1"] }));
});

it("returns to a valid selected-only page after removing the final row on page two", async () => {
  const seed = preview("many", false);
  const rows = Array.from({ length: 51 }, (_, i) => ({ ...seed.rows[0], rowKey: `r${i}`, rowNumber: i + 1, name: `镜头${i}` }));
  api.pick.mockResolvedValue({ ...seed, rows, shotCount: 51, validCount: 51 });
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} />);
  await pick();
  fireEvent.click(screen.getByRole("button", { name: "仅看已选（51）" }));
  fireEvent.click(screen.getByRole("button", { name: "下一页" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "导入 镜头50" }));
  expect(screen.getByRole("button", { name: "仅看已选（50）" }).getAttribute("aria-pressed")).toBe("true");
  expect(screen.getAllByRole("checkbox", { name: /导入 镜头/ })).toHaveLength(50);
  expect(screen.queryByRole("navigation", { name: "导入预览分页" })).toBeNull();
});

it("broadcasts entity, run, and video input invalidations on completed folder import commit", async () => {
  const onRun = vi.fn();
  const onInput = vi.fn();
  const onEntity = vi.fn();
  const unsubRun = subscribeRunInvalidation(onRun);
  const unsubInput = subscribeVideoInputInvalidation(onInput);
  window.addEventListener(STORY_ENTITIES_CHANGED, onEntity);
  try {
    api.commit.mockResolvedValueOnce({ ...result("completed"), createdEntityIds: ["ent-1"], importedAssetIds: ["ast-1"], batchId: "batch-1" });
    const view = render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} />);
    await pick();
    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
    await screen.findByText("导入完成");
    expect(onEntity).toHaveBeenCalledTimes(1);
    expect(onInput).toHaveBeenCalledWith("p");
    expect(onRun).toHaveBeenCalledWith("p", { library: true });

    onEntity.mockClear(); onInput.mockClear(); onRun.mockClear();
    api.commit.mockResolvedValueOnce(result("compensated"));
    view.rerender(<FolderBatchImportPanel projectId="p2" onImported={vi.fn()} onCancel={vi.fn()} />);
    await pick();
    fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
    await screen.findByText("导入失败，本次新增的数据已撤回");
    expect(onEntity).not.toHaveBeenCalled();
    expect(onInput).not.toHaveBeenCalled();
    expect(onRun).not.toHaveBeenCalled();
  } finally {
    unsubRun();
    unsubInput();
    window.removeEventListener(STORY_ENTITIES_CHANGED, onEntity);
  }
});

it("requires explicit selection when an automatic folder has no exact generator", async () => {
  const initial = { ...preview("auto", false), formatSource: "folder-auto" as const, validCount: 0, errorCount: 3, rows: preview("auto", false).rows.map(r => ({ ...r, errors: [{ code: "GENERATOR_UNAVAILABLE", message: "需要生成器" }] })) };
  const resolved = { ...preview("auto", false), formatSource: "folder-auto" as const, previewVersion: 2 };
  api.pick.mockResolvedValueOnce(initial);
  api.generators.mockResolvedValue([{ selectionRef: "generator:v1:7b7d", name: "Auto I2V", version: "1.0", mode: "I2V", mediaKind: "video", availability: true, recommended: true, availabilityReason: null, fields: [{ key: "duration_seconds", type: "integer", default: 5 }], resolutionPresets: [{ id: "mp-0_98-16x9", label: "16:9", width: 1344, height: 768 }] }]);
  api.rescan.mockResolvedValueOnce(resolved);
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} />);
  await pick();
  expect(api.rescan).not.toHaveBeenCalled();
  await screen.findByRole("option", {name:/Auto I2V/});
  fireEvent.change(screen.getByRole("combobox",{name:"生成器"}),{target:{value:"generator:v1:7b7d"}});
  await waitFor(() => expect(api.rescan).toHaveBeenCalledWith("auto", { nameSuffix: null, legacy: { selectionRef: "generator:v1:7b7d", durationSeconds: 0, width: 0, height: 0 } }));
  fireEvent.click(await screen.findByRole("button", {name:"勾选本次新通过镜头"}));
  await waitFor(() => expect(screen.getByRole("button", { name: "确认导入" })).toHaveProperty("disabled", false));
});

it("visual batch pairing board pairs folder images with pasted prompts, binds inputs, and configures generator", async () => {
  const onImported = vi.fn();
  const onOpenBatch = vi.fn();
  api.generators.mockResolvedValue([{ selectionRef: "generator:v1:i2v", name: "Wan I2V", version: "2.1", mode: "I2V", mediaKind: "video", availability: true, recommended: true, availabilityReason: null, fields: [{ key: "duration_seconds", type: "integer", default: 5 }], resolutionPresets: [{ id: "p1", label: "16:9", width: 1344, height: 768 }] }]);
  api.assetsImport.mockResolvedValueOnce({
    imported: [{ id: "ast-10", name: "10.png", mediaKind: "image" }],
    items: [
      { index:1,displayName:"10.png",status:"imported",assetId:"ast-10",mediaKind:"image",reason:null,message:null },
      { index:2,displayName:"2.png",status:"reused",assetId:"ast-2",mediaKind:"image",reason:null,message:null }
    ],
    failed: [],
    cancelled: false,
  });
  api.boardCommit.mockImplementation(async request=>({version:1,projectId:"p",operationId:request.operationId,shotIds:["shot-1","shot-2"]}));
  api.updateShot.mockResolvedValue({});
  api.inputsSave.mockResolvedValue({});
  api.shotsConfigure.mockResolvedValue({});

  render(<FolderBatchImportPanel projectId="p" initialTab="board" onImported={onImported} onCancel={vi.fn()} onOpenBatch={onOpenBatch} />);
  await waitFor(() => expect(screen.getByRole("combobox", { name: "配对表视频生成器" })).toHaveProperty("value", "generator:v1:i2v"));
  fireEvent.click(screen.getByRole("button", { name: "+ 导入图片文件夹" }));
  await screen.findByDisplayValue("2");
  expect(screen.getByDisplayValue("10")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "粘贴批量提示词" }));
  fireEvent.change(screen.getByLabelText("粘贴批量提示词"), { target: { value: "1. First shot motion\n\n2. Tenth shot motion" } });
  fireEvent.click(screen.getByRole("button", { name: "按顺序填入配对表（2 条）" }));

  const commitBtn = screen.getByRole("button", { name: "一键创建 2 个分镜并配参" });
  expect(commitBtn).toHaveProperty("disabled", false);
  fireEvent.click(commitBtn);

  await screen.findByText(/创建 2 个分镜镜头/);
  expect(api.boardCommit).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    projectId:"p",selectionRef:"generator:v1:i2v",
    operationId:expect.stringMatching(/^bdo_/),
    rows:[expect.objectContaining({name:"2",inputs:[{inputKey:"first_frame",ordinal:0,assetId:"ast-2"}]}),
      expect.objectContaining({name:"10",inputs:[{inputKey:"first_frame",ordinal:0,assetId:"ast-10"}]})],
  }));
  expect(api.inputsSave).not.toHaveBeenCalled();
  expect(api.createShot).not.toHaveBeenCalled();
  expect(api.shotsConfigure).not.toHaveBeenCalled();
  expect(api.libraryList).not.toHaveBeenCalled();
  expect(onImported).toHaveBeenCalledExactlyOnceWith(["shot-1", "shot-2"]);
  fireEvent.click(screen.getByRole("button", { name: "去批量准备视频 / 加入生产队列" }));
  expect(onOpenBatch).toHaveBeenCalledOnce();
});

async function readyAtomicBoard(onImported = vi.fn(), boardSession?: BoardDraftSession) {
  api.generators.mockResolvedValue([{selectionRef:"generator:v1:owned",name:"I2V",version:"1",mode:"I2V",mediaKind:"video",availability:true,recommended:true,fields:[]}]);
  api.assetsImport.mockResolvedValue({imported:[{id:"image-1",name:"1.png",mediaKind:"image"},{id:"image-2",name:"2.png",mediaKind:"image"}],failed:[],cancelled:false});
  api.boardCommit.mockImplementation(async request=>({version:1,projectId:"p",operationId:request.operationId,shotIds:["owned-1","owned-2"]}));
  render(<FolderBatchImportPanel projectId="p" initialTab="board" boardSession={boardSession} onImported={onImported} onCancel={vi.fn()} />);
  await waitFor(()=>expect(screen.getByRole("combobox",{name:"配对表视频生成器"})).toHaveProperty("value","generator:v1:owned"));
  fireEvent.click(screen.getByRole("button",{name:"+ 导入图片文件夹"}));
  await screen.findByDisplayValue("1");
  fireEvent.click(screen.getByRole("button",{name:"粘贴批量提示词"}));
  fireEvent.change(screen.getByLabelText("粘贴批量提示词"),{target:{value:"First motion\n\nSecond motion"}});
  fireEvent.click(screen.getByRole("button",{name:"按顺序填入配对表（2 条）"}));
  return screen.getByRole("button",{name:"一键创建 2 个分镜并配参"});
}

it("reports an atomic row failure without deleting anything and allows an explicit corrected request",async()=>{
  const button=await readyAtomicBoard();
  api.boardCommit.mockRejectedValueOnce({code:"BOARD_ROW_INVALID",details:{inputRow:2,inputReason:"镜头重名"}});
  fireEvent.click(button);
  await screen.findByText(/第 2 行/);
  expect(api.deleteShot).not.toHaveBeenCalled();
  expect(api.createShot).not.toHaveBeenCalled();
  expect(button).toHaveProperty("disabled",false);
  fireEvent.click(button);
  await screen.findByText(/创建 2 个分镜镜头/);
  expect(api.boardCommit.mock.calls[0][0].operationId).not.toBe(api.boardCommit.mock.calls[1][0].operationId);
});

it("retains a verified receipt when the parent view refresh fails",async()=>{
  const button=await readyAtomicBoard(vi.fn().mockRejectedValue(new Error("fixture refresh failure")));
  fireEvent.click(button);
  await screen.findByText(/列表刷新失败.*不要重复/);
  expect(api.boardCommit).toHaveBeenCalledTimes(1);
  expect(api.deleteShot).not.toHaveBeenCalled();
});

it("checks the original receipt instead of blindly resubmitting after a lost response",async()=>{
  const button=await readyAtomicBoard();
  api.boardCommit.mockRejectedValueOnce(new Error("fixture lost acknowledgement"));
  fireEvent.click(button);
  await screen.findByText(/提交结果暂无法确认/);
  expect(button).toHaveProperty("disabled",true);
  const id=api.boardCommit.mock.calls[0][0].operationId;
  api.boardReceipt.mockResolvedValue({version:1,projectId:"p",operationId:id,shotIds:["owned-1","owned-2"]});
  fireEvent.click(screen.getByRole("button",{name:"核对本次回执"}));
  await screen.findByText(/创建 2 个分镜镜头/);
  expect(api.boardReceipt).toHaveBeenCalledWith("p",id);
  expect(api.boardCommit).toHaveBeenCalledTimes(1);
  expect(api.deleteShot).not.toHaveBeenCalled();
});

it("preserves excluded auto-folder shots and backend defaults when only the suffix changes", async () => {
  const p: FolderImportPreview = { ...preview("auto", false), formatSource: "folder-auto",
    autoDefaults: { selectionRef: "exact-i2v", durationSeconds: 7, width: 768, height: 1344 } };
  p.rows = p.rows.map(row => ({ ...row, selectionKey: "source-" + row.rowKey, durationSeconds: 7 }));
  api.pick.mockResolvedValue(p);
  api.generators.mockResolvedValue([
    { selectionRef: "preferred-ref", name: "Catalog default", version: "1", mode: "REF2VA", mediaKind: "video", availability: true, recommended: true, fields: [] },
    { selectionRef: "exact-i2v", name: "Backend selected", version: "1", mode: "I2V", mediaKind: "video", availability: true, fields: [] },
  ]);
  api.rescan.mockResolvedValue({ ...p, nameSuffix: "-new", previewVersion: 2,
    rows: [...p.rows].reverse().map(row => ({ ...row, rowKey: "v2-" + row.rowKey })) });
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} />);
  await pick();
  await waitFor(() => expect(screen.getByRole("combobox", { name: "生成器" })).toHaveProperty("value", "exact-i2v"));
  expect(screen.getByRole("spinbutton", { name: "默认时长（秒）" }).getAttribute("placeholder")).toBe("7");
  fireEvent.click(screen.getByRole("checkbox", { name: "导入 镜头1" }));
  fireEvent.change(screen.getByLabelText("镜头名称后缀"), { target: { value: "-new" } });
  fireEvent.click(screen.getByRole("button", { name: "重新校验" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "确认导入" })).toHaveProperty("disabled", false));
  fireEvent.click(screen.getByRole("button", { name: "确认导入" }));
  await screen.findByText("导入完成");
  expect(api.rescan).toHaveBeenCalledExactlyOnceWith("auto", { nameSuffix: "-new" });
  expect(api.commit.mock.calls[0][0].includeRowKeys).toEqual(["v2-r2", "v2-r0"]);
});

it("exposes ordered video, audio and the exact 64-bit seed before import", async () => {
  const p = preview("media", false);
  Object.assign(p.rows[1], { referenceVideos: ["z.mp4", "a.mp4"], referenceAudios: ["voice.wav"], seedPreview: "18446744073709551615" });
  api.pick.mockResolvedValue(p);
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} />);
  await pick();
  expect(screen.getByText("Video 1 · z.mp4")).toBeTruthy();
  expect(screen.getByText("Video 2 · a.mp4")).toBeTruthy();
  expect(screen.getByText("Audio 1 · voice.wav")).toBeTruthy();
  expect(screen.getByText("种子 18446744073709551615")).toBeTruthy();
});

it("shows known rows of an interrupted import and never auto-commits after review", async () => {
  const op = { id: "old", manifestSha256: "abc", stage: "D", status: "writing" as const,
    shots: [{ id: "kept", name: "已存在的镜头" }], assets: [], entities: [], batch: null, unverifiedFiles: false };
  api.pick.mockResolvedValue({ ...preview(), unfinishedImports: [op] });
  api.acknowledge.mockResolvedValue(undefined);
  const open = vi.fn();
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} onOpenShot={open} />);
  await pick();
  expect(screen.getByRole("button", { name: "确认导入" })).toHaveProperty("disabled", true);
  fireEvent.click(screen.getByText("查看已写入的记录"));
  fireEvent.click(screen.getByRole("button", { name: "镜头：已存在的镜头" }));
  expect(open).toHaveBeenCalledWith("kept");
  fireEvent.click(screen.getByRole("button", { name: "标记已人工核对（不删除数据）" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "确认导入" })).toHaveProperty("disabled", false));
  expect(api.acknowledge).toHaveBeenCalledWith("p", "old");
  expect(api.commit).not.toHaveBeenCalled();
});

it("pages interrupted imports without requiring the source folder", async () => {
  const recovery = (idx: number) => ({
    id: `operation-${idx}`, manifestSha256: `hash-${idx}`, stage: "D", status: "writing" as const,
    shots: [{ id: `${idx}`, name: `已保存镜头${idx}` }], assets: [], entities: [], batch: null, unverifiedFiles: false,
  });
  api.unfinished.mockResolvedValueOnce(Array.from({ length: 20 }, (_, i) => recovery(i + 1)))
    .mockResolvedValueOnce([recovery(21)]);
  render(<FolderBatchImportPanel projectId="p" onImported={vi.fn()} onCancel={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "查看更多未核对导入" }));
  await waitFor(() => expect(screen.getAllByRole("button", { name: "标记已人工核对（不删除数据）" })).toHaveLength(21));
  expect(api.unfinished).toHaveBeenLastCalledWith("p", "operation-20", undefined);
  expect(api.pick).not.toHaveBeenCalled();
  expect(screen.queryByRole("button", { name: "查看更多未核对导入" })).toBeNull();
});

it("can close an uncommitted operation after restart without replaying or clearing other projects", async () => {
  const operation="bdo_7c309786-927f-4dcf-aa72-104f0bd3d18c";
  localStorage.setItem("ai-studio.board.operation:p",operation);
  localStorage.setItem("ai-studio.board.operation:other",operation);
  api.boardCloseUncommitted.mockResolvedValue(null);
  render(<FolderBatchImportPanel projectId="p" initialTab="board" onImported={vi.fn()} onCancel={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button",{name:"若尚未写入，关闭本次操作"}));
  await screen.findByText(/确认这次没有写入镜头/);
  expect(api.boardCloseUncommitted).toHaveBeenCalledExactlyOnceWith("p",operation);
  expect(api.boardCommit).not.toHaveBeenCalled();
  expect(api.deleteShot).not.toHaveBeenCalled();
  expect(localStorage.getItem("ai-studio.board.operation:p")).toBeNull();
  expect(localStorage.getItem("ai-studio.board.operation:other")).toBe(operation);
});

it("loads beyond the first 100 source images and retains ordered selections", async () => {
  api.generators.mockResolvedValue([{selectionRef:"exact",name:"One I2V",version:"1",mode:"I2V",availability:true,fields:[]}]);
  const date="2026-12-13T04:00:00Z";
  const asset=(idx:number)=>({resourceRef:{kind:"asset",id:"a-"+idx},title:"图片"+idx,subtype:"image",createdAt:date,updatedAt:date,thumbnailAvailable:false});
  const cursor={projectId:"p",category:"images",keyword:null,sourceKind:"source",position:{createdAt:date,id:"a-100"}};
  api.libraryList.mockImplementation(async (_project,q) => ({coverage:"keyset-page",coverageMessage:"",items:q.sourceKind==="source"?(q.cursor?[asset(101)]:Array.from({length:100},(_v,i)=>asset(i+1))):[],nextCursor:q.sourceKind==="source"&&!q.cursor?cursor:null}));
  render(<FolderBatchImportPanel projectId="p" initialTab="board" onImported={vi.fn()} onCancel={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button",{name:"从素材库挑选"}));
  fireEvent.change(screen.getByRole("combobox",{name:"图片来源"}),{target:{value:"source"}});
  fireEvent.click((await screen.findAllByText("图片1",{exact:true}))[0]);
  fireEvent.click(await screen.findByRole("button",{name:"加载更多图片"}));
  fireEvent.click((await screen.findAllByText("图片101",{exact:true}))[0]);
  expect(api.libraryList).toHaveBeenLastCalledWith("p",expect.objectContaining({sourceKind:"source",limit:100,cursor}));
  fireEvent.click(screen.getByRole("button",{name:"填入配对表（2 张）"}));
  expect(await screen.findByDisplayValue("图片1")).toBeTruthy();
  expect(await screen.findByDisplayValue("图片101")).toBeTruthy();
});

it("only removes submitted rows, leaves unselected content intact after reopening", async () => {
  const session = createBoardDraftSession("p", useStudioStore.getState().setBoardDraftDirty), imported = vi.fn();
  await readyAtomicBoard(imported, session);
  fireEvent.click(screen.getByLabelText("勾选第 2 行"));
  api.boardCommit.mockImplementationOnce(async request => ({
    version: 1, projectId: "p", operationId: request.operationId, shotIds: ["owned-1"],
  }));
  fireEvent.click(screen.getByRole("button", { name: "一键创建 1 个分镜并配参" }));
  await waitFor(() => expect(imported).toHaveBeenCalledExactlyOnceWith(["owned-1"]));
  expect(api.boardCommit.mock.calls[0][0].rows.map((row: { prompt: string }) => row.prompt)).toEqual(["First motion"]);
  expect(screen.queryByDisplayValue("First motion")).toBeNull();
  expect(screen.getByDisplayValue("Second motion")).toBeTruthy();
  cleanup();
  render(<FolderBatchImportPanel projectId="p" initialTab="board" boardSession={session} onImported={imported} onCancel={vi.fn()} />);
  expect(screen.getByDisplayValue("Second motion")).toBeTruthy();
  expect(screen.getByLabelText("勾选第 1 行")).toHaveProperty("checked", false);
  expect(studioHasUnsavedDraft(useStudioStore.getState())).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "删除行" }));
  expect(studioHasUnsavedDraft(useStudioStore.getState())).toBe(false);
});

it("replays the exact old request and never consumes revised or newly added rows", async () => {
  const session = createBoardDraftSession("p", useStudioStore.getState().setBoardDraftDirty), imported = vi.fn();
  const submit = await readyAtomicBoard(imported, session);
  api.boardCommit.mockRejectedValueOnce(new Error("lost acknowledgement"));
  fireEvent.click(submit);
  await screen.findByText(/提交结果暂无法确认/);
  const old = api.boardCommit.mock.calls[0][0];
  fireEvent.change(screen.getByLabelText("第 1 镜提示词"), { target: { value: "Only a later draft" } });
  fireEvent.click(screen.getByRole("button", { name: "+ 加一行" }));
  fireEvent.change(screen.getByLabelText("第 3 镜提示词"), { target: { value: "New unsent row" } });
  cleanup();
  render(<FolderBatchImportPanel projectId="p" initialTab="board" boardSession={session} onImported={imported} onCancel={vi.fn()} />);
  api.boardReceipt.mockResolvedValueOnce(null);
  fireEvent.click(await screen.findByRole("button", { name: "核对后重试同一操作" }));
  await screen.findByText(/原镜头已创建，后续编辑未提交/);
  expect(api.boardCommit).toHaveBeenCalledTimes(2);
  expect(api.boardCommit.mock.calls[1][0]).toBe(old);
  expect(JSON.stringify(old)).not.toContain("Only a later draft");
  expect(screen.getByDisplayValue("Only a later draft")).toBeTruthy();
  expect(screen.getByDisplayValue("New unsent row")).toBeTruthy();
  expect(screen.queryByDisplayValue("Second motion")).toBeNull();
  expect(screen.getByLabelText("勾选第 1 行")).toHaveProperty("checked", false);
  expect(studioHasUnsavedDraft(useStudioStore.getState())).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "清空表格" }));
  expect(studioHasUnsavedDraft(useStudioStore.getState())).toBe(false);
  expect(screen.queryByRole("button", { name: "核对本次回执" })).toBeNull();
});

it("treats a recovered or historical receipt without a row snapshot as informational", async () => {
  const operation = "bdo_7c309786-927f-4dcf-aa72-104f0bd3d18c";
  const old = { version: 1, projectId: "p", operationId: operation, shotIds: ["old-shot"] };
  localStorage.setItem("ai-studio.board.operation:p", operation);
  api.boardReceipt.mockResolvedValue(old);
  api.boardReceipts.mockResolvedValue({ items: [old] });
  const imported = vi.fn();
  render(<FolderBatchImportPanel projectId="p" initialTab="board" onImported={imported} onCancel={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "+ 加一行" }));
  fireEvent.change(screen.getByLabelText("第 1 镜提示词"), { target: { value: "Reopened and typed" } });
  fireEvent.click(await screen.findByRole("button", { name: "查看最近看板回执" }));
  await screen.findByText(/最近一次看板创建 1 个镜头/);
  expect(imported).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "核对本次回执" }));
  await waitFor(() => expect(imported).toHaveBeenCalledExactlyOnceWith(["old-shot"]));
  expect(screen.getByDisplayValue("Reopened and typed")).toBeTruthy();
  expect(api.boardCommit).not.toHaveBeenCalled();
});

it("a late receipt from the old mount cannot clear rows or navigate the new project", async () => {
  const session = createBoardDraftSession("p"), imported = vi.fn();
  const button = await readyAtomicBoard(imported, session);
  const reply = deferred<unknown>();
  api.boardCommit.mockReturnValueOnce(reply.promise);
  fireEvent.click(button);
  const id = api.boardCommit.mock.calls[0][0].operationId;
  cleanup();
  render(<FolderBatchImportPanel projectId="q" initialTab="board" boardSession={session} onImported={imported} onCancel={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "+ 加一行" }));
  fireEvent.change(screen.getByLabelText("第 1 镜提示词"), { target: { value: "New project only" } });
  await act(async () => reply.resolve({ version: 1, projectId: "p", operationId: id, shotIds: ["remote-1", "remote-2"] }));
  expect(imported).not.toHaveBeenCalled();
  expect(screen.getByDisplayValue("New project only")).toBeTruthy();
  expect(session.rows.map(row => row.prompt)).toEqual(["First motion", "Second motion"]);
  expect(localStorage.getItem("ai-studio.board.operation:p")).toBe(id);
});

describe("A2 · project pairing board participates in desktop close protection", () => {
  const dirty = () => studioHasUnsavedDraft(useStudioStore.getState());
  const board = (project: string) => createBoardDraftSession(project, useStudioStore.getState().setBoardDraftDirty);
  const show = (session: BoardDraftSession) => render(
    <FolderBatchImportPanel projectId={session.projectId} initialTab="board" boardSession={session} onImported={vi.fn()} onCancel={vi.fn()} />,
  );
  afterEach(() => useStudioStore.setState({ boardDraftProjects: new Set<string>() }));

  it("keeps an unchecked row on panel close, a cancelled exit and project round trip, until explicit clear", async () => {
    const a = board("p"), b = board("q");
    expect(dirty()).toBe(false);
    const first = show(a);
    fireEvent.click(screen.getByRole("button", { name: "+ 加一行" }));
    fireEvent.change(screen.getByLabelText("第 1 镜提示词"), { target: { value: "Do not lose" } });
    fireEvent.click(screen.getByLabelText("勾选第 1 行"));
    expect(dirty()).toBe(true);
    first.unmount();
    useStudioStore.getState().resetDraft("p");
    const second = show(b);
    expect(screen.queryByDisplayValue("Do not lose")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "+ 加一行" }));
    fireEvent.click(screen.getByRole("button", { name: "清空表格" }));
    expect(dirty()).toBe(true);
    second.unmount();
    show(a);
    expect(screen.getByDisplayValue("Do not lose")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "清空表格" }));
    expect(dirty()).toBe(false);
  });

  it("preserves unapplied pasted prompts while the panel is closed and clears the flag after the last row is acknowledged", async () => {
    const a = board("p");
    const first = show(a);
    fireEvent.click(screen.getByRole("button", { name: "粘贴批量提示词" }));
    fireEvent.change(screen.getByLabelText("粘贴批量提示词"), { target: { value: "Not yet applied" } });
    first.unmount();
    expect(dirty()).toBe(true);
    const reopened = show(a);
    expect(screen.getByDisplayValue("Not yet applied")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("粘贴批量提示词"), { target: { value: "" } });
    expect(dirty()).toBe(false);
    reopened.unmount();
    const imported = vi.fn();
    const submit = await readyAtomicBoard(imported, a);
    expect(dirty()).toBe(true);
    fireEvent.click(submit);
    await waitFor(() => expect(imported).toHaveBeenCalled());
    expect(dirty()).toBe(false);
  });
});

const packageApi=vi.hoisted(()=>({install:vi.fn(),recheck:vi.fn()}));
vi.mock("../../product/transport",async importOriginal=>{
  const actual = await importOriginal<typeof import("../../product/transport")>();
  return {...actual,customWorkflowTransport:{...actual.customWorkflowTransport,
    installWorkflowPackage:packageApi.install,recheckInstalledWorkflowPackage:packageApi.recheck}};
});
const installedPika = {
  status:"ALREADY_INSTALLED", name:"Pika Flex 6 步", workflowVersionId:"destination-v", recipeId:"destination-r",
  workflowVersion:"1.0.0", recipeVersion:"1.0.0", category:"video", capability:"COMFY_OFFLINE", enabled:true,
  runnable:false, isCurrent:true, canRecheck:true, issues:[],
};

it("opens the native ZIP picker from a blocked folder dialog without dropping the preview or submitting anything", async()=>{
  const blocked=preview("blocked",false);
  blocked.rows.forEach(row=>row.errors=[{code:"GENERATOR_UNAVAILABLE",message:"所选生成器不允许新的视频生产"}]);
  blocked.validCount=0; blocked.errorCount=blocked.rows.length;
  api.pick.mockResolvedValue(blocked);
  const pending=deferred<typeof installedPika>();
  packageApi.install.mockReturnValueOnce(pending.promise);
  packageApi.recheck.mockResolvedValueOnce({...installedPika,capability:"READY",runnable:true});
  const cancel=vi.fn();
  render(<FolderBatchImportDialog projectId="p" onImported={vi.fn()} onCancel={cancel}/>);
  await pick();
  const picker=screen.getByRole("button",{name:"安装工作流包（ZIP）"});
  fireEvent.click(picker);fireEvent.click(picker);
  expect(packageApi.install).toHaveBeenCalledOnce();
  expect(screen.getByRole("button",{name:"重新选择文件夹"})).toHaveProperty("disabled",true);
  expect(screen.getByRole("button",{name:"关闭"})).toHaveProperty("disabled",true);
  expect(screen.getByRole("button",{name:"重新校验"})).toHaveProperty("disabled",true);
  await act(async()=>pending.resolve(installedPika));
  await screen.findByText(/ComfyUI 当前离线/);
  fireEvent.click(screen.getByRole("button",{name:"重新检测运行环境"}));
  await waitFor(()=>expect(packageApi.recheck).toHaveBeenCalledExactlyOnceWith("destination-v","destination-r"));
  await screen.findByText(/工作流包已存在.*Pika Flex/);
  expect(screen.getByText("fixture")).toBeTruthy();
  expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",true);
  expect(api.discard).not.toHaveBeenCalled();
  expect(api.rescan).not.toHaveBeenCalled();
  expect(api.commit).not.toHaveBeenCalled();
  expect(cancel).not.toHaveBeenCalled();
  expect(api.generators.mock.calls.length).toBeGreaterThan(1);
});

it("does not invalidate a valid batch on picker cancel, and requires revalidation without auto-start after install",async()=>{
  packageApi.install.mockResolvedValueOnce(null).mockResolvedValueOnce({...installedPika,capability:"READY",runnable:true});
  render(<FolderBatchImportDialog projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);
  await pick();
  const picker=screen.getByRole("button",{name:"安装工作流包（ZIP）"});
  fireEvent.click(picker);
  await waitFor(()=>expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",false));
  const start = screen.getByRole("checkbox",{name:/导入后立即开始生产/});
  fireEvent.click(start);
  fireEvent.click(picker);
  await screen.findByText(/工作流包已存在.*Pika Flex/);
  expect(start).toHaveProperty("checked",false);
  expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",true);
  expect(api.commit).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button",{name:"重新校验"}));
  await waitFor(()=>expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",false));
  expect(api.rescan).toHaveBeenCalledExactlyOnceWith("session",{nameSuffix:null});
  expect(api.commit).not.toHaveBeenCalled();
});

it("keeps ZIP accessible during catalog failure, and retries the catalog without re-installing or rescanning",async()=>{
  api.generators.mockRejectedValueOnce(new Error("local read failed")).mockResolvedValue([]);
  render(<FolderBatchImportDialog projectId="p" onImported={vi.fn()} onCancel={vi.fn()}/>);
  const retry=await screen.findByRole("button",{name:"重新读取生成器"});
  expect(screen.getByRole("button",{name:"安装工作流包（ZIP）"})).toHaveProperty("disabled",false);
  fireEvent.click(retry);
  await waitFor(()=>expect(screen.queryByRole("button",{name:"重新读取生成器"})).toBeNull());
  expect(api.generators).toHaveBeenCalledTimes(2);
  expect(packageApi.install).not.toHaveBeenCalled();
  expect(api.rescan).not.toHaveBeenCalled();
  expect(api.commit).not.toHaveBeenCalled();
});

it("drops a late ZIP receipt after a project switch and leaves the new folder preview untouched",async()=>{
  const pending=deferred<typeof installedPika>();
  packageApi.install.mockReturnValueOnce(pending.promise);
  const props={onImported:vi.fn(),onCancel:vi.fn()};
  const view=render(<FolderBatchImportDialog projectId="p" {...props}/>);
  fireEvent.click(screen.getByRole("button",{name:"安装工作流包（ZIP）"}));
  view.rerender(<FolderBatchImportDialog projectId="q" {...props}/>);
  await pick();
  await act(async()=>pending.resolve(installedPika));
  expect(screen.queryByRole("article",{name:"工作流包安装结果"})).toBeNull();
  expect(screen.getByRole("button",{name:"确认导入"})).toHaveProperty("disabled",false);
  expect(api.pick).toHaveBeenCalledExactlyOnceWith("q");
  expect(api.rescan).not.toHaveBeenCalled();
  expect(api.commit).not.toHaveBeenCalled();
});
