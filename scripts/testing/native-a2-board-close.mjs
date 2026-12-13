import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";

/** Optional native acceptance for unsubmitted visual-board drafts. The caller
 * supplies an owned, isolated Tauri process and synthetic project. */
export async function verifyBoardClose({ app, owner, evalPage, until, wait }) {
  const pid = app.pid;
  assert.ok(Number.isInteger(pid) && pid > 0 && app.exitCode === null);
  const ps = (body) => execFileSync(
    "powershell.exe", ["-NoProfile", "-NonInteractive", "-Command",
      "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ErrorActionPreference='Stop';" + body],
    { encoding: "utf8", timeout: 12000 },
  ).trim();
  const owned = "$p=Get-Process -Id " + pid + " -ErrorAction Stop;if($p.ProcessName -ne 'ai-studio'){throw 'Not the owned test app'};";
  const ownsDialog = "Add-Type -AssemblyName UIAutomationClient;Add-Type -AssemblyName UIAutomationTypes; " +
    "$id=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty," + pid + ");" +
    "$windows=[Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children,$id);";
  const requestClose = () => assert.equal(ps(owned + "$p.CloseMainWindow()"), "True");
  const isExitPrompt = () => {
    if (app.exitCode !== null) throw new Error("Owned app exited without the unsaved draft prompt");
    const pattern = ps(owned + ownsDialog + "$windows | ForEach-Object {$_.Current.Name; $_.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition) | ForEach-Object {$_.Current.Name}} | Select-String '确认退出|尚未保存'");
    return pattern.includes("确认退出") && pattern.includes("当前有尚未保存的编辑内容");
  };
  const cancelExit = () => {
    const reply = ps(owned + ownsDialog +
      "$title=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,'确认退出');" +
      "$name=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,'返回保存');" +
      "$d=$null;foreach($w in $windows){$d=$w.FindAll([Windows.Automation.TreeScope]::Descendants,$title) | Where-Object {$_.Current.ClassName -eq '#32770' -and $_.Current.NativeWindowHandle -ne 0} | Select-Object -First 1;if($d){break}};" +
      "if(!$d){'NOT_FOUND';exit 0};" +
      "$b=$d.FindAll([Windows.Automation.TreeScope]::Descendants,$name) | Where-Object {$_.Current.ClassName -in @('CCPushButton','Button') -and $_.Current.NativeWindowHandle -ne 0} | Select-Object -First 1;" +
      "if($b){" +
      "Add-Type -Name OwnedModal -Namespace AiStudioAudit -MemberDefinition '" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\")] private static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);" +
      "[System.Runtime.InteropServices.DllImport(\"user32.dll\")] private static extern bool PostMessage(IntPtr h, uint msg, IntPtr x, IntPtr y);" +
      "public static bool Click(IntPtr h, uint wanted) { uint actual; return GetWindowThreadProcessId(h, out actual) != 0 && actual == wanted && PostMessage(h, 0x00F5, IntPtr.Zero, IntPtr.Zero); }';" +
      "if([AiStudioAudit.OwnedModal]::Click([IntPtr]$b.Current.NativeWindowHandle,"+pid+")){'CANCELLED';exit 0}};" +
      // If the platform exposes only the modal close action, dismiss the
      // verified owned dialog, not the main window (both cancel the exit).
      "$i=$null;if($d.TryGetCurrentPattern([Windows.Automation.WindowPattern]::Pattern,[ref]$i)){$i.Close();'CANCELLED';exit 0};'NOT_FOUND'");
    return reply === "CANCELLED";
  };
  const click = (label, selector = "button") => evalPage(
    "(()=>{const b=[...document.querySelectorAll(" + JSON.stringify(selector) + ")].find(x=>x.textContent.trim()===" +
    JSON.stringify(label) + "); if(!b||b.disabled)return false;b.click();return true})()",
  );
  const openBoard = async () => {
    await until(async()=> {
      if (await evalPage("Boolean(document.querySelector('dialog.folder-import-dialog[open] textarea[aria-label*=提示词]'))")) return true;
      if (await click("可视化手动配对表", "dialog.folder-import-dialog[open] button")) return true;
      if (!await evalPage("Boolean(document.querySelector('dialog.folder-import-dialog[open]'))")) await click("导入分镜脚本");
      return false;
    },25000,"Open owned visual pairing table");
  };
  const closeBoard = async () => {
    await until(() => click("关闭", "dialog.folder-import-dialog[open] .folder-import header button"),5000,"Close only the import panel");
    await until(() => evalPage("!document.querySelector('dialog.folder-import-dialog[open]')"),5000,"Import panel did not close");
  };
  const editor = "dialog.folder-import-dialog[open] textarea[aria-label*=提示词]";
  const text = "SYNTHETIC BOARD CLOSE DRAFT";
  const readBoard = () => evalPage("document.querySelector(" + JSON.stringify(editor) + ")?.value==="+JSON.stringify(text));

  const route=JSON.stringify(JSON.stringify({version:2,route:{kind:"create",projectId:owner.id,stage:"video"}}));
  await evalPage("localStorage.setItem('aistudio.appRoute.v2',"+route+");location.reload(); true").catch(()=>false);
  await until(() => evalPage("Boolean(document.querySelector('.storyboard-header-actions'))"),23000,"Wait for owner workbench");
  await wait(1000);
  await openBoard();
  await until(() => click("+ 加一行", "dialog.folder-import-dialog[open] button"),6000,"Add a row");
  const assigned=await evalPage("(()=>{const t=document.querySelector("+JSON.stringify(editor)+");if(!t)return false;Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(t,"+
    JSON.stringify(text)+");t.dispatchEvent(new Event('input',{bubbles:true}));return true})()");
  assert.equal(assigned,true);
  await until(readBoard,5000,"Synthetic board draft not visible");

  // Test parked, not just mounted: closing the import dialog must not clear its
  // dirty state, and declining a native window close must keep its content.
  await closeBoard();
  requestClose();
  await until(isExitPrompt,8000,"Owned native window did not show an unsaved-draft prompt");
  await until(cancelExit,8000,"Could not cancel the owned native close prompt");
  await until(()=>!isExitPrompt(),8000,"Owned native close prompt did not dismiss");
  await openBoard();
  await until(readBoard,6000,"Canceling native close lost the board draft");
  requestClose();
  await until(isExitPrompt,8000,"No unsaved-draft prompt with the board still open");
  await until(cancelExit,8000,"Could not cancel close while the board was still open");
  await until(()=>!isExitPrompt(),8000,"Owned native close prompt did not dismiss with board open");
  await until(readBoard,5000,"Canceling close with the board open lost its draft");

  // An explicit board clear removes its dirty contribution. There are no
  // other dirty editors or queued tasks in this fixture.
  await until(() => click("清空表格", "dialog.folder-import-dialog[open] button"),5000,"Clear synthetic board");
  await until(() => evalPage("!document.querySelector("+JSON.stringify(editor)+")"),5000,"Synthetic board did not clear");
  await closeBoard();
  await wait(450);
  requestClose();
  await until(() => app.exitCode !== null,10000,"An empty board incorrectly blocked window close");
  assert.equal(app.exitCode,0);
  console.log("PASS native A2: closed panel still warns; cancel retains draft; explicit clear allows normal exit");
}
