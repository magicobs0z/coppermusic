<script setup lang="ts">
import { Play, Shuffle } from "@lucide/vue";
import { ref } from "vue";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import CoverArt from "./CoverArt.vue";

const props = defineProps<{
  host: CopperHostSdkV1;
  title: string;
  coverUrl?: string | null;
  subtitle?: string;
  meta?: string;
  description?: string;
  disabled?: boolean;
}>();

const emit = defineEmits<{ play: []; shuffle: [] }>();

const t = props.host.i18n.t;
const expanded = ref(false);
</script>

<template>
  <header class="cp-detail">
    <div class="cp-detail__art">
      <CoverArt :src="coverUrl" size="100%" radius="var(--copper-radius-lg)" />
    </div>
    <div class="cp-detail__info">
      <h1 class="cp-detail__title">{{ title }}</h1>
      <div v-if="subtitle" class="cp-detail__sub">{{ subtitle }}</div>
      <div v-if="meta" class="cp-detail__meta">{{ meta }}</div>
      <p v-if="description" class="cp-detail__desc" :class="{ 'cp-detail__desc--open': expanded }" @click="expanded = !expanded">
        {{ description }}
      </p>
      <div class="cp-detail__btns">
        <button class="cp-pill cp-pill--primary" type="button" :disabled="disabled" @click="emit('play')">
          <Play :size="14" />{{ t("play") }}
        </button>
        <button class="cp-pill" type="button" :disabled="disabled" @click="emit('shuffle')">
          <Shuffle :size="15" />{{ t("shufflePlay") }}
        </button>
        <slot name="actions" />
      </div>
    </div>
  </header>
</template>

<style scoped>
.cp-detail {
  display: flex;
  align-items: flex-end;
  gap: var(--copper-space-5);
  margin-bottom: var(--copper-space-5);
}

.cp-detail__art {
  flex: none;
  width: 200px;
  aspect-ratio: 1;
  border-radius: var(--copper-radius-lg);
  box-shadow: var(--copper-shadow);
  overflow: hidden;
}

.cp-detail__info {
  flex: 1;
  min-width: 0;
}

.cp-detail__title {
  margin: 0;
  font-size: var(--copper-font-size-xl);
  font-weight: 700;
  line-height: 1.2;
}

.cp-detail__sub {
  margin-top: var(--copper-space-1);
  color: var(--copper-accent);
  font-size: var(--copper-font-size-lg);
  font-weight: 500;
}

.cp-detail__meta {
  margin-top: var(--copper-space-2);
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-xs);
  font-weight: 600;
  letter-spacing: 0.02em;
}

.cp-detail__desc {
  margin: var(--copper-space-3) 0 0;
  max-width: 720px;
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-sm);
  line-height: 1.5;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  white-space: pre-line;
  cursor: pointer;
}

.cp-detail__desc--open {
  -webkit-line-clamp: unset;
}

.cp-detail__btns {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--copper-space-2);
  margin-top: var(--copper-space-4);
}

@media (max-width: 720px) {
  .cp-detail {
    flex-direction: column;
    align-items: flex-start;
  }

  .cp-detail__art {
    width: 160px;
  }
}
</style>
