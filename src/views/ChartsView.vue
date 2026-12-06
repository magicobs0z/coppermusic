<script setup lang="ts">
import { ArrowLeft } from "@lucide/vue";
import { computed, onMounted, ref, watch } from "vue";
import type { Board, Track } from "../api/types";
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
const boards = ref<Board[]>([]);
const loading = ref(true);
const failure = ref<unknown>();
const selectedId = ref("");
const tracks = ref<Track[]>([]);
const page = ref(0);
const hasMore = ref(false);
const detailLoading = ref(false);
const detailFailure = ref<unknown>();
let sequence = 0;

const activeLabel = computed(() => props.session.sources.active.value?.label ?? "");
const selectedBoard = computed(() => boards.value.find(board => board.id === selectedId.value));

async function loadBoards(): Promise<void> {
  loading.value = true;
  failure.value = undefined;
  try {
    const result = await props.session.api.leaderboards(props.session.sources.activeId.value);
    boards.value = result.boards;
  } catch (error) {
    failure.value = error;
    boards.value = [];
  } finally {
    loading.value = false;
  }
}

async function loadTracks(reset: boolean): Promise<void> {
  if (!selectedId.value) return;
  if (reset) {
    sequence += 1;
    page.value = 0;
    tracks.value = [];
    detailFailure.value = undefined;
  } else if (detailLoading.value || !hasMore.value) {
    return;
  }
  const token = sequence;
  detailLoading.value = true;
  try {
    const result = await props.session.api.leaderboard(
      props.session.sources.activeId.value,
      selectedId.value,
      page.value + 1,
      50,
    );
    if (token !== sequence) return;
    tracks.value = reset ? result.items : [...tracks.value, ...result.items];
    page.value += 1;
    hasMore.value = result.hasMore;
    void props.session.library.syncLiked(result.items);
  } catch (error) {
    if (token === sequence) detailFailure.value = error;
  } finally {
    if (token === sequence) detailLoading.value = false;
  }
}

function open(boardId: string): void {
  selectedId.value = boardId;
  void loadTracks(true);
}

function close(): void {
  selectedId.value = "";
  tracks.value = [];
  hasMore.value = false;
}

watch(() => props.session.sources.activeId.value, () => {
  close();
  void loadBoards();
});

watch(() => props.intent?.nonce, () => {
  if (props.intent?.tab === "charts" && props.intent.boardId) open(props.intent.boardId);
});

onMounted(() => {
  void loadBoards();
  if (props.intent?.tab === "charts" && props.intent.boardId) open(props.intent.boardId);
});
</script>

<template>
  <div class="cp-page">
    <template v-if="selectedId">
      <button class="cp-pill cp-charts__back" type="button" @click="close">
        <ArrowLeft :size="14" />{{ t("back") }}
      </button>
      <StateBlock v-if="detailFailure" kind="error" :title="t('loadFailed')" :message="describeError(host, detailFailure)" :retry-label="t('retry')" @retry="loadTracks(true)" />
      <template v-else>
        <DetailHeader
          :host="host"
          :title="selectedBoard?.title ?? t('tabCharts')"
          :cover-url="selectedBoard?.coverUrl"
          :subtitle="activeLabel"
          :meta="t('trackCount', { count: tracks.length })"
          :disabled="!tracks.length"
          @play="actions.playTracks(tracks, 0)"
          @shuffle="actions.playTracks(shuffled(tracks), 0)"
        />
        <TrackTable
          v-if="tracks.length"
          :host="host"
          :tracks="tracks"
          numbered
          :current-id="session.player.track.value?.id"
          :playing="session.player.isPlaying.value"
          :liked="session.library.liked.value"
          @play="index => actions.playTracks(tracks, index)"
          @like="actions.toggleLike"
          @enqueue="track => actions.enqueue([track])"
          @playlist="actions.openPicker"
        />
        <StateBlock v-else-if="detailLoading" kind="loading" :message="t('loading')" />
        <div class="cp-charts__foot">
          <button v-if="hasMore" class="cp-pill" type="button" :disabled="detailLoading" @click="loadTracks(false)">{{ t("loadMore") }}</button>
        </div>
      </template>
    </template>

    <template v-else>
      <div class="cp-page-head">
        <h1 class="cp-page-title">{{ t("tabCharts") }}</h1>
        <span class="cp-chip cp-chip--on">{{ activeLabel }}</span>
      </div>
      <StateBlock v-if="loading" kind="loading" :message="t('loading')" />
      <StateBlock v-else-if="failure" kind="error" :title="t('loadFailed')" :message="describeError(host, failure)" :retry-label="t('retry')" @retry="loadBoards" />
      <div v-else-if="boards.length" class="cp-grid">
        <MediaTile
          v-for="board in boards"
          :key="board.id"
          :title="board.title"
          :subtitle="activeLabel"
          :cover-url="board.coverUrl"
          @open="open(board.id)"
          @play="open(board.id)"
        />
      </div>
      <StateBlock v-else kind="empty" :title="t('chartsEmpty')" :message="t('chartsEmptyHint')" />
    </template>
  </div>
</template>

<style scoped>
.cp-charts__back {
  margin-bottom: var(--copper-space-4);
}

.cp-charts__foot {
  display: grid;
  place-items: center;
  padding: var(--copper-space-4) 0;
}
</style>
