#!/usr/bin/env node
// 铜傀儡覆盖层图标数据生成器：把 `@lucide/vue` 的图标节点展平成折线，输出
// `native/mods/copper-mod-render/src/icons_data.rs`（生成产物，运行时不再解析 SVG）。
//
// 用法：
//   node scripts/gen-mod-icons.mjs
//
// 约定：
// - 坐标保持在 Lucide 的 24×24 网格内；`strokes` 为描边折线，`fills` 为实心填充的闭合多边形。
// - 贝塞尔与弧按固定细分展平；`circle` 用 48 段闭合折线，`rect` 圆角按弧展平。
// - 闭合折线保留首尾同点（不去重），填充多边形不重复首点。
// - 任何缺失或无法解析的图标一律失败退出，不静默跳过。

import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ICON_NAMES = [
  "play",
  "pause",
  "skip-back",
  "skip-forward",
  "shuffle",
  "repeat",
  "repeat-1",
  "volume-2",
  "volume-x",
  "music",
  "list-music",
  "settings",
  "move",
  "heart",
  "x",
  "trash-2",
  "disc-3",
  "list",
  "check",
  "plus",
  "chevron-down",
  "chevron-up",
  "search",
  "compass",
  "library",
  "user",
  "qr-code",
  "sliders-horizontal",
  "speaker",
  "arrow-left",
  "chevron-right",
  "chevron-left",
  "pencil",
  "log-out",
  "refresh-cw",
  "loader",
  "circle-alert",
  "clock",
  "list-plus",
  "inbox",
  "mic-vocal",
  "heart-filled",
];

/** 需要同时输出填充多边形的图标。 */
const FILL_ICONS = new Set(["play", "pause", "skip-back", "skip-forward"]);

/** 实心变体：几何来自同一个 Lucide 图标，只是把闭合轮廓同时输出为填充多边形。 */
const VARIANTS = { "heart-filled": "heart" };

const CURVE_SEGMENTS = 16;
const ARC_SEGMENTS = 16;
const CIRCLE_SEGMENTS = 48;
const CORNER_SEGMENTS = 8;
const CLOSE_EPSILON = 1e-6;
/** 展平弦高偏差上限（网格单位），超过说明细分不足。 */
const MAX_DEVIATION = 0.05;

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const PROJECT_ROOT = resolve(SCRIPT_DIR, "..");
const ICONS_DIR = join(PROJECT_ROOT, "node_modules", "@lucide", "vue", "dist", "esm", "icons");
const OUT_FILE = join(PROJECT_ROOT, "native", "mods", "copper-mod-render", "src", "icons_data.rs");

const NUMBER_RE = /^[+-]?(?:\d*\.\d+|\d+\.?)(?:[eE][+-]?\d+)?/;
const COMMAND_RE = /[A-Za-z]/;
const ARG_COUNTS = { M: 2, L: 2, H: 1, V: 1, C: 6, S: 4, Q: 4, T: 2, A: 7, Z: 0 };

/** 逐字符扫描 SVG path 数据 / points 列表，避免用正则硬抠整段字符串。 */
class Scanner {
  constructor(text) {
    this.text = text;
    this.i = 0;
  }

  skipSeparators() {
    while (this.i < this.text.length && /[\s,]/.test(this.text[this.i])) this.i += 1;
  }

  atEnd() {
    this.skipSeparators();
    return this.i >= this.text.length;
  }

  peekCommand() {
    this.skipSeparators();
    const c = this.text[this.i];
    return c !== undefined && COMMAND_RE.test(c) ? c : null;
  }

  nextCommand() {
    const c = this.peekCommand();
    if (c !== null) this.i += 1;
    return c;
  }

  hasNumber() {
    this.skipSeparators();
    if (this.i >= this.text.length) return false;
    return !COMMAND_RE.test(this.text[this.i]);
  }

  readNumber() {
    this.skipSeparators();
    const match = NUMBER_RE.exec(this.text.slice(this.i));
    if (!match) {
      throw new Error(`无法解析数字（位置 ${this.i}）：${this.text.slice(this.i, this.i + 16)}`);
    }
    this.i += match[0].length;
    const value = Number.parseFloat(match[0]);
    if (!Number.isFinite(value)) throw new Error(`出现非有限数字：${match[0]}`);
    return value;
  }

