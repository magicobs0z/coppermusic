// 独立布局预览（npm run dev）：没有启动器与原生后端，用假后端与内存存储顶替。
import { createApp, defineComponent, h, ref } from "vue";
import { createMockBackend } from "./dev/mockBackend";
import { activate } from "./register";
import type { AddonJson, AddonRouteV1, CopperHostSdkV1 } from "./sdk/hostSdkV1";
import "./styles/dev-preview.css";

const locale = ref(navigator.language.startsWith("zh") ? "zh-CN" : "en-US");
let route: AddonRouteV1 | undefined;
let packs: Record<string, Record<string, string>> = {};
const cleanup: Array<() => void> = [];
const titlebarTarget = "#preview-titlebar-actions";
const theme = { mode: "auto", accent: "" } as const;
const backend = createMockBackend();
const memory = new Map<string, AddonJson>();

const getCapability = ((name: string) => {
  if (name === "moduleBackend") return backend;
  if (name === "storage") {
    return {
      async get(key: string) { return memory.get(key) ?? null; },
      async set(key: string, value: AddonJson) { memory.set(key, value); },
      async remove(key: string) { return memory.delete(key); },
      async list(prefix = "") { return [...memory.keys()].filter(key => key.startsWith(prefix)); },
    };
  }
  return undefined;
}) as CopperHostSdkV1["getCapability"];

const PreviewSegmented = defineComponent({
  props: {
    modelValue: { type: String, default: "" },
    options: { type: Array, default: () => [] },
    disabled: Boolean,
  },
  emits: ["update:modelValue"],
  setup(props, { emit }) {
    return () => h("div", { role: "group" }, (props.options as { value: string; label: string }[]).map(option =>
      h("button", {
        type: "button",
        "aria-pressed": option.value === props.modelValue,
        disabled: props.disabled,
        onClick: () => emit("update:modelValue", option.value),
      }, option.label)));
  },
});

const host: CopperHostSdkV1 = {
  sdkVersion: 1,
  moduleId: "copper-lamp.player",
  onCleanup(fn) { cleanup.push(fn); },
  getCapability,
  ui: {
    components: { CoSegmented: PreviewSegmented },
    registerExtension() { return () => {}; },
    addRoute(value) { route = value; return () => { route = undefined; }; },
    addSettingsSection() { return () => {}; },
    titlebarTarget,
  },
  i18n: {
    locale,
    register(value) { packs = value; return () => { packs = {}; }; },
    t(key, params) {
      const value = packs[locale.value]?.[key] ?? packs["en-US"]?.[key] ?? key;
      return value.replace(/\{(\w+)\}/g, (match, name: string) => String(params?.[name] ?? match));
    },
  },
  toast(message, kind) { console.info(`[toast:${kind ?? "info"}]`, message); },
  theme,
};

const dispose = activate(host);
if (dispose) cleanup.push(dispose);
const page = route?.component;
if (!page) throw new Error("Copper Player did not register its route");
document.documentElement.lang = locale.value;
document.title = host.i18n.t("title");
const title = document.querySelector("#preview-title");
if (title) title.textContent = document.title;
const app = createApp({ render: () => h(page) });
app.mount("#app");
if (import.meta.hot) import.meta.hot.dispose(() => {
  app.unmount();
  for (const teardown of cleanup.reverse()) teardown();
});
