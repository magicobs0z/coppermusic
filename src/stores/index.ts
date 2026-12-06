// 会话装配：把宿主能力、后端接口与四个状态仓库接在一起。
// activate 只创建会话并立即握手（懒启动契约），页面与标题栏入口共享同一份状态。

import { ref } from "vue";
import { createBackendClient, errorTextKey, isBackendError } from "../api/backend";
import { createPlayerApi } from "../api/playerApi";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import { createLibrary } from "./library";
import { createPlayer } from "./player";
import { createSettings } from "./settings";
import { createSources } from "./sources";

export type SessionStatus = "idle" | "connecting" | "ready" | "unavailable";

export function createPlayerSession(host: CopperHostSdkV1) {
  const client = createBackendClient(host);
  const api = createPlayerApi(client);

  const report = (error: unknown): void => {
    const code = isBackendError(error) ? error.code : "";
    console.warn("[copper-player] backend call failed", error);
    const text = host.i18n.t(errorTextKey(error));
    host.toast?.(code ? `${text} (${code})` : text, "error");
  };

  const sources = createSources(api, host.getCapability("storage", 1));
  const player = createPlayer(api, report);
  const library = createLibrary(api, report);
  const settings = createSettings(api, report);

  const status = ref<SessionStatus>("idle");
  const failure = ref<unknown>();

  /** 首次调用 system.hello 会拉起后端进程，因此 activate 阶段必须执行一次。 */
  async function connect(): Promise<void> {
    if (status.value === "connecting") return;
    if (!client.available) {
      status.value = "unavailable";
      return;
    }
    status.value = "connecting";
    try {
      await sources.load(true);
      await settings.load();
      status.value = "ready";
      player.start();
    } catch (error) {
      failure.value = error;
      status.value = "unavailable";
      report(error);
    }
  }

  function dispose(): void {
    player.stop();
  }

  return { client, api, sources, player, library, settings, status, failure, connect, dispose };
}

export type PlayerSession = ReturnType<typeof createPlayerSession>;
