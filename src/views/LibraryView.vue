<script setup lang="ts">
import { ArrowLeft, Pencil, Plus, Trash2 } from "@lucide/vue";
import { computed, onMounted, ref } from "vue";
import type { Track } from "../api/types";
import DetailHeader from "../components/DetailHeader.vue";
import MediaTile from "../components/MediaTile.vue";
import StateBlock from "../components/StateBlock.vue";
import TrackTable from "../components/TrackTable.vue";
import { useTrackActions } from "../composables/useTrackActions";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import { describeError } from "../utils/error";
import { shuffled } from "../utils/list";

type Section = "favorites" | "history" | "playlists";

const props = defineProps<{ host: CopperHostSdkV1; session: PlayerSession }>();

const t = props.host.i18n.t;
const actions = useTrackActions(props.host, props.session);
const library = props.session.library;

const section = ref<Section>("favorites");
const loading = ref(false);
const failure = ref<unknown>();
const selectedId = ref("");
const playlistTracks = ref<Track[]>([]);
const playlistPage = ref(0);
const playlistHasMore = ref(false);
const playlistLoading = ref(false);
const draftName = ref("");
const renaming = ref(false);
const renameDraft = ref("");

const selectedPlaylist = computed(() => library.playlists.value.find(item => item.id === selectedId.value));
const historyTracks = computed(() => library.history.value.map(entry => entry.track));

async function loadSection(target: Section): Promise<void> {
  section.value = target;
  selectedId.value = "";
  playlistTracks.value = [];
  renaming.value = false;
  failure.value = undefined;
  loading.value = true;
  try {
    if (target === "favorites") await library.loadFavorites();
    else if (target === "history") await library.loadHistory();
    else await library.loadPlaylists();
  } catch (error) {
    failure.value = error;
  } finally {
    loading.value = false;
  }
}

async function openPlaylist(playlistId: string): Promise<void> {
  selectedId.value = playlistId;
  playlistTracks.value = [];
  playlistPage.value = 0;
  playlistHasMore.value = false;
  renaming.value = false;
  await loadPlaylistTracks(true);
}

async function loadPlaylistTracks(reset: boolean): Promise<void> {
  if (!selectedId.value) return;
  if (!reset && (playlistLoading.value || !playlistHasMore.value)) return;
  playlistLoading.value = true;
  try {
    const result = await props.session.api.playlistTracks(selectedId.value, playlistPage.value + 1, 50);
    playlistTracks.value = reset ? result.items : [...playlistTracks.value, ...result.items];
    playlistPage.value += 1;
    playlistHasMore.value = result.hasMore;
  } catch (error) {
    failure.value = error;
  } finally {
    playlistLoading.value = false;
  }
}

async function createPlaylist(): Promise<void> {
  const name = draftName.value.trim();
  if (!name) return;
  draftName.value = "";
  await library.createPlaylist(name);
}

async function submitRename(): Promise<void> {
  const name = renameDraft.value.trim();
  if (!name || !selectedId.value) return;
  await library.renamePlaylist(selectedId.value, name);
  renaming.value = false;
}

function startRename(): void {
  renameDraft.value = selectedPlaylist.value?.name ?? "";
  renaming.value = true;
}

async function removePlaylist(): Promise<void> {
  if (!selectedId.value) return;
  await library.deletePlaylist(selectedId.value);
  selectedId.value = "";
  playlistTracks.value = [];
}

async function removeTrack(index: number): Promise<void> {
  const track = playlistTracks.value[index];
  if (!track || !selectedId.value) return;
  await library.removeFromPlaylist(selectedId.value, [track.id]);
  playlistTracks.value = playlistTracks.value.filter((_, position) => position !== index);
}

onMounted(() => { void loadSection("favorites"); });
</script>

