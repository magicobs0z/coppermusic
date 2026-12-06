// 仅用于独立预览（npm run dev）的假后端：不进入发布包（lib 入口是 src/register.ts）。
// 目的是在没有启动器与原生后端时也能检查布局、交互与空/错态，不代表任何真实业务语义。

import type { AddonJson, ModuleBackendV1 } from "../sdk/hostSdkV1";

type Json = AddonJson;

const PROVIDERS = [
  {
    id: "wy",
    label: "网易云音乐",
    capabilities: { search: true, charts: true, playlists: true, lyrics: true, artist: true, login: true, playback: true, like: true, playlistWrite: true },
    qualities: ["128k", "320k", "flac", "hires"],
  },
  {
    id: "tx",
    label: "QQ 音乐",
    capabilities: { search: true, charts: true, playlists: true, lyrics: true, artist: true, login: true, playback: true, like: true, playlistWrite: true },
    qualities: ["128k", "320k", "flac"],
  },
  {
    id: "kg",
    label: "酷狗音乐",
    capabilities: { search: true, charts: true, playlists: true, lyrics: false, artist: false, login: true, playback: true, like: false, playlistWrite: false },
    qualities: ["128k", "320k"],
  },
];

const TITLES = ["晚风告白", "海盐汽水", "纸飞机", "落日航线", "月球漫游指南", "夏夜放映室", "潮汐信号", "半糖去冰", "银河慢递", "风起时", "晴空约定", "回声走廊"];
const ARTISTS = ["林屿", "白日梦游", "北纬三十度", "夏目汽水", "七十二小时", "纸鸢乐队"];
const ALBUMS = ["夏日限定", "城市漫游", "慢半拍", "信号不良"];

