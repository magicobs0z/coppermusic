<script setup lang="ts">
import { ArrowDownToLine, ArrowRight, LogOut, Save, Timer, X } from "@lucide/vue";
import { onBeforeUnmount, ref, shallowRef } from "vue";
import type { AddonJson, CopperHostSdkV1, ModuleBackendV1 } from "../sdk/hostSdkV1";

const { host, backend } = defineProps<{ host: CopperHostSdkV1; backend?: ModuleBackendV1 }>();
const t = (key: string) => host.i18n.t(key);
const echo = ref("Copper");
const note = ref("");
const response = ref<string>();
const errorCode = ref<string>();
const request = shallowRef<AbortController>();

onBeforeUnmount(() => request.value?.abort());

async function run(method: string, params: AddonJson, timeoutMs?: number) {
  if (!backend || request.value) return;
  const controller = new AbortController();
  request.value = controller;
  errorCode.value = undefined;
  response.value = undefined;
  try {
    const result = await backend.call(method, params, { signal: controller.signal, timeoutMs });
    if (controller.signal.aborted) return;
    if (method === "sample.data.read" && result && typeof result === "object" && "note" in result) {
      note.value = typeof result.note === "string" ? result.note : "";
    }
    response.value = JSON.stringify(result, null, 2);
  } catch (error) {
    errorCode.value = error && typeof error === "object" && "code" in error && typeof error.code === "string"
      ? error.code : "unknown";
  } finally {
    if (request.value === controller) request.value = undefined;
  }
}
</script>

<template>
  <main class="native-sample">
    <h1>{{ t("title") }}</h1>
    <p v-if="!backend" role="status">{{ t("unavailable") }}</p>
    <template v-else>
      <Teleport :to="host.ui.titlebarTarget">
        <button class="native-sample-button" type="button" :disabled="!request" @click="request?.abort()">
          <X :size="16" aria-hidden="true" /> {{ t("cancel") }}
        </button>
      </Teleport>
      <div class="native-sample-grid">
        <form class="native-sample-controls" @submit.prevent="run('sample.echo', { text: echo })">
          <label for="native-sample-echo">{{ t("echoText") }}</label>
          <input id="native-sample-echo" v-model="echo" maxlength="2048" :disabled="!!request" />
          <button class="native-sample-button primary" type="submit" :disabled="!!request">
            <ArrowRight :size="16" aria-hidden="true" /> {{ t("echo") }}
          </button>
        </form>
        <section class="native-sample-controls">
          <label for="native-sample-note">{{ t("privateNote") }}</label>
          <textarea id="native-sample-note" v-model="note" maxlength="4096" rows="4" :disabled="!!request" />
          <div class="native-sample-actions">
            <button class="native-sample-button" type="button" :disabled="!!request" @click="run('sample.data.write', { note })">
              <Save :size="16" aria-hidden="true" /> {{ t("save") }}
            </button>
            <button class="native-sample-button" type="button" :disabled="!!request" @click="run('sample.data.read', null)">
              <ArrowDownToLine :size="16" aria-hidden="true" /> {{ t("read") }}
            </button>
          </div>
        </section>
      </div>
      <div class="native-sample-actions">
        <button class="native-sample-button" type="button" :disabled="!!request" @click="run('sample.delay', { delayMs: 1000 }, 100)">
          <Timer :size="16" aria-hidden="true" /> {{ t("timeout") }}
        </button>
        <button class="native-sample-button" type="button" :disabled="!!request" @click="run('sample.delay', { delayMs: 5000 })">
          <Timer :size="16" aria-hidden="true" /> {{ t("delay") }}
        </button>
        <button class="native-sample-button" type="button" :disabled="!!request" @click="run('sample.exit', null)">
          <LogOut :size="16" aria-hidden="true" /> {{ t("exit") }}
        </button>
      </div>
      <section aria-live="polite" :aria-busy="!!request">
        <h2>{{ t("result") }}</h2>
        <p v-if="request">{{ t("pending") }}</p>
        <p v-else-if="errorCode" class="error">{{ t("failed") }} <code>{{ errorCode }}</code></p>
        <pre v-else-if="response !== undefined">{{ response }}</pre>
        <p v-else>{{ t("empty") }}</p>
      </section>
    </template>
  </main>
</template>

<style scoped>
.native-sample { min-width: 0; display: grid; gap: var(--copper-space-4); padding: var(--copper-page-pad-y) var(--copper-page-pad-x); color: var(--copper-text); }
h1, h2, p, pre { margin: 0; }
h1 { font-size: var(--copper-font-size-xl); }
h2 { font-size: var(--copper-font-size-lg); margin-bottom: var(--copper-space-2); }
.native-sample-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 20rem), 1fr)); gap: var(--copper-space-4); align-items: start; }
.native-sample-controls { min-width: 0; display: grid; gap: var(--copper-space-2); }
.native-sample-actions { display: flex; flex-wrap: wrap; gap: var(--copper-space-2); }
input, textarea, pre { box-sizing: border-box; min-width: 0; width: 100%; padding: var(--copper-space-2); border: 0; border-radius: var(--copper-radius-sm); color: var(--copper-text); background: var(--copper-surface-2); }
input, textarea { font: inherit; min-height: var(--copper-control-h); }
textarea { resize: vertical; }
pre { overflow: auto; max-height: 18rem; }
p { color: var(--copper-text-secondary); overflow-wrap: anywhere; }
.error { color: var(--copper-danger); }
.native-sample-button { display: inline-flex; align-items: center; gap: var(--copper-space-2); width: fit-content; min-height: var(--copper-control-h); padding: var(--copper-space-1) var(--copper-space-3); border: 0; border-radius: var(--copper-radius-sm); background: var(--copper-surface-3); color: var(--copper-text); box-shadow: var(--copper-shadow-subtle); font: inherit; cursor: pointer; }
.native-sample-button.primary { background: var(--copper-accent); color: var(--copper-accent-foreground); }
.native-sample-button:disabled { opacity: .55; cursor: not-allowed; }
.native-sample-button:focus-visible, input:focus-visible, textarea:focus-visible { outline: 2px solid var(--copper-accent); outline-offset: 2px; }
</style>