  /** 弧标志位可能与后续数字连写（`a2 2 0 012 2`），因此按单字符读取。 */
  readFlag() {
    this.skipSeparators();
    const c = this.text[this.i];
    if (c === "0" || c === "1") {
      this.i += 1;
      return c === "1" ? 1 : 0;
    }
    return this.readNumber() !== 0 ? 1 : 0;
  }
}

const cubicAt = (p0, p1, p2, p3) => (t) => {
  const mt = 1 - t;
  const a = mt * mt * mt;
  const b = 3 * mt * mt * t;
  const c = 3 * mt * t * t;
  const d = t * t * t;
  return [
    a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0],
    a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1],
  ];
};

const quadAt = (p0, p1, p2) => (t) => {
  const mt = 1 - t;
  return [
    mt * mt * p0[0] + 2 * mt * t * p1[0] + t * t * p2[0],
    mt * mt * p0[1] + 2 * mt * t * p1[1] + t * t * p2[1],
  ];
};

/**
 * endpoint → center 弧转换，返回以 t∈[0,1] 为参数的椭圆弧采样函数。
 * rx/ry 为 0 或起终点重合时返回 null（按 SVG 规范退化成直线）。
 */
function arcAt(x1, y1, rxIn, ryIn, phiDeg, largeArc, sweep, x2, y2) {
  if (rxIn === 0 || ryIn === 0) return null;
  if (x1 === x2 && y1 === y2) return null;

  let rx = Math.abs(rxIn);
  let ry = Math.abs(ryIn);
  const phi = (phiDeg * Math.PI) / 180;
  const cos = Math.cos(phi);
  const sin = Math.sin(phi);

  const dx = (x1 - x2) / 2;
  const dy = (y1 - y2) / 2;
  const x1p = cos * dx + sin * dy;
  const y1p = -sin * dx + cos * dy;

  const lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
  if (lambda > 1) {
    const scale = Math.sqrt(lambda);
    rx *= scale;
    ry *= scale;
  }

  const sign = largeArc === sweep ? -1 : 1;
  const num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
  const den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
  if (den === 0) return null;
  const coef = Math.sqrt(Math.max(0, num / den)) * sign;
  const cxp = (coef * rx * y1p) / ry;
  const cyp = (-coef * ry * x1p) / rx;
  const cx = cos * cxp - sin * cyp + (x1 + x2) / 2;
  const cy = sin * cxp + cos * cyp + (y1 + y2) / 2;

  const angleBetween = (ux, uy, vx, vy) => {
    const len = Math.hypot(ux, uy) * Math.hypot(vx, vy);
    if (len === 0) return 0;
    const dot = (ux * vx + uy * vy) / len;
    const a = Math.acos(Math.min(1, Math.max(-1, dot)));
    return ux * vy - uy * vx < 0 ? -a : a;
  };

  const theta1 = angleBetween(1, 0, (x1p - cxp) / rx, (y1p - cyp) / ry);
  let delta = angleBetween(
    (x1p - cxp) / rx,
    (y1p - cyp) / ry,
    (-x1p - cxp) / rx,
    (-y1p - cyp) / ry,
  );
  if (sweep === 0 && delta > 0) delta -= 2 * Math.PI;
  else if (sweep === 1 && delta < 0) delta += 2 * Math.PI;

  return (t) => {
    const theta = theta1 + delta * t;
    const ex = rx * Math.cos(theta);
    const ey = ry * Math.sin(theta);
    return [cos * ex - sin * ey + cx, sin * ex + cos * ey + cy];
  };
}

/** 按固定细分展平参数曲线，返回除起点外的采样点与最大弦高偏差。 */
function flatten(pointAt, segments, endPoint) {
  const points = [];
  let maxDeviation = 0;
  let prev = pointAt(0);
  for (let i = 1; i <= segments; i += 1) {
    const cur = pointAt(i / segments);
    const mid = pointAt((i - 0.5) / segments);
    const deviation = Math.hypot(
      mid[0] - (prev[0] + cur[0]) / 2,
      mid[1] - (prev[1] + cur[1]) / 2,
    );
    if (deviation > maxDeviation) maxDeviation = deviation;
    points.push(i === segments ? endPoint : cur);
    prev = cur;
  }
  return { points, maxDeviation };
}

