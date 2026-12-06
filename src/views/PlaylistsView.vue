<script setup lang="ts">
import { ArrowLeft, FolderPlus } from "@lucide/vue";
import { computed, onMounted, ref, watch } from "vue";
import type { IdName, PlaylistDetail, PlaylistSummary, Track } from "../api/types";
import DetailHeader from "../components/DetailHeader.vue";
import MediaTile from "../components/MediaTile.vue";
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
const items = ref<PlaylistSummary[]>([]);
const sorts = ref<IdName[]>([]);
const tags = ref<IdName[]>([]);
const sortId = ref("");
const tagId = ref("");
const page = ref(0);
const hasMore = ref(false);
const loading = ref(true);
const failure = ref<unknown>();

const selectedId = ref("");
const detail = ref<PlaylistDetail>();
const tracks = ref<Track[]>([]);
const detailPage = ref(0);
const detailHasMore = ref(false);
const detailLoading = ref(false);
const detailFailure = ref<unknown>();
let squareSequence = 0;
let detailSequence = 0;

const activeLabel = computed(() => props.session.sources.active.value?.label ?? "");
const detailMeta = computed(() => {
  const parts: string[] = [];
  if (detail.value?.creator) parts.push(detail.value.creator);
  if (detail.value?.tags.length) parts.push(detail.value.tags.join(" / "));
  parts.push(t("trackCount", { count: tracks.value.length }));
  return parts.join(" · ");
});

async function loadSquare(reset: boolean): Promise<void> {
  if (reset) {
    squareSequence += 1;
    page.value = 0;
    items.value = [];
    failure.value = undefined;
  } else if (loading.value || !hasMore.value) {
    return;
  }
  const token = squareSequence;
  loading.value = true;
  try {
    const result = await props.session.api.playlistSquare(
      props.session.sources.activeId.value,
      sortId.value || undefined,
      tagId.value || undefined,
      page.value + 1,
      30,
    );
    if (token !== squareSequence) return;
    sorts.value = result.sorts;
    tags.value = result.tags;
    items.value = reset ? result.items : [...items.value, ...result.items];
    page.value += 1;
    hasMore.value = result.hasMore;
  } catch (error) {
    if (token === squareSequence) failure.value = error;
  } finally {
    if (token === squareSequence) loading.value = false;
  }
}

async function loadDetail(reset: boolean): Promise<void> {
  if (!selectedId.value) return;
  if (reset) {
    detailSequence += 1;
    detailPage.value = 0;
    tracks.value = [];
    detail.value = undefined;
    detailFailure.value = undefined;
  } else if (detailLoading.value || !detailHasMore.value) {
    return;
  }
  const token = detailSequence;
  detailLoading.value = true;
  try {
    const bundle = await props.session.api.playlist(
      props.session.sources.activeId.value,
      selectedId.value,
      detailPage.value + 1,
      50,
    );
    if (token !== detailSequence) return;
    detail.value = bundle.playlist;
    tracks.value = reset ? bundle.tracks.items : [...tracks.value, ...bundle.tracks.items];
    detailPage.value += 1;
    detailHasMore.value = bundle.tracks.hasMore;
    void props.session.library.syncLiked(bundle.tracks.items);
  } catch (error) {
    if (token === detailSequence) detailFailure.value = error;
  } finally {
    if (token === detailSequence) detailLoading.value = false;
  }
}

function open(playlistId: string): void {
  selectedId.value = playlistId;
  void loadDetail(true);
}

function close(): void {
  selectedId.value = "";
  detail.value = undefined;
  tracks.value = [];
  detailHasMore.value = false;
}

function chooseSort(id: string): void {
  if (sortId.value === id) return;
  sortId.value = id;
  void loadSquare(true);
}

function chooseTag(id: string): void {
  if (tagId.value === id) return;
  tagId.value = id;
  void loadSquare(true);
}

async function saveToLocal(): Promise<void> {
  if (!detail.value) return;
  const created = await props.session.library.createPlaylist(detail.value.name);
  if (!created || !tracks.value.length) return;
  await props.session.library.addToPlaylist(created.id, tracks.value);
  props.host.toast?.(t("savedToLocal"), "success");
}

watch(() => props.session.sources.activeId.value, () => {
  close();
  sortId.value = "";
  tagId.value = "";
  void loadSquare(true);
});