<template>
  <div class="cp-page">
    <template v-if="selectedId && selectedPlaylist">
      <button class="cp-pill cp-library__back" type="button" @click="selectedId = ''">
        <ArrowLeft :size="14" />{{ t("back") }}
      </button>
      <DetailHeader
        :host="host"
        :title="selectedPlaylist.name"
        :cover-url="selectedPlaylist.coverUrl"
        :meta="t('trackCount', { count: playlistTracks.length })"
        :disabled="!playlistTracks.length"
        @play="actions.playTracks(playlistTracks, 0)"
        @shuffle="actions.playTracks(shuffled(playlistTracks), 0)"
      >
        <template #actions>
          <button class="cp-pill" type="button" @click="startRename"><Pencil :size="14" />{{ t("rename") }}</button>
          <button class="cp-pill" type="button" @click="removePlaylist"><Trash2 :size="14" />{{ t("delete") }}</button>
        </template>
      </DetailHeader>
      <form v-if="renaming" class="cp-library__rename" @submit.prevent="submitRename">
        <label class="cp-field">
          <Pencil :size="14" aria-hidden="true" />
          <input v-model="renameDraft" :placeholder="t('newPlaylistName')" maxlength="60" />
        </label>
        <button class="cp-pill cp-pill--primary" type="submit" :disabled="!renameDraft.trim()">{{ t("save") }}</button>
        <button class="cp-pill" type="button" @click="renaming = false">{{ t("cancel") }}</button>
      </form>
      <TrackTable
        v-if="playlistTracks.length"
        :host="host"
        :tracks="playlistTracks"
        removable
        :show-album="false"
        :current-id="session.player.track.value?.id"
        :playing="session.player.isPlaying.value"
        :liked="library.liked.value"
        @play="index => actions.playTracks(playlistTracks, index)"
        @like="actions.toggleLike"
        @enqueue="track => actions.enqueue([track])"
        @playlist="actions.openPicker"
        @remove="removeTrack"
      />
      <StateBlock v-else-if="playlistLoading" kind="loading" :message="t('loading')" />
      <StateBlock v-else kind="empty" :title="t('playlistEmpty')" :message="t('playlistEmptyHint')" />
      <div class="cp-library__foot">
        <button v-if="playlistHasMore" class="cp-pill" type="button" :disabled="playlistLoading" @click="loadPlaylistTracks(false)">{{ t("loadMore") }}</button>
      </div>
    </template>

    <template v-else>
      <div class="cp-page-head">
        <h1 class="cp-page-title">{{ t("tabLibrary") }}</h1>
        <div class="cp-library__tabs">
          <button class="cp-chip" :class="{ 'cp-chip--on': section === 'favorites' }" type="button" @click="loadSection('favorites')">
            {{ t("favorites") }}
          </button>
          <button class="cp-chip" :class="{ 'cp-chip--on': section === 'history' }" type="button" @click="loadSection('history')">
            {{ t("history") }}
          </button>
          <button class="cp-chip" :class="{ 'cp-chip--on': section === 'playlists' }" type="button" @click="loadSection('playlists')">
            {{ t("localPlaylists") }}
          </button>
        </div>
      </div>

      <StateBlock v-if="failure" kind="error" :title="t('loadFailed')" :message="describeError(host, failure)" :retry-label="t('retry')" @retry="loadSection(section)" />

      <template v-else-if="section === 'favorites'">
        <TrackTable
          v-if="library.favorites.value.length"
          :host="host"
          :tracks="library.favorites.value"
          :current-id="session.player.track.value?.id"
          :playing="session.player.isPlaying.value"
          :liked="library.liked.value"
          @play="index => actions.playTracks(library.favorites.value, index)"
          @like="actions.toggleLike"
          @enqueue="track => actions.enqueue([track])"
          @playlist="actions.openPicker"
        />
        <StateBlock v-else-if="loading" kind="loading" :message="t('loading')" />
        <StateBlock v-else kind="empty" :title="t('favoritesEmpty')" :message="t('favoritesEmptyHint')" />
        <div class="cp-library__foot">
          <button v-if="library.favoritesHasMore.value" class="cp-pill" type="button" :disabled="loading" @click="library.loadFavorites(Math.ceil(library.favorites.value.length / 50) + 1)">
            {{ t("loadMore") }}
          </button>
        </div>
      </template>

      <template v-else-if="section === 'history'">
        <div class="cp-library__bar">
          <span class="cp-muted">{{ t("historyCount", { count: historyTracks.length }) }}</span>
          <button class="cp-pill" type="button" :disabled="!historyTracks.length" @click="library.clearHistory()">{{ t("clearHistory") }}</button>
        </div>
        <TrackTable
          v-if="historyTracks.length"
          :host="host"
          :tracks="historyTracks"
          :current-id="session.player.track.value?.id"
          :playing="session.player.isPlaying.value"
          :liked="library.liked.value"
          @play="index => actions.playTracks(historyTracks, index)"
          @like="actions.toggleLike"
          @enqueue="track => actions.enqueue([track])"
          @playlist="actions.openPicker"
        />
        <StateBlock v-else-if="loading" kind="loading" :message="t('loading')" />
        <StateBlock v-else kind="empty" :title="t('historyEmpty')" :message="t('historyEmptyHint')" />
        <div class="cp-library__foot">
          <button v-if="library.historyHasMore.value" class="cp-pill" type="button" :disabled="loading" @click="library.loadHistory(Math.ceil(historyTracks.length / 50) + 1)">
            {{ t("loadMore") }}
          </button>
        </div>
      </template>

      <template v-else>
        <form class="cp-library__create" @submit.prevent="createPlaylist">
          <label class="cp-field">
            <Plus :size="15" aria-hidden="true" />
            <input v-model="draftName" :placeholder="t('newPlaylistName')" maxlength="60" />
          </label>
          <button class="cp-pill cp-pill--primary" type="submit" :disabled="!draftName.trim()">{{ t("create") }}</button>
        </form>
        <div v-if="library.playlists.value.length" class="cp-grid">
          <MediaTile
            v-for="playlist in library.playlists.value"
            :key="playlist.id"
            :title="playlist.name"
            :subtitle="t('trackCount', { count: playlist.trackCount })"
            :cover-url="playlist.coverUrl"
            @open="openPlaylist(playlist.id)"
            @play="openPlaylist(playlist.id)"
          />
        </div>
        <StateBlock v-else-if="loading" kind="loading" :message="t('loading')" />
        <StateBlock v-else kind="empty" :title="t('noLocalPlaylists')" :message="t('noLocalPlaylistsHint')" />
      </template>
    </template>
  </div>
</template>

<style scoped>
.cp-library__back {
  margin-bottom: var(--copper-space-4);
}

.cp-library__tabs {
  display: flex;
  gap: var(--copper-space-2);
}

.cp-library__bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--copper-space-3);
  margin-bottom: var(--copper-space-2);
}

.cp-library__create,
.cp-library__rename {
  display: flex;
  align-items: center;
  gap: var(--copper-space-2);
  max-width: 480px;
  margin-bottom: var(--copper-space-4);
}

.cp-library__create .cp-field,
.cp-library__rename .cp-field {
  flex: 1;
  min-width: 0;
}

.cp-library__foot {
  display: grid;
  place-items: center;
  padding: var(--copper-space-4) 0;
}
</style>