/** 解析 path 的 `d`，返回子路径列表（每条为一条折线）与最大展平偏差。 */
function parsePath(d) {
  if (typeof d !== "string" || d.length === 0) throw new Error("path 缺少 d 属性");
  const scanner = new Scanner(d);
  const subpaths = [];
  let current = null;
  let cx = 0;
  let cy = 0;
  let sx = 0;
  let sy = 0;
  let lastCubicCtrl = null;
  let lastQuadCtrl = null;
  let maxDeviation = 0;

  const flush = () => {
    if (current && current.points.length > 0) subpaths.push(current);
    current = null;
  };
  const begin = (x, y) => {
    flush();
    current = { points: [[x, y]], closed: false };
    sx = x;
    sy = y;
    cx = x;
    cy = y;
  };
  const ensure = () => {
    if (!current) current = { points: [[cx, cy]], closed: false };
  };
  const pushPoint = (x, y) => {
    current.points.push([x, y]);
    cx = x;
    cy = y;
  };
  const appendCurve = (pointAt, segments, endPoint) => {
    const { points, maxDeviation: dev } = flatten(pointAt, segments, endPoint);
    if (dev > maxDeviation) maxDeviation = dev;
    for (const p of points) pushPoint(p[0], p[1]);
  };
  const reflect = (ctrl) => [2 * cx - ctrl[0], 2 * cy - ctrl[1]];

  let implicit = null;
  while (!scanner.atEnd()) {
    const explicit = scanner.nextCommand();
    const cmd = explicit ?? implicit;
    if (cmd === null) throw new Error(`path 数据缺少命令：${d}`);
    const upper = cmd.toUpperCase();
    const relative = cmd !== upper;
    if (!(upper in ARG_COUNTS)) throw new Error(`不支持的 path 命令 ${cmd}：${d}`);
    if (upper === "Z") {
      if (current) {
        const last = current.points[current.points.length - 1];
        if (Math.hypot(last[0] - sx, last[1] - sy) > CLOSE_EPSILON) {
          current.points.push([sx, sy]);
        }
        current.closed = true;
        flush();
      }
      cx = sx;
      cy = sy;
      lastCubicCtrl = null;
      lastQuadCtrl = null;
      implicit = null;
      continue;
    }

    let isFirstGroup = true;
    do {
      // `M`/`m` 后续的隐式坐标组按 `L`/`l` 处理（SVG 规范）。
      const groupUpper = upper === "M" && !isFirstGroup ? "L" : upper;
      const abs = (x, y) => (relative ? [cx + x, cy + y] : [x, y]);
      switch (groupUpper) {
        case "M": {
          const [x, y] = abs(scanner.readNumber(), scanner.readNumber());
          begin(x, y);
          lastCubicCtrl = null;
          lastQuadCtrl = null;
          break;
        }
        case "L": {
          const [x, y] = abs(scanner.readNumber(), scanner.readNumber());
          ensure();
          pushPoint(x, y);
          lastCubicCtrl = null;
          lastQuadCtrl = null;
          break;
        }
        case "H": {
          const [x] = abs(scanner.readNumber(), 0);
          ensure();
          pushPoint(x, cy);
          lastCubicCtrl = null;
          lastQuadCtrl = null;
          break;
        }
        case "V": {
          const [, y] = abs(0, scanner.readNumber());
          ensure();
          pushPoint(cx, y);
          lastCubicCtrl = null;
          lastQuadCtrl = null;
          break;
        }
        case "C": {
          const p1 = abs(scanner.readNumber(), scanner.readNumber());
          const p2 = abs(scanner.readNumber(), scanner.readNumber());
          const p3 = abs(scanner.readNumber(), scanner.readNumber());
          ensure();
          appendCurve(cubicAt([cx, cy], p1, p2, p3), CURVE_SEGMENTS, p3);
          lastCubicCtrl = p2;
          lastQuadCtrl = null;
          break;
        }
        case "S": {
          const p2 = abs(scanner.readNumber(), scanner.readNumber());
          const p3 = abs(scanner.readNumber(), scanner.readNumber());
          ensure();
          const p1 = lastCubicCtrl ? reflect(lastCubicCtrl) : [cx, cy];
          appendCurve(cubicAt([cx, cy], p1, p2, p3), CURVE_SEGMENTS, p3);
          lastCubicCtrl = p2;
          lastQuadCtrl = null;
          break;
        }
        case "Q": {
          const p1 = abs(scanner.readNumber(), scanner.readNumber());
          const p2 = abs(scanner.readNumber(), scanner.readNumber());
          ensure();
          appendCurve(quadAt([cx, cy], p1, p2), CURVE_SEGMENTS, p2);
          lastQuadCtrl = p1;
          lastCubicCtrl = null;
          break;
        }
        case "T": {
          const p2 = abs(scanner.readNumber(), scanner.readNumber());
          ensure();
          const p1 = lastQuadCtrl ? reflect(lastQuadCtrl) : [cx, cy];
          appendCurve(quadAt([cx, cy], p1, p2), CURVE_SEGMENTS, p2);
          lastQuadCtrl = p1;
          lastCubicCtrl = null;
          break;
        }
        case "A": {
          const rx = scanner.readNumber();
          const ry = scanner.readNumber();
          const rotation = scanner.readNumber();
          const largeArc = scanner.readFlag();
          const sweep = scanner.readFlag();
          const [x, y] = abs(scanner.readNumber(), scanner.readNumber());
          ensure();
          const pointAt = arcAt(cx, cy, rx, ry, rotation, largeArc, sweep, x, y);
          if (pointAt === null) {
            pushPoint(x, y);
          } else {
            appendCurve(pointAt, ARC_SEGMENTS, [x, y]);
          }
          lastCubicCtrl = null;
          lastQuadCtrl = null;
          break;
        }
        default:
          throw new Error(`不支持的 path 命令 ${cmd}：${d}`);
      }
      isFirstGroup = false;
    } while (scanner.hasNumber());

    implicit = upper === "M" ? (relative ? "l" : "L") : cmd;
  }

  flush();
  return { subpaths, maxDeviation };
}

