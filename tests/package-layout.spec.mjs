import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { crc32 } from "node:zlib";
import { REPO_ROOT, packageFileName, readManifest } from "../scripts/lib/paths.mjs";

const manifest = readManifest();
const pack = join(REPO_ROOT, "scripts/package-module.mjs");
const platform = manifest.platforms[0];
const digest = value => createHash("sha256").update(value).digest("hex");
const run = args => spawnSync(process.execPath, [pack, "--platform", platform, ...args], { encoding: "utf8" });

function filesFromZip(zip) {
  const eocd = zip.length - 22;
  assert.equal(zip.readUInt32LE(eocd), 0x06054b50);
  const count = zip.readUInt16LE(eocd + 10);
  let entry = zip.readUInt32LE(eocd + 16);
  assert.equal(entry + zip.readUInt32LE(eocd + 12), eocd);
  const files = new Map();
  for (let i = 0; i < count; ++i) {
    assert.equal(zip.readUInt32LE(entry), 0x02014b50);
    const nameLength = zip.readUInt16LE(entry + 28);
    const name = zip.toString("utf8", entry + 46, entry + 46 + nameLength);
    const offset = zip.readUInt32LE(entry + 42);
    assert.equal(zip.readUInt32LE(offset), 0x04034b50);
    assert.equal(zip.readUInt16LE(offset + 8), 0, "stored, not compressed");
    assert.equal(zip.readUInt16LE(offset + 12), 0x21, "fixed DOS date 1980-01-01");
    assert.equal(zip.readUInt16LE(offset + 26), nameLength);
    assert.equal(zip.toString("utf8", offset + 30, offset + 30 + nameLength), name);
    const dataStart = offset + 30 + nameLength + zip.readUInt16LE(offset + 28);
    const data = zip.subarray(dataStart, dataStart + zip.readUInt32LE(offset + 18));
    assert.equal(data.length, zip.readUInt32LE(entry + 24));
    assert.equal(crc32(data), zip.readUInt32LE(offset + 14), name);
    assert.equal(crc32(data), zip.readUInt32LE(entry + 16), name);
    assert.equal(files.has(name), false, name);
    files.set(name, data);
    entry += 46 + nameLength + zip.readUInt16LE(entry + 30) + zip.readUInt16LE(entry + 32);
  }
  assert.equal(entry, eocd);
  return files;
}

test("real production ZIP is deterministic and each inner and outer SHA-256 matches", () => {
  const work = mkdtempSync(join(REPO_ROOT, ".test-package-"));
  try {
    const asset = packageFileName(manifest, platform);
    const path = join(work, asset);
    for (const flags of [["--plan-only"], []]) {
      const result = run(["--out", work, ...flags]);
      assert.equal(result.status, 0, result.stderr || result.stdout);
      assert.equal(existsSync(path), flags.length === 0);
    }
    const zip = readFileSync(path);
    const files = filesFromZip(zip);
    const paths = [...files.keys()];
    assert.deepEqual(paths, paths.slice().sort());
    for (const required of ["module.json", "manifest.sha256", "icon.svg", "LICENSE", "THIRD_PARTY_NOTICES.md", "DISTRIBUTION_NOTICE.md", "frontend/" + manifest.frontend.register]) {
      assert.ok(files.has(required), required);
    }
    assert.ok(paths.some(name => /^frontend\/.*\.css$/.test(name)));
    assert.ok(!paths.some(name => /^(?:backend|runtime|vendor)\//.test(name)));
    assert.deepEqual(JSON.parse(files.get("module.json")), manifest);
    const expected = paths.filter(name => name !== "manifest.sha256")
      .map(name => digest(files.get(name)) + "  " + name).join("\n") + "\n";
    assert.equal(files.get("manifest.sha256").toString("utf8"), expected);
    assert.equal(readFileSync(path + ".sha256", "utf8"), digest(zip) + "  " + asset + "\n");
    const repeat = run(["--out", work]);
    assert.equal(repeat.status, 0, repeat.stderr || repeat.stdout);
    assert.deepEqual(readFileSync(path), zip);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("release index entry uses the downloaded package hash, not the SDK or archive schema version", () => {
  const work = mkdtempSync(join(REPO_ROOT, ".test-package-"));
  try {
    const assets = manifest.platforms.map(declared => {
      const packed = run(["--platform", declared, "--out", work]);
      assert.equal(packed.status, 0, packed.stderr || packed.stdout);
      const name = packageFileName(manifest, declared);
      const contents = readFileSync(join(work, name));
      return { name, url: "https://example.test/releases/" + name, size: contents.length, platform: declared, hash: digest(contents) };
    });
    const publishedAt = "2026-05-26T12:00:00Z";
    const release = join(work, "release.json");
    const out = join(work, "entry");
    const releaseAssets = assets.flatMap(({ name, url, size }) => [
      { name, url, size }, { name: name + ".sha256", url: url + ".sha256" },
    ]);
    const update = () => writeFileSync(release, JSON.stringify({ publishedAt, assets: releaseAssets }));
    const generate = () => spawnSync(process.execPath, [join(REPO_ROOT, "scripts/build-libs-entry.mjs"), "--tag", "v" + manifest.version, "--assets-json", release, "--dir", work, "--out", out], { encoding: "utf8" });
    update();
    const result = generate();
    assert.equal(result.status, 0, result.stderr || result.stdout);
    const entry = JSON.parse(readFileSync(join(out, "entry.json"), "utf8"));
    assert.equal(entry.api_version, 1);
    assert.equal(entry.published_at, publishedAt);
    assert.deepEqual(entry.assets, assets.map(({ platform, url, size, hash }) => ({ platform, url, mirrors: [], size, sha256: hash })));
    releaseAssets[0].size++;
    update();
    const badSize = generate();
    assert.equal(badSize.status, 1);
    assert.match(badSize.stderr, /与下载文件不一致/);
    releaseAssets[0].size--;
    update();
    writeFileSync(join(work, assets[0].name + ".sha256"), assets[0].hash + "  wrong.cglm\n");
    const badName = generate();
    assert.equal(badName.status, 1);
    assert.match(badName.stderr, /校验文件名与归档不匹配/);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("rejects an undeclared platform, missing frontend and legacy flags", () => {
  for (const [args, error] of [
    [["--platform", "linux-x86_64"], /不在 module.json 的 platforms/],
    [["--frontend", "nonexistent-dist"], /前端产物目录为空或不存在/],
    [["--backend", "probe.dll"], /不接受 --backend 或 --runtime/],
    [["--runtime=node"], /不接受 --backend 或 --runtime/],
  ]) {
    const runResult = run([...args, "--plan-only"]);
    assert.equal(runResult.status, 1, runResult.stderr || runResult.stdout);
    assert.match(runResult.stderr, error);
  }
});
