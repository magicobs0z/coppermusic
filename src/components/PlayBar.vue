<script setup lang="ts">
import { Heart, ListMusic, Pause, Play, Repeat, Repeat1, Shuffle, SkipBack, SkipForward, Volume2, VolumeX } from "@lucide/vue";
import { computed, ref } from "vue";
import { artistNames } from "../api/types";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import { fillPercent, formatDuration } from "../utils/format";
import CoverArt from "./CoverArt.vue";

const props = defineProps<{
  host: CopperHostSdkV1;
  session: PlayerSession;
}>();

const emit = defineEmits<{ openQueue: [] }>();

const t = props.host.i18n.t;
const player = props.session.player;
const library = props.session.library;
const scrub = ref<number>();
const lastVolume = ref(0.8);

const track = computed(() => player.track.value);
const shownPosition = computed(() => scrub.value ?? player.positionMs.value);
const progressRatio = computed(() => (player.durationMs.value > 0 ? shownPosition.value / player.durationMs.value : 0));
const liked = computed(() => Boolean(track.value && library.liked.value[track.value.id]));
const muted = computed(() => player.volume.value <= 0.001);

function commitSeek(event: Event): void {
  const value = Number((event.target as HTMLInputElement).value);
  scrub.value = undefined;
  void player.seek(value);
}

function previewSeek(event: Event): void {
  scrub.value = Number((event.target as HTMLInputElement).value);
}

function setVolume(event: Event): void {
  player.setVolume(Number((event.target as HTMLInputElement).value) / 100);
}

function toggleMute(): void {
  if (muted.value) {
    player.setVolume(lastVolume.value || 0.6);
  } else {
    lastVolume.value = player.volume.value;
    player.setVolume(0);
  }
}

function cycleRepeat(): void {
  const order = ["off", "all", "one"] as const;
  const next = order[(order.indexOf(player.state.value.repeat) + 1) % order.length];
  void player.setMode({ repeat: next });
}

function toggleShuffle(): void {
  void player.setMode({ shuffle: !player.state.value.shuffle });
}

function toggleLike(): void {
  if (track.value) void library.toggleFavorite(track.value);
}
</script>

<template>
  <div class="cp-playbar cp-popover" role="group" :aria-label="t('playBar')">
    <div class="cp-playbar__track">
      <CoverArt :src="track?.coverUrl" size="44px" radius="var(--copper-radius-full)" />
      <div class="cp-playbar__meta">
        <div class="cp-ellipsis cp-playbar__title">{{ track?.title ?? t("nothingPlaying") }}</div>
        <div class="cp-ellipsis cp-muted cp-playbar__artist">
          {{ track ? artistNames(track) : t("pickSong") }}
        </div>
      </div>
    </div>

    <div class="cp-playbar__controls">
      <button class="cp-circle" type="button" :aria-label="t('previous')" :disabled="!player.queue.value.length" @click="player.previous()">
        <SkipBack :size="16" />
      </button>
      <button class="cp-playbar__play" type="button" :aria-label="player.isPlaying.value ? t('pause') : t('play')" :disabled="!track" @click="player.toggle()">
        <Pause v-if="player.isPlaying.value" :size="18" />
        <Play v-else :size="18" />
      </button>
      <button class="cp-circle" type="button" :aria-label="t('next')" :disabled="!player.queue.value.length" @click="player.next()">
        <SkipForward :size="16" />
      </button>
    </div>

    <div class="cp-playbar__progress">
      <span class="cp-playbar__time">{{ formatDuration(shownPosition) }}</span>
      <input
        class="cp-range"
        type="range"
        min="0"
        :max="Math.max(1, player.durationMs.value)"
        step="1000"
        :value="Math.round(shownPosition)"
        :style="{ '--cp-range-fill': fillPercent(progressRatio) }"
        :disabled="!player.state.value.canSeek"
        :aria-label="t('progress')"
        @input="previewSeek"
        @change="commitSeek"
      />
      <span class="cp-playbar__time">{{ formatDuration(player.durationMs.value) }}</span>
    </div>

    <div class="cp-playbar__extra">
      <button class="cp-circle" :class="{ 'cp-circle--on': liked }" type="button" :aria-label="t('like')" :disabled="!track" @click="toggleLike">
        <Heart :size="15" />
      </button>
      <button class="cp-circle" :class="{ 'cp-circle--on': player.state.value.repeat !== 'off' }" type="button" :aria-label="t('repeat')" @click="cycleRepeat">
        <Repeat1 v-if="player.state.value.repeat === 'one'" :size="15" />
        <Repeat v-else :size="15" />
      </button>
      <button class="cp-circle" :class="{ 'cp-circle--on': player.state.value.shuffle }" type="button" :aria-label="t('shuffle')" @click="toggleShuffle">
        <Shuffle :size="15" />
      </button>
      <button class="cp-circle" type="button" :aria-label="t('mute')" @click="toggleMute">
        <VolumeX v-if="muted" :size="15" />
        <Volume2 v-else :size="15" />
      </button>
      <input
        class="cp-range cp-playbar__volume"
        type="range"
        min="0"
        max="100"
        :value="Math.round(player.volume.value * 100)"
        :style="{ '--cp-range-fill': fillPercent(player.volume.value) }"
        :aria-label="t('volume')"
        @input="setVolume"
      />
      <button class="cp-circle" type="button" :aria-label="t('tabPlaying')" @click="emit('openQueue')">
        <ListMusic :size="15" />
      </button>
    </div>
  </div>
