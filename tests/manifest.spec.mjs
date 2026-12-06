import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";
import Ajv from "ajv/dist/2020.js";
import { REPO_ROOT, readManifest, readSchema } from "../scripts/lib/paths.mjs";

const manifest = readManifest();
const validate = new Ajv({ allErrors: true, strict: false }).compile(readSchema());

test("v4 native manifest is valid and declares one backend entrypoint", () => {
  assert.equal(validate(manifest), true, JSON.stringify(validate.errors));
  assert.equal(manifest.schema_version, "4");
  assert.equal(manifest.api_version, 1);
  assert.equal(manifest.frontend.sdk_version, 1);
  assert.deepEqual(manifest.permissions, []);
  assert.equal(manifest.backend.kind, "native");
  assert.equal(manifest.backend.ipc_version, 1);
  assert.deepEqual(Object.keys(manifest.backend.entrypoints), manifest.platforms);
  assert.equal(manifest.backend.methods.length, 60);
  assert.equal(new Set(manifest.backend.methods).size, 60);
  // 模组只声明游戏内注入能力；不声明 theme:read 等其它宿主能力。
  assert.deepEqual(manifest.backend.capabilities, ["game:inject"]);
});

for (const [label, edits] of [
  ["legacy schema", m => { m.schema_version = "2"; }],
  ["wrong index gate", m => { m.api_version = 2; }],
  ["wrong SDK", m => { m.frontend.sdk_version = 2; }],
  ["missing SDK", m => { delete m.frontend.sdk_version; }],
  ["backend even if null", m => { m.backend = null; }],
  ["v4 without backend", m => { delete m.backend; }],
  ["wrong IPC version", m => { m.backend.ipc_version = 2; }],
  ["unknown backend kind", m => { m.backend.kind = "wasm"; }],
  ["backend entrypoint outside backend/", m => { m.backend.entrypoints["windows-x86_64"] = "player-backend.exe"; }],
  ["backend entrypoint for undeclared platform", m => { m.backend.entrypoints["linux-x86_64"] = "backend/linux/player"; }],
  ["empty methods", m => { m.backend.methods = []; }],
  ["duplicate methods", m => { m.backend.methods.push(m.backend.methods[0]); }],
  ["malformed method", m => { m.backend.methods[0] = "system"; }],
  ["runtime even if null", m => { m.runtime = null; }],
  ["absolute register path", m => { m.frontend.register = "/module.js"; }],
  ["parent register path", m => { m.frontend.register = "assets/../module.js"; }],
  ["Windows register path", m => { m.frontend.register = "assets\\module.js"; }],
  ["non-JS register path", m => { m.frontend.register = "module.ts"; }],
  ["escaped traversal", m => { m.frontend.register = "%2e%2e/register.js"; }],
  ["parent dist path", m => { m.frontend.dist = "../other/dist"; }],
  ["parent icon path", m => { m.icon = "assets/../LICENSE"; }],
]) {
  test(`rejects ${label}`, () => {
    const candidate = structuredClone(manifest);
    edits(candidate);
    assert.equal(validate(candidate), false, label);
  });
}

test("validates complete locale sets and exact release version using the CLI", () => {
  const validateFile = join(REPO_ROOT, "scripts", "validate-manifest.mjs");
  const args = [validateFile, "--check-locales", "--json", "--expect-version"];
  const valid = spawnSync(process.execPath, [...args, manifest.version], { encoding: "utf8" });
  assert.equal(valid.status, 0, valid.stderr || valid.stdout);
  assert.equal(JSON.parse(valid.stdout).ok, true);
  const invalid = spawnSync(process.execPath, [...args, "9.9.9"], { encoding: "utf8" });
  assert.equal(invalid.status, 1, invalid.stderr || invalid.stdout);
  assert.equal(JSON.parse(invalid.stdout).ok, false);
});
