<script setup lang="ts">
import { Layers3, NotebookPen, Pencil, RefreshCw, Trash2 } from "@lucide/vue";
import { computed, nextTick, onMounted, ref } from "vue";
import { MAX_BODY, MAX_NOTES, MAX_TITLE, type Notebook, type Note } from "./notes";
import type { CopperHostSdkV1, LauncherInstanceV1 } from "./sdk/hostSdkV1";

const { host, notebook } = defineProps<{ host: CopperHostSdkV1; notebook: Notebook }>();
const { notes, status: notesStatus, saving, load: refreshNotes, replace } = notebook;
const t = host.i18n.t;
const launcher = host.getCapability("launcher", 1);
const instances = ref<LauncherInstanceV1[]>([]);
const instancesStatus = ref<"loading" | "ready" | "error">("loading");
const refreshing = ref(false);
const shown = ref(30);
const visibleInstances = computed(() => instances.value.slice(0, shown.value));
const instanceError = ref(false);
const editing = ref<string | null>(null);
const deleting = ref<Note | null>(null);
const title = ref("");
const body = ref("");
const feedback = ref<"saved" | "deleted" | "notesSaveError" | "titleRequired">();
const atLimit = computed(() => notes.value.length >= MAX_NOTES && editing.value === null);
const titleInput = ref<HTMLInputElement>();

onMounted(() => {
  void refreshInstances();
  void refreshNotes();
});

async function refreshInstances() {
  if (!launcher || refreshing.value) return;
  refreshing.value = true;
  instanceError.value = false;
  if (instancesStatus.value === "error") instancesStatus.value = "loading";
  try {
    instances.value = await launcher.listInstances();
    instancesStatus.value = "ready";
  } catch {
    if (instancesStatus.value !== "ready") instancesStatus.value = "error";
    instanceError.value = true;
  } finally {
    refreshing.value = false;
  }
}

function clearDraft() {
  editing.value = null;
  title.value = "";
  body.value = "";
  feedback.value = undefined;
}

async function edit(note: Note) {
  editing.value = note.id;
  title.value = note.title;
  body.value = note.body;
  feedback.value = undefined;
  await nextTick();
  titleInput.value?.focus();
}

async function save() {
  if (notesStatus.value !== "ready" || saving.value || atLimit.value) return;
  const trimmed = title.value.trim();
  if (!trimmed) {
    feedback.value = "titleRequired";
    titleInput.value?.focus();
    return;
  }
  const id = editing.value;
  if (id !== null && !notes.value.some(note => note.id === id)) return;
  const next = id === null
    ? [{ id: Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, "0")).join(""), title: trimmed, body: body.value }, ...notes.value]
    : notes.value.map(note => note.id === id ? { id, title: trimmed, body: body.value } : note);
  try {
    await replace(next);
    clearDraft();
    feedback.value = "saved";
  } catch {
    feedback.value = "notesSaveError";
  }
}

async function confirmDelete() {
  if (notesStatus.value !== "ready" || saving.value || deleting.value === null) return;
  const id = deleting.value.id;
  feedback.value = undefined;
  try {
    await replace(notes.value.filter(note => note.id !== id));
    deleting.value = null;
    if (editing.value === id) clearDraft();
    feedback.value = "deleted";
  } catch {
    // Keep the confirmation controls visible so the user can retry the failed write.
    feedback.value = "notesSaveError";
  }
}
</script>

