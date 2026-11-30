import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { loadNotes, createNotebook } from "../src/notes.ts";
import { REPO_ROOT, readManifest } from "../scripts/lib/paths.mjs";

const manifest = readManifest();
const dist = join(REPO_ROOT, manifest.frontend.dist);
const note = { id: "note-1", title: "Pack order", body: "Try the resource pack first." };

function storageFixture(initial = null) {
  let value = initial;
  let rejectWrite = false;
  return {
    failNextWrite() { rejectWrite = true; },
    async get(key) { assert.equal(key, "notes-v1"); return structuredClone(value); },
    async set(key, data) {
      assert.equal(key, "notes-v1");
      if (rejectWrite) { rejectWrite = false; throw Error("write failed"); }
      value = structuredClone(data);
    },
  };
}

test("notebook loads, persists changes, and preserves saved state on failure", async () => {
  const storage = storageFixture();
  const first = createNotebook(storage);
  await first.load();
  assert.equal(first.status.value, "ready");
  assert.deepEqual(first.notes.value, []);
  await first.replace([note]);
  const second = createNotebook(storage);
  await second.load();
  assert.deepEqual(second.notes.value, [note]);
  storage.failNextWrite();
  await assert.rejects(second.replace([]), /write failed/);
  assert.deepEqual(second.notes.value, [note]);
  assert.equal(second.saving.value, false);
  assert.deepEqual(await loadNotes(storage), [note]);
  await second.replace([]);
  assert.deepEqual(await loadNotes(storage), []);
});

test("missing or invalid storage data cannot be overwritten", async () => {
  const missing = createNotebook(undefined);
  await missing.load();
  assert.equal(missing.status.value, "unavailable");
  await assert.rejects(missing.replace([note]), /not writable/);
  for (const saved of [{ legacy: 2 }, [note, note], [{ ...note, title: " " }], [{ ...note, body: 2 }]]) {
    const storage = storageFixture(saved);
    const bad = createNotebook(storage);
    await bad.load();
    assert.equal(bad.status.value, "error");
    await assert.rejects(bad.replace([note]), /not writable/);
    assert.deepEqual(await storage.get("notes-v1"), saved);
  }
});

test("production ESM activates with module i18n, a scoped route and cleanup", async () => {
  const entry = join(dist, manifest.frontend.register);
  const source = readFileSync(entry, "utf8");
  assert.match(source, /from\s*["']vue["']/);
  assert.doesNotMatch(source, /__COPPER_HOST__|@tauri-apps\/api|CopperCore/);
  const { activate } = await import(pathToFileURL(entry));
  assert.equal(typeof activate, "function");
  const cleanups = [];
  const capabilities = [];
  let route, packs;
  activate({
    sdkVersion: 1,
    moduleId: manifest.id,
    onCleanup: cleanup => cleanups.push(cleanup),
    getCapability: (name, version) => { capabilities.push([name, version]); return undefined; },
    ui: { addRoute: value => { route = value; return () => { route = undefined; }; } },
    i18n: {
      register: value => { packs = value; return () => { packs = undefined; }; },
      t: key => packs["en-US"][key],
    },
  });
  assert.equal(route.path, `/modules/${manifest.id}`);
  assert.equal(route.title(), "Demo Tools");
  assert.ok(route.icon && route.component);
  assert.equal(packs["zh-CN"].title, "实例笔记本");
  assert.deepEqual(capabilities, [["storage", 1]]);
  for (const cleanup of cleanups.reverse()) cleanup();
  assert.equal(route, undefined);
  assert.equal(packs, undefined);
});

test("built addon includes scoped CSS and no direct host/private runtime dependency", () => {
  const assets = join(dist, "assets");
  const css = readdirSync(assets).filter(name => name.endsWith(".css"));
  assert.ok(css.length > 0);
  assert.match(readFileSync(join(assets, css[0]), "utf8"), /\.demo-workspace[^}]*var\(--copper-/);
  function check(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const file = join(dir, entry.name);
      if (entry.isDirectory()) check(file);
      else if (/.(ts|vue)$/.test(file)) {
        assert.doesNotMatch(readFileSync(file, "utf8"), /__COPPER_HOST__|@tauri-apps\/api|from\s*["'][^"']*CopperCore/, file);
      }
    }
  }
  check(join(REPO_ROOT, "src"));
});
