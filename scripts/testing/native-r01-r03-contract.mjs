import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, readdirSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawn, execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { verifyBoardClose } from "./native-a2-board-close.mjs";

if(process.env.AI_STUDIO_NATIVE_R01_03_ISOLATED!=="YES")throw Error("Set AI_STUDIO_NATIVE_R01_03_ISOLATED=YES to permit a new temporary native app fixture.");
const root=process.cwd(), directory=mkdtempSync(join(tmpdir(),"ai-studio-r01-03-native-"));
const frontPort=Number(process.env.AI_STUDIO_NATIVE_FRONT_PORT ?? "1420");
assert.ok(Number.isInteger(frontPort) && frontPort >= 1024 && frontPort < 65536 && ![19246,19247].includes(frontPort));
const appRoot=join(directory,"data"), viteUrl="http://127.0.0.1:"+frontPort, cdpPort=19246, comfyPort=19247;
const bin=process.env.AI_STUDIO_NATIVE_BIN ?? join(root,"src-tauri","target","debug","ai-studio.exe");
let freeCalls=0, generationCalls=0, mode="pending", vite, app, socket, walHolder;
const checkBlockedBackup=process.env.AI_STUDIO_NATIVE_UPGRADE_BLOCKED === "YES";
const upgradeFrom = Number(process.env.AI_STUDIO_NATIVE_UPGRADE_FROM ?? "56");
assert.ok([55, 56].includes(upgradeFrom), "Expected an audited 055 or 056 upgrade prefix");
const migrationHead = Math.max(...readdirSync(join(root, "src-tauri", "migrations"))
  .filter(name => /^\d+_.*\.sql$/.test(name)).map(name => Number(name.split("_")[0])));
