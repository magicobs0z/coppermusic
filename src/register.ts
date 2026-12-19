import { Music } from "@lucide/vue";
import { createApp, defineComponent, h, type App } from "vue";
import PlayerShell from "./components/PlayerShell.vue";
import ModuleSettings from "./ModuleSettings.vue";
import { createPreferences } from "./preferences";
import TitleBarEntry from "./components/TitleBarEntry.vue";
import enUS from "./locales/en-US.json";
import zhCN from "./locales/zh-CN.json";
import type { ActivateAddonV1, CopperHostSdkV1 } from "./sdk/hostSdkV1";
import { createPlayerSession, type PlayerSession } from "./stores";
import "./styles/module.css";

/**
 * 标题栏常驻入口。路由页卸载时 Teleport 内容会一起消失，而播放入口必须固定存在，
 * 因此这里在 activate 阶段独立挂一个 Vue 应用到宿主的标题栏目标里，
 * 并在目标被宿主重建时把容器重新挂回去。
 */
function mountTitlebarEntry(host: CopperHostSdkV1, session: PlayerSession): () => void {
  if (typeof document === "undefined" || !host.ui.titlebarTarget) return () => {};

  let container: HTMLDivElement | undefined;
  let app: App<Element> | undefined;
  let disposed = false;

  const ensure = (): void => {
    if (disposed) return;
    const target = document.querySelector(host.ui.titlebarTarget);
    if (!target) return;
    if (!container) {
      container = document.createElement("div");
      container.className = "cp-titlebar-entry";
    }
    if (container.parentElement !== target) target.appendChild(container);
    if (!app) {
      app = createApp(TitleBarEntry, { host, session });
      app.mount(container);
    }
  };

  ensure();
  const timer = setInterval(() => {
    if (disposed || container?.isConnected) return;
    ensure();
  }, 1000);

  return () => {
    disposed = true;
    clearInterval(timer);
    app?.unmount();
    app = undefined;
    container?.remove();
    container = undefined;
  };
}

// 库导入无副作用：宿主在激活时提供新的 SDK 实例。
export const activate: ActivateAddonV1 = (host) => {
  host.onCleanup(host.i18n.register({ "en-US": enUS, "zh-CN": zhCN }));

  const preferences = createPreferences(host.getCapability("storage", 1));
  void preferences.load();
  host.onCleanup(host.ui.addSettingsSection({ id: "interface", title: () => host.i18n.t("settingsTitle"), component: defineComponent({ name: "CopperPlayerSettings", setup: () => () => h(ModuleSettings, { host, preferences }) }) }));
  const session = createPlayerSession(host);
  host.onCleanup(() => session.dispose());
  // 后端在第一次 system.hello 时懒启动；激活阶段就握手，
  // 这样用户只开启动器听歌时本地 RPC 也已经就绪。
  void session.connect();

  host.onCleanup(mountTitlebarEntry(host, session));

  host.onCleanup(host.ui.addRoute({
    id: "player",
    path: `/modules/${host.moduleId}`,
    title: () => host.i18n.t("navTitle"),
    icon: Music,
    component: defineComponent({
      name: "CopperPlayerPage",
      setup: () => () => h(PlayerShell, { host, session, preferences }),
    }),
  }));
};
