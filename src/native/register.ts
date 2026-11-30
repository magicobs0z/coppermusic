import { Terminal } from "@lucide/vue";
import { defineComponent, h } from "vue";
import type { ActivateAddonV1 } from "../sdk/hostSdkV1";
import NativeSamplePage from "./NativeSamplePage.vue";
import enUS from "./en-US.json";
import zhCN from "./zh-CN.json";

export const activate: ActivateAddonV1 = host => {
  host.onCleanup(host.i18n.register({ "en-US": enUS, "zh-CN": zhCN }));
  const backend = host.getCapability("moduleBackend", 1);
  host.onCleanup(host.ui.addRoute({
    id: "workspace",
    path: `/modules/${host.moduleId}`,
    title: () => host.i18n.t("title"),
    icon: Terminal,
    component: defineComponent({ setup: () => () => h(NativeSamplePage, { host, backend }) }),
  }));
};
