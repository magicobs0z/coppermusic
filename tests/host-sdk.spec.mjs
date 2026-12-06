import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { createBackendClient, errorTextKey } from "../src/api/backend.ts";
import { createPlayer } from "../src/stores/player.ts";
import { createSources } from "../src/stores/sources.ts";
import { fillPercent, formatBytes, formatCount, formatDuration } from "../src/utils/format.ts";
import { shuffled, uniqueById } from "../src/utils/list.ts";
import { REPO_ROOT, readManifest } from "../scripts/lib/paths.mjs";

const manifest = readManifest();
const dist = join(REPO_ROOT, manifest.frontend.dist);

function provider(id, label) {
  return {
    id,
    label,
    capabilities: { search: true, charts: true, playlists: true, lyrics: true, artist: true, login: true, playback: true, like: true, playlistWrite: true },
    qualities: ["128k", "320k"],
  };
}

const hello = {
  backendVersion: "test",
  rpcVersion: 1,
  platform: "test",
  providers: [provider("wy", "网易云音乐"), provider("tx", "QQ 音乐")],
  features: { backend: true, websocket: false, localHttp: false, audioOutput: true, gameInject: false },
};

function memoryStorage(initial = null) {
  return {
    value: initial,
    async get() { return structuredClone(this.value); },
    async set(_key, data) { this.value = structuredClone(data); },
  };
}

test("format helpers produce stable, bounded text", () => {
  assert.equal(formatDuration(0), "");
  assert.equal(formatDuration(65_000), "1:05");
  assert.equal(formatDuration(-1), "");
  assert.equal(formatBytes(0), "0 B");
  assert.equal(formatBytes(1536), "1.5 KB");
  assert.equal(formatCount(12_345), "1 万");
  assert.equal(fillPercent(0.5), "50.00%");
  assert.equal(fillPercent(9), "100.00%");
  assert.equal(fillPercent(Number.NaN), "0%");
});

test("list helpers do not mutate their input", () => {
  const items = [{ id: "a" }, { id: "b" }, { id: "a" }];
  assert.deepEqual(uniqueById(items).map(item => item.id), ["a", "b"]);
  assert.equal(items.length, 3);
  const mixed = shuffled([1, 2, 3, 4, 5]);
  assert.deepEqual([...mixed].sort(), [1, 2, 3, 4, 5]);
});

test("backend client maps rejections without pretending they succeeded", async () => {
  const host = {
    getCapability: () => ({
      async call(method) {
        if (method === "ok") return { value: 1 };
        throw Object.assign(new Error("boom"), { code: "NETWORK" });
      },
    }),
  };
  const client = createBackendClient(host);
  assert.equal(client.available, true);
  assert.deepEqual(await client.call("ok"), { value: 1 });
  await assert.rejects(client.call("bad"), error => {
    assert.equal(error.code, "NETWORK");
    assert.equal(error.retryable, true);
    assert.equal(errorTextKey(error), "errorNetwork");
    return true;
  });
  const missing = createBackendClient({ getCapability: () => undefined });
  assert.equal(missing.available, false);
  await assert.rejects(missing.call("ok"), /unavailable/);
});

test("only one platform source is active and the choice is persisted", async () => {
  const api = { hello: async () => hello, authStatus: async () => [] };
  const storage = memoryStorage();
  const sources = createSources(api, storage);
  await sources.load(true);
  assert.equal(sources.activeId.value, "wy");
  await sources.setActive("tx");
  assert.equal(sources.activeId.value, "tx");
  assert.deepEqual(storage.value, { active: "tx" });
  await sources.setActive("unknown-provider");
  assert.equal(sources.activeId.value, "tx");

  const restored = createSources(api, storage);
  await restored.load(true);
  assert.equal(restored.activeId.value, "tx");

  storage.value = { active: "not-a-provider" };
  const fallback = createSources(api, storage);
  await fallback.load(true);
  assert.equal(fallback.activeId.value, "wy");
});

test("player mirrors backend state, interpolates position and reports failures", async () => {
  const track = {
    id: "wy-1",
    provider: "wy",
    nativeId: "1",
    title: "曲",
    artists: [{ id: "a", name: "艺人" }],
    durationMs: 100_000,
    vip: false,
    playable: true,
    qualityTags: ["128k"],
  };
  const playing = {
    sessionId: "s",
    track,
    queue: [track],
    index: 0,
    status: "playing",
    positionMs: 1_000,
    sampledAtEpochMs: Date.now(),
    rate: 1,
    volume: 0.5,
    repeat: "off",
    shuffle: false,
    quality: "320k",
    canSeek: true,
  };
  const errors = [];
  const api = {
    state: async () => ({ state: playing }),
    toggle: async () => { throw Object.assign(new Error("nope"), { code: "PLAYBACK_URL_UNAVAILABLE" }); },
    lyric: async () => ({ lyrics: { format: "lrc", lines: [] } }),
  };
  const player = createPlayer(api, error => errors.push(error));
  await player.refresh();
  assert.equal(player.isPlaying.value, true);
  assert.equal(player.track.value.id, "wy-1");
  assert.ok(player.positionMs.value >= 1_000);
  assert.ok(player.positionMs.value <= 100_000);
  assert.equal(await player.toggle(), false);
  assert.equal(errors.length, 1);
  assert.equal(errors[0].code, "PLAYBACK_URL_UNAVAILABLE");
});

test("locales stay in sync and cover the manifest contract", () => {
  const zh = JSON.parse(readFileSync(join(REPO_ROOT, "src/locales/zh-CN.json"), "utf8"));
  const en = JSON.parse(readFileSync(join(REPO_ROOT, "src/locales/en-US.json"), "utf8"));
  assert.deepEqual(Object.keys(zh).sort(), Object.keys(en).sort());
  for (const key of Object.keys(zh)) {
    assert.doesNotMatch(key, /\./, key);
    assert.equal(typeof zh[key], "string");
    assert.equal(typeof en[key], "string");
  }
  assert.ok(zh.navTitle && zh.title);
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
    ui: { addRoute: value => { route = value; return () => { route = undefined; }; }, titlebarTarget: "#copper-titlebar-actions" },
    i18n: {
      register: value => { packs = value; return () => { packs = undefined; }; },
      t: key => packs["en-US"][key],
    },
  });
  assert.equal(route.path, `/modules/${manifest.id}`);
  assert.equal(route.title(), "Music");
  assert.ok(route.icon && route.component);
  assert.equal(packs["zh-CN"].title, "铜傀儡播放器");
  assert.deepEqual(capabilities, [["moduleBackend", 1], ["storage", 1]]);
  for (const cleanup of cleanups.reverse()) cleanup();
  assert.equal(route, undefined);
  assert.equal(packs, undefined);
});

test("built addon includes token-based CSS and no direct host/private runtime dependency", () => {
  const assets = join(dist, "assets");
  const css = readdirSync(assets).filter(name => name.endsWith(".css"));
  assert.ok(css.length > 0);
  assert.match(readFileSync(join(assets, css[0]), "utf8"), /\.cp-[^}]*var\(--copper-/);
  function check(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const file = join(dir, entry.name);
      if (entry.isDirectory()) check(file);
      else if (/\.(ts|vue)$/.test(entry.name)) {
        assert.doesNotMatch(readFileSync(file, "utf8"), /__COPPER_HOST__|@tauri-apps\/api|from\s*["'][^"']*CopperCore/, file);
      }
    }
  }
  check(join(REPO_ROOT, "src"));
});
