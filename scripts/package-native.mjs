#!/usr/bin/env node
// 原生后端发布包：定位 Windows x64 后端、校验 PE 头，再交给通用打包脚本。
//
// 用法：
//   npm run package:native -- [--out dist-package]
//   COPPER_BACKEND_EXE=/path/to/copper-player-backend.exe npm run package:native

import { spawnSync } from "node:child_process";
import { existsSync, openSync, readSync, closeSync, statSync } from "node:fs";
import { join } from "node:path";

import { REPO_ROOT, fail, info, readManifest } from "./lib/paths.mjs";

const manifest = readManifest();
if (manifest.schema_version !== "4" || !manifest.backend) {
  fail("package:native 仅用于 schema 4 的原生后端清单");
}

const platform = "windows-x86_64";
const entry = manifest.backend.entrypoints?.[platform];
if (!entry) fail(`清单没有声明 ${platform} 的后端入口`);
if (!manifest.platforms.includes(platform)) fail(`清单 platforms 未包含 ${platform}`);

const exe =
  process.env.COPPER_BACKEND_EXE ||
  join(REPO_ROOT, "native/backend/target/x86_64-pc-windows-msvc/release/copper-player-backend.exe");

if (!existsSync(exe)) {
  fail(
    `未找到后端可执行文件 ${exe}\n` +
      "请先运行：cargo build --release --target x86_64-pc-windows-msvc\n" +
      "或设置 COPPER_BACKEND_EXE 指向已有的 Windows x64 产物",
  );
}
if (!statSync(exe).isFile()) fail(`后端路径不是文件：${exe}`);

/** 读取 DOS 头与 PE 签名，提前给出比打包脚本更直接的错误。 */
function verifyPe(path) {
  const fd = openSync(path, "r");
  try {
    const dos = Buffer.alloc(0x40);
    readSync(fd, dos, 0, dos.length, 0);
    if (dos.toString("ascii", 0, 2) !== "MZ") fail(`${path} 不是 Windows PE 文件（缺少 MZ）`);
    const peOffset = dos.readUInt32LE(0x3c);
    const signature = Buffer.alloc(4);
    readSync(fd, signature, 0, 4, peOffset);
    if (signature.toString("binary") !== "PE\u0000\u0000") fail(`${path} 不是 Windows PE 文件（缺少 PE 签名）`);
    const machine = Buffer.alloc(2);
    readSync(fd, machine, 0, 2, peOffset + 4);
    if (machine.readUInt16LE(0) !== 0x8664) fail(`${path} 不是 x86_64 PE（machine=0x${machine.readUInt16LE(0).toString(16)}）`);
  } finally {
    closeSync(fd);
  }
}

verifyPe(exe);
info(`后端产物 ${exe}`);

const result = spawnSync(
  process.execPath,
  [
    join(REPO_ROOT, "scripts", "package-module.mjs"),
    "--native",
    "--platform",
    platform,
    "--backend",
    `${platform}=${exe}`,
    ...process.argv.slice(2),
  ],
  { stdio: "inherit" },
);
process.exit(result.status ?? 1);
