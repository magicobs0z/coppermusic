// 后端 60 个方法的类型化封装。方法名与参数形状以 player-rpc/src/dispatch.rs 为准，
// 这里只做「方法名 + 参数名 + 返回类型」的集中登记，不做任何业务判断。

import type { BackendClient } from "./backend";
import type {
  ArtistDetail,
  AuthPoll,
  AuthStatus,
  Board,
  CacheInfo,
  CacheKind,
  CoverResponse,
  Diagnostics,
  EndpointInfo,
  HelloResponse,
  HistoryEntry,
  HomeResponse,
  Lyrics,
  ModRegistration,
  ModStatus,
  OutputDeviceList,
  Page,
  PlaybackState,
  PlaylistBundle,
  PlaylistDetail,
  PlaylistSquare,
  PlaylistSummary,
  ProviderId,
  QrSession,
  Quality,
  RepeatMode,
  SearchPage,
  Settings,
  SettingsPatch,
  Track,
} from "./types";

/** 播放链接解析可能跨平台容灾，超时按验收文档放宽。 */
const PLAYBACK_TIMEOUT_MS = 30_000;
const QUERY_TIMEOUT_MS = 20_000;
const LOGIN_TIMEOUT_MS = 10_000;

interface StateEnvelope {
  state: PlaybackState;
}

