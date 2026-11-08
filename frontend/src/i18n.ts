import { onScopeDispose, ref } from "vue";
import { moduleHost } from "./host";

/** Existing demo keys stay namespaced in source; the host only receives flat keys. */
export function useI18n() {
  const locale = ref(moduleHost.locale());
  const unlisten = moduleHost.onLocaleChange((value) => { locale.value = value; });
  onScopeDispose(unlisten);
  function t(key: string, params?: Record<string, string | number>): string {
    // Track the locale in render effects; translation itself belongs to the host.
    void locale.value;
    const prefix = "module.demo-tools.";
    return moduleHost.t(key.startsWith(prefix) ? key.slice(prefix.length) : key, params);
  }
  return { t, locale };
}