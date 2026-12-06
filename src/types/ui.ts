// 模块内部导航意图：视图之间不直接互相引用，统一由页面壳分发。

export type TabId = "home" | "search" | "charts" | "playlists" | "library" | "playing" | "settings";

export interface NavIntent {
  tab: TabId;
  playlistId?: string;
  boardId?: string;
  query?: string;
  /** 同一意图重复触发时靠它区分。 */
  nonce: number;
}
