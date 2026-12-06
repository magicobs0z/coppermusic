// 曲目行的公共动作：播放、红心、入队、加入本地歌单。视图只负责触发，不各自实现。

import { ref } from "vue";
import type { Track } from "../api/types";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";

export function useTrackActions(host: CopperHostSdkV1, session: PlayerSession) {
  const pickerTrack = ref<Track>();
  const pickerOpen = ref(false);

  function playTracks(tracks: Track[], index = 0): void {
    if (tracks.length === 0) return;
    const target = tracks[index];
    if (target && target.id === session.player.track.value?.id) {
      void session.player.toggle();
      return;
    }
    void session.player.playTracks(tracks, index);
  }

  function playNow(track: Track): void {
    void session.player.playNow(track);
  }

  function toggleLike(track: Track): void {
    void session.library.toggleFavorite(track);
  }

  function enqueue(tracks: Track[]): void {
    if (tracks.length === 0) return;
    void session.player.enqueue(tracks);
  }

  function openPicker(track: Track): void {
    pickerTrack.value = track;
    pickerOpen.value = true;
  }

  function closePicker(): void {
    pickerOpen.value = false;
    pickerTrack.value = undefined;
  }

  async function addToPlaylist(playlistId: string): Promise<void> {
    const track = pickerTrack.value;
    if (!track) return;
    await session.library.addToPlaylist(playlistId, [track]);
    closePicker();
    host.toast?.(host.i18n.t("addedToPlaylist"), "success");
  }

  async function createPlaylistWithTrack(name: string): Promise<void> {
    const track = pickerTrack.value;
    const created = await session.library.createPlaylist(name);
    if (!created || !track) return;
    await session.library.addToPlaylist(created.id, [track]);
    closePicker();
    host.toast?.(host.i18n.t("addedToPlaylist"), "success");
  }

  return {
    pickerTrack,
    pickerOpen,
    playTracks,
    playNow,
    toggleLike,
    enqueue,
    openPicker,
    closePicker,
    addToPlaylist,
    createPlaylistWithTrack,
  };
}

export type TrackActions = ReturnType<typeof useTrackActions>;
