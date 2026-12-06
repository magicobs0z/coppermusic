// 音源状态：按平台分离，同一时刻只启用一个平台的源。
//
// 「只启用一个」由这里的 activeId 单值保证：所有目录、登录、平台写操作都只针对 activeId，
// 切换音源即整体切换。后端 settings.enabledProviders 不随切换改写，
// 以保留播放链接的跨平台容灾能力（见 docs/设计-启动器内前端.md）。

import { computed, ref, shallowRef } from "vue";
import type { PlayerApi } from "../api/playerApi";
import type { AuthStatus, HelloResponse, ProviderCaps, ProviderId, ProviderInfo } from "../api/types";
import type { StorageV1 } from "../sdk/hostSdkV1";

export const SOURCE_STORAGE_KEY = "player-active-source-v1";

interface PersistedSource {
  active: ProviderId;
}

function isProviderId(value: unknown, providers: ProviderInfo[]): value is ProviderId {
  return typeof value === "string" && providers.some(provider => provider.id === value);
}

export function createSources(api: PlayerApi, storage: StorageV1 | undefined) {
  const hello = shallowRef<HelloResponse>();
  const providers = ref<ProviderInfo[]>([]);
  const auth = ref<AuthStatus[]>([]);
  const activeId = ref<ProviderId>("wy");
  const ready = ref(false);

  const active = computed(() => providers.value.find(provider => provider.id === activeId.value));
  const activeCaps = computed<ProviderCaps | undefined>(() => active.value?.capabilities);
  const activeAuth = computed(() => auth.value.find(item => item.provider === activeId.value));

  function provider(id: ProviderId): ProviderInfo | undefined {
    return providers.value.find(item => item.id === id);
  }

  function authOf(id: ProviderId): AuthStatus | undefined {
    return auth.value.find(item => item.provider === id);
  }

  function supports(id: ProviderId, capability: keyof ProviderCaps): boolean {
    return Boolean(provider(id)?.capabilities[capability]);
  }

  async function restoreActive(): Promise<void> {
    if (!storage) return;
    try {
      const saved = await storage.get(SOURCE_STORAGE_KEY);
      if (saved && typeof saved === "object" && !Array.isArray(saved)) {
        const candidate = (saved as Partial<PersistedSource>).active;
        if (isProviderId(candidate, providers.value)) activeId.value = candidate;
      }
    } catch {
      // 存储读失败不阻塞启动：使用默认音源即可，界面不伪造「已保存」状态。
    }
  }

  async function persistActive(): Promise<void> {
    if (!storage) return;
    try {
      await storage.set(SOURCE_STORAGE_KEY, { active: activeId.value } satisfies PersistedSource);
    } catch {
      // 写失败只影响下次启动的默认值，本次切换照常生效。
    }
  }

  /** 载入后端能力表与登录状态；重复调用只刷新登录状态。 */
  async function load(refreshHello = false): Promise<void> {
    if (refreshHello || !hello.value) {
      hello.value = await api.hello();
      providers.value = hello.value.providers;
      await restoreActive();
      if (!isProviderId(activeId.value, providers.value)) {
        activeId.value = providers.value[0]?.id ?? "wy";
      }
    }
    auth.value = await api.authStatus();
    ready.value = true;
  }

  async function refreshAuth(): Promise<void> {
    auth.value = await api.authStatus();
  }

  /** 切换唯一启用的音源；调用方负责刷新依赖音源的视图。 */
  async function setActive(id: ProviderId): Promise<void> {
    if (!isProviderId(id, providers.value) || id === activeId.value) return;
    activeId.value = id;
    await persistActive();
  }

  return {
    hello,
    providers,
    auth,
    activeId,
    active,
    activeCaps,
    activeAuth,
    ready,
    provider,
    authOf,
    supports,
    load,
    refreshAuth,
    setActive,
  };
}

export type SourcesStore = ReturnType<typeof createSources>;
