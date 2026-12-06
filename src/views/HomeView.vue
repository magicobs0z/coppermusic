<script setup lang="ts">
import { Play } from "@lucide/vue";
import { computed, onMounted, ref, watch } from "vue";
import { artistNames, isTrack, type HomeSection, type PlaylistSummary, type Track } from "../api/types";
import CoverArt from "../components/CoverArt.vue";
import MediaTile from "../components/MediaTile.vue";
import StateBlock from "../components/StateBlock.vue";
import { useTrackActions } from "../composables/useTrackActions";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import type { NavIntent } from "../types/ui";
import { describeError } from "../utils/error";

const props = defineProps<{ host: CopperHostSdkV1; session: PlayerSession }>();
const emit = defineEmits<{ navigate: [intent: Omit<NavIntent, "nonce">] }>();

const t = props.host.i18n.t;
const actions = useTrackActions(props.host, props.session);
const sections = ref<HomeSection[]>([]);
const loading = ref(true);
const failure = ref<unknown>();

const activeLabel = computed(() => props.session.sources.active.value?.label ?? "");
const trackSections = computed(() => sections.value.filter(section => section.kind === "tracks"));
const playlistSections = computed(() => sections.value.filter(section => section.kind === "playlists"));
const recent = computed(() => props.session.library.history.value.slice(0, 14).map(entry => entry.track));

function tracksOf(section: HomeSection): Track[] {
  return section.items.filter(isTrack);
}

function playlistsOf(section: HomeSection): PlaylistSummary[] {
  return section.items.filter((item): item is PlaylistSummary => !isTrack(item));
}

async function load(): Promise<void> {
  loading.value = true;
  failure.value = undefined;
  try {
    const result = await props.session.api.home(props.session.sources.activeId.value);
    sections.value = result.sections;
  } catch (error) {
    failure.value = error;
    sections.value = [];
  } finally {
    loading.value = false;
  }
}

async function playPlaylist(summary: PlaylistSummary): Promise<void> {
  const provider = summary.provider ?? props.session.sources.activeId.value;
  try {
    const bundle = await props.session.api.playlist(provider, summary.id, 1, 50);
    actions.playTracks(bundle.tracks.items, 0);
  } catch (error) {
    props.host.toast?.(describeError(props.host, error), "error");
  }
}

watch(() => props.session.sources.activeId.value, () => { void load(); }, { immediate: true });
onMounted(() => { if (!props.session.library.history.value.length) void props.session.library.loadHistory(); });
</script>

