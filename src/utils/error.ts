// 错误文案：统一走语言包键，后端原始 message 作为补充细节附在后面。

import { errorTextKey, isBackendError } from "../api/backend";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";

export function describeError(host: CopperHostSdkV1, error: unknown): string {
  const text = host.i18n.t(errorTextKey(error));
  if (!isBackendError(error)) return error instanceof Error && error.message ? `${text} · ${error.message}` : text;
  // 宿主把后端拒绝统一成 backend_error 时，message 不含业务信息，只在有内容时补充。
  return error.message && error.code !== "backend_error" ? `${text} · ${error.message}` : text;
}
