// 纯展示格式化工具：不依赖 Vue 与宿主，Node 测试可直接导入。

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  const total = Math.round(ms / 1000);
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const rounded = value >= 100 || Number.isInteger(value) ? Math.round(value) : Math.round(value * 10) / 10;
  return `${rounded} ${units[unit]}`;
}

export function formatCount(count: number): string {
  if (!Number.isFinite(count) || count <= 0) return "0";
  if (count >= 100_000_000) return `${Math.round(count / 100_000_000)} 亿`;
  if (count >= 10_000) return `${Math.round(count / 10_000)} 万`;
  return String(Math.round(count));
}

/** 把 0..1 的进度换算成 range 控件的填充百分比。 */
export function fillPercent(ratio: number): string {
  if (!Number.isFinite(ratio)) return "0%";
  return `${Math.min(100, Math.max(0, ratio * 100)).toFixed(2)}%`;
}
