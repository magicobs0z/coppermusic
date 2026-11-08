import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { createHash } from "node:crypto";
import { join } from "node:path";
import { test } from "node:test";
import ts from "typescript";
import { REPO_ROOT } from "../scripts/lib/paths.mjs";

function hostSource() {
  const source = readFileSync(join(REPO_ROOT, "frontend/src/host.ts"), "utf8");
  return ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
}
function moduleUrl(source) { return `data:text/javascript;base64,${Buffer.from(source).toString("base64")}`; }

test("host bridge survives global cleanup and retains module identity", async () => {
  const calls = [];
  const originalWindow = globalThis.window;
  globalThis.window = { __COPPER_HOST__: { async invoke(command, args) { calls.push({ command, args }); return { ok: true, data: "real-bridge-result" }; } } };
  try {
    const captured = await import(moduleUrl(hostSource()));
    globalThis.window.__COPPER_HOST__ = { invoke() { throw new Error("wrong module"); } };
    globalThis.window.__COPPER_HOST__ = undefined;
    assert.deepEqual(await captured.call("demo_tools_ping", { value: 42 }), { ok: true, data: "real-bridge-result" });
    assert.deepEqual(calls, [{ command: "demo_tools_ping", args: { value: 42 } }]);
  } finally { globalThis.window = originalWindow; }
});

test("missing host bridge fails explicitly rather than creating a private registry", async () => {
  const originalWindow = globalThis.window;
  globalThis.window = {};
  try { await assert.rejects(import(moduleUrl(hostSource() + "\n// missing-host-case")), /host bridge is unavailable/); }
  finally { globalThis.window = originalWindow; }
});

test("template source has no sibling kernel or Tauri runtime imports", () => {
  function walk(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const file = join(dir, entry.name);
      if (entry.isDirectory()) walk(file);
      else if (/\.(ts|vue)$/.test(file)) assert.doesNotMatch(readFileSync(file, "utf8"), /(?:from\s*["'][^"']*CopperCore|from\s*["']@tauri-apps\/api)/, file);
    }
  }
  walk(join(REPO_ROOT, "frontend/src"));
  assert.match(readFileSync(join(REPO_ROOT, "src-tauri/Cargo.toml"), "utf8"), /path = "\.\.\/vendor\/copper-module-abi"/);
});

test("vendored first-party ABI snapshot matches every recorded digest and license", () => {
  const dir = join(REPO_ROOT, "vendor/copper-module-abi");
  const provenance = JSON.parse(readFileSync(join(dir, "PROVENANCE.json"), "utf8"));
  assert.match(provenance.base_commit, /^[0-9a-f]{40}$/);
  assert.equal(typeof provenance.source_worktree_status, "string");
  for (const [name, digest] of Object.entries(provenance.vendored_files_sha256)) {
    assert.equal(createHash("sha256").update(readFileSync(join(dir, name))).digest("hex"), digest, name);
  }
  assert.match(readFileSync(join(dir, "Cargo.toml"), "utf8"), /license = "GPL-3.0"/);
  assert.match(readFileSync(join(dir, "LICENSE"), "utf8"), /GNU General Public License/);
  assert.match(readFileSync(join(REPO_ROOT, "LICENSE"), "utf8"), /MIT License/);
});