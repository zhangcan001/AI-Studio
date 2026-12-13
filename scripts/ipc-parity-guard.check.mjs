import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { verifyIpc } from './ipc-parity-guard.mjs';

test('IPC guard follows import aliases and reexports and rejects missing registrations or unresolved command names', () => {
  const base = resolve(tmpdir());
  const root = mkdtempSync(join(base, 'ai-studio-ipc-contract-'));
  const files = [];
  const src = (name, contents, scan = false) => {
    const path = join(root, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, contents);
    if (scan) files.push(path);
  };
  const registry = (names) => src('src-tauri/src/lib.rs', 'app.invoke_handler(tauri::generate_handler![' + names.join(',') + ']);');
  const definitions = (commandAttr = '#[tauri::command]') => src('src-tauri/src/commands/example.rs',
    commandAttr + '\npub async fn fixture_bulk() {}\n#[tauri::command]\npub fn legacy_fixture() {}');
  const frontend = (arg, scan = false) => src('src/services/caller.ts',
    'import { bridge as route } from "./barrel"; const call = route; call(' + arg + ');', scan);
  try {
    src('src/services/ipc.ts', 'export async function invokeCommand(name:string) {}', true);
    src('src/services/barrel.ts', 'export { invokeCommand as bridge } from "./ipc";', true);
    src('src/product/transport.ts', 'export interface ProductCommands { fixture_bulk:{args:{},result:{}} }; export function productRequest() {}', true);
    frontend('"legacy_fixture"', true);
    registry(['commands::example::fixture_bulk','commands::example::legacy_fixture']);
    definitions();
    assert.deepEqual(verifyIpc(root, files), { commands: 2, typed: 1 });

    registry(['commands::example::legacy_fixture']);
    assert.throws(() => verifyIpc(root, files), /fixture_bulk not registered\/defined/);
    registry(['commands::example::fixture_bulk']);
    assert.throws(() => verifyIpc(root, files), /legacy_fixture not registered\/defined/);
    registry(['commands::example::fixture_bulk','commands::example::legacy_fixture']);
    definitions('// #[tauri::command]');
    assert.throws(() => verifyIpc(root, files), /fixture_bulk not registered\/defined/);
    definitions();
    frontend('String(Date.now())');
    assert.throws(() => verifyIpc(root, files), /nonliteral command/);
  } finally {
    const rel = relative(base, root);
    if (!rel.startsWith('ai-studio-ipc-contract-') || rel.includes(sep)) throw new Error('Unexpected fixture folder');
    rmSync(root, { recursive: true, force: true });
  }
});
