import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";
import Ajv from "ajv/dist/2020.js";
import { REPO_ROOT, readManifest, readSchema } from "../scripts/lib/paths.mjs";

const manifest = readManifest();
const validate = new Ajv({ allErrors: true, strict: false }).compile(readSchema());

test("v3 frontend-only manifest is valid and uses separate version fields", () => {
  assert.equal(validate(manifest), true, JSON.stringify(validate.errors));
  assert.equal(manifest.schema_version, "3");
  assert.equal(manifest.api_version, 1);
  assert.equal(manifest.frontend.sdk_version, 1);
  assert.deepEqual(manifest.permissions, []);
});

for (const [label, edits] of [
  ["legacy schema", m => { m.schema_version = "2"; }],
  ["wrong index gate", m => { m.api_version = 2; }],
  ["wrong SDK", m => { m.frontend.sdk_version = 2; }],
  ["missing SDK", m => { delete m.frontend.sdk_version; }],
  ["backend even if null", m => { m.backend = null; }],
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
