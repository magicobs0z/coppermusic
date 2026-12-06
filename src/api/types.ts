// 后端线协议的数据形状。字段名与 player-domain / player-application 的 camelCase 序列化一一对应，
// 不在此处做「前端友好」改写，避免与后端漂移。

export type ProviderId = "wy" | "tx" | "kg" | "kw" | "mg";
export type Quality = "128k" | "320k" | "flac" | "flac24bit" | "hires";
export type RepeatMode = "off" | "all" | "one";
export type PlaybackStatus = "idle" | "loading" | "playing" | "paused" | "error";
export type AuthPollStatus = "pending" | "scanned" | "confirmed" | "expired" | "canceled";
export type LyricFormat = "lrc" | "yrc" | "krc" | "mrc";
export type HomeSectionKind = "tracks" | "playlists";
export type CacheKind = "audio" | "cover" | "all";

export interface ProviderCaps {
  search: boolean;
  charts: boolean;
  playlists: boolean;
  lyrics: boolean;
  artist: boolean;
  login: boolean;
  playback: boolean;
  like: boolean;
  playlistWrite: boolean;
}

export interface ProviderInfo {
  id: ProviderId;
  label: string;
  capabilities: ProviderCaps;
  qualities: Quality[];
}

export interface HelloFeatures {
  backend: boolean;
  websocket: boolean;
  localHttp: boolean;
  audioOutput: boolean;
  gameInject: boolean;
}

export interface HelloResponse {
  backendVersion: string;
  rpcVersion: number;
  platform: string;
  providers: ProviderInfo[];
  features: HelloFeatures;
}

export interface EndpointInfo {
  wsUrl: string;
  token: string;
  expiresAtEpochMs: number;
}

export interface Diagnostics {
  dataDir: string;
  dbVersion: number;
  cacheBytes: number;
  uptimeMs: number;
}

export interface ModStatus {
  supported: boolean;
  registered: boolean;
  modVersion?: string;
  platform?: string;
  lastError?: string;
}

export interface ModRegistration {
  registered: boolean;
  target?: string;
}

export interface Account {
  nickname: string;
  avatarUrl?: string;
  vip: boolean;
}

export interface AuthStatus {
  provider: ProviderId;
  loggedIn: boolean;
  account?: Account;
}

export interface QrSession {
  provider: ProviderId;
  sessionId: string;
  qrDataUrl: string;
  expiresAtEpochMs: number;
}

export interface AuthPoll {
  status: AuthPollStatus;
  account?: Account;
}

export interface ArtistRef {
  id: string;
  name: string;
}

export interface AlbumRef {
  id: string;
  name: string;
}

export interface Track {
  id: string;
  provider: ProviderId;
  nativeId: string;
  title: string;
  artists: ArtistRef[];
  album?: AlbumRef;
  durationMs: number;
  coverUrl?: string;
  vip: boolean;
  playable: boolean;
  qualityTags: Quality[];
  extra?: Record<string, string>;
}

export interface Page<T> {
  items: T[];
  page: number;
  limit: number;
  hasMore: boolean;
  total?: number;
}

export interface ProviderHits {
  count: number;
  hasMore: boolean;
  error?: string;
}

export interface SearchPage extends Page<Track> {
  byProvider?: Record<string, ProviderHits>;
}

export interface Board {
  id: string;
  title: string;
  coverUrl?: string;
}

export interface PlaylistSummary {
  id: string;
  provider?: ProviderId;
  name: string;
  coverUrl: string;
  trackCount: number;
  creator?: string;
}

export interface PlaylistDetail extends PlaylistSummary {
  description: string;
  tags: string[];
}

export interface PlaylistBundle {
  playlist: PlaylistDetail;
  tracks: Page<Track>;
}

export interface IdName {
  id: string;
  name: string;
}

export interface PlaylistSquare {
  sorts: IdName[];
  tags: IdName[];
  items: PlaylistSummary[];
  hasMore: boolean;
}

export interface Artist {
  id: string;
  name: string;
  avatarUrl?: string;
  bio?: string;
}

export interface AlbumSummary {
  id: string;
  name: string;
  coverUrl: string;
  trackCount: number;
}

export interface ArtistDetail {
  artist: Artist;
  hotSongs: Track[];
  albums: AlbumSummary[];
}

export interface HomeSection {
  id: string;
  title: string;
  kind: HomeSectionKind;
  items: Array<Track | PlaylistSummary>;
}

export interface HomeResponse {
  sections: HomeSection[];
}

export interface LyricWord {
  startMs: number;
  endMs: number;
  text: string;
}

export interface LyricLine {
  startMs: number;
  endMs: number;
  text: string;
  translation?: string;
  words?: LyricWord[];
}

export interface Lyrics {
  format: LyricFormat;
  lines: LyricLine[];
  translation?: LyricLine[];
}

export interface CoverResponse {
  url: string;
  dataUrl?: string;
}

export interface ResolverInfo {
  provider: ProviderId;
  fallback: boolean;
}

export interface PlaybackError {
  code: string;
  message: string;
  retryable: boolean;
  details?: unknown;
}

export interface PlaybackState {
  sessionId: string;
  track?: Track;
  queue: Track[];
  index: number;
  status: PlaybackStatus;
  positionMs: number;
  sampledAtEpochMs: number;
  rate: number;
  volume: number;
  repeat: RepeatMode;
  shuffle: boolean;
  quality: Quality;
  resolvedQuality?: Quality;
  resolver?: ResolverInfo;
  canSeek: boolean;
  error?: PlaybackError;
}

export interface OutputDevice {
  id: string;
  name: string;
  isDefault: boolean;
}

export interface OutputDeviceList {
  devices: OutputDevice[];
  currentId?: string;
}

export interface HistoryEntry {
  track: Track;
  playedAtEpochMs: number;
}

export interface Settings {
  defaultQuality: Quality;
  cacheLimitBytes: number;
  enabledProviders: ProviderId[];
  volume: number;
  repeat: RepeatMode;
  shuffle: boolean;
  outputDeviceId?: string;
  autoPlay: boolean;
}

export interface SettingsPatch {
  defaultQuality?: Quality;
  cacheLimitBytes?: number;
  enabledProviders?: ProviderId[];
  volume?: number;
  repeat?: RepeatMode;
  shuffle?: boolean;
  outputDeviceId?: string;
  autoPlay?: boolean;
}

export interface CacheInfo {
  audioBytes: number;
  audioCount: number;
  coverBytes: number;
  coverCount: number;
  limitBytes: number;
}

export function isTrack(item: Track | PlaylistSummary): item is Track {
  return typeof (item as Track).nativeId === "string";
}

export function artistNames(track: Track): string {
  return track.artists.map(artist => artist.name).filter(Boolean).join(" / ");
}
