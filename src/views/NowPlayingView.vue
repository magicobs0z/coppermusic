<script setup lang="ts">
import { Pause, Shuffle, Trash2 } from "@lucide/vue";
import { computed, nextTick, ref, watch } from "vue";
import { artistNames } from "../api/types";
import CoverArt from "../components/CoverArt.vue";
import StateBlock from "../components/StateBlock.vue";
import TrackTable from "../components/TrackTable.vue";
import { useTrackActions } from "../composables/useTrackActions";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import { shuffled } from "../utils/list";

const props = defineProps<{ host: CopperHostSdkV1; session: PlayerSession }>();

const t = props.host.i18n.t;
const actions = useTrackActions(props.host, props.session);
const player = props.session.player;
const lyricsBox = ref<HTMLElement>();

const track = computed(() => player.track.value);
const queue = computed(() => player.queue.value);
const lines = computed(() => player.lyrics.value?.lines ?? []);
const activeIndex = computed(() => {
  const position = player.positionMs.value;
  let low = 0;
  let high = lines.value.length - 1;
  let result = -1;
  while (low <= high) {
    const middle = (low + high) >> 1;
    if (lines.value[middle].startMs <= position) {
      result = middle;
      low = middle + 1;
    } else {
      high = middle - 1;
    }
  }
  return result;
});

watch(activeIndex, async index => {
  if (index < 0) return;
  await nextTick();
  const element = lyricsBox.value?.querySelector<HTMLElement>(`[data-line="${index}"]`);
  element?.scrollIntoView({ block: "center", behavior: "smooth" });
});

function seekTo(startMs: number): void {
  if (!player.state.value.canSeek) return;
  void player.seek(startMs);
}
</script>

<template>
  <div class="cp-page">
    <div class="cp-page-head">
      <h1 class="cp-page-title">{{ t("tabPlaying") }}</h1>
      <span v-if="queue.length" class="cp-muted">{{ t("queueCount", { count: queue.length }) }}</span>
    </div>

    <template v-if="track">
      <header class="cp-now">
        <div class="cp-now__art">
          <CoverArt :src="track.coverUrl" size="100%" radius="var(--copper-radius-lg)" />
        </div>
        <div class="cp-now__info">
          <h2 class="cp-now__title">{{ track.title }}</h2>
          <div class="cp-now__artist">{{ artistNames(track) }}</div>
          <div v-if="track.album" class="cp-muted">{{ track.album.name }}</div>
          <div class="cp-now__meta">
            <span class="cp-chip">{{ session.sources.provider(track.provider)?.label ?? track.provider }}</span>
            <span v-if="player.state.value.resolvedQuality" class="cp-chip">{{ player.state.value.resolvedQuality }}</span>
            <span v-if="player.state.value.resolver?.fallback" class="cp-chip">{{ t("resolverFallback") }}</span>
          </div>
          <p v-if="player.playbackError.value" class="cp-error-text">
            {{ player.playbackError.value.message }}
          </p>
          <div class="cp-now__btns">
            <button class="cp-pill cp-pill--primary" type="button" @click="player.toggle()">
              <Pause v-if="player.isPlaying.value" :size="14" />{{ player.isPlaying.value ? t("pause") : t("play") }}
            </button>
            <button class="cp-pill" type="button" :disabled="!queue.length" @click="actions.playTracks(shuffled(queue), 0)">
              <Shuffle :size="15" />{{ t("shufflePlay") }}
            </button>
            <button class="cp-pill" type="button" :disabled="!queue.length" @click="player.clearQueue()">
              <Trash2 :size="14" />{{ t("clearQueue") }}
            </button>
          </div>
        </div>
      </header>

      <section class="cp-now__lyrics">
        <h2 class="cp-section-title">{{ t("lyrics") }}</h2>
        <div v-if="lines.length" ref="lyricsBox" class="cp-lyrics">
          <button
            v-for="(line, index) in lines"
            :key="`${line.startMs}:${index}`"
            class="cp-lyrics__line"
            :class="{ 'cp-lyrics__line--on': index === activeIndex }"
            type="button"
            :data-line="index"
            @click="seekTo(line.startMs)"
          >
            {{ line.text || "♪" }}
          </button>
        </div>
        <StateBlock v-else kind="empty" :title="t('lyricsEmpty')" :message="t('lyricsEmptyHint')" />
      </section>

      <section>
        <h2 class="cp-section-title">{{ t("queue") }}</h2>
        <TrackTable
          :host="host"
          :tracks="queue"
          removable
          :show-album="false"
          :current-id="track.id"
          :playing="player.isPlaying.value"
          :liked="session.library.liked.value"
          @play="index => player.jump(index)"
          @like="actions.toggleLike"
          @enqueue="track => actions.enqueue([track])"
          @playlist="actions.openPicker"
          @remove="index => player.removeAt(index)"
        />
      </section>
    </template>

    <StateBlock v-else kind="empty" :title="t('nothingPlaying')" :message="t('pickSong')" />
  </div>
</template>

<style scoped>
.cp-now {
  display: flex;
  align-items: flex-end;
  gap: var(--copper-space-5);
  margin-bottom: var(--copper-space-5);
}

.cp-now__art {
  flex: none;
  width: 200px;
  aspect-ratio: 1;
  border-radius: var(--copper-radius-lg);
  box-shadow: var(--copper-shadow);
  overflow: hidden;
}

.cp-now__info {
  flex: 1;
  min-width: 0;
}

.cp-now__title {
  margin: 0;
  font-size: var(--copper-font-size-xl);
  font-weight: 700;
  line-height: 1.2;
}

.cp-now__artist {
  margin-top: var(--copper-space-1);
  color: var(--copper-accent);
  font-size: var(--copper-font-size-lg);
  font-weight: 500;
}

.cp-now__meta {
  display: flex;
  flex-wrap: wrap;
  gap: var(--copper-space-2);
  margin-top: var(--copper-space-3);
}

.cp-now__btns {
  display: flex;
  flex-wrap: wrap;
  gap: var(--copper-space-2);
  margin-top: var(--copper-space-4);
}

.cp-lyrics {
  display: grid;
  gap: 2px;
  max-height: 320px;
  padding: var(--copper-space-2);
  border-radius: var(--copper-radius-lg);
  background: var(--copper-surface-2);
  overflow-y: auto;
  scrollbar-width: thin;
}

.cp-lyrics__line {
  padding: var(--copper-space-2) var(--copper-space-3);
  border-radius: var(--copper-radius-md);
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-lg);
  line-height: 1.5;
  text-align: center;
  transition:
    color var(--copper-duration) var(--copper-easing),
    transform var(--copper-duration) var(--copper-easing),
    background-color var(--copper-duration) var(--copper-easing);
}

.cp-lyrics__line:hover {
  background: var(--copper-hover);
}

.cp-lyrics__line--on {
  color: var(--copper-text);
  font-weight: 700;
  transform: scale(1.04);
}

@media (max-width: 720px) {
  .cp-now {
    flex-direction: column;
    align-items: flex-start;
  }

  .cp-now__art {
    width: 160px;
  }
}
</style>