<template>
  <div class="cp-page">
    <div class="cp-page-head">
      <h1 class="cp-page-title">{{ t("tabHome") }}</h1>
      <span class="cp-chip cp-chip--on">{{ activeLabel }}</span>
    </div>

    <StateBlock v-if="loading && !sections.length" kind="loading" :message="t('loading')" />
    <StateBlock
      v-else-if="failure"
      kind="error"
      :title="t('loadFailed')"
      :message="describeError(host, failure)"
      :retry-label="t('retry')"
      @retry="load"
    />
    <template v-else>
      <section v-for="section in trackSections" :key="section.id">
        <h2 class="cp-section-title">{{ section.title }}</h2>
        <div class="cp-heroes">
          <article
            v-for="hero in [{ section, tracks: tracksOf(section) }]"
            :key="section.id"
            class="cp-hero"
            @click="actions.playTracks(hero.tracks, 0)"
          >
            <div class="cp-hero__body">
              <span class="cp-hero__kicker">{{ activeLabel }}</span>
              <h3 class="cp-hero__title">{{ section.title }}</h3>
              <ol class="cp-hero__top">
                <li v-for="(track, index) in hero.tracks.slice(0, 3)" :key="track.id">
                  <b>{{ index + 1 }}</b>
                  <span class="cp-ellipsis">{{ track.title }} <i>— {{ artistNames(track) }}</i></span>
                </li>
              </ol>
            </div>
            <div class="cp-hero__art">
              <CoverArt :src="hero.tracks[0]?.coverUrl" size="100%" radius="var(--copper-radius-md)" />
              <button class="cp-hero__play" type="button" :aria-label="t('play')" @click.stop="actions.playTracks(hero.tracks, 0)">
                <Play :size="18" />
              </button>
            </div>
          </article>
        </div>
      </section>

      <section v-for="section in playlistSections" :key="section.id">
        <h2 class="cp-section-title">{{ section.title }}</h2>
        <div class="cp-grid">
          <MediaTile
            v-for="playlist in playlistsOf(section)"
            :key="playlist.id"
            :title="playlist.name"
            :subtitle="playlist.creator ?? ''"
            :cover-url="playlist.coverUrl"
            @open="emit('navigate', { tab: 'playlists', playlistId: playlist.id })"
            @play="playPlaylist(playlist)"
          />
        </div>
      </section>

      <section v-if="recent.length">
        <h2 class="cp-section-title">{{ t("recentPlayed") }}</h2>
        <div class="cp-shelf">
          <MediaTile
            v-for="track in recent"
            :key="track.id"
            :title="track.title"
            :subtitle="artistNames(track)"
            :cover-url="track.coverUrl"
            @open="actions.playNow(track)"
            @play="actions.playNow(track)"
          />
        </div>
      </section>

      <StateBlock v-if="!sections.length" kind="empty" :title="t('homeEmpty')" :message="t('homeEmptyHint')" />
    </template>
  </div>
</template>

<style scoped>
.cp-heroes {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 320px), 1fr));
  gap: var(--copper-space-4);
}

.cp-hero {
  position: relative;
  display: flex;
  align-items: flex-end;
  gap: var(--copper-space-4);
  min-height: 168px;
  padding: var(--copper-space-4);
  border-radius: var(--copper-radius-lg);
  background: linear-gradient(
    135deg,
    color-mix(in srgb, var(--copper-accent) 16%, var(--copper-surface-2)),
    var(--copper-surface-2) 70%
  );
  box-shadow: var(--copper-shadow-subtle);
  overflow: hidden;
  cursor: pointer;
  transition: transform var(--copper-duration) var(--copper-easing);
}

.cp-hero:hover {
  transform: translateY(-2px);
}

.cp-hero__art {
  position: relative;
  flex: none;
  width: 112px;
  aspect-ratio: 1;
  border-radius: var(--copper-radius-md);
  box-shadow: var(--copper-shadow);
  overflow: hidden;
}

.cp-hero__body {
  display: grid;
  gap: var(--copper-space-1);
  flex: 1;
  min-width: 0;
  color: var(--copper-text);
}

.cp-hero__kicker {
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-xs);
  font-weight: 700;
  letter-spacing: 0.04em;
}

.cp-hero__title {
  margin: 0 0 var(--copper-space-2);
  font-size: var(--copper-font-size-xl);
  font-weight: 700;
}

.cp-hero__top {
  display: grid;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
  font-size: var(--copper-font-size-sm);
}

.cp-hero__top li {
  display: flex;
  gap: var(--copper-space-2);
  min-width: 0;
}

.cp-hero__top b {
  flex: none;
  width: 12px;
  color: var(--copper-text-secondary);
}

.cp-hero__top i {
  color: var(--copper-text-secondary);
  font-style: normal;
}

.cp-hero__play {
  position: absolute;
  right: var(--copper-space-2);
  bottom: var(--copper-space-2);
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  border-radius: var(--copper-radius-full);
  background: var(--copper-accent);
  color: var(--copper-accent-foreground);
  box-shadow: var(--copper-shadow-raised);
  opacity: 0;
  transform: scale(0.9);
  transition:
    opacity var(--copper-duration-fast) var(--copper-easing),
    transform var(--copper-duration-fast) var(--copper-easing);
}

.cp-hero:hover .cp-hero__play {
  opacity: 1;
  transform: scale(1);
}
</style>