function parsePoints(text) {
  const scanner = new Scanner(String(text));
  const values = [];
  while (!scanner.atEnd()) values.push(scanner.readNumber());
  if (values.length === 0 || values.length % 2 !== 0) {
    throw new Error(`points 属性无效：${text}`);
  }
  const points = [];
  for (let i = 0; i < values.length; i += 2) points.push([values[i], values[i + 1]]);
  return points;
}

function ellipseArcPoints(cx, cy, rx, ry, startAngle, endAngle, segments) {
  const points = [];
  for (let i = 1; i <= segments; i += 1) {
    const angle = startAngle + ((endAngle - startAngle) * i) / segments;
    points.push([cx + rx * Math.cos(angle), cy + ry * Math.sin(angle)]);
  }
  return points;
}

/** 把单个 SVG 节点统一转成折线。 */
function nodeToPolylines(tag, attrs) {
  const num = (key) => {
    const raw = attrs[key];
    if (raw === undefined) throw new Error(`<${tag}> 缺少 ${key} 属性`);
    const value = Number(raw);
    if (!Number.isFinite(value)) throw new Error(`<${tag}> 的 ${key} 不是有限数值：${raw}`);
    return value;
  };

  switch (tag) {
    case "path":
      return parsePath(attrs.d);
    case "circle": {
      const cx = num("cx");
      const cy = num("cy");
      const r = num("r");
      if (!(r > 0)) throw new Error(`<circle> 半径无效：${r}`);
      const points = [];
      for (let i = 0; i < CIRCLE_SEGMENTS; i += 1) {
        const angle = (i / CIRCLE_SEGMENTS) * Math.PI * 2;
        points.push([cx + r * Math.cos(angle), cy + r * Math.sin(angle)]);
      }
      points.push([points[0][0], points[0][1]]);
      const maxDeviation = r * (1 - Math.cos(Math.PI / CIRCLE_SEGMENTS));
      return { subpaths: [{ points, closed: true }], maxDeviation };
    }
    case "rect": {
      const x = num("x");
      const y = num("y");
      const width = num("width");
      const height = num("height");
      const rxRaw = attrs.rx !== undefined ? Number(attrs.rx) : 0;
      const ryRaw = attrs.ry !== undefined ? Number(attrs.ry) : rxRaw;
      if (!Number.isFinite(rxRaw) || !Number.isFinite(ryRaw)) {
        throw new Error("<rect> 的 rx/ry 不是有限数值");
      }
      const rx = Math.min(Math.max(rxRaw, 0), width / 2);
      const ry = Math.min(Math.max(ryRaw, 0), height / 2);
      const points = [];
      if (rx === 0 || ry === 0) {
        points.push([x, y], [x + width, y], [x + width, y + height], [x, y + height], [x, y]);
        return { subpaths: [{ points, closed: true }], maxDeviation: 0 };
      }
      const half = Math.PI / 2;
      points.push([x + rx, y], [x + width - rx, y]);
      points.push(...ellipseArcPoints(x + width - rx, y + ry, rx, ry, -half, 0, CORNER_SEGMENTS));
      points.push([x + width, y + height - ry]);
      points.push(
        ...ellipseArcPoints(x + width - rx, y + height - ry, rx, ry, 0, half, CORNER_SEGMENTS),
      );
      points.push([x + rx, y + height]);
      points.push(...ellipseArcPoints(x + rx, y + height - ry, rx, ry, half, 2 * half, CORNER_SEGMENTS));
      points.push([x, y + ry]);
      points.push(...ellipseArcPoints(x + rx, y + ry, rx, ry, 2 * half, 3 * half, CORNER_SEGMENTS));
      const last = points[points.length - 1];
      points[points.length - 1] = [points[0][0], points[0][1]];
      if (Math.hypot(last[0] - points[0][0], last[1] - points[0][1]) > CLOSE_EPSILON) {
        throw new Error("<rect> 圆角展平后未回到起点");
      }
      const maxDeviation = Math.max(rx, ry) * (1 - Math.cos(half / (2 * CORNER_SEGMENTS)));
      return { subpaths: [{ points, closed: true }], maxDeviation };
    }
    case "line":
      return {
        subpaths: [
          { points: [[num("x1"), num("y1")], [num("x2"), num("y2")]], closed: false },
        ],
        maxDeviation: 0,
      };
    case "polyline":
      return { subpaths: [{ points: parsePoints(attrs.points), closed: false }], maxDeviation: 0 };
    case "polygon": {
      const points = parsePoints(attrs.points);
      points.push([points[0][0], points[0][1]]);
      return { subpaths: [{ points, closed: true }], maxDeviation: 0 };
    }
    default:
      throw new Error(`不支持的 SVG 元素 <${tag}>`);
  }
}

