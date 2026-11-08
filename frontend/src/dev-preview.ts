// Browser-only preview: renders actual module routes; there is no backend emulation.
import { createApp, defineComponent, h } from "vue";
import { createRouter, createWebHashHistory, RouterView, type RouteRecordRaw } from "vue-router";
import type { CopperHostBridge } from "./host";
import "./styles/module.css";
import "./styles/dev-preview.css";

const routes: RouteRecordRaw[] = [];
let packs: Record<string, Record<string, string>> = {};
const language = navigator.language.startsWith("zh") ? "zh-CN" : "en-US";
const bridge: CopperHostBridge = {
  registerModule(registration) { routes.push(...registration.routes); },
  async invoke() { throw new Error("Backend IPC is unavailable in browser preview; install the built .cglm in the launcher."); },
  registerI18n(value) { packs = value; },
  t(key, params) {
    const value = packs[language]?.[key] ?? packs["en-US"]?.[key] ?? key;
    return value.replace(/\{(\w+)\}/g, (match, name: string) => String(params?.[name] ?? match));
  },
  locale() { return language; },
  onLocaleChange() { return () => {}; },
  async listen() { throw new Error("Backend events are unavailable in browser preview."); },
};
window.__COPPER_HOST__ = bridge;
await import("./register");
window.__COPPER_HOST__ = undefined;
const router = createRouter({
  history: createWebHashHistory(),
  routes: [{ path: "/", redirect: "/demo-tools" }, ...routes],
});
const shell = defineComponent({
  setup() {
    return () => h("div", { class: "dev-preview" }, [
      h("header", { class: "dev-preview__bar" }, bridge.t("navTitle")),
      h("div", { id: "copper-titlebar-actions" }),
      h("main", { class: "dev-preview__body" }, [h(RouterView)]),
    ]);
  },
});
createApp(shell).use(router).mount("#app");