
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";

// Opt-in, invoked only for the test runner's owned synthetic Windows app.
// Use the actual installed file picker without global mouse/keyboard events.
export function chooseOwnedFile(pid, path) {
  assert.ok(Number.isInteger(pid) && pid > 0);
  const quote = value => "'" + value.replaceAll("'", "''") + "'";
  const ps = [
    "$ErrorActionPreference='Stop'",
    "$p=Get-Process -Id " + pid,
    "if($p.ProcessName -ne 'ai-studio'){throw 'Not the owned test app'}",
    "Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes",
    "Add-Type -Name OwnedFileDialog -Namespace AiStudioTests -MemberDefinition '" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\")] private static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\")] private static extern bool EnumChildWindows(IntPtr h, EnumChild callback, IntPtr extra); private delegate bool EnumChild(IntPtr h, IntPtr extra);" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\")] private static extern int GetDlgCtrlID(IntPtr h);" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\")] private static extern IntPtr GetParent(IntPtr h);" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\",CharSet=System.Runtime.InteropServices.CharSet.Unicode)] private static extern int GetClassName(IntPtr h,System.Text.StringBuilder result,int n);" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\",CharSet=System.Runtime.InteropServices.CharSet.Unicode)] private static extern IntPtr SendMessage(IntPtr h,uint msg,IntPtr p,string s);" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\")] private static extern bool PostMessage(IntPtr h,uint msg,IntPtr a,IntPtr b);" +
      "private static string Kind(IntPtr h) { var s=new System.Text.StringBuilder(100); GetClassName(h,s,s.Capacity);return s.ToString(); }" +
      "private static bool Own(IntPtr h,uint wanted) { uint actual;return GetWindowThreadProcessId(h,out actual)!=0 && actual==wanted; }" +
      "public static string Select(IntPtr root,uint pid,string path) {" +
      " if(Kind(root)!=\"#32770\" || !Own(root,pid))return \"WRONG_WINDOW\";" +
      " var hlist=new System.Collections.Generic.List<IntPtr>();EnumChildWindows(root,(h,x)=>{if(Own(h,pid))hlist.Add(h);return true;},IntPtr.Zero);" +
      " IntPtr edit=IntPtr.Zero, button=IntPtr.Zero; var desc=new System.Text.StringBuilder();" +
      " foreach(var h in hlist){var k=Kind(h);int id=GetDlgCtrlID(h); if(k==\"Edit\" || k==\"ComboBox\" || k==\"ComboBoxEx32\" || k==\"Button\")desc.Append(k).Append(\":\").Append(id).Append(\",\");" +
      " if(k==\"Button\" && id==1)button=h; if(k==\"Edit\"){var a=h;while(a!=IntPtr.Zero && a!=root){if(GetDlgCtrlID(a)==1148 || GetDlgCtrlID(h)==1001){edit=h;break;}a=GetParent(a);}}}" +
      " if(edit==IntPtr.Zero || button==IntPtr.Zero)return desc.ToString();" +
      " if(SendMessage(edit,0x000C,IntPtr.Zero,path)==IntPtr.Zero)return \"FAILED_SET_FILENAME\";" +
      " return PostMessage(button,0x00F5,IntPtr.Zero,IntPtr.Zero)?\"FILE_CHOSEN\":\"FAILED_CLICK_DEFAULT\"; }';",
    "$root=[Windows.Automation.AutomationElement]::RootElement",
    "$owner=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty," + pid + ")",
    "$tree=[Windows.Automation.TreeScope]::Descendants",
    "$any=[Windows.Automation.Condition]::TrueCondition",
    "$observed=@()",
    "foreach($i in 1..24){",
    " foreach($w in $root.FindAll([Windows.Automation.TreeScope]::Children,$owner)){",
    "  $dialogs=@($w)+@($w.FindAll($tree,[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ClassNameProperty,'#32770')))",
    "  if($i -eq 24){$observed+='window '+$w.Current.ClassName+' '+$w.Current.Name}",
    "  foreach($d in $dialogs){",
    "   if($d.Current.ClassName -ne '#32770' -or $d.Current.ProcessId -ne " + pid + "){continue}",
    "   $parts=@($d.FindAll($tree,$any))",
    "   if($i -eq 24){$observed+=$d.Current.Name;$observed+=@($parts | Where-Object {$_.Current.ControlType -in @([Windows.Automation.ControlType]::Edit,[Windows.Automation.ControlType]::Button)} | Select-Object -First 35 | ForEach-Object {$_.Current.AutomationId+':'+$_.Current.ClassName+':'+$_.Current.Name})}",
    "   $edit=$parts | Where-Object {$_.Current.AutomationId -in ('1001','1148') -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Edit -and $_.Current.IsEnabled} | Select-Object -First 1",
    "   $ok=$parts | Where-Object {$_.Current.AutomationId -eq '1' -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Button -and $_.Current.IsEnabled} | Select-Object -First 1",
    "   if(!$edit){$edit=$parts | Where-Object {$_.Current.Name -match '^[^:]*?(文件名|File name)' -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Edit -and $_.Current.IsEnabled} | Select-Object -First 1}",
    "   if(!$ok){$ok=$parts | Where-Object {$_.Current.Name -match '^(打开|保存|Open|Save)(\\s*\\(|$)' -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Button -and $_.Current.IsEnabled} | Select-Object -First 1}",
    "   if(!$edit -or !$ok){$native=[AiStudioTests.OwnedFileDialog]::Select([IntPtr]$d.Current.NativeWindowHandle," + pid + "," + quote(path) + ");if($native -eq 'FILE_CHOSEN'){$native;exit 0};if($i -eq 24){$observed+=$native};continue}",
    "   $edit.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue(" + quote(path) + ")",
    "   $ok.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()",
    "   'FILE_CHOSEN';exit 0",
    "  }",
    " }",
    " Start-Sleep -Milliseconds 250",
    "}",
    "throw ('Owned file dialog controls not found: ' + ($observed -join '; '))",
  ];
  const result = execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", ps.join("\n")],
    { encoding: "utf8", windowsHide: true, timeout: 17000 });
  assert.match(result, /FILE_CHOSEN/);
}

