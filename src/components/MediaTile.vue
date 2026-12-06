<script setup lang="ts">
import { Play } from "@lucide/vue";
import CoverArt from "./CoverArt.vue";

withDefaults(defineProps<{
  title: string;
  subtitle?: string;
  coverUrl?: string | null;
  badge?: string;
  playable?: boolean;
}>(), {
  subtitle: "",
  coverUrl: "",
  badge: "",
  playable: true,
});

const emit = defineEmits<{ open: []; play: [] }>();
</script>

<template>
  <div class="cp-tile" @click="emit('open')">
    <div class="cp-tile__art">
      <CoverArt :src="coverUrl" size="100%" radius="var(--copper-radius-md)" />
      <div class="cp-tile__hover">
        <button v-if="playable" class="cp-tile__play" type="button" :aria-label="title" @click.stop="emit('play')">
          <Play :size="16" />
        </button>
      </div>
      <span v-if="badge" class="cp-tile__badge">{{ badge }}</span>
    </div>
    <div class="cp-tile__title cp-ellipsis" :title="title">{{ title }}</div>
    <div v-if="subtitle" class="cp-tile__subtitle cp-ellipsis" :title="subtitle">{{ subtitle }}</div>
  </div>
</template>

<style scoped>
.cp-tile {
  min-width: 0;
  cursor: pointer;
}

.cp-tile__art {
  position: relative;
  aspect-ratio: 1;
  border-radius: var(--copper-radius-md);
  box-shadow: var(--copper-shadow-subtle);
  transition: transform var(--copper-duration) var(--copper-easing);
}

.cp-tile:hover .cp-tile__art {
  transform: translateY(-2px);
}

.cp-tile__hover {
  position: absolute;
  inset: 0;
  border-radius: inherit;
  background: linear-gradient(to top, var(--copper-overlay), transparent 55%);
  opacity: 0;
  transition: opacity var(--copper-duration-fast) var(--copper-easing);
}

.cp-tile:hover .cp-tile__hover {
  opacity: 1;
}

.cp-tile__play {
  position: absolute;
  left: var(--copper-space-2);
  bottom: var(--copper-space-2);
  display: grid;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: var(--copper-radius-full);
  background: var(--copper-accent);
  color: var(--copper-accent-foreground);
  box-shadow: var(--copper-shadow-raised);
  transform: scale(0.92);
  transition: transform var(--copper-duration-fast) var(--copper-easing);
}

.cp-tile__play:hover {
  transform: scale(1.06);
}

.cp-tile__badge {
  position: absolute;
  top: var(--copper-space-2);
  right: var(--copper-space-2);
  padding: 2px var(--copper-space-2);
  border-radius: var(--copper-radius-full);
  background: var(--copper-overlay);
  color: var(--copper-text);
  font-size: var(--copper-font-size-xs);
  font-weight: 600;
}

.cp-tile__title {
  margin-top: var(--copper-space-2);
  font-weight: 500;
}

.cp-tile__subtitle {
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-sm);
}
</style>
