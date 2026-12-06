<script setup lang="ts">
import { Music } from "@lucide/vue";
import { ref, watch } from "vue";

const props = withDefaults(defineProps<{
  src?: string | null;
  size?: string;
  radius?: string;
}>(), {
  src: "",
  size: "40px",
  radius: "var(--copper-radius-md)",
});

const failed = ref(false);
watch(() => props.src, () => { failed.value = false; });
</script>

<template>
  <div class="cp-cover" :style="{ width: size, height: size, borderRadius: radius }">
    <img v-if="src && !failed" :src="src" alt="" loading="lazy" decoding="async" @error="failed = true" />
    <span v-else class="cp-cover__fallback" aria-hidden="true"><Music :size="16" /></span>
  </div>
</template>

<style scoped>
.cp-cover {
  position: relative;
  flex: none;
  overflow: hidden;
  background: var(--copper-surface-3);
}

.cp-cover img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.cp-cover__fallback {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  color: var(--copper-text-disabled);
}
</style>
