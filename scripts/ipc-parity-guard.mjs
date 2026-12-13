import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import ts from "typescript";
import { maskRust } from "./backend-boundary-guard.mjs";

const norm = (root, path) => relative(root, path).replaceAll("\\", "/");
const is = (root, path, target) => norm(root, path) === target;
const walk = (dir) => readdirSync(dir, { withFileTypes: true })
  .flatMap((e) => e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]);
const id = "[a-zA-Z_][a-zA-Z_0-9]*";

export function registeredCommands(src) {
  const block = maskRust(src).match(/\.invoke_handler\(\s*(?:tauri::)?generate_handler!\s*\[([\s\S]*?)\]\s*\)/)?.[1];
  if (!block) throw new Error("RPC_PARITY: no production Tauri handler");
  const entries = new Map();
  for (const path of block.split(",").map((x) => x.trim()).filter(Boolean)) {
    const m = new RegExp("^commands(?:::(?:" + "(" + id + "(?:::" + id + ")*)"+"))?::(" + id + ")$").exec(path);
    if (!m || entries.has(m[2])) throw new Error("RPC_PARITY: invalid or duplicate handler " + path);
    entries.set(m[2], m[1] || "mod");
  }
  return entries;
}

export function verifyIpc(root, files) {
  const opts = { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Bundler, jsx: ts.JsxEmit.ReactJSX, skipLibCheck: true };
  const program = ts.createProgram(files, opts);
  const check = program.getTypeChecker();
  const byName = new Map();
  const unresolved = [];
  const typedCommands = new Set();
  const typed = program.getSourceFile(join(root, "src/product/transport.ts"));
  const definition = typed?.statements.find((node) => ts.isInterfaceDeclaration(node) && node.name.text === "ProductCommands");
  if (!definition?.members.length) throw new Error("PRODUCT_COMMAND_PARITY: typed map is missing");
  for (const item of definition.members) {
    if (!ts.isPropertySignature(item) || !item.name || !ts.isIdentifier(item.name))
      throw new Error("PRODUCT_COMMAND_PARITY: nonliteral command key");
    typedCommands.add(item.name.text);
    byName.set(item.name.text, ["src/product/transport.ts (type)"]);
  }
  function engine(expr, seen = new Set()) {
    const symbol = check.getSymbolAtLocation(expr);
    if (!symbol || seen.has(symbol)) return null;
    seen.add(symbol);
    if (symbol.flags & ts.SymbolFlags.Alias) {
      const alias = check.getAliasedSymbol(symbol);
      for (const target of alias.declarations || []) {
        if (is(root, target.getSourceFile().fileName, "src/services/ipc.ts") && alias.name === "invokeCommand") return "legacyAdapter";
        if (is(root, target.getSourceFile().fileName, "src/product/transport.ts") && alias.name === "productRequest") return "typedAdapter";
      }
    }
    for (const d of symbol.declarations || []) {
      if (is(root, d.getSourceFile().fileName, "src/services/ipc.ts") && symbol.name === "invokeCommand") return "legacyAdapter";
      if (is(root, d.getSourceFile().fileName, "src/product/transport.ts") && symbol.name === "productRequest") return "typedAdapter";
      if (ts.isVariableDeclaration(d) && d.initializer) {
        const v = engine(d.initializer, seen);
        if (v) return v;
      }
    }
    return null;
  }
  for (const path of files) {
    const source = program.getSourceFile(path);
    if (!source) throw new Error("RPC_PARITY: cannot parse " + path);
    function visit(node) {
      if (ts.isCallExpression(node)) {
        const edge = engine(node.expression);
        if (edge) {
          const arg = node.arguments[0];
          const loc = source.getLineAndCharacterOfPosition(node.getStart(source));
          const at = norm(root, path) + ":" + (loc.line + 1);
          const wrapper = norm(root, path) === "src/product/transport.ts" &&
            arg && ts.isIdentifier(arg) && arg.text === "command" && (() => {
              let p = node.parent;
              while (p && !ts.isFunctionDeclaration(p)) p = p.parent;
              return p?.name?.text === "productRequest";
            })();
          if (arg && ts.isStringLiteralLike(arg)) {
            if (edge === "typedAdapter" && !typedCommands.has(arg.text)) unresolved.push(at + " missing typed entry " + arg.text);
            byName.set(arg.text, [...(byName.get(arg.text) || []), at]);
          } else if (!wrapper) {
            unresolved.push(at + " nonliteral command; add it to the finite typed transport");
          }
        }
      }
      ts.forEachChild(node, visit);
    }
    visit(source);
  }
  const backend = registeredCommands(readFileSync(join(root, "src-tauri/src/lib.rs"), "utf8"));
  const commandsRoot = join(root, "src-tauri/src/commands");
  const rust = walk(commandsRoot).filter((f) => f.endsWith(".rs"));
  const moduleCache = new Map();
  function definitionFor(command, place) {
    const base = place.split("::")[0];
    if (!moduleCache.has(base)) {
      const candidates = rust.filter((p) => { const rel = norm(commandsRoot, p); return rel === base + ".rs" || rel.startsWith(base + "/") || rel === "mod.rs"; });
      moduleCache.set(base, candidates.map((p) => maskRust(readFileSync(p, "utf8"))).join("\n"));
    }
    return new RegExp("#\\s*\\[\\s*tauri\\s*::\\s*command(?:\\([^\\]]*\\))?\\s*\\]\\s*(?:#\\[[^\\]]*\\]\\s*)*pub(?:\\([^)]*\\))?\\s+(?:async\\s+)?fn\\s+" + command + "\\s*(?:<[^>]*>)?\\s*\\(").test(moduleCache.get(base));
  }
  for (const [command, sites] of byName) {
    const entry = backend.get(command);
    if (!entry || !definitionFor(command, entry))
      unresolved.push(command + " not registered/defined (" + sites.join(", ") + ")");
  }
  if (unresolved.length) throw new Error("RPC_PARITY failed:\n" + unresolved.join("\n"));
  return { commands: byName.size, typed: typedCommands.size };
}
