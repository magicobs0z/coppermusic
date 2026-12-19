import { ref } from "vue";
import type { StorageV1 } from "./sdk/hostSdkV1";

const KEY = "ui-preferences-v1";
export type Density = "comfortable" | "compact";

export function createPreferences(storage?: StorageV1) {
  const density = ref<Density>("comfortable");
  const ready = ref(false);
  async function load() {
    if (!storage) { ready.value = true; return; }
    try {
      const value = await storage.get(KEY);
      if (value === "compact" || value === "comfortable") density.value = value;
    } finally { ready.value = true; }
  }
  async function set(next: Density): Promise<boolean> {
    if (!storage || !ready.value) return false;
    const previous = density.value;
    density.value = next;
    try { await storage.set(KEY, next); return true; }
    catch { density.value = previous; return false; }
  }
  return { density, ready, load, set };
}
export type Preferences = ReturnType<typeof createPreferences>;
