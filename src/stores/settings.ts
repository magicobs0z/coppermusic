// 后端设置、缓存、输出设备与游戏内模组状态。全部只读后端快照，改动一律走 patch/指令。

import { ref } from "vue";
import type { PlayerApi } from "../api/playerApi";
import type { CacheInfo, CacheKind, Diagnostics, ModStatus, OutputDeviceList, Settings, SettingsPatch } from "../api/types";

export type SettingsReporter = (error: unknown) => void;

export function createSettings(api: PlayerApi, report: SettingsReporter) {
  const settings = ref<Settings>();
  const cache = ref<CacheInfo>();
  const devices = ref<OutputDeviceList>();
  const modStatus = ref<ModStatus>();
  const diagnostics = ref<Diagnostics>();
  const saving = ref(false);

  async function guard<T>(action: () => Promise<T>): Promise<T | undefined> {
    try {
      return await action();
    } catch (error) {
      report(error);
      return undefined;
    }
  }

  async function load(): Promise<void> {
    const result = await guard(() => api.settingsGet());
    if (result) settings.value = result;
  }

  async function patch(next: SettingsPatch): Promise<void> {
    saving.value = true;
    try {
      settings.value = await api.settingsSet(next);
    } catch (error) {
      report(error);
    } finally {
      saving.value = false;
    }
  }

  async function refreshCache(): Promise<void> {
    const result = await guard(() => api.cacheInfo());
    if (result) cache.value = result;
  }

  async function clearCache(kind: CacheKind): Promise<void> {
    await guard(() => api.cacheClear(kind));
    await refreshCache();
  }

  async function refreshDevices(): Promise<void> {
    const result = await guard(() => api.outputDevices());
    if (result) devices.value = result;
  }

  async function refreshModStatus(): Promise<void> {
    const result = await guard(() => api.modStatus());
    if (result) modStatus.value = result;
  }

  async function registerMod(): Promise<void> {
    await guard(() => api.modRegister());
    await refreshModStatus();
  }

  async function refreshDiagnostics(): Promise<void> {
    const result = await guard(() => api.diagnostics());
    if (result) diagnostics.value = result;
  }

  return {
    settings,
    cache,
    devices,
    modStatus,
    diagnostics,
    saving,
    load,
    patch,
    refreshCache,
    clearCache,
    refreshDevices,
    refreshModStatus,
    registerMod,
    refreshDiagnostics,
  };
}

export type SettingsStore = ReturnType<typeof createSettings>;
