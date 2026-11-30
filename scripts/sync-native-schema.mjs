import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fail, info, parseArgs, REPO_ROOT } from "./lib/paths.mjs";

const args = parseArgs(process.argv.slice(2));
const source = resolve(REPO_ROOT, args.get("source", "../CopperCore/schemas/cglm-manifest-v4.schema.json"));
const target = resolve(REPO_ROOT, "examples/native/module.schema.json");
if (source === target) fail("同步源必须是 CopperCore 的权威 v4 schema，而非本地副本");
try {
  // Ignore checkout line endings, but preserve the authority's JSON and formatting.
  const canonical = readFileSync(source, "utf8").replace(/\r\n/g, "\n");
  JSON.parse(canonical);
  const current = existsSync(target) ? readFileSync(target, "utf8").replace(/\r\n/g, "\n") : undefined;
  if (args.has("check")) {
    if (current !== canonical) fail("v4 schema 与 CopperCore 不一致；请执行 npm run schema:native:sync");
    info("v4 schema 与 CopperCore 一致");
  } else {
    if (current !== canonical) writeFileSync(target, canonical, "utf8");
    info("已同步 CopperCore v4 schema");
  }
} catch (error) { fail(error.message); }