watch(() => props.intent?.nonce, () => {
  if (props.intent?.tab === "playlists" && props.intent.playlistId) open(props.intent.playlistId);
});

onMounted(() => {
  void loadSquare(true);
  if (props.intent?.tab === "playlists" && props.intent.playlistId) open(props.intent.playlistId);
});
</script>

<template>
  <div class="cp-page">
    <template v-if="selectedId">
      <button class="cp-pill cp-playlists__back" type="button" @click="close">
        <ArrowLeft :size="14" />{{ t("back") }}
      </button>
      <StateBlock v-if="detailFailure" kind="error" :title="t('loadFailed')" :message="describeError(host, detailFailure)" :retry-label="t('retry')" @retry="loadDetail(true)" />
      <template v-else>
        <DetailHeader
          :host="host"
          :title="detail?.name ?? t('tabPlaylists')"
          :cover-url="detail?.coverUrl"
          :subtitle="detail?.creator"
          :meta="detailMeta"
          :description="detail?.description"
          :disabled="!tracks.length"
          @play="actions.playTracks(tracks, 0)"
          @shuffle="actions.playTracks(shuffled(tracks), 0)"
        >
          <template #actions>
            <button class="cp-pill" type="button" :disabled="!tracks.length" @click="saveToLocal">
              <FolderPlus :size="15" />{{ t("saveToLocal") }}
            </button>
          </template>
        </DetailHeader>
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
        <StateBlock v-else-if="detailLoading" kind="loading" :message="t('loading')" />
        <div class="cp-playlists__foot">
          <button v-if="detailHasMore" class="cp-pill" type="button" :disabled="detailLoading" @click="loadDetail(false)">{{ t("loadMore") }}</button>
        </div>
      </template>
    </template>

    <template v-else>
      <div class="cp-page-head">
        <h1 class="cp-page-title">{{ t("tabPlaylists") }}</h1>
        <span class="cp-chip cp-chip--on">{{ activeLabel }}</span>
      </div>
      <div v-if="sorts.length || tags.length" class="cp-playlists__filters">
        <div v-if="sorts.length" class="cp-playlists__chips">
          <button
            v-for="sort in sorts"
            :key="sort.id"
            class="cp-chip"
            :class="{ 'cp-chip--on': sort.id === sortId }"
            type="button"
            @click="chooseSort(sort.id)"
          >
            {{ sort.name }}
          </button>
        </div>
        <div v-if="tags.length" class="cp-playlists__chips">
          <button
            v-for="tag in tags"
            :key="tag.id"
            class="cp-chip"
            :class="{ 'cp-chip--on': tag.id === tagId }"
            type="button"
            @click="chooseTag(tag.id)"
          >
            {{ tag.name }}
          </button>
        </div>
      </div>
      <StateBlock v-if="failure" kind="error" :title="t('loadFailed')" :message="describeError(host, failure)" :retry-label="t('retry')" @retry="loadSquare(true)" />
      <div v-else-if="items.length" class="cp-grid">
        <MediaTile
          v-for="playlist in items"
          :key="playlist.id"
          :title="playlist.name"
          :subtitle="playlist.creator ?? activeLabel"
          :cover-url="playlist.coverUrl"
          :badge="playlist.trackCount ? String(playlist.trackCount) : ''"
          @open="open(playlist.id)"
          @play="open(playlist.id)"
        />
      </div>
      <StateBlock v-else-if="loading" kind="loading" :message="t('loading')" />
      <StateBlock v-else kind="empty" :title="t('playlistsEmpty')" :message="t('playlistsEmptyHint')" />
      <div class="cp-playlists__foot">
        <button v-if="hasMore" class="cp-pill" type="button" :disabled="loading" @click="loadSquare(false)">{{ t("loadMore") }}</button>
      </div>
    </template>
  </div>
</template>

<style scoped>
.cp-playlists__back {
  margin-bottom: var(--copper-space-4);
}

.cp-playlists__filters {
  display: grid;
  gap: var(--copper-space-2);
  margin-bottom: var(--copper-space-4);
}

.cp-playlists__chips {
  display: flex;
  flex-wrap: wrap;
  gap: var(--copper-space-2);
}

.cp-playlists__foot {
  display: grid;
  place-items: center;
  padding: var(--copper-space-4) 0;
}
</style>
