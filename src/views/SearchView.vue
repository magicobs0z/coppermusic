<script setup lang="ts">
import { Search, Shuffle, Play } from "@lucide/vue";
import { onMounted, ref, watch } from "vue";
import type { Track } from "../api/types";
import StateBlock from "../components/StateBlock.vue";
import TrackTable from "../components/TrackTable.vue";
import { useTrackActions } from "../composables/useTrackActions";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import type { NavIntent } from "../types/ui";
import { describeError } from "../utils/error";
import { shuffled } from "../utils/list";

const props = defineProps<{
  host: CopperHostSdkV1;
  session: PlayerSession;
  intent?: NavIntent;
}>();

const t = props.host.i18n.t;
const actions = useTrackActions(props.host, props.session);
const query = ref("");
const tracks = ref<Track[]>([]);
const hot = ref<string[]>([]);
const page = ref(0);
const hasMore = ref(false);
const loading = ref(false);
const failure = ref<unknown>();
let sequence = 0;

async function search(reset: boolean): Promise<void> {
  const keyword = query.value.trim();
  if (!keyword) return;
  if (reset) {
    sequence += 1;
    page.value = 0;
    tracks.value = [];
    failure.value = undefined;
  } else if (loading.value || !hasMore.value) {
    return;
  }
  const token = sequence;
  loading.value = true;
  try {
    const result = await props.session.api.search(keyword, props.session.sources.activeId.value, page.value + 1, 30);
    if (token !== sequence) return;
    tracks.value = reset ? result.items : [...tracks.value, ...result.items];
    page.value += 1;
    hasMore.value = result.hasMore;
    void props.session.library.syncLiked(result.items);
  } catch (error) {
    if (token === sequence) failure.value = error;
  } finally {
    if (token === sequence) loading.value = false;
  }
}

function submit(): void {
  void search(true);
}

function useKeyword(keyword: string): void {
  query.value = keyword;
  void search(true);
}

async function loadHot(): Promise<void> {
  try {
    const result = await props.session.api.hotKeywords(props.session.sources.activeId.value);
    hot.value = result.keywords;
  } catch {
    hot.value = [];
  }
}

watch(() => props.session.sources.activeId.value, () => {
  tracks.value = [];
  page.value = 0;
  hasMore.value = false;
  failure.value = undefined;
  void loadHot();
  if (query.value.trim()) void search(true);
});

watch(() => props.intent?.nonce, () => {
  const keyword = props.intent?.tab === "search" ? props.intent.query : undefined;
  if (keyword) useKeyword(keyword);
});

onMounted(() => {
  void loadHot();
  if (props.intent?.tab === "search" && props.intent.query) useKeyword(props.intent.query);
});
</script>

<template>
  <div class="cp-page">
    <div class="cp-page-head">
      <h1 class="cp-page-title">{{ t("tabSearch") }}</h1>
    </div>

    <form class="cp-search" @submit.prevent="submit">
      <label class="cp-field">
        <Search :size="16" aria-hidden="true" />
        <input v-model="query" :placeholder="t('searchPlaceholder')" :aria-label="t('tabSearch')" />
      </label>
      <button class="cp-pill cp-pill--primary" type="submit" :disabled="!query.trim() || loading">{{ t("search") }}</button>
    </form>

    <template v-if="tracks.length || loading || failure">
      <div class="cp-search__bar">
        <span class="cp-muted">{{ t("resultCount", { count: tracks.length }) }}</span>
        <div class="cp-search__actions">
          <button class="cp-pill" type="button" :disabled="!tracks.length" @click="actions.playTracks(tracks, 0)">
            <Play :size="14" />{{ t("play") }}
          </button>
          <button class="cp-pill" type="button" :disabled="!tracks.length" @click="actions.playTracks(shuffled(tracks), 0)">
            <Shuffle :size="14" />{{ t("shufflePlay") }}
          </button>
        </div>
      </div>

      <StateBlock v-if="failure" kind="error" :title="t('searchFailed')" :message="describeError(host, failure)" :retry-label="t('retry')" @retry="submit" />
      <TrackTable
        v-if="tracks.length"
        :host="host"
        :tracks="tracks"
        :current-id="session.player.track.value?.id"
        :playing="session.player.isPlaying.value"
        :liked="session.library.liked.value"
        @play="index => actions.playTracks(tracks, index)"
        @like="actions.toggleLike"
        @enqueue="track => actions.enqueue([track])"
        @playlist="actions.openPicker"
      />
      <StateBlock v-else-if="loading" kind="loading" :message="t('loading')" />
      <div class="cp-search__foot">
        <button v-if="hasMore" class="cp-pill" type="button" :disabled="loading" @click="search(false)">{{ t("loadMore") }}</button>
        <span v-else-if="tracks.length && !loading" class="cp-muted">{{ t("noMore") }}</span>
      </div>
    </template>

    <template v-else>
      <h2 class="cp-section-title">{{ t("hotKeywords") }}</h2>
      <div class="cp-search__hot">
        <button v-for="(keyword, index) in hot" :key="keyword" class="cp-search__hot-item" type="button" @click="useKeyword(keyword)">
          <span class="cp-search__rank" :class="{ 'cp-search__rank--top': index < 3 }">{{ index + 1 }}</span>
          <span class="cp-ellipsis">{{ keyword }}</span>
        </button>
        <StateBlock v-if="!hot.length" kind="empty" :message="t('hotKeywordsEmpty')" />
      </div>
    </template>
  </div>
</template>

<style scoped>
.cp-search {
  display: flex;
  align-items: center;
  gap: var(--copper-space-2);
  max-width: 560px;
}

.cp-search .cp-field {
  flex: 1;
  min-width: 0;
}

.cp-search__bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--copper-space-3);
  margin: var(--copper-space-4) 0 var(--copper-space-2);
}

.cp-search__actions {
  display: flex;
  gap: var(--copper-space-2);
}

.cp-search__foot {
  display: grid;
  place-items: center;
  padding: var(--copper-space-4) 0;
}

.cp-search__hot {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
  gap: 2px var(--copper-space-5);
}

.cp-search__hot-item {
  display: flex;
  align-items: center;
  gap: var(--copper-space-3);
  min-height: 40px;
  padding: 0 var(--copper-space-2);
  border-radius: var(--copper-radius-md);
  text-align: left;
  transition: background-color var(--copper-duration-fast) var(--copper-easing);
}

.cp-search__hot-item:hover {
  background: var(--copper-hover);
}

.cp-search__rank {
  flex: none;
  width: 20px;
  color: var(--copper-text-disabled);
  font-weight: 700;
  font-variant-numeric: tabular-nums;
}

.cp-search__rank--top {
  color: var(--copper-accent);
}
</style>
