// 播放状态：后端是唯一真相源，这里只做快照镜像、位置插值与指令转发。
//
// - 轮询：页面可见 1 秒、隐藏 5 秒（验收文档 §4.2），不按帧发请求。
// - 位置：`positionMs + (now - sampledAtEpochMs) * rate`，由本地时钟插值。
// - 指令：全部走 `playback.*`，返回的 state 直接覆盖快照；失败交给 report 统一反馈。

import { computed, ref, shallowRef } from "vue";
import type { PlayerApi } from "../api/playerApi";
import type { Lyrics, PlaybackState, Quality, RepeatMode, Track } from "../api/types";

const VISIBLE_POLL_MS = 1000;
const HIDDEN_POLL_MS = 5000;
const CLOCK_TICK_MS = 200;
const VOLUME_DEBOUNCE_MS = 250;

function idleState(): PlaybackState {
  return {
    sessionId: "",
    queue: [],
    index: 0,
    status: "idle",
    positionMs: 0,
    sampledAtEpochMs: Date.now(),
    rate: 0,
    volume: 1,
    repeat: "off",
    shuffle: false,
    quality: "320k",
    canSeek: false,
  };
}

export type PlayerReporter = (error: unknown) => void;

export function createPlayer(api: PlayerApi, report: PlayerReporter) {
  const state = shallowRef<PlaybackState>(idleState());
  const now = ref(Date.now());
  const lyrics = shallowRef<Lyrics>();
  const lyricsTrackId = ref<string>();
  const pending = ref(0);
  const volumeDraft = ref<number>();
  const pollError = ref<unknown>();

  let started = false;
  let polling = false;
  let pollTimer: ReturnType<typeof setTimeout> | undefined;
  let clockTimer: ReturnType<typeof setInterval> | undefined;
  let volumeTimer: ReturnType<typeof setTimeout> | undefined;

  const track = computed(() => state.value.track);
  const queue = computed(() => state.value.queue);
  const status = computed(() => state.value.status);
  const isPlaying = computed(() => status.value === "playing");
  const isBusy = computed(() => pending.value > 0 || status.value === "loading");
  const durationMs = computed(() => track.value?.durationMs ?? 0);
  const volume = computed(() => volumeDraft.value ?? state.value.volume);
  const positionMs = computed(() => {
    const snapshot = state.value;
    const base = snapshot.positionMs;
    if (snapshot.rate <= 0) return durationMs.value > 0 ? Math.min(base, durationMs.value) : base;
    const elapsed = Math.max(0, now.value - snapshot.sampledAtEpochMs) * snapshot.rate;
    const total = base + elapsed;
    return durationMs.value > 0 ? Math.min(total, durationMs.value) : total;
  });
  const progress = computed(() => (durationMs.value > 0 ? positionMs.value / durationMs.value : 0));
  const playbackError = computed(() => state.value.error);

  async function loadLyrics(target: Track): Promise<void> {
    try {
      const result = await api.lyric(target.provider, target.id);
      if (lyricsTrackId.value === target.id) lyrics.value = result.lyrics;
    } catch {
      // 歌词失败只影响歌词区，不影响播放；保持空态而不是伪造内容。
      if (lyricsTrackId.value === target.id) lyrics.value = undefined;
    }
  }

  function apply(next: PlaybackState): void {
    state.value = next;
    const id = next.track?.id;
    if (id !== lyricsTrackId.value) {
      lyricsTrackId.value = id;
      lyrics.value = undefined;
      if (next.track) void loadLyrics(next.track);
    }
  }

  async function command(action: () => Promise<{ state: PlaybackState }>): Promise<boolean> {
    pending.value += 1;
    try {
      const result = await action();
      apply(result.state);
      return true;
    } catch (error) {
      report(error);
      return false;
    } finally {
      pending.value -= 1;
    }
  }

  async function poll(): Promise<void> {
    if (polling) return;
    polling = true;
    try {
      const result = await api.state();
      apply(result.state);
      pollError.value = undefined;
    } catch (error) {
      pollError.value = error;
    } finally {
      polling = false;
    }
  }

  function schedule(): void {
    const delay = document.visibilityState === "visible" ? VISIBLE_POLL_MS : HIDDEN_POLL_MS;
    pollTimer = setTimeout(() => {
      void poll().finally(schedule);
    }, delay);
  }

  function onVisibility(): void {
    if (!started) return;
    if (pollTimer) clearTimeout(pollTimer);
    void poll().finally(schedule);
  }

  function start(): void {
    if (started) return;
    started = true;
    now.value = Date.now();
    void poll().finally(schedule);
    clockTimer = setInterval(() => { now.value = Date.now(); }, CLOCK_TICK_MS);
    document.addEventListener("visibilitychange", onVisibility);
  }

  function stop(): void {
    if (!started) return;
    started = false;
    if (pollTimer) clearTimeout(pollTimer);
    if (clockTimer) clearInterval(clockTimer);
    if (volumeTimer) clearTimeout(volumeTimer);
    pollTimer = undefined;
    clockTimer = undefined;
    volumeTimer = undefined;
    document.removeEventListener("visibilitychange", onVisibility);
  }

  function setVolume(next: number): void {
    const clamped = Math.min(1, Math.max(0, next));
    volumeDraft.value = clamped;
    if (volumeTimer) clearTimeout(volumeTimer);
    volumeTimer = setTimeout(() => {
      void command(() => api.setVolume(clamped)).then(() => { volumeDraft.value = undefined; });
    }, VOLUME_DEBOUNCE_MS);
  }

  return {
    state,
    track,
    queue,
    status,
    isPlaying,
    isBusy,
    durationMs,
    positionMs,
    progress,
    volume,
    lyrics,
    playbackError,
    pollError,
    start,
    stop,
    refresh: poll,
    playTracks: (tracks: Track[], startIndex = 0) => command(() => api.play(tracks, startIndex)),
    playNow: (target: Track) => command(() => api.playNow(target)),
    toggle: () => command(() => api.toggle()),
    next: () => command(() => api.next()),
    previous: () => command(() => api.previous()),
    seek: (ms: number) => command(() => api.seek(ms)),
    setVolume,
    setMode: (mode: { repeat?: RepeatMode; shuffle?: boolean }) => command(() => api.setMode(mode)),
    setQuality: (quality: Quality) => command(() => api.setQuality(quality)),
    enqueue: (tracks: Track[], position?: number) => command(() => api.enqueue(tracks, position)),
    removeAt: (index: number) => command(() => api.remove(index)),
    move: (from: number, to: number) => command(() => api.move(from, to)),
    jump: (index: number) => command(() => api.jump(index)),
    clearQueue: () => command(() => api.clearQueue()),
    setOutputDevice: (deviceId?: string) => command(() => api.setOutputDevice(deviceId)),
  };
}

export type PlayerStore = ReturnType<typeof createPlayer>;