export function createPlayerApi(client: BackendClient) {
  const call = client.call;
  return {
    // system
    hello: () => call<HelloResponse>("system.hello", {}, QUERY_TIMEOUT_MS),
    endpoint: () => call<EndpointInfo>("system.endpoint"),
    diagnostics: () => call<Diagnostics>("system.diagnostics"),
    modStatus: () => call<ModStatus>("system.modStatus"),
    modRegister: () => call<ModRegistration>("system.modRegister", {}, QUERY_TIMEOUT_MS),
    // auth
    authStatus: () => call<AuthStatus[]>("auth.status"),
    qrBegin: (provider: ProviderId) => call<QrSession>("auth.qr.begin", { provider }, LOGIN_TIMEOUT_MS),
    qrPoll: (provider: ProviderId, sessionId: string) =>
      call<AuthPoll>("auth.qr.poll", { provider, sessionId }, LOGIN_TIMEOUT_MS),
    qrCancel: (provider: ProviderId, sessionId: string) =>
      call<{ ok: true }>("auth.qr.cancel", { provider, sessionId }, LOGIN_TIMEOUT_MS),
    logout: (provider: ProviderId) => call<{ ok: true }>("auth.logout", { provider }, QUERY_TIMEOUT_MS),
    // catalog
    search: (query: string, provider: ProviderId, page = 1, limit = 30) =>
      call<SearchPage>("catalog.search", { query, provider, page, limit }, QUERY_TIMEOUT_MS),
    suggest: (query: string, provider: ProviderId) =>
      call<{ keywords: string[] }>("catalog.suggest", { query, provider }, QUERY_TIMEOUT_MS),
    hotKeywords: (provider: ProviderId) =>
      call<{ keywords: string[] }>("catalog.hotKeywords", { provider }, QUERY_TIMEOUT_MS),
    home: (provider: ProviderId) => call<HomeResponse>("catalog.home", { provider }, QUERY_TIMEOUT_MS),
    leaderboards: (provider: ProviderId) =>
      call<{ boards: Board[] }>("catalog.leaderboards", { provider }, QUERY_TIMEOUT_MS),
    leaderboard: (provider: ProviderId, boardId: string, page = 1, limit = 50) =>
      call<Page<Track>>("catalog.leaderboard", { provider, boardId, page, limit }, QUERY_TIMEOUT_MS),
    playlistSquare: (provider: ProviderId, sortId?: string, tagId?: string, page = 1, limit = 30) =>
      call<PlaylistSquare>("catalog.playlistSquare", { provider, sortId, tagId, page, limit }, QUERY_TIMEOUT_MS),
    playlist: (provider: ProviderId, playlistId: string, page = 1, limit = 50) =>
      call<PlaylistBundle>("catalog.playlist", { provider, playlistId, page, limit }, QUERY_TIMEOUT_MS),
    artist: (provider: ProviderId, artistId: string, page = 1, limit = 30) =>
      call<ArtistDetail>("catalog.artist", { provider, artistId, page, limit }, QUERY_TIMEOUT_MS),
    lyric: (provider: ProviderId, trackId: string) =>
      call<{ lyrics: Lyrics }>("catalog.lyric", { provider, trackId }, QUERY_TIMEOUT_MS),
    cover: (provider: ProviderId, trackId: string, px = 300) =>
      call<CoverResponse>("catalog.cover", { provider, trackId, px }, QUERY_TIMEOUT_MS),
    // playback
    play: (tracks: Track[], startIndex = 0, quality?: Quality) =>
      call<StateEnvelope>("playback.play", { tracks, startIndex, quality }, PLAYBACK_TIMEOUT_MS),
    playNow: (track: Track) => call<StateEnvelope>("playback.playNow", { track }, PLAYBACK_TIMEOUT_MS),
    pause: () => call<StateEnvelope>("playback.pause", {}, PLAYBACK_TIMEOUT_MS),
    resume: () => call<StateEnvelope>("playback.resume", {}, PLAYBACK_TIMEOUT_MS),
    toggle: () => call<StateEnvelope>("playback.toggle", {}, PLAYBACK_TIMEOUT_MS),
    next: () => call<StateEnvelope>("playback.next", {}, PLAYBACK_TIMEOUT_MS),
    previous: () => call<StateEnvelope>("playback.previous", {}, PLAYBACK_TIMEOUT_MS),
    seek: (positionMs: number) =>
      call<StateEnvelope>("playback.seek", { positionMs: Math.max(0, Math.round(positionMs)) }, PLAYBACK_TIMEOUT_MS),
    setVolume: (volume: number) =>
      call<StateEnvelope>("playback.setVolume", { volume: Math.min(1, Math.max(0, volume)) }, PLAYBACK_TIMEOUT_MS),
    setMode: (mode: { repeat?: RepeatMode; shuffle?: boolean }) =>
      call<StateEnvelope>("playback.setMode", mode, PLAYBACK_TIMEOUT_MS),
    setQuality: (quality: Quality) =>
      call<StateEnvelope>("playback.setQuality", { quality }, PLAYBACK_TIMEOUT_MS),
    state: () => call<StateEnvelope>("playback.state", {}, QUERY_TIMEOUT_MS),
    enqueue: (tracks: Track[], position?: number) =>
      call<StateEnvelope>("playback.enqueue", { tracks, position }, PLAYBACK_TIMEOUT_MS),
    remove: (index: number) => call<StateEnvelope>("playback.remove", { index }, PLAYBACK_TIMEOUT_MS),
    move: (from: number, to: number) =>
      call<StateEnvelope>("playback.move", { from, to }, PLAYBACK_TIMEOUT_MS),
    jump: (index: number) => call<StateEnvelope>("playback.jump", { index }, PLAYBACK_TIMEOUT_MS),
    clearQueue: () => call<StateEnvelope>("playback.clearQueue", {}, PLAYBACK_TIMEOUT_MS),
    outputDevices: () => call<OutputDeviceList>("playback.outputDevices", {}, QUERY_TIMEOUT_MS),
    setOutputDevice: (deviceId?: string) =>
      call<StateEnvelope>("playback.setOutputDevice", { deviceId }, PLAYBACK_TIMEOUT_MS),
    // library
    playlists: () => call<{ items: PlaylistSummary[] }>("library.playlists"),
    playlistCreate: (name: string) =>
      call<{ playlist: PlaylistDetail }>("library.playlist.create", { name }),
    playlistRename: (playlistId: string, name: string) =>
      call<{ playlist: PlaylistDetail }>("library.playlist.rename", { playlistId, name }),
    playlistDelete: (playlistId: string) =>
      call<{ ok: true }>("library.playlist.delete", { playlistId }),
    playlistTracks: (playlistId: string, page = 1, limit = 50) =>
      call<Page<Track>>("library.playlist.tracks", { playlistId, page, limit }),
    playlistAdd: (playlistId: string, tracks: Track[]) =>
      call<{ playlist: PlaylistDetail }>("library.playlist.add", { playlistId, tracks }),
    playlistRemove: (playlistId: string, trackIds: string[]) =>
      call<{ playlist: PlaylistDetail }>("library.playlist.remove", { playlistId, trackIds }),
    playlistReorder: (playlistId: string, from: number, to: number) =>
      call<{ playlist: PlaylistDetail }>("library.playlist.reorder", { playlistId, from, to }),
    favoritesList: (page = 1, limit = 50) =>
      call<Page<Track>>("library.favorites.list", { page, limit }),
    favoritesHas: (tracks: Track[]) =>
      call<{ liked: Record<string, boolean> }>("library.favorites.has", { tracks }),
    favoritesSet: (track: Track, liked: boolean) =>
      call<{ liked: boolean }>("library.favorites.set", { track, liked }),
    historyList: (page = 1, limit = 50) =>
      call<Page<HistoryEntry>>("library.history.list", { page, limit }),
    historyClear: () => call<{ ok: true }>("library.history.clear"),
    providerPlaylists: (provider: ProviderId) =>
      call<{ items: PlaylistSummary[] }>("library.providerPlaylists", { provider }, QUERY_TIMEOUT_MS),
    providerPlaylistAdd: (provider: ProviderId, playlistId: string, track: Track) =>
      call<{ added: boolean }>("library.providerPlaylist.add", { provider, playlistId, track }, QUERY_TIMEOUT_MS),
    providerLike: (provider: ProviderId, track: Track, liked: boolean) =>
      call<{ liked: boolean }>("library.providerLike", { provider, track, liked }, QUERY_TIMEOUT_MS),
    // settings / cache
    settingsGet: () => call<Settings>("settings.get"),
    settingsSet: (patch: SettingsPatch) => call<Settings>("settings.set", { patch }),
    cacheInfo: () => call<CacheInfo>("cache.info"),
    cacheClear: (kind: CacheKind) => call<{ freedBytes: number }>("cache.clear", { kind }),
  };
}

export type PlayerApi = ReturnType<typeof createPlayerApi>;