</template>

<style scoped>
/* 独立悬浮在主页面底部：绝对定位，不参与布局流。 */
.cp-playbar {
  position: absolute;
  left: 50%;
  bottom: var(--copper-space-4);
  z-index: 10;
  transform: translateX(-50%);
  display: flex;
  align-items: center;
  gap: var(--copper-space-4);
  width: min(920px, calc(100% - var(--copper-space-5) * 2));
  padding: var(--copper-space-2) var(--copper-space-4);
  border-radius: var(--copper-radius-full);
  container-type: inline-size;
}

.cp-playbar__track {
  display: flex;
  align-items: center;
  gap: var(--copper-space-3);
  min-width: 0;
  flex: 0 1 240px;
}

.cp-playbar__meta {
  min-width: 0;
}

.cp-playbar__title {
  font-weight: 600;
}

.cp-playbar__artist {
  font-size: var(--copper-font-size-sm);
}

.cp-playbar__controls {
  display: flex;
  align-items: center;
  gap: var(--copper-space-1);
  flex: none;
}

.cp-playbar__play {
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  flex: none;
  border-radius: var(--copper-radius-full);
  background: var(--copper-accent);
  color: var(--copper-accent-foreground);
  box-shadow: var(--copper-shadow-raised);
  transition: transform var(--copper-duration-fast) var(--copper-easing);
}

.cp-playbar__play:hover:not(:disabled) {
  transform: scale(1.06);
}

.cp-playbar__play:active:not(:disabled) {
  transform: scale(0.95);
}

.cp-playbar__play:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.cp-playbar__progress {
  display: flex;
  align-items: center;
  gap: var(--copper-space-2);
  flex: 1 1 240px;
  min-width: 0;
}

.cp-playbar__time {
  flex: none;
  min-width: 36px;
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-xs);
  font-variant-numeric: tabular-nums;
  text-align: center;
}

.cp-playbar__extra {
  display: flex;
  align-items: center;
  gap: var(--copper-space-1);
  flex: none;
}

.cp-playbar__volume {
  flex: 0 0 84px;
}

@container (max-width: 760px) {
  .cp-playbar__volume,
  .cp-playbar__extra .cp-circle:nth-child(-n + 3) {
    display: none;
  }
}

@container (max-width: 560px) {
  .cp-playbar {
    gap: var(--copper-space-2);
  }

  .cp-playbar__progress {
    display: none;
  }
}
</style>