<template>
  <main class="demo-workspace">
    <Teleport :to="host.ui.titlebarTarget">
      <button class="demo-button" type="button" :disabled="!launcher || refreshing" @click="refreshInstances">
        <RefreshCw aria-hidden="true" :size="16" />{{ t('refresh') }}
      </button>
    </Teleport>

    <header class="demo-page-header">
      <h1>{{ t('title') }}</h1>
      <p>{{ t('subtitle') }}</p>
    </header>

    <div class="demo-grid">
      <section class="demo-panel" aria-labelledby="demo-instances-title" :aria-busy="refreshing">
        <header class="demo-section-header">
          <Layers3 aria-hidden="true" :size="20" />
          <div><h2 id="demo-instances-title">{{ t('instancesTitle') }}</h2><p>{{ t('instancesHint') }}</p></div>
        </header>
        <p v-if="!launcher">{{ t('instancesUnavailable') }}</p>
        <p v-else-if="instancesStatus === 'loading'" role="status">{{ t('loading') }}</p>
        <template v-else>
          <div v-if="instanceError" class="demo-retry">
            <p role="alert">{{ t('instancesError') }}</p>
            <button class="demo-button" type="button" :disabled="refreshing" @click="refreshInstances">{{ t('retry') }}</button>
          </div>
          <template v-if="instancesStatus === 'ready'">
            <p v-if="instances.length === 0">{{ t('instancesEmpty') }}</p>
            <ul v-else class="demo-list">
              <li v-for="(instance, index) in visibleInstances" :key="index" class="demo-row">
                <div class="demo-row-text">
                  <strong>{{ instance.name }}</strong>
                  <p>{{ instance.gameVersion }}<template v-if="instance.versionType"> · {{ instance.versionType }}</template></p>
                </div>
                <span class="demo-platform">{{ t(instance.isAndroid ? 'instanceAndroid' : 'instanceDesktop') }}</span>
              </li>
            </ul>
            <button v-if="shown < instances.length" class="demo-button" type="button" @click="shown += 30">{{ t('showMore') }}</button>
          </template>
        </template>
      </section>

      <section class="demo-panel" aria-labelledby="demo-notes-title" :aria-busy="notesStatus === 'loading' || saving">
        <header class="demo-section-header">
          <NotebookPen aria-hidden="true" :size="20" />
          <div><h2 id="demo-notes-title">{{ t('notesTitle') }}</h2><p>{{ t('notesHint') }}</p></div>
        </header>
        <p v-if="notesStatus === 'unavailable'">{{ t('notesUnavailable') }}</p>
        <p v-else-if="notesStatus === 'loading'" role="status">{{ t('loading') }}</p>
        <div v-else-if="notesStatus === 'error'" class="demo-retry">
          <p role="alert">{{ t('notesLoadError') }}</p>
          <button class="demo-button" type="button" @click="refreshNotes">{{ t('retry') }}</button>
        </div>
        <template v-else>
          <p v-if="atLimit" role="status">{{ t('notesLimit', { limit: MAX_NOTES }) }}</p>
          <form v-else class="demo-form" @submit.prevent="save">
            <label for="demo-note-title">{{ t('titleLabel') }}</label>
            <input id="demo-note-title" ref="titleInput" v-model="title" :maxlength="MAX_TITLE" :disabled="saving" />
            <label for="demo-note-body">{{ t('bodyLabel') }}</label>
            <textarea id="demo-note-body" v-model="body" :maxlength="MAX_BODY" :disabled="saving" rows="3" />
            <div class="demo-actions">
              <button class="demo-button demo-button--primary" type="submit" :disabled="saving">{{ t(saving && !deleting ? 'saving' : 'save') }}</button>
              <button v-if="editing !== null" class="demo-button" type="button" :disabled="saving" @click="clearDraft">{{ t('cancel') }}</button>
            </div>
          </form>
          <p class="demo-feedback" role="status" :class="{ 'demo-feedback--error': feedback === 'notesSaveError' || feedback === 'titleRequired' }">{{ feedback ? t(feedback) : '' }}</p>
          <p v-if="notes.length === 0">{{ t('notesEmpty') }}</p>
          <ul v-else class="demo-list">
            <li v-for="note in notes" :key="note.id" class="demo-row demo-row--note">
              <template v-if="deleting?.id === note.id">
                <p>{{ t('confirmDelete', { title: note.title }) }}</p>
                <div class="demo-actions">
                  <button class="demo-button" type="button" :disabled="saving" @click="confirmDelete">{{ t(saving ? 'saving' : 'remove') }}</button>
                  <button class="demo-button" type="button" :disabled="saving" @click="deleting = null">{{ t('cancel') }}</button>
                </div>
              </template>
              <template v-else>
                <div class="demo-row-text"><strong>{{ note.title }}</strong><p v-if="note.body">{{ note.body }}</p></div>
                <div class="demo-actions">
                  <button class="demo-button" type="button" :disabled="saving || deleting !== null" @click="edit(note)"><Pencil aria-hidden="true" :size="14" />{{ t('edit') }}</button>
                  <button class="demo-button" type="button" :disabled="saving || deleting !== null" @click="deleting = note"><Trash2 aria-hidden="true" :size="14" />{{ t('remove') }}</button>
                </div>
              </template>
            </li>
          </ul>
        </template>
      </section>
    </div>
  </main>
</template>
