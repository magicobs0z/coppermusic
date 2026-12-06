<script setup lang="ts">
import { FolderPlus, Heart, ListPlus, Pause, Play, X } from "@lucide/vue";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { Track } from "../api/types";
import { artistNames } from "../api/types";
import { formatDuration } from "../utils/format";
import CoverArt from "./CoverArt.vue";

const props = withDefaults(defineProps<{
  host: CopperHostSdkV1;
  tracks: Track[];
  numbered?: boolean;
  showAlbum?: boolean;
  currentId?: string;
  playing?: boolean;
  liked?: Record<string, boolean>;
  removable?: boolean;
}>(), {
  numbered: false,
  showAlbum: true,
  currentId: "",
  playing: false,
  liked: () => ({}),
  removable: false,
});

const emit = defineEmits<{
  play: [index: number];
  like: [track: Track];
  enqueue: [track: Track];
  playlist: [track: Track];
  remove: [index: number];
}>();

const t = props.host.i18n.t;
</script>

<template>
  <div class="cp-table" :class="{ 'cp-table--no-album': !showAlbum }">
    <div class="cp-table__row cp-table__head">
      <div class="cp-table__idx" />
      <div>{{ t("colTitle") }}</div>
      <div>{{ t("colArtist") }}</div>
      <div v-if="showAlbum" class="cp-table__album">{{ t("colAlbum") }}</div>
      <div class="cp-table__time">{{ t("colDuration") }}</div>
      <div class="cp-table__actions" />
    </div>
    <div
      v-for="(track, index) in tracks"
      :key="`${track.id}:${index}`"
      class="cp-table__row"
      :class="{ 'cp-table__row--now': track.id === currentId }"
      @dblclick="emit('play', index)"
    >
      <div class="cp-table__idx">
        <div class="cp-table__thumb">
          <CoverArt :src="track.coverUrl" size="40px" radius="var(--copper-radius-sm)" />
          <button
            class="cp-table__over"
            type="button"
            :aria-label="t('play')"
            @click.stop="emit('play', index)"
          >
            <Pause v-if="track.id === currentId && playing" :size="14" />
            <Play v-else :size="14" />
          </button>
          <div v-if="track.id === currentId" class="cp-table__eq" :class="{ 'cp-table__eq--paused': !playing }" aria-hidden="true">
            <i /><i /><i />
          </div>
        </div>
      </div>
      <div class="cp-table__name">
        <span v-if="numbered" class="cp-table__rank">{{ index + 1 }}</span>
        <span class="cp-ellipsis" :title="track.title">{{ track.title }}</span>
        <span v-if="track.vip" class="cp-table__tag">VIP</span>
      </div>
      <div class="cp-ellipsis cp-muted" :title="artistNames(track)">{{ artistNames(track) }}</div>
      <div v-if="showAlbum" class="cp-ellipsis cp-muted cp-table__album" :title="track.album?.name">
        {{ track.album?.name ?? "" }}
      </div>
      <div class="cp-table__time cp-muted">{{ formatDuration(track.durationMs) }}</div>
      <div class="cp-table__actions">
        <button
          class="cp-circle"
          :class="{ 'cp-circle--on': liked[track.id] }"
          type="button"
          :aria-label="t('like')"
          @click.stop="emit('like', track)"
        >
          <Heart :size="15" />
        </button>
        <button class="cp-circle" type="button" :aria-label="t('addToQueue')" @click.stop="emit('enqueue', track)">
          <ListPlus :size="15" />
        </button>
        <button class="cp-circle" type="button" :aria-label="t('addToPlaylist')" @click.stop="emit('playlist', track)">
          <FolderPlus :size="15" />
        </button>
        <button v-if="removable" class="cp-circle" type="button" :aria-label="t('removeFromQueue')" @click.stop="emit('remove', index)">
          <X :size="15" />
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.cp-table {
  container-type: inline-size;
  --cols: 48px minmax(0, 3.2fr) minmax(0, 2fr) minmax(0, 2fr) 56px 136px;
  display: grid;
  gap: 2px;
}

