<script setup lang="ts">
import { AlertTriangle, Inbox } from "@lucide/vue";

withDefaults(defineProps<{
  kind: "loading" | "error" | "empty";
  title?: string;
  message?: string;
  retryLabel?: string;
}>(), {
  title: "",
  message: "",
  retryLabel: "",
});

const emit = defineEmits<{ retry: [] }>();
</script>

<template>
  <div class="cp-state" :class="`cp-state--${kind}`">
    <span v-if="kind === 'loading'" class="cp-spin" aria-hidden="true" />
    <AlertTriangle v-else-if="kind === 'error'" :size="20" aria-hidden="true" />
    <Inbox v-else :size="20" aria-hidden="true" />
    <b v-if="title">{{ title }}</b>
    <p v-if="message">{{ message }}</p>
    <button v-if="kind === 'error' && retryLabel" class="cp-pill" type="button" @click="emit('retry')">
      {{ retryLabel }}
    </button>
  </div>
</template>

<style scoped>
.cp-state {
  display: grid;
  justify-items: center;
  gap: var(--copper-space-2);
  padding: var(--copper-space-6) var(--copper-space-4);
  color: var(--copper-text-secondary);
  text-align: center;
}

.cp-state b {
  color: var(--copper-text);
  font-size: var(--copper-font-size-lg);
}

.cp-state p {
  margin: 0;
  max-width: 46ch;
  overflow-wrap: anywhere;
}

.cp-state--error {
  color: var(--copper-danger);
}

.cp-state--error b {
  color: var(--copper-text);
}
</style>