function extractIconData(source, file) {
  const marker = "const __iconData =";
  const markerAt = source.indexOf(marker);
  if (markerAt < 0) throw new Error(`${file}：未找到 __iconData`);
  const start = source.indexOf("{", markerAt);
  if (start < 0) throw new Error(`${file}：__iconData 不是对象字面量`);
  let depth = 0;
  let quote = null;
  let end = -1;
  for (let i = start; i < source.length; i += 1) {
    const c = source[i];
    if (quote) {
      if (c === "\\") i += 1;
      else if (c === quote) quote = null;
      continue;
    }
    if (c === '"' || c === "'" || c === "`") quote = c;
    else if (c === "{") depth += 1;
    else if (c === "}") {
      depth -= 1;
      if (depth === 0) {
        end = i + 1;
        break;
      }
    }
  }
  if (end < 0) throw new Error(`${file}：__iconData 对象未闭合`);
  // 图标数据是纯数据字面量（字符串 / 数组 / 对象），不含外部引用。
  const data = new Function(`return (${source.slice(start, end)});`)();
  if (!data || !Array.isArray(data.node)) throw new Error(`${file}：__iconData 缺少 node 数组`);
  return data;
}

function readIconFile(file) {
  try {
    return readFileSync(file, "utf8");
  } catch {
    return null;
  }
}

