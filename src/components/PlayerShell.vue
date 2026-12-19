<script setup lang="ts">
import { ref } from "vue";
import { useTrackActions } from "../composables/useTrackActions";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import type { Preferences } from "../preferences";
import type { NavIntent, TabId } from "../types/ui";
import { describeError } from "../utils/error";
import ChartsView from "../views/ChartsView.vue";
import HomeView from "../views/HomeView.vue";
import LibraryView from "../views/LibraryView.vue";
import NowPlayingView from "../views/NowPlayingView.vue";
import PlaylistsView from "../views/PlaylistsView.vue";
import SearchView from "../views/SearchView.vue";
import SettingsView from "../views/SettingsView.vue";
import PlayBar from "./PlayBar.vue";
import PlaylistPicker from "./PlaylistPicker.vue";
import StateBlock from "./StateBlock.vue";
import TabRail from "./TabRail.vue";

const props = defineProps<{
  host: CopperHostSdkV1;
  session: PlayerSession;
  preferences: Preferences;
}>();

const t = props.host.i18n.t;
const actions = useTrackActions(props.host, props.session);
const tab = ref<TabId>("home");
const intent = ref<NavIntent>();
let nonce = 0;

function navigate(next: Omit<NavIntent, "nonce">): void {
  nonce += 1;
  intent.value = { ...next, nonce };
  tab.value = next.tab;
}
</script>

<template>
  <div class="cp-root cp-shell" :class="{ 'cp-shell--compact': preferences.density.value === 'compact' }">
    <TabRail :host="host" :session="session" :active="tab" @select="tab = $event" />

    <div class="cp-main">
      <div class="cp-scroll">
        <StateBlock
          v-if="session.status.value === 'unavailable'"
          kind="error"
          :title="t('backendUnavailable')"
          :message="describeError(host, session.failure.value)"
          :retry-label="t('retry')"
          @retry="session.connect()"
        />
        <StateBlock v-else-if="session.status.value !== 'ready'" kind="loading" :message="t('connectingBackend')" />
        <template v-else>
          <HomeView v-if="tab === 'home'" :host="host" :session="session" @navigate="navigate" />
          <SearchView v-else-if="tab === 'search'" :host="host" :session="session" :intent="intent" />
          <ChartsView v-else-if="tab === 'charts'" :host="host" :session="session" :intent="intent" />
          <PlaylistsView v-else-if="tab === 'playlists'" :host="host" :session="session" :intent="intent" />
          <LibraryView v-else-if="tab === 'library'" :host="host" :session="session" />
          <NowPlayingView v-else-if="tab === 'playing'" :host="host" :session="session" />
          <SettingsView v-else :host="host" :session="session" />
        </template>
      </div>

      <PlayBar v-if="session.status.value === 'ready'" :host="host" :session="session" @open-queue="navigate({ tab: 'playing' })" />
    </div>

    <PlaylistPicker
      :host="host"
      :session="session"
      :open="actions.pickerOpen.value"
      @close="actions.closePicker()"
      @pick="playlistId => actions.addToPlaylist(playlistId)"
      @create="name => actions.createPlaylistWithTrack(name)"
    />
  </div>
</template>

<style scoped>
/* 两栏：左侧标签栏 + 右侧内容。壳本身无卡片、无描边。 */
.cp-shell {
  display: flex;
  height: 100%;
  min-height: 0;
  container-type: inline-size;
}

.cp-main {
  position: relative;
  flex: 1;
  min-width: 0;
  min-height: 0;
}

.cp-scroll {
  height: 100%;
  overflow-y: auto;
  scrollbar-width: thin;
}
</style>
