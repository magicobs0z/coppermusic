<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import type { CopperHostSdkV1 } from "./sdk/hostSdkV1";
import type { Preferences } from "./preferences";

const { host, preferences } = defineProps<{ host: CopperHostSdkV1; preferences: Preferences }>();
const failed = ref(false);
const busy = ref(false);
const options = computed(() => [
  { value: "comfortable", label: host.i18n.t("densityComfortable") },
  { value: "compact", label: host.i18n.t("densityCompact") },
]);
onMounted(() => { void preferences.load(); });
async function choose(value: string) {
  if (busy.value || !preferences.ready.value) return;
  busy.value = true;
  failed.value = !(await preferences.set(value === "compact" ? "compact" : "comfortable"));
  busy.value = false;
}
</script>
<template>
  <div class="module-preference">
    <div class="module-preference__text">
      <p>{{ host.i18n.t("densityHint") }}</p>
      <p v-if="failed" class="module-preference__error" role="alert">{{ host.i18n.t("densitySaveError") }}</p>
    </div>
    <component
      :is="host.ui.components.CoSegmented"
      :model-value="preferences.density.value"
      :options="options"
      :disabled="!preferences.ready.value || busy"
      @update:model-value="choose"
    />
  </div>
</template>
<style scoped>
.module-preference { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--copper-space-3); padding: var(--copper-space-2) 0; }
.module-preference__text { flex: 1 1 16rem; }
.module-preference__error { color: var(--copper-danger); }
</style>
