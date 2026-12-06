<script setup lang="ts">
import { ListMusic, Plus, X } from "@lucide/vue";
import { ref } from "vue";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";

const props = defineProps<{
  host: CopperHostSdkV1;
  session: PlayerSession;
  open: boolean;
}>();

const emit = defineEmits<{ close: []; pick: [playlistId: string]; create: [name: string] }>();

const t = props.host.i18n.t;
const draft = ref("");

function submit(): void {
  const name = draft.value.trim();
  if (!name) return;
  emit("create", name);
  draft.value = "";
}
</script>

<template>
  <div v-if="open" class="cp-dialog-backdrop" @click.self="emit('close')">
    <div class="cp-dialog cp-popover" role="dialog" :aria-label="t('addToPlaylist')">
      <header class="cp-picker__head">
        <h2 class="cp-dialog__title">{{ t("addToPlaylist") }}</h2>
        <button class="cp-circle" type="button" :aria-label="t('close')" @click="emit('close')">
          <X :size="16" />
        </button>
      </header>
      <form class="cp-picker__create" @submit.prevent="submit">
        <label class="cp-field">
          <Plus :size="15" aria-hidden="true" />
          <input v-model="draft" :placeholder="t('newPlaylistName')" maxlength="60" />
        </label>
        <button class="cp-pill" type="submit" :disabled="!draft.trim()">{{ t("create") }}</button>
      </form>
      <div class="cp-dialog__list">
        <button
          v-for="playlist in session.library.playlists.value"
          :key="playlist.id"
          class="cp-dialog__item"
          type="button"
          @click="emit('pick', playlist.id)"
        >
          <ListMusic :size="16" aria-hidden="true" />
          <span class="cp-ellipsis">{{ playlist.name }}</span>
          <span class="cp-muted">{{ playlist.trackCount }}</span>
        </button>
        <p v-if="!session.library.playlists.value.length" class="cp-muted cp-picker__empty">
          {{ t("noLocalPlaylists") }}
        </p>
      </div>
    </div>
  </div>
</template>

<style scoped>
.cp-picker__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--copper-space-2);
}

.cp-picker__create {
  display: flex;
  align-items: center;
  gap: var(--copper-space-2);
}

.cp-picker__create .cp-field {
  flex: 1;
  min-width: 0;
}

.cp-picker__empty {
  margin: 0;
  padding: var(--copper-space-3);
  text-align: center;
}

.cp-dialog__item span:last-child {
  margin-left: auto;
  font-size: var(--copper-font-size-sm);
}
</style>
