// 本地库：模块自己的 SQLite（本地歌单、红心、历史）。与平台账号无关，跨音源共享。

import { ref } from "vue";
import type { PlayerApi } from "../api/playerApi";
import type { HistoryEntry, PlaylistDetail, PlaylistSummary, Track } from "../api/types";

export type LibraryReporter = (error: unknown) => void;

export function createLibrary(api: PlayerApi, report: LibraryReporter) {
  const playlists = ref<PlaylistSummary[]>([]);
  const favorites = ref<Track[]>([]);
  const favoritesHasMore = ref(false);
  const history = ref<HistoryEntry[]>([]);
  const historyHasMore = ref(false);
  const liked = ref<Record<string, boolean>>({});
  const loading = ref(false);

  async function guard<T>(action: () => Promise<T>): Promise<T | undefined> {
    loading.value = true;
    try {
      return await action();
    } catch (error) {
      report(error);
      return undefined;
    } finally {
      loading.value = false;
    }
  }

  async function loadPlaylists(): Promise<void> {
    const result = await guard(() => api.playlists());
    if (result) playlists.value = result.items;
  }

  async function loadFavorites(page = 1): Promise<void> {
    const result = await guard(() => api.favoritesList(page));
    if (!result) return;
    favorites.value = page === 1 ? result.items : [...favorites.value, ...result.items];
    favoritesHasMore.value = result.hasMore;
    const next = { ...liked.value };
    for (const track of result.items) next[track.id] = true;
    liked.value = next;
  }

  async function loadHistory(page = 1): Promise<void> {
    const result = await guard(() => api.historyList(page));
    if (!result) return;
    history.value = page === 1 ? result.items : [...history.value, ...result.items];
    historyHasMore.value = result.hasMore;
  }

  /** 批量同步一批曲目的红心状态（列表渲染前调用，避免逐行请求）。 */
  async function syncLiked(tracks: Track[]): Promise<void> {
    if (tracks.length === 0) return;
    try {
      const result = await api.favoritesHas(tracks);
      liked.value = { ...liked.value, ...result.liked };
    } catch (error) {
      report(error);
    }
  }

  async function toggleFavorite(track: Track): Promise<void> {
    const next = !liked.value[track.id];
    liked.value = { ...liked.value, [track.id]: next };
    try {
      const result = await api.favoritesSet(track, next);
      liked.value = { ...liked.value, [track.id]: result.liked };
      if (result.liked) {
        if (!favorites.value.some(item => item.id === track.id)) favorites.value = [track, ...favorites.value];
      } else {
        favorites.value = favorites.value.filter(item => item.id !== track.id);
      }
    } catch (error) {
      liked.value = { ...liked.value, [track.id]: !next };
      report(error);
    }
  }

  async function createPlaylist(name: string): Promise<PlaylistDetail | undefined> {
    const result = await guard(() => api.playlistCreate(name));
    if (result) await loadPlaylists();
    return result?.playlist;
  }

  async function renamePlaylist(playlistId: string, name: string): Promise<void> {
    const result = await guard(() => api.playlistRename(playlistId, name));
    if (result) await loadPlaylists();
  }

  async function deletePlaylist(playlistId: string): Promise<void> {
    const result = await guard(() => api.playlistDelete(playlistId));
    if (result) playlists.value = playlists.value.filter(item => item.id !== playlistId);
  }

  async function addToPlaylist(playlistId: string, tracks: Track[]): Promise<void> {
    const result = await guard(() => api.playlistAdd(playlistId, tracks));
    if (result) await loadPlaylists();
  }

  async function removeFromPlaylist(playlistId: string, trackIds: string[]): Promise<void> {
    const result = await guard(() => api.playlistRemove(playlistId, trackIds));
    if (result) await loadPlaylists();
  }

  async function clearHistory(): Promise<void> {
    const result = await guard(() => api.historyClear());
    if (result) {
      history.value = [];
      historyHasMore.value = false;
    }
  }

  return {
    playlists,
    favorites,
    favoritesHasMore,
    history,
    historyHasMore,
    liked,
    loading,
    loadPlaylists,
    loadFavorites,
    loadHistory,
    syncLiked,
    toggleFavorite,
    createPlaylist,
    renamePlaylist,
    deletePlaylist,
    addToPlaylist,
    removeFromPlaylist,
    clearHistory,
  };
}

export type LibraryStore = ReturnType<typeof createLibrary>;
