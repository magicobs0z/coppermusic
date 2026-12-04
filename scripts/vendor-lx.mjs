#!/usr/bin/env node
// 把 libs/lx-music-am 的公共 crate 原样复制到 native/backend/vendor/lx，
// 并把 `xxx.workspace = true` 改写成具体版本，使 vendor 不依赖上游 workspace。
// 用法：node scripts/vendor-lx.mjs
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const sourceRoot = path.join(root, "libs/lx-music-am/crates");
const targetRoot = path.join(root, "native/backend/vendor/lx");

const crates = ["lx-core", "lx-wy", "lx-tx", "lx-kg", "lx-kw", "lx-mg"];

// 与 libs/lx-music-am/Cargo.toml 的 [workspace.dependencies] 保持一致。
const dependencies = {
  "lx-core": '{ path = "../lx-core", version = "0.1.5" }',
  anyhow: '"1"',
  serde: '{ version = "1", features = ["derive"] }',
  serde_json: '"1"',
  tokio: '{ version = "1", features = ["rt-multi-thread", "macros", "time", "sync", "fs", "io-util"] }',
  reqwest:
    '{ version = "0.12", default-features = false, features = ["rustls-tls", "gzip", "deflate", "brotli", "json", "cookies", "multipart"] }',
  futures: '"0.3"',
  regex: '"1"',
  once_cell: '"1"',
  "md-5": '"0.10"',
  sha1: '"0.10"',
  sha2: '"0.10"',
  aes: '"0.8"',
  cbc: '{ version = "0.1", features = ["std"] }',
  ecb: '{ version = "0.1", features = ["std"] }',
  des: '"0.8"',
  base64: '"0.22"',
  hex: '"0.4"',
  flate2: '"1"',
  rand: '"0.8"',
  "num-bigint": '"0.4"',
  urlencoding: '"2"',
  "html-escape": '"0.2"',
  chrono: '{ version = "0.4", default-features = false, features = ["clock", "std"] }',
};

const packageFields = {
  version: '"0.1.5"',
  edition: '"2021"',
  license: '"Apache-2.0"',
};

function rewriteManifest(manifestPath) {
  const text = fs.readFileSync(manifestPath, "utf8");
  const lines = text.split("\n").map((line) => {
    const field = line.match(/^(version|edition|license)\.workspace = true$/);
    if (field) return `${field[1]} = ${packageFields[field[1]]}`;
    const dep = line.match(/^([A-Za-z0-9_-]+)\.workspace = true$/);
    if (dep) {
      const value = dependencies[dep[1]];
      if (!value) throw new Error(`unknown workspace dependency: ${dep[1]}`);
      return `${dep[1]} = ${value}`;
    }
    return line;
  });
  fs.writeFileSync(manifestPath, lines.join("\n"));
}

fs.rmSync(targetRoot, { recursive: true, force: true });
for (const name of crates) {
  const from = path.join(sourceRoot, name);
  const to = path.join(targetRoot, name);
  fs.cpSync(from, to, {
    recursive: true,
    filter: (entry) => path.basename(entry) !== "target" && path.basename(entry) !== ".git",
  });
  rewriteManifest(path.join(to, "Cargo.toml"));
}
console.log(`vendored ${crates.length} lx crates into ${path.relative(root, targetRoot)}`);