export async function verifyWorkflowDirect({ app, owner, evalPage, until, value, directory, file }) {
  const stringify = JSON.stringify;
  const selector = ".custom-workflow-panel";
  const click = label => evalPage("(()=>{const b=[...document.querySelectorAll(" + stringify(selector + " button") +
    ")].find(x=>x.textContent.trim()===" + stringify(label) + "&&!x.disabled); if(!b)return false;b.click();return true})()");
  const text = fragment => evalPage("document.querySelector(" + stringify(selector) + ")?.textContent.includes(" + stringify(fragment) + ")");
  const dbCounts = () => JSON.parse(execFileSync("python", ["-B", "-c",
    "import json,sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print(json.dumps({t:c.execute('SELECT count(*) FROM '+t).fetchone()[0] for t in ('tasks','workflow_versions','recipes','project_workflow_bindings')}))",
    file], { encoding: "utf8" }));
  async function pick(path) {
    try { chooseOwnedFile(app.pid, path); } catch (error) {
      const current = await evalPage("({alerts:[...document.querySelectorAll('.custom-workflow-panel [role=alert]')].map(e=>e.textContent),busy:document.querySelector('.generator-settings')?.getAttribute('aria-busy')})");
      throw Error("Native file picker: " + JSON.stringify(current) + " / " + String(error.stderr || error.message).split("\n")[0]);
    }
  }
  const before = dbCounts();
  const prior = await value("workflow_workspace_query", { mode: "FAST" });
  const pika = prior.items.flatMap(item => item.runtime).find(rt => /pika.*flex\s*6/i.test(rt.name));
  assert.ok(pika && pika.workflowVersionId && pika.recipeId, "No exact embedded Pika Flex 6-step pair");

  const route = stringify(stringify({ version: 2, route: { kind: "project-settings", projectId: owner.id, section: "generators" } }));
  await evalPage("localStorage.setItem('aistudio.appRoute.v2'," + route + ");location.reload();true").catch(() => false);
  await until(() => text("导出所选配方为工作流包"), 25000, "Generator settings did not expose ZIP actions");
  const pair = stringify(stringify([pika.workflowVersionId, pika.recipeId]));
  const selected = await evalPage("(()=>{const s=document.querySelector('.custom-workflow-package-export select');s.value=" + pair +
    ";s.dispatchEvent(new Event('change',{bubbles:true}));return Boolean(s.value)})()");
  assert.equal(selected, true);

  const zip = join(directory, "Pika6.aistudio-workflow.zip");
  await until(() => click("导出所选配方为工作流包"), 5000, "Exact export action disabled");
  await pick(zip);
  await until(() => existsSync(zip), 6500, "Exact export never wrote the ZIP");
  const json = join(directory, "pika-renamed.json");
  const hash = execFileSync("python", ["-B", "-c",
    "import hashlib,sys,zipfile; from pathlib import Path; z=zipfile.ZipFile(sys.argv[1]); data=z.read('workflow_api.json'); Path(sys.argv[2]).write_bytes(data); print(hashlib.sha256(data).hexdigest())",
    zip, json], { encoding: "utf8" }).trim();
  assert.equal(hash.toLowerCase(), pika.workflowSha256.toLowerCase());
  await until(() => text("导出所选配方为工作流包"), 3500, "No workflow panel");

  await until(() => click("导入自定义工作流（JSON）"), 5000, "JSON action missing");
  await pick(json);
  await until(() => text("已找到相同的 API 工作流"), 12000, "Exact Pika JSON did not show reuse, or entered recognition");
  assert.ok(!await text("识别结果预览"));
  await until(() => click("使用已有配方"), 6000, "Existing recipe did not appear selectable");
  await until(() => evalPage("document.querySelector('.generator-settings')?.textContent.includes('没有新建配方')"), 12000, "No reuse receipt");

  await until(() => click("安装工作流包（ZIP）"), 5000, "ZIP install action missing");
  await pick(zip);
  await until(() => text("工作流包已存在"), 12000, "Exact Pika package was not reused");
  assert.ok(!await text("可从生成器下拉框选用"), "Missing mock nodes were reported as usable");
  assert.deepEqual(dbCounts(), before, "Reuse/installation changed package counts, tasks, or project bindings");
  console.log("PASS native workflow package: exact Pika6 ZIP save/open dialogs, unchanged API bytes, renamed JSON direct reuse, already-installed ZIP, missing runtime not called ready, no tasks or bindings");
}
