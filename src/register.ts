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
