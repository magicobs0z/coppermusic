import { Puzzle } from "@lucide/vue";
import { defineComponent, h } from "vue";
import ModulePage from "./ModulePage.vue";
import { createNotebook } from "./notes";
import "./styles/module.css";
import enUS from "./locales/en-US.json";
import zhCN from "./locales/zh-CN.json";
import type { ActivateAddonV1 } from "./sdk/hostSdkV1";

// Library import has no side effects: the host provides a fresh SDK on activation.
export const activate: ActivateAddonV1 = (host) => {
  host.onCleanup(host.i18n.register({ "en-US": enUS, "zh-CN": zhCN }));
  // The native backend starts lazily on the first real call. Kick off the
  // handshake during activation so the local RPC endpoint exists even when the
  // user only opens the launcher to play the game.
  const backend = host.getCapability("moduleBackend", 1);
  if (backend) {
    void backend.call("system.hello", {}, { timeoutMs: 15000 }).then(
      hello => console.info("[copper-player] backend ready", hello),
      error => console.warn("[copper-player] backend unavailable", error),
    );
  } else {
    console.warn("[copper-player] backend capability is unavailable");
  }
  const notebook = createNotebook(host.getCapability("storage", 1));
  host.onCleanup(host.ui.addRoute({
    id: "workspace",
    path: `/modules/${host.moduleId}`,
    title: () => host.i18n.t("navTitle"),
    icon: Puzzle,
    component: defineComponent({
      name: "DemoToolsWorkspace",
      setup: () => () => h(ModulePage, { host, notebook }),
    }),
  }));
};