assert.ok(migrationHead >= 57, "Expected the batch-item ownership guard");
const mock=createServer((req,res)=>{
  res.setHeader("Content-Type","application/json");
  const path=new URL(req.url,"http://127.0.0.1").pathname;
  if(path.endsWith("/queue")){
    if(mode==="unavailable"){res.statusCode=503;res.end("{}");return;}
    res.end(JSON.stringify({queue_running:[],queue_pending:mode==="pending"?[[1,"fixture-external-prompt",{},{}]]:[]}));
  } else if(path.endsWith("/free")&&req.method==="POST"){
    freeCalls++;res.end("{}");
  }else if(path.endsWith("/prompt")&&req.method==="POST"){ generationCalls++; res.statusCode=409; res.end("{}"); }
  else if(path.endsWith("/system_stats")) res.end('{"system":{},"devices":[]}');
  else if(path.endsWith("/object_info"))res.end("{}");
  else {res.statusCode=404;res.end("{}");}
});
const wait=ms=>new Promise(r=>setTimeout(r,ms));
async function until(fn,timeout,label){
  const end=Date.now()+timeout;
  while(Date.now()<end){
    try{const x=await fn();if(x)return x;}catch{}
    await wait(180);
  }
  throw Error(label);
}
async function get(url){return fetch(url,{signal:AbortSignal.timeout(1000)});}
const enc=JSON.stringify;
try{
  for(const url of [viteUrl,"http://127.0.0.1:"+cdpPort]){
    let occupied=false; try{await get(url);occupied=true;}catch{}
    if(occupied)throw Error("Test endpoint already occupied; not reusing "+url);
  }
  await new Promise((r,j)=>{mock.once("error",j);mock.listen(comfyPort,"127.0.0.1",r);});
  for(const t of ["config","roaming","local","webview"]) mkdirSync(t==="config"?join(appRoot,t):join(directory,t),{recursive:true});
  writeFileSync(join(appRoot,"config","settings.json"),enc({schemaVersion:1,comfy:{endpoint:"http://127.0.0.1:"+comfyPort,allowSystemProxy:false},desktopPreferences:{onboardingDismissed:true}}));
  if (process.env.AI_STUDIO_NATIVE_UPGRADE === "YES" || checkBlockedBackup) {
    walHolder=spawn("python",["-B",join(root,"scripts","testing","seed-native-upgrade.py"),appRoot,join(root,"src-tauri","migrations"),String(upgradeFrom)],{windowsHide:true,stdio:"inherit"});
    await until(()=>readFileSync(join(appRoot,"seed-ready"),"utf8"),14000,"Old test database did not seed");
    if(checkBlockedBackup)writeFileSync(join(appRoot,"backups"),"synthetic backup path unavailable",{flag:"wx"});
  }
  const dist = process.env.AI_STUDIO_NATIVE_DIST;
  if (dist) assert.ok(statSync(join(dist, "index.html")).isFile(), "Native test preview build is missing");
  vite=spawn(process.execPath,[join(root,"node_modules","vite","bin","vite.js"),...(dist?["preview","--outDir",dist]:[]),"--host","127.0.0.1","--port",String(frontPort),"--strictPort"],{cwd:root,windowsHide:true,stdio:"ignore"});
  await until(async()=>{if(vite.exitCode!=null)throw Error();return (await get(viteUrl)).ok;},30000,"Vite did not start");
  app=spawn(bin,[],{cwd:root,windowsHide:true,stdio:"ignore",env:{...process.env,APPDATA:join(directory,"roaming"),LOCALAPPDATA:join(directory,"local"),AI_STUDIO_DATA_ROOT:appRoot,WEBVIEW2_USER_DATA_FOLDER:join(directory,"webview"),WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:"--remote-debugging-address=127.0.0.1 --remote-debugging-port="+cdpPort}});

  if (checkBlockedBackup) {
    // Look only at windows owned by our synthetic app PID; never send keystrokes to the desktop.
    const windows = execFileSync("powershell.exe",["-NoProfile","-Command",[
      "Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes",
      "$root=[System.Windows.Automation.AutomationElement]::RootElement",
      "$proc=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ProcessIdProperty,"+app.pid+")",
      "foreach($i in 1..36){",
      " $windows=$root.FindAll([System.Windows.Automation.TreeScope]::Children,$proc)",
      " foreach($w in $windows){",
      "  try { $parts=$w.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition) } catch { continue }",
      "  $texts=($parts | ForEach-Object {$_.Current.Name}) -join ' | '",
      "  if ($texts -match '无法创建并验证升级前备份' -and $texts -match '本次未执行升级') {Write-Output 'OWNED_BACKUP_BLOCKED_DIALOG';exit 0}",
      " }; Start-Sleep -Milliseconds 250",
      "}; exit 9"
    ].join("\n")],{encoding:"utf8",windowsHide:true,timeout:14000});
    assert.ok(windows.includes("OWNED_BACKUP_BLOCKED_DIALOG"));
    const marker=readFileSync(join(appRoot,"seed-ready"),"utf8");
    const counts=JSON.parse(execFileSync("python",["-B","-c","import json,sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print(json.dumps([c.execute('select max(version) from _sqlx_migrations').fetchone()[0],c.execute('select count(*) from projects where id=?',(sys.argv[2],)).fetchone()[0],c.execute('pragma quick_check').fetchone()[0]]))",join(appRoot,"app.db"),marker],{encoding:"utf8"}));
    assert.deepEqual(counts,[upgradeFrom,1,"ok"]);
    console.log("PASS native blocked backup: owned startup dialog observed; version",upgradeFrom,"and the WAL marker are untouched; no upgrade to",migrationHead);
    process.exitCode=0;
  } else {
  const tab=await until(async()=>{const r=await get("http://127.0.0.1:"+cdpPort+"/json/list");return (await r.json()).find(t=>new URL(t.url).port===String(frontPort) && ["127.0.0.1","localhost"].includes(new URL(t.url).hostname));},35000,"isolated native WebView did not start");
  socket=new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((r,j)=>{socket.onopen=r;socket.onerror=j;});
  let id=0;const calls=new Map();
  socket.onmessage=e=>{const x=JSON.parse(e.data),p=calls.get(x.id);if(!p)return;calls.delete(x.id);clearTimeout(p.timer);if(x.error||x.result?.exceptionDetails)p.reject(Error(enc(x.error||x.result.exceptionDetails)));else p.resolve(x.result?.result?.value);};
  async function evalPage(expression){
    return new Promise((resolve,reject)=>{
      const k=++id;calls.set(k,{resolve,reject,timer:setTimeout(()=>{calls.delete(k);reject(Error("Native evaluation timeout"));},6500)});
      socket.send(enc({id:k,method:"Runtime.evaluate",params:{expression,awaitPromise:true,returnByValue:true}}));
    });
  }
  await until(()=>evalPage('Boolean(window.__TAURI_INTERNALS__ && document.querySelector(".v3-shell"))'),25000,"Native UI not ready");
  async function ipc(command,args){
    return evalPage("window.__TAURI_INTERNALS__.invoke("+enc(command)+","+enc(args)+").then(value=>({value})).catch(error=>({error}))");
  }
  async function value(c,a){const r=await ipc(c,a);if(r.error)throw Error(c+": "+enc(r.error));return r.value;}

  if (process.env.AI_STUDIO_NATIVE_UPGRADE === "YES") {
    const marker=readFileSync(join(appRoot,"seed-ready"),"utf8");
    const projects=await value("project_list",{});
    assert.ok(projects.some(project=>project.id===marker));
    const backup=readdirSync(join(appRoot,"backups")).find(name=>name.startsWith("app.db.pre-migrate-v"+upgradeFrom+"-")&&name.endsWith(".bak"));
    assert.ok(backup,"Previous version snapshot is missing");
    let checked=JSON.parse(execFileSync("python",["-B","-c","import json,sqlite3,sys; p,c,b=sys.argv[1:]; a=sqlite3.connect(c); z=sqlite3.connect(b); print(json.dumps([[d.execute('select max(version) from _sqlx_migrations').fetchone()[0],d.execute('select name from projects where id=?',(p,)).fetchone()[0],d.execute('pragma quick_check').fetchone()[0],d.execute('select count(*) from sqlite_master where type=? and name=?',('trigger','immutable_batch_item_parent')).fetchone()[0]] for d in (a,z)]))",marker,join(appRoot,"app.db"),join(appRoot,"backups",backup)],{encoding:"utf8"}));
    assert.deepEqual(checked,[[migrationHead,"WAL-only isolated upgrade marker","ok",1],[upgradeFrom,"WAL-only isolated upgrade marker","ok",0]]);
    walHolder?.kill();
    console.log("PASS native upgrade:",upgradeFrom,"to",migrationHead,"preserves the WAL marker; ownership guard only in the upgraded database; pre-upgrade snapshot verified");
  }
  const owner=await value("project_create",{name:"R02 Isolated owner",description:null});
  const other=await value("project_create",{name:"R02 Isolated other",description:null});
  const shot=projectId=>value("product_creation_shot_create",{projectId,sourceShotId:null});
  const [a,b,c]=[await shot(owner.id),await shot(owner.id),await shot(other.id)];
  const ids=[a.id??a.shotId,b.id??b.shotId],cross=c.id??c.shotId;
  assert.ok(ids.every(Boolean)&&cross);
  const ask=(shotIds,text)=>({request:{projectId:owner.id,shotIds,stage:"video",source:{type:"text",text}}});
  const receipt=await value("bulk_assign_shot_prompt",ask(ids,"Native fixture video prompt"));
  assert.equal(receipt.projectId,owner.id);assert.equal(receipt.stage,"video");assert.deepEqual(new Set(receipt.updatedShotIds),new Set(ids));
  assert.ok((await ipc("bulk_assign_shot_prompt",ask([ids[0],cross],"must not persist"))).error);
  const malformed=ask(ids,"bad DTO");delete malformed.request.shotIds;
  assert.ok((await ipc("bulk_assign_shot_prompt",malformed)).error);
  assert.ok((await ipc("comfy_free_memory",{})).error);
  assert.equal(freeCalls,0);
  mode="unavailable";
  assert.ok((await ipc("comfy_free_memory",{})).error);
  assert.equal(freeCalls,0);
  mode="idle";
  await value("comfy_free_memory",{});assert.equal(freeCalls,1);
  function dbs(dir,depth=0){return readdirSync(dir,{withFileTypes:true}).flatMap(e=>e.isDirectory()&&depth<4?dbs(join(dir,e.name),depth+1):e.name==="app.db"?[join(dir,e.name)]:[]);}
  const file=dbs(appRoot)[0];if(!file)throw Error("Isolated DB path not found");
  const output=execFileSync("python",["-c","import json,sqlite3,sys; d=sqlite3.connect(sys.argv[1]); print(json.dumps([d.execute('SELECT shot_id,stage,prompt_text FROM shot_stage_prompts').fetchall(),d.execute('SELECT count(*) FROM tasks').fetchone()[0]]))",file],{encoding:"utf8"});
  const [rows,tasks]=JSON.parse(output);
  if (process.env.AI_STUDIO_NATIVE_R04_05 === "YES") {
    const startup=await until(async()=>{
      const status=await value("task_startup_recovery_status",{});
      return status.phase==="complete"&&status;
    },15000,"Rust startup recovery report did not complete");
    assert.equal(startup.report.examined,0);
    const initial=await value("product_run_page",{request:{projectId:owner.id,filter:"all"}});
    assert.deepEqual(initial.items,[]);
    execFileSync("python",["-c",[
      "import sqlite3,sys",
      "d=sqlite3.connect(sys.argv[1])",
      "stamp='2026-12-13T01:00:00+00:00'",
      "data=[('pbt_fixture%02d'%i,sys.argv[2],'Synthetic '+str(i),'COMPLETED' if i==39 else 'READY',stamp,stamp) for i in range(40)]",
      "d.executemany('INSERT INTO production_batches(id,project_id,name,status,created_at,updated_at) VALUES (?,?,?,?,?,?)',data)",
      "d.commit()"
    ].join("\n"),file,owner.id],{encoding:"utf8"});
    const runPage=(params)=>value("product_run_page",{request:{projectId:owner.id,...params}});
    const first=await runPage({});
    assert.equal(first.items.length,30);assert.ok(first.nextCursor);
    const second=await runPage({cursor:first.nextCursor});
    assert.equal(second.items.length,10);assert.equal(second.nextCursor,null);
    const narrow=[...first.items,...second.items];
    assert.deepEqual(narrow.map(row=>row.ref.id),Array.from({length:40},(_,i)=>'pbt_fixture'+String(i).padStart(2,'0')));
    assert.ok(narrow.every(row=>row.resultCount===0&&row.projectId===owner.id));
    assert.ok((await ipc("product_run_list",{projectId:owner.id,filter:"all"})).error, "retired runtime entry is still callable");
    for (const projected of narrow) {
      assert.ok(!("availableActions" in projected)&&!("detail" in projected)&&!("resultsSummary" in projected));
    }
    const filtered=await runPage({filter:"completed",keyword:"synthetic 39"});
    assert.deepEqual(filtered.items.map(r=>r.ref.id),["pbt_fixture39"]);
    assert.ok((await ipc("product_run_page",{request:{projectId:other.id,cursor:first.nextCursor}})).error);
    assert.ok((await ipc("product_run_page",{request:{projectId:owner.id,filter:"active",cursor:first.nextCursor}})).error);
    const activity=await value("product_run_activity_summary",{projectId:owner.id});
    assert.equal(activity.total,39);assert.equal(activity.items.length,3);
    assert.equal(activity.primaryTaskId,null);
    if (process.env.AI_STUDIO_NATIVE_R06 === "YES") {
      const fixtureSql = [
        "import sqlite3,sys",
        "db=sqlite3.connect(sys.argv[1]); db.execute('PRAGMA foreign_keys=ON')",
        "project,shot=sys.argv[2:4]; stamp='2026-12-13T01:00:00+00:00'",
        "db.execute(\"INSERT INTO workflows (id,name,category,mode,created_at,updated_at) VALUES ('wf-r06','Fixture','video','video',?,?)\",(stamp,stamp))",
        "db.execute(\"INSERT INTO workflow_versions (id,workflow_id,version,api_workflow_json,workflow_sha256,created_at) VALUES ('ver-r06','wf-r06','1','{}','test',?)\",(stamp,))",
        "db.execute(\"INSERT INTO recipes (id,workflow_version_id,version,schema_version,recipe_yaml,recipe_sha256,created_at) VALUES ('rec-r06','ver-r06','1',1,'','test',?)\",(stamp,))",
        "db.execute(\"INSERT INTO production_batch_items (id,batch_id,ordinal,workflow_version_id,recipe_id,values_json,status,created_at,updated_at) VALUES ('pbi_fixture01','pbt_fixture00',0,'ver-r06','rec-r06','{}','PENDING',?,?)\",(stamp,stamp))",
        "db.execute(\"INSERT INTO shot_generation_links (id,shot_id,stage,production_batch_item_id,created_at) VALUES ('link-r06',?,'video','pbi_fixture01',?)\",(shot,stamp))",
        "db.commit()",
      ].join("\n");
      execFileSync("python",["-c",fixtureSql,file,owner.id,ids[0]],{encoding:"utf8"});
      const state=await value("product_run_shot_states",{request:{projectId:owner.id,shotIds:ids}});
      assert.equal(state.unlocatedActiveCount,0);
      assert.equal(state.items.find(row=>row.shotId===ids[0]).state,"QUEUED");
      assert.equal(state.items.find(row=>row.shotId===ids[0]).taskId,null);
      assert.equal(state.items.find(row=>row.shotId===ids[0]).progress.total,1);
      assert.ok((await ipc("product_run_shot_states",{request:{projectId:owner.id,shotIds:[ids[0],cross]}})).error);
      async function restoreNative(route) {
        const payload = enc({version:2,route});
        await evalPage("localStorage.setItem('aistudio.appRoute.v2',"+enc(payload)+"); location.reload(); true").catch(()=>false);
      }
      await restoreNative({kind:"runs",projectId:owner.id,run:{source:"queue-batch",id:"pbt_fixture39"}});
      await until(()=>evalPage("Boolean(document.querySelector('.run-detail h2')?.textContent?.includes('Synthetic 39'))"),22000,"Deep link outside first page did not open");
      await until(()=>evalPage("Boolean(document.querySelector('.v3-queue-pill')?.textContent?.includes('39项'))"),10000,"Topbar activity count did not arrive");
      await until(()=>evalPage("Boolean([...document.querySelectorAll('button')].find(x=>x.textContent?.trim()==='加载更多运行')?.click() || document.querySelectorAll('.run-card-head').length===40)"),10000,"Run page did not load more");
      await restoreNative({kind:"create",projectId:owner.id,stage:"video"});
      await until(()=>evalPage("Boolean(document.querySelector('[data-status=QUEUED]'))"),23000,"Board did not show a queued Shot without a Task");
      console.log("PASS native R06: shot IPC read & cross-project rejection, no-Task queue shown on real board, exact header activity, deep-link and load more on real Runs page");
    }

    console.log("PASS native R04/R05: read-only startup report, 40 scoped runs ordered across two pages, retired list rejected, server search, rejected mixed cursors and exact activity counts");
  }

  if (process.env.AI_STUDIO_NATIVE_R08_R11 === "YES") {
    const file=join(appRoot,"app.db");
    const ir=join(root,"H3-Context-IR");
    const project=await value("project_create",{name:"Native H3 and board synthetic",description:""});
    const profile=JSON.parse(execFileSync("python",["-B",join(ir,"h3-context-ir-director","scripts","profile.py"),file],{encoding:"utf8"}));
    const exactRef=pair=>"generator:v1:"+Buffer.from(JSON.stringify([pair.workflowVersionId,pair.recipeId])).toString("hex");
    const catalog=await value("product_generators_list",{projectId:project.id,stage:"video"});
    for (const pair of Object.values(profile)) assert.ok(catalog.some(option=>option.availability&&option.selectionRef===exactRef(pair)), "Python and Native generator identity disagree");
    const text=catalog.find(g=>g.availability&&g.selectionRef===exactRef(profile.text));
    assert.ok(text);
    const textPrompt="integrated_multimodal_description: [Shot 1] A ceramic cup rests beside a rain-streaked window.\n\noverall_soundscape: Rain taps the glass.\n\nnon_diegetic_music: N/A";
    const rows=[{name:"Native isolated board",prompt:textPrompt,values:{},inputs:[]}];
    const request={projectId:project.id,operationId:"bdo_"+randomUUID(),selectionRef:text.selectionRef,rows};
    const receipt=await value("product_creation_board_commit",{request});
    assert.equal(receipt.shotIds.length,1);
    assert.deepEqual(await value("product_creation_board_commit",{request}),receipt);
    assert.deepEqual(await value("product_creation_board_receipt",{projectId:project.id,operationId:request.operationId}),receipt);
    assert.ok((await ipc("product_creation_board_receipt",{projectId:other.id,operationId:request.operationId})).error);
    const mismatch={...request,rows:[{...rows[0],name:"Changed name"}]};
    assert.equal((await ipc("product_creation_board_commit",{request:mismatch})).error?.code,"BOARD_OPERATION_CONFLICT");
    const invalid={...request,operationId:"bdo_"+randomUUID(),rows:[{...rows[0],name:"Valid but not written"},{...rows[0],name:"",prompt:""}]};
    const error=(await ipc("product_creation_board_commit",{request:invalid})).error;
    assert.equal(error?.code,"BOARD_ROW_INVALID",JSON.stringify(error));
    assert.equal(error.details.inputRow,2);
    assert.equal(await value("product_creation_board_receipt",{projectId:project.id,operationId:invalid.operationId}),null);
    assert.equal(await value("product_creation_board_close_uncommitted",{projectId:project.id,operationId:invalid.operationId}),null);
    assert.equal((await ipc("product_creation_board_commit",{request:{...invalid,rows:[{...rows[0],name:"Too late to create"}]}})).error?.code,"BOARD_OPERATION_CONFLICT");
    assert.deepEqual(await value("product_creation_board_close_uncommitted",{projectId:project.id,operationId:request.operationId}),receipt);

    const listed=await value("product_creation_board_receipts",{projectId:project.id});
    assert.equal(listed.items.length,1);
    assert.deepEqual(listed.items[0],receipt);
    const before=JSON.parse(execFileSync("python",["-B","-c","import json,sqlite3,sys; p=sys.argv[2]; c=sqlite3.connect(sys.argv[1]); print(json.dumps([c.execute('select count(*) from '+t+' where project_id=?',(p,)).fetchone()[0] for t in ('shots','tasks','production_batches')]))",file,project.id],{encoding:"utf8"}));
    assert.deepEqual(before,[1,0,0]);
    const packageRoot=join(directory,"h3-synthetic");
    execFileSync("python",["-B",join(ir,"tests","acceptance.py"),"build",file,packageRoot],{stdio:"ignore"});
    const pack=join(packageRoot,"combined","production_package");
    const manifest=JSON.parse(readFileSync(join(pack,"manifest.json"),"utf8"));

    const recipeViews=await value("generation_catalog_list",{});
    const recipeFixtures=Object.fromEntries(Object.entries(profile).map(([mode,pair])=>[mode,recipeViews.find(recipe=>recipe.workflowVersionId===pair.workflowVersionId&&recipe.recipeId===pair.recipeId)]));
    assert.ok(Object.values(recipeFixtures).every(Boolean),"native generation catalog omitted an exact H3 pair");
    const sharedContract = await evalPage("(async()=>{const {h3RecipeContract,h3ModeSupported}=await import('/src/features/runtime/h3RecipeContract.ts'); const modes={text:'FL2VA_TEXT_TO_VIDEO',image:'FL2VA_IMAGE_TO_VIDEO',firstLast:'FL2VA_FIRST_LAST',reference:'REF2VA_VIDEO_IMAGE'}; return Object.fromEntries(Object.entries("+enc(recipeFixtures)+").map(([mode,recipe])=>{const r=h3RecipeContract(recipe); return [mode,r.ok?{supported:h3ModeSupported(r.contract,modes[mode]),durations:r.contract.durationOptions}:{reason:r.reason}]}));})()");
    for(const s of manifest.shots){
      const contract=sharedContract[s.mode];
      assert.ok(contract?.supported,JSON.stringify({mode:s.mode,contract}));
      assert.ok(contract.durations.includes(s.durationSeconds),JSON.stringify({mode:s.mode,seconds:s.durationSeconds}));
    }
    const preview=await value("folder_batch_import_pick_path",{projectId:project.id,path:pack});
    assert.equal(preview.validCount,manifest.shots.length,JSON.stringify(preview.rows.flatMap(row=>row.errors)));
    const write=await value("folder_batch_import_commit",{request:{sessionId:preview.sessionId,previewVersion:preview.previewVersion,manifestSha256:preview.manifestSha256,includeRowKeys:preview.rows.map(row=>row.rowKey),createQueue:true,autoStart:false,nameSuffix:null}});
    assert.equal(write.outcome,"completed",JSON.stringify(write));
    assert.equal(write.itemCount,manifest.shots.length);
    assert.equal(write.autoStarted,false);
    execFileSync("python",["-B",join(ir,"tests","verify_import.py"),file,pack,write.batchId],{stdio:"ignore"});
    const audit=await value("product_project_integrity_page",{request:{projectId:project.id}});
    assert.deepEqual(audit.items,[]);
    const assetsAudit=await value("product_project_integrity_page",{request:{projectId:project.id,kind:"ASSET_FILE"}});
    assert.deepEqual(assetsAudit.items,[]);
    console.log("PASS native R08/R10/R11: same Python H3 fixture accepted by TypeScript contract and Native active pair/inputs, synthetic package keeps authored sequences and frozen inputs, board exact atomic receipt and late failure, no generation Tasks, project/media integrity IPC");
  }

  for(const item of ids)assert.equal(rows.find(x=>x[0]===item&&x[1]==="video")?.[2],"Native fixture video prompt");
  assert.ok(!rows.some(x=>x[2]==="must not persist"||x[2]==="bad DTO"));assert.equal(tasks,0);
  console.log("PASS Native Tauri: 2 video prompts written, wrong-project and malformed calls rejected, 0 Tasks; mock Comfy free counts pending=0 unknown=0 idle=1");
  if (process.env.AI_STUDIO_NATIVE_WORKFLOW_DIRECT === "YES") {
    const { verifyWorkflowDirect } = await import("./native-workflow-direct.mjs");
    await verifyWorkflowDirect({ app, owner, evalPage, until, value, directory, file });
  }
  if (process.env.AI_STUDIO_NATIVE_FOLDER_REBIND === "YES") {
    const { verifyFolderGeneratorRebind } = await import("./native-folder-generator-rebind.mjs");
    await verifyFolderGeneratorRebind({ app, owner, evalPage, until, value, directory, file });
    assert.equal(generationCalls, 0, "Import-only must not POST /prompt");
  }
  if (process.env.AI_STUDIO_NATIVE_BOARD_CLOSE === "YES")
    await verifyBoardClose({app, owner, evalPage, until, wait});
  console.log("Isolated evidence dir="+directory);
  }
}finally{
  socket?.close();
  if(walHolder&&walHolder.exitCode===null)walHolder.kill();
  if(app&&app.exitCode===null)app.kill();
  if(vite&&vite.exitCode===null)vite.kill();
  mock.close();
}