/** 读取图标数据；文件缺失时仅接受包内 `aliases` 的显式映射，其余一律失败。 */
function loadIcon(name) {
  const direct = join(ICONS_DIR, `${name}.mjs`);
  const source = readIconFile(direct);
  if (source !== null) return { data: extractIconData(source, direct), resolvedFrom: null };

  const candidates = [];
  for (const entry of readdirSync(ICONS_DIR)) {
    if (!entry.endsWith(".mjs")) continue;
    const file = join(ICONS_DIR, entry);
    const text = readIconFile(file);
    if (text === null || !text.includes(`"${name}"`)) continue;
    const data = extractIconData(text, file);
    if (Array.isArray(data.aliases) && data.aliases.includes(name)) {
      candidates.push({ data, file });
    }
  }
  if (candidates.length === 1) {
    return { data: candidates[0].data, resolvedFrom: candidates[0].file };
  }
  return null;
}

function round2(value) {
  if (!Number.isFinite(value)) throw new Error(`坐标不是有限数值：${value}`);
  return Number(value.toFixed(2)) + 0; // + 0 消除 -0
}

function samePoint(a, b, epsilon) {
  return Math.hypot(a[0] - b[0], a[1] - b[1]) <= epsilon;
}

function polygonArea(points) {
  let sum = 0;
  for (let i = 0; i < points.length; i += 1) {
    const a = points[i];
    const b = points[(i + 1) % points.length];
    sum += a[0] * b[1] - b[0] * a[1];
  }
  return Math.abs(sum) / 2;
}

function buildIcon(name) {
  const source = VARIANTS[name] ?? name;
  const loaded = loadIcon(source);
  if (loaded === null) throw new Error(`图标数据缺失：${source}`);
  const { data, resolvedFrom } = loaded;
  const wantFill = FILL_ICONS.has(source) || name in VARIANTS;

  const strokes = [];
  const fills = [];
  let maxDeviation = 0;
  for (const [tag, attrs] of data.node) {
    const { subpaths, maxDeviation: dev } = nodeToPolylines(tag, attrs ?? {});
    if (dev > maxDeviation) maxDeviation = dev;
    for (const subpath of subpaths) {
      const points = subpath.points.map(([x, y]) => [round2(x), round2(y)]);
      if (points.length < 2) throw new Error(`${name}：折线点数不足（${tag}）`);
      const closed =
        subpath.closed ||
        samePoint(subpath.points[0], subpath.points[subpath.points.length - 1], CLOSE_EPSILON);
      if (closed) points[points.length - 1] = [points[0][0], points[0][1]];
      strokes.push({ points, closed });
      if (wantFill && closed) {
        fills.push(points.slice(0, points.length - 1));
      }
    }
  }

  return { name, strokes, fills, maxDeviation, resolvedFrom };
}

function fmt(value) {
  return Number.isInteger(value) ? `${value}.0` : `${value}`;
}

function renderPolyline(points) {
  return `&[${points.map(([x, y]) => `(${fmt(x)}, ${fmt(y)})`).join(", ")}]`;
}

function renderList(list) {
  if (list.length === 0) return "&[]";
  if (list.length === 1) return `&[${renderPolyline(list[0])}]`;
  const body = list.map((points) => `            ${renderPolyline(points)},`).join("\n");
  return `&[\n${body}\n        ]`;
}

function renderIcon(icon) {
  return [
    "    IconData {",
    `        name: "${icon.name}",`,
    `        strokes: ${renderList(icon.strokes.map((s) => s.points))},`,
    `        fills: ${renderList(icon.fills)},`,
    "    },",
  ].join("\n");
}

