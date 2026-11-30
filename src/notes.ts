import { ref } from "vue";
import type { AddonJson, StorageV1 } from "./sdk/hostSdkV1";

export const MAX_TITLE = 80;
export const MAX_BODY = 500;
export const MAX_NOTES = 16;
const KEY = "notes-v1";

export interface Note {
  id: string;
  title: string;
  body: string;
}

function isNote(value: AddonJson): value is Note & AddonJson {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    && typeof value.id === "string" && value.id.length > 0
    && typeof value.title === "string" && value.title.trim().length > 0 && value.title.length <= MAX_TITLE
    && typeof value.body === "string" && value.body.length <= MAX_BODY;
}

export async function loadNotes(storage: StorageV1): Promise<Note[]> {
  const value = await storage.get(KEY);
  if (value === null) return [];
  if (!Array.isArray(value) || value.length > MAX_NOTES || !value.every(isNote)
    || new Set(value.map(note => note.id)).size !== value.length) {
    // Never treat unrecognized saved data as an empty notebook and overwrite it.
    throw new Error("Invalid notes-v1 storage data");
  }
  return value.map(({ id, title, body }) => ({ id, title, body }));
}

export async function saveNotes(storage: StorageV1, notes: Note[]): Promise<void> {
  await storage.set(KEY, notes.map(({ id, title, body }) => ({ id, title, body })));
}

export function createNotebook(storage: StorageV1 | undefined) {
  const notes = ref<Note[]>([]);
  const status = ref<"unavailable" | "loading" | "ready" | "error">(storage ? "loading" : "unavailable");
  const saving = ref(false);
  let loading = false;

  async function load() {
    if (!storage || loading || status.value === "ready") return;
    loading = true;
    status.value = "loading";
    try {
      notes.value = await loadNotes(storage);
      status.value = "ready";
    } catch {
      status.value = "error";
    } finally {
      loading = false;
    }
  }

  async function replace(next: Note[]) {
    if (!storage || saving.value || status.value !== "ready") throw new Error("Notebook is not writable");
    saving.value = true;
    try {
      await saveNotes(storage, next);
      notes.value = next;
    } finally {
      saving.value = false;
    }
  }

  return { notes, status, saving, load, replace };
}

export type Notebook = ReturnType<typeof createNotebook>;
