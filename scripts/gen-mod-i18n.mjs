#!/usr/bin/env node
// 铜傀儡覆盖层语言包生成器：把启动器模块的语言包（`src/locales/*.json`）导出成
// `native/mods/copper-mod-render/src/i18n_data.rs`（生成产物，运行时不再读文件）。
//
// 用法：
//   node scripts/gen-mod-i18n.mjs
//
// 约定：
// - 键与启动器语言包一一对齐，游戏内覆盖层与启动器模块共用同一套键名；
// - 两个语言包的键集合必须完全一致，缺键直接失败，不静默跳过；
// - 文案里的 `{name}` 占位符原样保留，由运行时 `i18n::t_with` 替换。

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const PROJECT_ROOT = resolve(SCRIPT_DIR, "..");
const LOCALES = {
  zh_cn: join(PROJECT_ROOT, "src", "locales", "zh-CN.json"),
  en_us: join(PROJECT_ROOT, "src", "locales", "en-US.json"),
};
const OUT_FILE = join(PROJECT_ROOT, "native", "mods", "copper-mod-render", "src", "i18n_data.rs");

function readLocale(file) {
  const data = JSON.parse(readFileSync(file, "utf8"));
  if (data === null || typeof data !== "object" || Array.isArray(data)) {
    throw new Error(`${file}：语言包必须是对象`);
  }
  for (const [key, value] of Object.entries(data)) {
    if (typeof value !== "string") throw new Error(`${file}：键 ${key} 的值不是字符串`);
    if (value.length === 0) throw new Error(`${file}：键 ${key} 的值为空`);
  }
  return data;
}

function escape(text) {
  return text.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\n/g, "\\n").replace(/\r/g, "\\r");
}

function main() {
  const zh = readLocale(LOCALES.zh_cn);
  const en = readLocale(LOCALES.en_us);
  const zhKeys = Object.keys(zh);
  const enKeys = Object.keys(en);
  const missingInEn = zhKeys.filter((key) => !(key in en));
  const missingInZh = enKeys.filter((key) => !(key in zh));
  if (missingInEn.length > 0 || missingInZh.length > 0) {
    throw new Error(
      `语言包键集合不一致：en-US 缺 ${missingInEn.join(", ") || "无"}；zh-CN 缺 ${
        missingInZh.join(", ") || "无"
      }`,
    );
  }

  const entries = zhKeys
    .map(
      (key) =>
        `    LocaleEntry { key: "${escape(key)}", zh_cn: "${escape(zh[key])}", en_us: "${escape(
          en[key],
        )}" },`,
    )
    .join("\n");

  const text = [
    "//! 语言包数据（由 `scripts/gen-mod-i18n.mjs` 从 `src/locales/*.json` 生成，请勿手改）。",
    "//!",
    "//! 键与启动器模块语言包一一对齐；`{name}` 占位符由运行时替换。",
    "",
    "pub struct LocaleEntry {",
    "    pub key: &'static str,",
    "    pub zh_cn: &'static str,",
    "    pub en_us: &'static str,",
    "}",
    "",
    "pub static ENTRIES: &[LocaleEntry] = &[",
    entries,
    "];",
    "",
  ].join("\n");

  mkdirSync(dirname(OUT_FILE), { recursive: true });
  writeFileSync(OUT_FILE, text, "utf8");
  console.log(`[gen-mod-i18n] 已写入 ${OUT_FILE}（${zhKeys.length} 条）`);
}

try {
  main();
} catch (error) {
  console.error(`[gen-mod-i18n] 失败：${error.message}`);
  process.exit(1);
}
