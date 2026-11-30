// @vitest-environment node
import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

it("acquires single-instance ownership before migration and initializes logging after root selection", () => {
  const source = readFileSync("src-tauri/src/lib.rs", "utf8");
  const singleInstance = source.indexOf("tauri_plugin_single_instance::init(");
  const setup = source.indexOf(".setup(move |app|");
  const migration = source.indexOf("complete_pending_data_root_migration(");
  const logging = source.indexOf("logging::initialize(");
  const database = source.indexOf("database::initialize(");
  expect(singleInstance).toBeGreaterThan(0);
  expect(setup).toBeGreaterThan(singleInstance);
  expect(migration).toBeGreaterThan(setup);
  expect(logging).toBeGreaterThan(migration);
  expect(database).toBeGreaterThan(logging);
  const entry = source.slice(source.indexOf("pub fn run()"), source.indexOf("fn run_application("));
  expect(entry).not.toMatch(/migration|initialize_logging|install_panic_hook/);
});
