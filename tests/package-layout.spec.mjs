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
const backendExe = process.env.COPPER_BACKEND_EXE;
const runNative = args => spawnSync(
  process.execPath,
  [pack, "--native", "--platform", platform, "--backend", `${platform}=${backendExe}`, ...args],
  { encoding: "utf8" },
);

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

test("real production ZIP is deterministic and each inner and outer SHA-256 matches", { skip: !backendExe }, () => {
  const work = mkdtempSync(join(REPO_ROOT, ".test-package-"));
  try {
    const asset = packageFileName(manifest, platform);
    const path = join(work, asset);
    for (const flags of [["--plan-only"], []]) {
      const result = runNative(["--out", work, ...flags]);
      assert.equal(result.status, 0, result.stderr || result.stdout);
      assert.equal(existsSync(path), flags.length === 0);
    }
    const zip = readFileSync(path);
    const files = filesFromZip(zip);
    const paths = [...files.keys()];
    assert.deepEqual(paths, paths.slice().sort());
    for (const required of ["module.json", "manifest.sha256", "icon.svg", "LICENSE", "THIRD_PARTY_NOTICES.md", "DISTRIBUTION_NOTICE.md", "frontend/" + manifest.frontend.register, manifest.backend.entrypoints[platform]]) {
      assert.ok(files.has(required), required);
    }
    assert.ok(paths.some(name => /^frontend\/.*\.css$/.test(name)));
    assert.deepEqual(JSON.parse(files.get("module.json")), manifest);
    const expected = paths.filter(name => name !== "manifest.sha256")
      .map(name => digest(files.get(name)) + "  " + name).join("\n") + "\n";
    assert.equal(files.get("manifest.sha256").toString("utf8"), expected);
    assert.equal(readFileSync(path + ".sha256", "utf8"), digest(zip) + "  " + asset + "\n");
    const repeat = runNative(["--out", work]);
    assert.equal(repeat.status, 0, repeat.stderr || repeat.stdout);
    assert.deepEqual(readFileSync(path), zip);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("release index entry uses the downloaded package hash, not the SDK or archive schema version", { skip: !backendExe }, () => {
  const work = mkdtempSync(join(REPO_ROOT, ".test-package-"));
  try {
    const assets = manifest.platforms.map(declared => {
      const packed = declared === platform
        ? runNative(["--platform", declared, "--out", work])
        : run(["--platform", declared, "--out", work]);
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

test("v4 without a backend packages all four declared frontend targets", () => {
  const work = mkdtempSync(join(REPO_ROOT, ".test-package-"));
  const targets = ["windows-x86_64", "windows-aarch64", "linux-x86_64", "android-arm64"];
  const source = { ...manifest, schema_version: "4", platforms: targets };
  delete source.icon;
  delete source.backend;
  const path = join(work, "frontend-only.json");
  const args = ["--manifest", path, "--frontend", manifest.frontend.dist, "--out", work];
  try {
    writeFileSync(path, JSON.stringify(source));
    for (const target of targets) {
      const result = run([...args, "--platform", target]);
      assert.equal(result.status, 0, result.stderr || result.stdout);
      const files = filesFromZip(readFileSync(join(work, packageFileName(source, target))));
      assert.deepEqual(JSON.parse(files.get("module.json")), source);
      assert.ok(files.has("frontend/" + source.frontend.register));
      assert.ok(![...files.keys()].some(name => /^(backend|runtime)\//.test(name)));
    }
    const unexpected = run([...args, "--backend", path]);
    assert.equal(unexpected.status, 1, unexpected.stdout);
    assert.match(unexpected.stderr, /无后端清单不接受 --backend/);
    const native = readManifest(join(REPO_ROOT, "examples/native"));
    native.platforms.push("linux-x86_64");
    native.backend.entrypoints["linux-x86_64"] = "backend/linux/sample";
    writeFileSync(path, JSON.stringify(native));
    const missing = run([...args, "--backend", "windows-x86_64=" + path]);
    assert.equal(missing.status, 1, missing.stdout);
    assert.match(missing.stderr, /缺少 linux-x86_64 后端/);
    native.platforms.push("android-arm64");
    native.backend.entrypoints["android-arm64"] = "backend/android/sample";
    writeFileSync(path, JSON.stringify(native));
    const unsupported = run(args);
    assert.equal(unsupported.status, 1, unsupported.stdout);
    assert.match(unsupported.stderr, /Android|不符合 v4 清单/);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("native opt-in archives the real executable at its declared path with matching hashes", { skip: !process.env.COPPER_NATIVE_SAMPLE_EXE }, () => {
  const work = mkdtempSync(join(REPO_ROOT, ".test-package-"));
  const native = readManifest(join(REPO_ROOT, "examples/native"));
  const binary = process.env.COPPER_NATIVE_SAMPLE_EXE;
  const zipPath = native.backend.entrypoints[platform];
  const asset = packageFileName(native, platform);
  const out = join(work, asset);
  try {
    const wrong = run(["--native", "--backend", join(REPO_ROOT, "module.json"), "--out", work]);
    assert.equal(wrong.status, 1, wrong.stderr);
    assert.match(wrong.stderr, /必须是 Windows x64 PE/);
    assert.equal(existsSync(out), false);
    const wrongPlatform = run(["--native", "--backend", binary, "--platform", "windows-aarch64", "--out", work]);
    assert.equal(wrongPlatform.status, 1, wrongPlatform.stderr);
    assert.match(wrongPlatform.stderr, /不在 module.json 的 platforms/);
    for (const flags of [["--plan-only"], []]) {
      const result = run(["--native", "--backend", binary, "--out", work, ...flags]);
      assert.equal(result.status, 0, result.stderr || result.stdout);
      assert.equal(existsSync(out), flags.length === 0);
    }
    const bytes = readFileSync(out);
    const files = filesFromZip(bytes);
    const paths = [...files.keys()];
    assert.deepEqual(paths, paths.slice().sort());
    assert.deepEqual(JSON.parse(files.get("module.json")), native);
    assert.deepEqual(files.get(zipPath), readFileSync(binary));
    assert.ok(files.has("frontend/" + native.frontend.register));
    assert.ok(paths.some(name => /^frontend\/.*\.css$/.test(name)));
    assert.equal(files.get("manifest.sha256").toString(), paths.filter(name => name !== "manifest.sha256")
      .map(name => digest(files.get(name)) + "  " + name).join("\n") + "\n");
    assert.equal(readFileSync(out + ".sha256", "utf8"), digest(bytes) + "  " + asset + "\n");
    const repeated = run(["--native", "--backend", binary, "--out", work]);
    assert.equal(repeated.status, 0, repeated.stderr || repeated.stdout);
    assert.deepEqual(readFileSync(out), bytes);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("rejects an undeclared platform, missing frontend and legacy flags", () => {
  for (const [args, error] of [
    [["--platform", "linux-x86_64"], /不在 module.json 的 platforms/],
    [["--frontend", "nonexistent-dist", "--backend", "windows-x86_64=" + pack], /前端产物目录为空或不存在/],
    [["--backend", "probe.dll"], /缺少必需文件：probe\.dll/],
    [["--runtime=node"], /v4 模块不接受 --runtime/],
  ]) {
    const runResult = run([...args, "--plan-only"]);
    assert.equal(runResult.status, 1, runResult.stderr || runResult.stdout);
    assert.match(runResult.stderr, error);
  }
});
