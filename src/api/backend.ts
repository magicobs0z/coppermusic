// 宿主 moduleBackend 能力的薄封装：统一可用性判断、超时与错误归一化。
// 后端错误对象是 { code, message, retryable }；宿主目前只透传 code/message，
// 因此这里对已知的传输码与业务码分别归类，未知码一律按「不可重试的未知错误」处理，
// 绝不用空结果伪装失败。

import type { AddonJson, CopperHostSdkV1 } from "../sdk/hostSdkV1";

/** 后端业务错误码（player-domain::ErrorCode）。 */
export const BACKEND_ERROR_CODES = [
  "AUTH_REQUIRED",
  "AUTH_EXPIRED",
  "PROVIDER_UNSUPPORTED",
  "PROVIDER_ERROR",
  "NETWORK",
  "TIMEOUT",
  "RATE_LIMITED",
  "NOT_FOUND",
  "INVALID_PARAM",
  "QUEUE_EMPTY",
  "PLAYBACK_URL_UNAVAILABLE",
  "AUDIO_DEVICE",
  "DECODE",
  "STORAGE_CORRUPT",
  "HOST_UNSUPPORTED",
  "INTERNAL",
  "SHUTTING_DOWN",
] as const;

export type BackendErrorCode = (typeof BACKEND_ERROR_CODES)[number];

/** 宿主与桥接层自己的错误码，与后端业务码区分开。 */
export const TRANSPORT_ERROR_CODES = [
  "inactive",
  "cancelled",
  "invalid_request",
  "native_transport_unavailable",
  "native_transport_failed",
  "native_transport_timeout",
] as const;

const RETRYABLE_BACKEND_CODES = new Set<string>(["NETWORK", "TIMEOUT", "RATE_LIMITED", "PROVIDER_ERROR"]);
const RETRYABLE_TRANSPORT_CODES = new Set<string>(["native_transport_timeout", "native_transport_unavailable"]);

export class BackendError extends Error {
  readonly code: string;
  readonly retryable: boolean;
  readonly backend: boolean;

  constructor(code: string, message: string, backend: boolean) {
    super(message);
    this.name = "BackendError";
    this.code = code;
    this.backend = backend;
    this.retryable = backend ? RETRYABLE_BACKEND_CODES.has(code) : RETRYABLE_TRANSPORT_CODES.has(code);
  }
}

export function isBackendError(value: unknown): value is BackendError {
  return value instanceof BackendError;
}

/** 宿主当前把后端拒绝统一映射成 `backend_error`，业务码被吞掉时按未知后端错误处理。 */
const HOST_OPAQUE_BACKEND_CODE = "backend_error";

function normalize(error: unknown): BackendError {
  if (error instanceof BackendError) return error;
  const code = typeof (error as { code?: unknown } | null)?.code === "string"
    ? (error as { code: string }).code
    : "";
  const message = typeof (error as { message?: unknown } | null)?.message === "string"
    ? (error as { message: string }).message
    : String(error);
  if ((BACKEND_ERROR_CODES as readonly string[]).includes(code)) return new BackendError(code, message, true);
  if ((TRANSPORT_ERROR_CODES as readonly string[]).includes(code)) return new BackendError(code, message, false);
  if (code === HOST_OPAQUE_BACKEND_CODE) return new BackendError(HOST_OPAQUE_BACKEND_CODE, message, true);
  return new BackendError(code || "unknown", message || "unknown error", false);
}

export interface BackendClient {
  /** 宿主是否提供了 moduleBackend 能力（与后端是否已启动无关）。 */
  readonly available: boolean;
  /** 参数按后端契约原样透传；调用方负责字段名，这里只做 JSON 边界断言。 */
  call<T>(method: string, params?: unknown, timeoutMs?: number): Promise<T>;
}

const DEFAULT_TIMEOUT_MS = 15_000;

export function createBackendClient(host: CopperHostSdkV1): BackendClient {
  const capability = host.getCapability("moduleBackend", 1);
  return {
    available: Boolean(capability),
    async call<T>(method: string, params: unknown = {}, timeoutMs = DEFAULT_TIMEOUT_MS): Promise<T> {
      if (!capability) throw new BackendError("native_transport_unavailable", "moduleBackend capability is unavailable", false);
      try {
        return await capability.call(method, params as AddonJson, { timeoutMs }) as T;
      } catch (error) {
        throw normalize(error);
      }
    },
  };
}

/** 把后端错误码映射到语言包键；未知码回落到通用文案。 */
export function errorTextKey(error: unknown): string {
  const code = isBackendError(error) ? error.code : "";
  switch (code) {
    case "AUTH_REQUIRED":
    case "AUTH_EXPIRED":
      return "errorAuthRequired";
    case "PROVIDER_UNSUPPORTED":
      return "errorProviderUnsupported";
    case "PLAYBACK_URL_UNAVAILABLE":
      return "errorPlaybackUrl";
    case "QUEUE_EMPTY":
      return "errorQueueEmpty";
    case "AUDIO_DEVICE":
      return "errorAudioDevice";
    case "NETWORK":
    case "TIMEOUT":
    case "RATE_LIMITED":
      return "errorNetwork";
    case "NOT_FOUND":
      return "errorNotFound";
    case "HOST_UNSUPPORTED":
      return "errorHostUnsupported";
    case "native_transport_unavailable":
    case "native_transport_failed":
    case "native_transport_timeout":
    case "inactive":
      return "errorBackendUnavailable";
    default:
      return "errorUnknown";
  }
}