function selfCheck(icons) {
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  let closedCount = 0;
  let fillCount = 0;
  let worstDeviation = 0;

  for (const icon of icons) {
    if (icon.maxDeviation > worstDeviation) worstDeviation = icon.maxDeviation;
    if (icon.maxDeviation > MAX_DEVIATION) {
      throw new Error(`${icon.name}：展平偏差 ${icon.maxDeviation.toFixed(4)} 超过阈值`);
    }
    for (const stroke of icon.strokes) {
      for (const [x, y] of stroke.points) {
        if (!Number.isFinite(x) || !Number.isFinite(y)) {
          throw new Error(`${icon.name}：出现非有限坐标`);
        }
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
        if (y < minY) minY = y;
        if (y > maxY) maxY = y;
      }
      if (stroke.closed) {
        closedCount += 1;
        const first = stroke.points[0];
        const last = stroke.points[stroke.points.length - 1];
        if (first[0] !== last[0] || first[1] !== last[1]) {
          throw new Error(`${icon.name}：闭合折线首尾不同点`);
        }
      }
    }
    for (const fill of icon.fills) {
      fillCount += 1;
      if (fill.length < 3) throw new Error(`${icon.name}：填充多边形点数不足`);
      const first = fill[0];
      const last = fill[fill.length - 1];
      if (first[0] === last[0] && first[1] === last[1]) {
        throw new Error(`${icon.name}：填充多边形重复了首点`);
      }
      if (polygonArea(fill) <= 0) throw new Error(`${icon.name}：填充多边形面积为 0`);
    }
  }

  if (minX < -0.5 || maxX > 24.5 || minY < -0.5 || maxY > 24.5) {
    throw new Error(`坐标越出 24×24 网格：x[${minX}, ${maxX}] y[${minY}, ${maxY}]`);
  }

  return { minX, maxX, minY, maxY, closedCount, fillCount, worstDeviation };
}

function main() {
  const icons = [];
  const missing = [];
  for (const name of ICON_NAMES) {
    let icon;
    try {
      icon = buildIcon(name);
    } catch (error) {
      if (String(error.message).startsWith("图标数据缺失")) missing.push(name);
      else throw error;
      continue;
    }
    if (icon.resolvedFrom) {
      console.warn(
        `[gen-mod-icons] 警告：${name}.mjs 不存在，已按 @lucide/vue 的 aliases 解析为 ${icon.resolvedFrom}`,
      );
    }
    icons.push(icon);
  }
  if (missing.length > 0) {
    throw new Error(`以下图标在 ${ICONS_DIR} 中不存在：${missing.join(", ")}`);
  }

  const stats = selfCheck(icons);

  const text = [
    "//! Lucide 图标数据（由 `scripts/gen-mod-icons.mjs` 从 `@lucide/vue` 生成，请勿手改）。",
    "//!",
    "//! 坐标在 24×24 网格内；`strokes` 是描边折线，`fills` 是需要实心填充的闭合多边形。",
    "",
    "pub struct IconData {",
    "    pub name: &'static str,",
    "    pub strokes: &'static [&'static [(f32, f32)]],",
    "    pub fills: &'static [&'static [(f32, f32)]],",
    "}",
    "",
    "pub static ICONS: &[IconData] = &[",
    icons.map(renderIcon).join("\n"),
    "];",
    "",
  ].join("\n");

  mkdirSync(dirname(OUT_FILE), { recursive: true });
  writeFileSync(OUT_FILE, text, "utf8");

  console.log(`[gen-mod-icons] 已写入 ${OUT_FILE}`);
  for (const icon of icons) {
    const strokePoints = icon.strokes.reduce((sum, s) => sum + s.points.length, 0);
    const fillPoints = icon.fills.reduce((sum, f) => sum + f.length, 0);
    console.log(
      `[gen-mod-icons] ${icon.name.padEnd(13)} strokes=${icon.strokes.length} pts=${String(
        strokePoints,
      ).padStart(3)}  fills=${icon.fills.length} pts=${String(fillPoints).padStart(3)}`,
    );
  }
  const totalStrokes = icons.reduce((sum, i) => sum + i.strokes.length, 0);
  const totalPoints = icons.reduce(
    (sum, i) => sum + i.strokes.reduce((s, p) => s + p.points.length, 0),
    0,
  );
  console.log(
    `[gen-mod-icons] 合计：图标 ${icons.length}，描边折线 ${totalStrokes}，点数 ${totalPoints}`,
  );
  console.log(
    `[gen-mod-icons] 自检：坐标有限且在 x[${stats.minX}, ${stats.maxX}] y[${stats.minY}, ${
      stats.maxY
    }]；闭合折线 ${stats.closedCount} 条首尾同点；填充多边形 ${
      stats.fillCount
    } 个均为非退化闭合多边形；最大展平弦高偏差 ${stats.worstDeviation.toFixed(4)}（阈值 ${MAX_DEVIATION}）`,
  );
}

try {
  main();
} catch (error) {
  console.error(`[gen-mod-icons] 失败：${error.message}`);
  process.exit(1);
}
