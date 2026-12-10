// Runs against an owned Native app and database with an embedded frontend.
import { spawn, execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'node:net';
import assert from 'node:assert/strict';

const [exeArg, resultArg, ...folders] = process.argv.slice(2);
assert(exeArg && resultArg, 'native_import.mjs <executable> <receipt.json> [package directories]');
const executable = resolve(exeArg);
const root = mkdtempSync(join(tmpdir(), 'h3-native-'));
const dataRoot = join(root, 'data');
mkdirSync(dataRoot);
const server = createServer();
await new Promise((ok, fail) => server.once('error', fail).listen(0, '127.0.0.1', ok));
const { port } = server.address();
await new Promise(ok => server.close(ok));
const child = spawn(executable, [], {
  windowsHide: true,
  stdio: 'ignore',
  env: { ...process.env, AI_STUDIO_DATA_ROOT: dataRoot,
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` },
});
const result = { root, pid: child.pid, catalog: [], packages: [] };
let socket;
let serial = 0;
const sleep = ms => new Promise(ok => setTimeout(ok, ms));

async function evaluate(expression) {
  const id = ++serial;
  return new Promise((ok, fail) => {
    const handler = event => {
      const { id: reply, result: value, error } = JSON.parse(event.data);
      if (reply !== id) return;
      clearTimeout(timer);
      socket.removeEventListener('message', handler);
      if (error || value.exceptionDetails) fail(Error(JSON.stringify(error ?? value.exceptionDetails)));
      else ok(value.result.value);
    };
    const timer = setTimeout(() => {
      socket.removeEventListener('message', handler);
      fail(Error('Native IPC debugger timeout'));
    }, 35000);
    socket.addEventListener('message', handler);
    socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: {
      expression, awaitPromise: true, returnByValue: true,
    } }));
  });
}

async function invoke(name, args) {
  const receipt = await evaluate(`(async()=>{try{return {ok:await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(name)},${JSON.stringify(args)})}}catch(error){return {error}}})()`);
  if ('error' in receipt) throw Error(`${name}: ${JSON.stringify(receipt.error)}`);
  return receipt.ok;
}

try {
  const deadline = Date.now() + 30000;
  for (let target; Date.now() < deadline && !socket; await sleep(250)) {
    if (child.exitCode !== null) throw Error(`Owned app exited with code ${child.exitCode}`);
    try {
      const tabs = await (await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(600) })).json();
      target = tabs.find(tab => tab.type === 'page' && tab.url !== 'about:blank');
    } catch { continue; }
    if (target) {
      socket = new WebSocket(target.webSocketDebuggerUrl);
      await new Promise((ok, fail) => { socket.onopen = ok; socket.onerror = fail; });
    }
  }
  assert(socket, 'Owned app debugger was unavailable');
  let page;
  while (Date.now() < deadline) {
    page = await evaluate("({ url: location.href, ready: !!window.__TAURI_INTERNALS__?.invoke && !!document.querySelector('.v3-shell') })");
    const url = new URL(page.url);
    if (url.protocol === 'chrome-error:') break;
    if (page.ready) {
      assert(
        url.protocol === 'tauri:' || (['http:', 'https:'].includes(url.protocol) && url.hostname === 'tauri.localhost'),
        'Use a Tauri build with the embedded frontend for Native acceptance',
      );
      break;
    }
    await sleep(250);
  }
  assert(page?.ready, 'Embedded AI Studio frontend failed to load');
  const project = await invoke('project_create', { name: 'H3 isolated acceptance', description: '' });
  result.project = project.id;
  const catalog = await invoke('product_generators_list', { projectId: project.id, stage: 'video' });
  result.catalog = catalog.map(({ selectionRef, name, mode, availability, availabilityReason }) => ({ selectionRef, name, mode, availability, availabilityReason }));
  const projectFiles = resolve(dirname(fileURLToPath(import.meta.url)), '..');
  const profile = JSON.parse(execFileSync('python', [join(projectFiles, 'h3-context-ir-director', 'scripts', 'profile.py'), join(dataRoot, 'app.db')], { encoding: 'utf8' }));
  for (const pair of Object.values(profile)) {
    const selection = 'generator:v1:' + Buffer.from(JSON.stringify([pair.workflowVersionId, pair.recipeId])).toString('hex');
    assert(catalog.some(entry => entry.availability && entry.selectionRef === selection));
  }
  result.profile = profile;
  if (folders[0] === '--minimal') {
    const folder = join(root, 'MINIMAL_IMPORT_FIXTURE');
    mkdirSync(folder);
    writeFileSync(join(folder, 'manifest.json'), JSON.stringify({
      format: 'ai-studio-shot-batch', version: 1, name: 'H3 minimal Native fixture',
      generators: { text: profile.text }, shots: [{ id: 'MIN-01', name: 'MIN-01', mode: 'text',
        prompt: 'integrated_multimodal_description: [Shot 1] A ceramic cup rests beside a rain-streaked window.\n\noverall_soundscape: Rain taps the glass.\n\nnon_diegetic_music: N/A', durationSeconds: 5 }],
      queue: { create: true, autoStart: false },
    }, null, 2));
    folders.splice(0, 1, folder);
  }
  if (folders[0] === '--suite') {
    const output = resolve(folders[1]);
    execFileSync('python', [join(projectFiles, 'tests', 'acceptance.py'), 'build', join(dataRoot, 'app.db'), output], { stdio: 'inherit' });
    folders.splice(0, 2, join(output, 'combined', 'production_package'));
  }
  if (folders[0] === '--veda') {
    const corpus = folders[1];
    const output = join(root, 'veda');
    execFileSync('python', [join(projectFiles, 'h3-context-ir-director', 'scripts', 'director.py'),
      join(corpus, 'cases', 'reference-01', 'source_context', 'context-ir.json'),
      '--media-root', join(corpus, 'source_media'), '--database', join(dataRoot, 'app.db'),
      '--reference-package', 'minimax_h3_reference_veda_turbo_1_3_0', '--output', output], { stdio: 'inherit' });
    folders.splice(0, 2, join(output, 'production_package'));
  }
  for (const folder of folders) {
    const path = resolve(folder);
    const manifest = JSON.parse(readFileSync(join(path, 'manifest.json'), 'utf8'));
    const preview = await invoke('folder_batch_import_pick_path', { projectId: project.id, path });
    const receipt = { path, preview };
    result.packages.push(receipt);
    assert.equal(preview.validCount, manifest.shots.length, JSON.stringify(preview.rows.flatMap(row => row.errors)));
    const request = {
      sessionId: preview.sessionId, previewVersion: preview.previewVersion,
      manifestSha256: preview.manifestSha256, includeRowKeys: preview.rows.map(row => row.rowKey),
      createQueue: true, autoStart: false, nameSuffix: null,
    };
    receipt.commit = await invoke('folder_batch_import_commit', { request });
    assert.equal(receipt.commit.outcome, 'completed', JSON.stringify(receipt.commit));
    assert.equal(receipt.commit.itemCount, manifest.shots.length);
    assert.equal(receipt.commit.autoStarted, false);
    receipt.database = JSON.parse(execFileSync('python', [join(projectFiles, 'tests', 'verify_import.py'),
      join(dataRoot, 'app.db'), path, receipt.commit.batchId], { encoding: 'utf8' }));
  }
} catch (error) {
  result.error = String(error);
  process.exitCode = 1;
} finally {
  socket?.close();
  try {
    if (child.pid && child.exitCode === null) {
      const childPath = executable.replaceAll("'", "''");
      execFileSync('powershell.exe', ['-NoProfile', '-Command',
        `$p=Get-Process -Id ${child.pid} -ErrorAction Stop; if($p.Path -ne '${childPath}') {throw 'Owned app identity mismatch'}; if(!$p.CloseMainWindow() -or !$p.WaitForExit(15000)) {throw 'Owned app remained open'}`],
      { windowsHide: true, timeout: 18000 });
    }
  } catch (error) {
    result.closeError = String(error);
    process.exitCode = 1;
  }
  writeFileSync(resultArg, JSON.stringify(result, null, 2));
  console.log(JSON.stringify({ path: resultArg, imported: result.packages.length, error: result.error, closeError: !!result.closeError }));
}
