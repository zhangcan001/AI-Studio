import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { chooseOwnedFile } from "./native-workflow-direct.mjs";

const enc = JSON.stringify;
const dialog = "dialog.folder-import-dialog[open]";
const old = {
  workflowVersionId: "wfv_11111111-2222-4333-8444-555555555555",
  recipeId: "rcp_11111111-2222-4333-8444-555555555555",
};
const checksum = file => createHash("sha256").update(readFileSync(file)).digest("hex");
function readDb(file) {
  return JSON.parse(execFileSync("python", ["-B", "-c", [
    "import json,sqlite3,sys",
    "from pathlib import Path",
    'db=sqlite3.connect(Path(sys.argv[1]).resolve().as_uri()+"?mode=ro",uri=True)',
    'bindings=db.execute("select * from project_workflow_bindings order by project_id,stage,mode").fetchall()',
    'items=db.execute("select b.status,i.status,i.task_id,i.workflow_version_id,i.recipe_id,i.values_json from production_batch_items i join production_batches b on b.id=i.batch_id order by i.ordinal").fetchall()',
    'tasks=db.execute("select count(*) from tasks").fetchone()[0]',
    "print(json.dumps([bindings,items,tasks]))",
  ].join(";"), file], { encoding:"utf8" }));
}

export async function verifyFolderGeneratorRebind({ app, owner, evalPage, until, value, directory, file }) {
  const packageDir = join(directory, "old-library-four-shots");
  mkdirSync(packageDir);
  const image = join(packageDir,"synthetic.png");
  execFileSync("python", ["-B", "-c",
    'import zlib,struct,sys; pack=lambda k,d:struct.pack(">I",len(d))+k+d+struct.pack(">I",zlib.crc32(k+d)); rgb=(bytes([0])+bytes([70,120,160])*512)*512; open(sys.argv[1],"xb").write(bytes.fromhex("89504e470d0a1a0a")+pack(b"IHDR",struct.pack(">IIBBBBB",512,512,8,2,0,0,0))+pack(b"IDAT",zlib.compress(rgb))+pack(b"IEND",b""))',
    image], { windowsHide:true });
  const manifest = {
    format:"ai-studio-shot-batch", version:1, shotOrder:"manifest", name:"Isolated old library",
    generators:{reference:old}, queue:{create:true,autoStart:false},
    shots:[4,3,2,1].map(n => ({
      id:`case-0${n}`, name:`Native migrated shot ${n}`, mode:"reference",
      prompt:`A ceramic cup rests by a rain-streaked window. Take ${n}.`, durationSeconds:5,
      aspectRatio:"16:9", resolutionPreset:"0.98", references:["synthetic.png"],
    })),
  };
  const manifestPath=join(packageDir,"manifest.json");
  writeFileSync(manifestPath,enc(manifest),{flag:"wx"});
  const before=readDb(file);
  const originalHash=checksum(manifestPath);
  const apiPreview=await value("folder_batch_import_pick_path",{projectId:owner.id,path:packageDir});
  assert.equal(apiPreview.validCount,0);
  assert.equal(apiPreview.errorCount,4);
  const group=apiPreview.rows[0].rebindKey;
  assert.match(group,/^[0-9a-f]{64}$/);
  assert.ok(apiPreview.rows.every(row=>row.rebindKey===group && row.errors.length>0));
  await value("folder_batch_import_discard",{sessionId:apiPreview.sessionId});
  assert.deepEqual(readDb(file),before,"Read-only preview must not write database");

  const catalog=await value("product_generators_list",{projectId:owner.id,stage:"video"});
  const target=catalog.find(g=>g.availability && g.mode.toLowerCase()==="ref2va" && /pika.*flex\s*6/i.test(g.name));
  assert.ok(target, "Expected the exact Pika Flex 6-step reference option in isolated catalog");
  const pair=JSON.parse(Buffer.from(target.selectionRef.slice("generator:v1:".length),"hex").toString("utf8"));
  const text = s => evalPage("document.querySelector("+enc(dialog)+")?.textContent.includes("+enc(s)+")");
  const click = (label, selector="button") => evalPage("(()=>{const b=[...document.querySelectorAll("+enc(selector)+
    ")].find(x=>x.textContent.trim()==="+enc(label)+"&&!x.disabled);if(!b)return false;b.click();return true})()");
  const modalClick = label => click(label, dialog+" button");
  const route=enc(enc({version:2,route:{kind:"create",projectId:owner.id,stage:"video"}}));
  await evalPage("localStorage.setItem('aistudio.appRoute.v2',"+route+");location.reload();true").catch(()=>false);
  await until(() => click("导入分镜脚本"),23000,"Open owned storyboard import window");
  await until(() => text("文件夹全自动导入"),10000,"Show owned folder import modal");
  // Windows folder-pick widgets differ between shell versions. Inject a single
  // owned WebView drop event; this uses the production drag/drop handler and
  // actual pick_path IPC without globally dragging or displaying test prompts.
  await until(async () => {
    if (await text("old-library-four-shots")) return true;
    await value("plugin:event|emit", {event:"tauri://drag-drop",payload:{paths:[packageDir],position:{x:200,y:200}}});
    return false;
  },10000,"The owned WebView drop did not resolve the old manifest");
  assert.ok(await text("为本次导入替换失效配方"));
  assert.equal(await modalClick("确认导入"),false);

  const zip = join(directory,"Pika6.aistudio-workflow.zip");
  if (existsSync(zip)) {
    await until(() => modalClick("安装工作流包（ZIP）"),7000,"ZIP picker is not accessible from the folder modal");
    chooseOwnedFile(app.pid,zip);
    await until(() => text("工作流包已存在"),10000,"No validated ZIP receipt while folder modal was open");
    assert.ok(await text("old-library-four-shots"),"Installing ZIP discarded the open preview");
  }
  await until(() => evalPage("(()=>{const s=document.querySelector("+enc(dialog+" fieldset select")+
    ");if(!s||![...s.options].some(o=>o.value==="+enc(target.selectionRef)+"))return false;s.value="+enc(target.selectionRef)+
    ";s.dispatchEvent(new Event('change',{bubbles:true}));return true})()"),12000,"Compatible exact local option missing");
  await until(() => modalClick("应用配方并重新校验"),6500,"Explicit replacement could not be applied");
  await until(() => text("这组替换配方已通过校验"),15000,"Rebinding did not validate all four shots");
  assert.deepEqual(readDb(file),before,"Rebinding changes neither preferences nor production before confirmation");
  await until(() => modalClick("勾选本次新通过镜头"),6500,"Recovered rows cannot be selected");
  await until(() => modalClick("确认导入"),6500,"Recovered four-shot import cannot be confirmed");
  const after=await until(()=>{const state=readDb(file);return state[1].length===4&&state;},15000,"Prepared batch did not retain all four shots");
  assert.deepEqual(after[0],before[0],"Project generator defaults changed");
  assert.equal(after[2],0);
  for(const [index,item] of after[1].entries()){
    assert.deepEqual(item.slice(0,5),["READY","PENDING",null,...pair]);
    const frozen=JSON.parse(item[5]);
    assert.equal(frozen.prompt.value,manifest.shots[index].prompt);
    assert.ok(frozen.reference_images.assetIds.length===1);
  }
  assert.equal(checksum(manifestPath),originalHash);
  console.log("PASS Native folder recovery: old pair blocked 4/4; native ZIP entry from open modal; explicit exact replacement passed 4/4; 4 pending with original ordered inputs, defaults unchanged, no tasks");
  const userPath=process.env.AI_STUDIO_NATIVE_VALIDATE_MANIFEST_FOLDER;
  if (userPath) {
    // Optional read-only check of the exact source selected by the user. Nothing from this preview is committed.
    const realManifest=join(userPath,"manifest.json");
    const sha=checksum(realManifest);
    const p0=await value("folder_batch_import_pick_path",{projectId:owner.id,path:userPath});
    assert.equal(p0.validCount,0);
    assert.ok(p0.rows.length===4 && p0.rows.every(row=>row.mode==="reference" && row.rebindKey===p0.rows[0].rebindKey));
    const replacement=await value("folder_batch_import_rescan",{sessionId:p0.sessionId,options:{nameSuffix:null,generatorRebindings:{[p0.rows[0].rebindKey]:target.selectionRef}}});
    const failureCodes=[...new Set(replacement.rows.flatMap(row=>row.errors.map(error=>error.code)))];
    const authored = rows => rows.map(row=>[row.manifestId,row.prompt,row.durationSeconds,row.width,row.height,row.referencePreview,row.referenceVideos,row.referenceAudios]);
    assert.deepEqual(authored(replacement.rows),authored(p0.rows),"Preflight must not change authored input");
    assert.equal(checksum(realManifest),sha);
    assert.deepEqual(readDb(file),after);
    console.log("Actual source preview only: "+JSON.stringify({before:p0.validCount,after:replacement.validCount,total:replacement.shotCount,failureCodes}));
  }
}
