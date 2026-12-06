<script setup lang="ts">
import { AudioLines, Heart, Music, Pause, Play, SkipBack, SkipForward } from "@lucide/vue";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { artistNames } from "../api/types";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import { fillPercent, formatDuration } from "../utils/format";
import CoverArt from "./CoverArt.vue";

const props = defineProps<{
  host: CopperHostSdkV1;
  session: PlayerSession;
}>();

const t = props.host.i18n.t;
const player = props.session.player;
const library = props.session.library;

const open = ref(false);
const trigger = ref<HTMLButtonElement>();
const cardStyle = ref<Record<string, string>>({});
const CARD_WIDTH = 288;

const track = computed(() => player.track.value);
const liked = computed(() => Boolean(track.value && library.liked.value[track.value.id]));
const statusText = computed(() => {
  if (props.session.status.value === "unavailable") return t("backendUnavailable");
  switch (player.status.value) {
    case "loading":
      return t("statusLoading");
    case "playing":
      return t("statusPlaying");
    case "paused":
      return t("statusPaused");
    case "error":
      return player.playbackError.value?.message || t("statusError");
    default:
      return track.value ? t("statusIdle") : t("nothingPlaying");
  }
});

function place(): void {
  const element = trigger.value;
  if (!element) return;
  const rect = element.getBoundingClientRect();
  const left = Math.max(12, Math.min(rect.right - CARD_WIDTH, window.innerWidth - CARD_WIDTH - 12));
  cardStyle.value = { top: `${Math.round(rect.bottom + 8)}px`, left: `${Math.round(left)}px`, width: `${CARD_WIDTH}px` };
}

async function toggle(): Promise<void> {
  open.value = !open.value;
  if (open.value) {
    await nextTick();
    place();
  }
}

function onDocumentPointerdown(event: PointerEvent): void {
  if (!open.value) return;
  const target = event.target;
  if (target instanceof Node && (trigger.value?.contains(target) || (target as HTMLElement).closest?.(".cp-titlebar-card"))) return;
  open.value = false;
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === "Escape") open.value = false;
}

function commitSeek(event: Event): void {
  void player.seek(Number((event.target as HTMLInputElement).value));
}

function toggleLike(): void {
  if (track.value) void library.toggleFavorite(track.value);
}

watch(() => player.track.value?.id, () => { if (open.value) void nextTick(place); });

onMounted(() => {
  document.addEventListener("pointerdown", onDocumentPointerdown);
  document.addEventListener("keydown", onKeydown);
  window.addEventListener("resize", place);
});

onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onDocumentPointerdown);
  document.removeEventListener("keydown", onKeydown);
  window.removeEventListener("resize", place);
});
</script>

<template>
  <div class="cp-titlebar">
    <button
      ref="trigger"
      class="cp-titlebar__btn"
      :class="{ 'cp-titlebar__btn--on': player.isPlaying.value }"
      type="button"
      :title="player.isPlaying.value ? t('statusPlaying') : t('statusIdle')"
      :aria-label="t('titlebarEntry')"
      :aria-expanded="open"
      @click="toggle"
    >
      <AudioLines v-if="player.isPlaying.value" :size="18" aria-hidden="true" />
      <Music v-else :size="18" aria-hidden="true" />
    </button>

    <Teleport to="body">
      <div v-if="open" class="cp-titlebar-card cp-popover cp-floating" :style="cardStyle" role="dialog" :aria-label="t('titlebarEntry')">
        <div class="cp-titlebar-card__head">
          <CoverArt :src="track?.coverUrl" size="48px" radius="var(--copper-radius-md)" />
          <div class="cp-titlebar-card__meta">
            <div class="cp-ellipsis cp-titlebar-card__title">{{ track?.title ?? t("nothingPlaying") }}</div>
            <div class="cp-ellipsis cp-muted">{{ track ? artistNames(track) : t("pickSong") }}</div>
            <div class="cp-ellipsis cp-titlebar-card__status">{{ statusText }}</div>
          </div>
        </div>

        <div class="cp-titlebar-card__progress">
          <span class="cp-titlebar-card__time">{{ formatDuration(player.positionMs.value) }}</span>
          <input
            class="cp-range"
            type="range"
            min="0"
            :max="Math.max(1, player.durationMs.value)"
            step="1000"
            :value="Math.round(player.positionMs.value)"
            :style="{ '--cp-range-fill': fillPercent(player.progress.value) }"
            :disabled="!player.state.value.canSeek"
            :aria-label="t('progress')"
            @change="commitSeek"
          />
          <span class="cp-titlebar-card__time">{{ formatDuration(player.durationMs.value) }}</span>
        </div>

        <div class="cp-titlebar-card__controls">
          <button class="cp-circle" type="button" :aria-label="t('previous')" :disabled="!player.queue.value.length" @click="player.previous()">
            <SkipBack :size="16" />
          </button>
          <button class="cp-titlebar-card__play" type="button" :aria-label="player.isPlaying.value ? t('pause') : t('play')" :disabled="!track" @click="player.toggle()">
            <Pause v-if="player.isPlaying.value" :size="18" />
            <Play v-else :size="18" />
          </button>
          <button class="cp-circle" type="button" :aria-label="t('next')" :disabled="!player.queue.value.length" @click="player.next()">
            <SkipForward :size="16" />
          </button>
          <button class="cp-circle" :class="{ 'cp-circle--on': liked }" type="button" :aria-label="t('like')" :disabled="!track" @click="toggleLike">
            <Heart :size="15" />
          </button>
        </div>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.cp-titlebar__btn {
  display: grid;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: var(--copper-radius-full);
  color: var(--copper-text-secondary);
  transition:
    background-color var(--copper-duration-fast) var(--copper-easing),
    color var(--copper-duration-fast) var(--copper-easing);
}

.cp-titlebar__btn:hover {
  background: var(--copper-hover);
  color: var(--copper-text);
}

.cp-titlebar__btn--on {
  color: var(--copper-accent);
}

.cp-titlebar-card {
  position: fixed;
  z-index: 80;
  display: grid;
  gap: var(--copper-space-3);
  padding: var(--copper-space-3);
}

.cp-titlebar-card__head {
  display: flex;
  align-items: center;
  gap: var(--copper-space-3);
  min-width: 0;
}

.cp-titlebar-card__meta {
  display: grid;
  gap: 2px;
  min-width: 0;
}

.cp-titlebar-card__title {
  font-weight: 600;
}

.cp-titlebar-card__status {
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-xs);
}

.cp-titlebar-card__progress {
  display: flex;
  align-items: center;
  gap: var(--copper-space-2);
}

.cp-titlebar-card__time {
  flex: none;
  min-width: 34px;
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-xs);
  font-variant-numeric: tabular-nums;
  text-align: center;
}

.cp-titlebar-card__controls {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: var(--copper-space-2);
}

.cp-titlebar-card__play {
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  border-radius: var(--copper-radius-full);
  background: var(--copper-accent);
  color: var(--copper-accent-foreground);
  box-shadow: var(--copper-shadow-raised);
  transition: transform var(--copper-duration-fast) var(--copper-easing);
}

.cp-titlebar-card__play:hover:not(:disabled) {
  transform: scale(1.06);
}

.cp-titlebar-card__play:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
</style>