function cover(seed: number): string {
  const hue = (seed * 47) % 360;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="240" height="240"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${hue} 70% 55%)"/><stop offset="1" stop-color="hsl(${(hue + 60) % 360} 70% 35%)"/></linearGradient></defs><rect width="240" height="240" fill="url(#g)"/><circle cx="120" cy="120" r="46" fill="rgba(255,255,255,.22)"/></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

function makeTrack(index: number, provider = "wy"): Json {
  const id = `${provider}-${index}`;
  return {
    id,
    provider,
    nativeId: String(1000 + index),
    title: `${TITLES[index % TITLES.length]} ${index > TITLES.length ? `(${index})` : ""}`.trim(),
    artists: [{ id: `a${index % ARTISTS.length}`, name: ARTISTS[index % ARTISTS.length] }],
    album: { id: `al${index % ALBUMS.length}`, name: ALBUMS[index % ALBUMS.length] },
    durationMs: 150_000 + ((index * 37) % 120) * 1000,
    coverUrl: cover(index),
    vip: index % 7 === 0,
    playable: true,
    qualityTags: ["128k", "320k"],
  };
}

function page(items: Json[], pageNumber = 1, limit = 30, total = items.length): Json {
  return { items, page: pageNumber, limit, hasMore: pageNumber * limit < total, total };
}

export function createMockBackend(): ModuleBackendV1 {
  let queue: Json[] = [];
  let index = 0;
  let status: "idle" | "playing" | "paused" = "idle";
  let positionMs = 0;
  let sampledAt = Date.now();
  let volume = 0.8;
  let repeat: "off" | "all" | "one" = "off";
  let shuffle = false;
  let quality = "320k";
  const liked = new Set<string>();
  const localPlaylists: Array<{ id: string; name: string; tracks: Json[] }> = [];

  const current = (): Json | undefined => queue[index] as Json | undefined;

  function state(): Json {
    const track = current();
    if (status === "playing" && track) {
      const now = Date.now();
      const duration = Number((track as { durationMs: number }).durationMs);
      positionMs = Math.min(duration, positionMs + (now - sampledAt));
      sampledAt = now;
      if (positionMs >= duration) {
        index = (index + 1) % Math.max(1, queue.length);
        positionMs = 0;
      }
    }
    return {
      sessionId: "mock",
      track: track ?? null,
      queue,
      index,
      status: track ? status : "idle",
      positionMs,
      sampledAtEpochMs: sampledAt,
      rate: status === "playing" ? 1 : 0,
      volume,
      repeat,
      shuffle,
      quality,
      resolvedQuality: quality,
      canSeek: Boolean(track),
    };
  }

  const wrap = (): Json => ({ state: state() });

  function play(tracks: Json[], startIndex: number): Json {
    queue = tracks;
    index = Math.max(0, Math.min(startIndex, tracks.length - 1));
    positionMs = 0;
    sampledAt = Date.now();
    status = "playing";
    return wrap();
  }

  async function call(method: string, params: Json): Promise<Json> {
    const arg = (params ?? {}) as Record<string, Json>;
    const provider = typeof arg.provider === "string" ? arg.provider : "wy";
    switch (method) {
      case "system.hello":
        return {
          backendVersion: "0.1.0-mock",
          rpcVersion: 1,
          platform: "preview",
          providers: PROVIDERS,
          features: { backend: true, websocket: false, localHttp: false, audioOutput: true, gameInject: false },
        };
      case "system.diagnostics":
        return { dataDir: "C:/preview/module_data", dbVersion: 3, cacheBytes: 12_582_912, uptimeMs: 120_000 };
      case "system.modStatus":
        return { supported: true, registered: false, platform: "windows-x86_64" };
      case "system.modRegister":
        return { registered: true, target: "Minecraft.Windows.exe" };
      case "auth.status":
        return PROVIDERS.map(item => ({ provider: item.id, loggedIn: false }));
      case "settings.get":
        return { defaultQuality: quality, cacheLimitBytes: 2_147_483_648, enabledProviders: ["wy", "tx", "kg"], volume, repeat, shuffle, autoPlay: false };
      case "settings.set": {
        const patch = (arg.patch ?? {}) as Record<string, Json>;
        if (typeof patch.defaultQuality === "string") quality = patch.defaultQuality as typeof quality;
        if (typeof patch.volume === "number") volume = patch.volume;
        return call("settings.get", {});
      }
      case "catalog.hotKeywords":
        return { keywords: ["晚风告白", "夏日限定", "林屿", "纸飞机", "落日航线", "半糖去冰", "银河慢递", "潮汐信号"] };
      case "catalog.search": {
        const query = String(arg.query ?? "");
        const items = Array.from({ length: 24 }, (_, offset) => makeTrack(offset, provider)).filter(track =>
          String((track as { title: string }).title).includes(query) || query.length > 0);
        const result = page(items as Json[], Number(arg.page ?? 1), 30, 24) as Record<string, Json>;
        result.byProvider = { [provider]: { count: items.length, hasMore: false } };
        return result;
      }
      case "catalog.home":
        return {
          sections: [
            { id: "hot", title: "热歌榜", kind: "tracks", items: Array.from({ length: 6 }, (_, offset) => makeTrack(offset, provider)) },
            { id: "new", title: "新歌速递", kind: "tracks", items: Array.from({ length: 6 }, (_, offset) => makeTrack(offset + 6, provider)) },
            {
              id: "pl",
              title: "精选歌单",
              kind: "playlists",
              items: Array.from({ length: 10 }, (_, offset) => ({
                id: `pl-${offset}`,
                provider,
                name: `${ALBUMS[offset % ALBUMS.length]} · ${offset + 1}`,
                coverUrl: cover(offset + 20),
                trackCount: 12 + offset,
                creator: ARTISTS[offset % ARTISTS.length],
              })),
            },
          ],
        };
      case "catalog.leaderboards":
        return { boards: Array.from({ length: 8 }, (_, offset) => ({ id: `board-${offset}`, title: `${TITLES[offset]} 榜`, coverUrl: cover(offset + 40) })) };
      case "catalog.leaderboard":
        return page(Array.from({ length: 60 }, (_, offset) => makeTrack(offset, provider)), Number(arg.page ?? 1), 50, 60);
      case "catalog.playlistSquare":
        return {
          sorts: [{ id: "hot", name: "最热" }, { id: "new", name: "最新" }],
          tags: [{ id: "pop", name: "流行" }, { id: "rock", name: "摇滚" }, { id: "lofi", name: "Lo-Fi" }],
          items: Array.from({ length: 24 }, (_, offset) => ({
            id: `sq-${offset}`,
            provider,
            name: `${ALBUMS[offset % ALBUMS.length]} 精选 ${offset + 1}`,
            coverUrl: cover(offset + 60),
            trackCount: 20 + offset,
            creator: ARTISTS[offset % ARTISTS.length],
          })),
          hasMore: false,
        };
      case "catalog.playlist":
        return {
          playlist: {
            id: String(arg.playlistId ?? "pl-0"),
            provider,
            name: "夏日限定 · 精选",
            coverUrl: cover(77),
            trackCount: 40,
            creator: ARTISTS[1],
            description: "预览用歌单描述：这里展示两行截断与点击展开。\n第二段文字用于验证多行滚动。",
            tags: ["流行", "夏日"],
          },
          tracks: page(Array.from({ length: 40 }, (_, offset) => makeTrack(offset, provider)), Number(arg.page ?? 1), 50, 40),
        };
      case "catalog.lyric":
        return {
          lyrics: {
            format: "lrc",
            lines: Array.from({ length: 16 }, (_, offset) => ({
              startMs: offset * 8000,
              endMs: offset * 8000 + 7800,
              text: `${TITLES[offset % TITLES.length]} · 第 ${offset + 1} 行`,
            })),
          },
        };
      case "playback.state":
        return wrap();
      case "playback.play":
        return play((arg.tracks as Json[]) ?? [], Number(arg.startIndex ?? 0));
      case "playback.playNow": {
        const track = arg.track as Json;
        queue = [track, ...queue];
        return play(queue, 0);
      }
      case "playback.toggle":
      case "playback.pause":
      case "playback.resume":
        if (queue.length) {
          status = method === "playback.resume" || (method === "playback.toggle" && status !== "playing") ? "playing" : "paused";
          sampledAt = Date.now();
        }
        return wrap();
      case "playback.next":
        if (queue.length) index = (index + 1) % queue.length;
        positionMs = 0;
        sampledAt = Date.now();
        return wrap();
      case "playback.previous":
        if (queue.length) index = (index - 1 + queue.length) % queue.length;
        positionMs = 0;
        sampledAt = Date.now();
        return wrap();
      case "playback.seek":
        positionMs = Number(arg.positionMs ?? 0);
        sampledAt = Date.now();
        return wrap();
      case "playback.setVolume":
        volume = Number(arg.volume ?? volume);
        return wrap();
      case "playback.setMode":
        if (typeof arg.repeat === "string") repeat = arg.repeat as typeof repeat;
        if (typeof arg.shuffle === "boolean") shuffle = arg.shuffle;
        return wrap();
      case "playback.setQuality":
        if (typeof arg.quality === "string") quality = arg.quality as typeof quality;
        return wrap();
      case "playback.enqueue": {
        const tracks = (arg.tracks as Json[]) ?? [];
        queue = [...queue, ...tracks];
        return wrap();
      }
      case "playback.remove":
        queue = queue.filter((_, position) => position !== Number(arg.index ?? -1));
        index = Math.min(index, Math.max(0, queue.length - 1));
        return wrap();
      case "playback.move": {
        const from = Number(arg.from ?? 0);
        const to = Number(arg.to ?? 0);
        const [moved] = queue.splice(from, 1);
        if (moved) queue.splice(to, 0, moved);
        return wrap();
      }
      case "playback.jump":
        index = Number(arg.index ?? 0);
        positionMs = 0;
        sampledAt = Date.now();
        status = "playing";
        return wrap();
      case "playback.clearQueue":
        queue = [];
        index = 0;
        status = "idle";
        return wrap();
      case "playback.outputDevices":
        return { devices: [{ id: "default", name: "扬声器 (Realtek)", isDefault: true }], currentId: "default" };
      case "playback.setOutputDevice":
        return wrap();
      case "library.playlists":
        return { items: localPlaylists.map(item => ({ id: item.id, name: item.name, coverUrl: cover(item.id.length + 5), trackCount: item.tracks.length })) };
      case "library.playlist.create": {
        const name = String(arg.name ?? "新歌单");
        const created = { id: `local-${localPlaylists.length + 1}`, name, tracks: [] as Json[] };
        localPlaylists.push(created);
        return { playlist: { id: created.id, name, coverUrl: cover(3), trackCount: 0, description: "", tags: [] } };
      }
      case "library.playlist.rename": {
        const target = localPlaylists.find(item => item.id === arg.playlistId);
        if (target) target.name = String(arg.name ?? target.name);
        return { playlist: { id: String(arg.playlistId), name: target?.name ?? "", coverUrl: cover(3), trackCount: target?.tracks.length ?? 0, description: "", tags: [] } };
      }
      case "library.playlist.delete":
        return { ok: true };
      case "library.playlist.tracks": {
        const target = localPlaylists.find(item => item.id === arg.playlistId);
        return page(target?.tracks ?? [], Number(arg.page ?? 1), 50, target?.tracks.length ?? 0);
      }
      case "library.playlist.add": {
        const target = localPlaylists.find(item => item.id === arg.playlistId);
        if (target) target.tracks.push(...((arg.tracks as Json[]) ?? []));
        return { playlist: { id: String(arg.playlistId), name: target?.name ?? "", coverUrl: cover(3), trackCount: target?.tracks.length ?? 0, description: "", tags: [] } };
      }
      case "library.playlist.remove": {
        const target = localPlaylists.find(item => item.id === arg.playlistId);
        const ids = new Set(((arg.trackIds as string[]) ?? []).map(String));
        if (target) target.tracks = target.tracks.filter(track => !ids.has(String((track as { id: string }).id)));
        return { playlist: { id: String(arg.playlistId), name: target?.name ?? "", coverUrl: cover(3), trackCount: target?.tracks.length ?? 0, description: "", tags: [] } };
      }
      case "library.favorites.list":
        return page(Array.from(liked).map(id => makeTrack(Number(id.split("-")[1] ?? 0), id.split("-")[0])), Number(arg.page ?? 1), 50, liked.size);
      case "library.favorites.has": {
        const result: Record<string, boolean> = {};
        for (const track of ((arg.tracks as Json[]) ?? [])) result[String((track as { id: string }).id)] = liked.has(String((track as { id: string }).id));
        return { liked: result };
      }
      case "library.favorites.set": {
        const id = String((arg.track as { id: string }).id);
        if (arg.liked) liked.add(id);
        else liked.delete(id);
        return { liked: Boolean(arg.liked) };
      }
      case "library.history.list":
        return page(Array.from({ length: 8 }, (_, offset) => ({ track: makeTrack(offset + 3, provider), playedAtEpochMs: Date.now() - offset * 600_000 })), 1, 50, 8);
      case "library.history.clear":
        return { ok: true };
      case "cache.info":
        return { audioBytes: 148_897_792, audioCount: 212, coverBytes: 12_582_912, coverCount: 388, limitBytes: 2_147_483_648 };
      case "cache.clear":
        return { freedBytes: 148_897_792 };
      default:
        throw Object.assign(new Error(`mock backend does not implement ${method}`), { code: "INTERNAL" });
    }
  }

  return { call };
}