.cp-table--no-album {
  --cols: 48px minmax(0, 3.2fr) minmax(0, 2fr) 56px 136px;
}

.cp-table__row {
  display: grid;
  grid-template-columns: var(--cols);
  align-items: center;
  column-gap: var(--copper-space-3);
  min-height: 50px;
  padding: 0 var(--copper-space-2);
  border-radius: var(--copper-radius-md);
  content-visibility: auto;
  contain-intrinsic-size: auto 50px;
  transition: background-color var(--copper-duration-fast) var(--copper-easing);
}

.cp-table__row:not(.cp-table__head):hover {
  background: var(--copper-hover);
}

.cp-table__head {
  min-height: 30px;
  color: var(--copper-text-disabled);
  font-size: var(--copper-font-size-xs);
  font-weight: 600;
}

.cp-table__idx {
  display: grid;
  place-items: center;
  height: 40px;
}

.cp-table__thumb {
  position: relative;
  width: 40px;
  height: 40px;
}

.cp-table__over {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  border-radius: var(--copper-radius-sm);
  background: var(--copper-overlay);
  color: var(--copper-text);
  opacity: 0;
  transition: opacity var(--copper-duration-fast) var(--copper-easing);
}

.cp-table__row:hover .cp-table__over {
  opacity: 1;
}

.cp-table__eq {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 2px;
  border-radius: var(--copper-radius-sm);
  background: var(--copper-overlay);
}

.cp-table__row:hover .cp-table__eq {
  display: none;
}

.cp-table__eq i {
  width: 3px;
  height: 12px;
  border-radius: var(--copper-radius-full);
  background: var(--copper-accent);
  transform-origin: bottom;
  animation: cp-eq 0.9s ease-in-out infinite;
}

.cp-table__eq i:nth-child(2) {
  animation-delay: -0.3s;
}

.cp-table__eq i:nth-child(3) {
  animation-delay: -0.6s;
}

.cp-table__eq--paused i {
  animation-play-state: paused;
}

.cp-table__name {
  display: flex;
  align-items: center;
  gap: var(--copper-space-2);
  min-width: 0;
}

.cp-table__rank {
  flex: none;
  width: 20px;
  color: var(--copper-text-secondary);
  font-variant-numeric: tabular-nums;
  text-align: right;
}

.cp-table__row--now .cp-table__name {
  color: var(--copper-accent);
  font-weight: 600;
}

.cp-table__tag {
  flex: none;
  padding: 0 var(--copper-space-1);
  border-radius: var(--copper-radius-full);
  background: color-mix(in srgb, var(--copper-accent) 16%, transparent);
  color: var(--copper-accent);
  font-size: var(--copper-font-size-xs);
  font-weight: 600;
}

.cp-table__time {
  text-align: right;
  font-variant-numeric: tabular-nums;
}

.cp-table__actions {
  display: flex;
  justify-content: flex-end;
  gap: var(--copper-space-1);
}

.cp-table__actions .cp-circle {
  width: 26px;
  height: 26px;
  opacity: 0;
}

.cp-table__row:hover .cp-table__actions .cp-circle,
.cp-table__actions .cp-circle--on,
.cp-table__actions .cp-circle:focus-visible {
  opacity: 1;
}

@container (max-width: 620px) {
  .cp-table {
    --cols: 48px minmax(0, 3.2fr) minmax(0, 2fr) 56px 136px;
  }

  .cp-table__album {
    display: none;
  }
}

@container (max-width: 460px) {
  .cp-table {
    --cols: 48px minmax(0, 1fr) 56px 104px;
  }

  .cp-table__row > :nth-child(3) {
    display: none;
  }
}

@keyframes cp-eq {
  0%,
  100% {
    transform: scaleY(0.3);
  }

  50% {
    transform: scaleY(1);
  }
}
</style>
