import type { Component } from "vue";
import type { RouteRecordRaw } from "vue-router";

export interface CopperHostBridge {
  registerModule(registration: {
    nav: { path: string; titleKey: string; icon: Component };
    routes: RouteRecordRaw[];
  }): void;
  invoke(command: string, args?: unknown): Promise<unknown>;
  registerI18n(packs: Record<string, Record<string, string>>): void;
  t(key: string, params?: Record<string, string | number>): string;
  locale(): string;
  onLocaleChange(handler: (locale: string) => void): () => void;
  listen<T>(event: string, handler: (event: { payload: T }) => void): Promise<() => void>;
}

declare global {
  interface Window { __COPPER_HOST__?: CopperHostBridge }
}

// Capture while the host imports register.js; the global is cleared immediately
// afterwards. Lazy page chunks must never look up another module's global bridge.
const host = window.__COPPER_HOST__;
if (!host) throw new Error("Copper module host bridge is unavailable; open this module through the launcher or npm run dev.");
export const moduleHost: CopperHostBridge = host;

export class KernelApiError extends Error {
  constructor(readonly kind: string, message: string) {
    super(message);
    this.name = "KernelApiError";
  }
}
export function isKernelApiError(error: unknown): error is KernelApiError {
  return error instanceof KernelApiError;
}
export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await moduleHost.invoke(command, args) as T;
  } catch (error) {
    if (error instanceof KernelApiError) throw error;
    if (error && typeof error === "object" && "kind" in error && "message" in error) {
      throw new KernelApiError(String(error.kind), String(error.message));
    }
    throw new KernelApiError("invoke", error instanceof Error ? error.message : String(error));
  }
}