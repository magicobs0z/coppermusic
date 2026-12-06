//! 目录 / 资料库 / 设置 / 登录的数据视图：请求入队、结果解析与演示占位数据。
//!
//! 渲染线程只做两件事：`request`（入队）与 `poll`（读缓存），两者都无锁等待，
//! 绝不做网络 IO。写操作走 [`Commands`] 通用命令队列：命令结果回来后作废相关
//! 缓存并给出 Toast 反馈，失败不静默吞掉。
//!
//! 没有后端时（独立验证程序）用占位数据，只为检查排版。

use crate::overlay_data::Feedback;
use copper_mod_core::{ModCore, Poll, RequestOptions};
use copper_mod_render::i18n;
use serde_json::{json, Value};
use std::sync::OnceLock;

/// 一条曲目：保留原始 JSON（播放 / 入队都要原样回传）。
#[derive(Debug, Clone, PartialEq)]
pub struct TrackItem {
    pub raw: Value,
    pub id: String,
    pub provider: String,
    pub title: String,
    pub artists: String,
    pub album: String,
    pub duration_ms: u64,
    pub vip: bool,
    pub playable: bool,
    /// 带平台 id 的艺人（目前只有网易云给 id），可点进歌手页。
    pub artist_links: Vec<(String, String)>,
}

impl TrackItem {
    pub fn title_or_placeholder(&self) -> &str {
        if self.title.is_empty() {
            i18n::t("unknownTitle")
        } else {
            &self.title
        }
    }

    pub fn artists_or_placeholder(&self) -> &str {
        if self.artists.is_empty() {
            i18n::t("unknownArtist")
        } else {
            &self.artists
        }
    }
}

/// 平台歌单（含详情字段）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CatalogPlaylist {
    pub id: String,
    pub provider: Option<String>,
    pub name: String,
    pub cover_url: String,
    pub track_count: u64,
    pub creator: String,
    pub description: String,
}

/// 排行榜条目。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Board {
    pub id: String,
    pub title: String,
    pub cover_url: String,
}

/// 歌手信息。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArtistInfo {
    pub id: String,
    pub name: String,
    pub avatar_url: String,
    pub bio: String,
}

/// 专辑摘要（后端没有专辑详情接口，只展示）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AlbumItem {
    pub id: String,
    pub name: String,
    pub cover_url: String,
    pub track_count: u64,
}

/// 歌手页数据。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArtistDetailData {
    pub artist: ArtistInfo,
    pub hot_songs: Vec<TrackItem>,
    pub albums: Vec<AlbumItem>,
}

/// 首页分区里的一项。
#[derive(Debug, Clone, PartialEq)]
pub enum HomeItem {
    Track(TrackItem),
    Playlist(CatalogPlaylist),
}

/// 首页分区。
#[derive(Debug, Clone, PartialEq)]
pub struct HomeSection {
    pub id: String,
    pub title: String,
    /// `true` 表示分区里是曲目，`false` 表示歌单。
    pub tracks: bool,
    pub items: Vec<HomeItem>,
}

/// 音源能力。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProviderInfo {
    pub id: String,
    pub label: String,
    pub search: bool,
    pub charts: bool,
    pub playlists: bool,
    pub artist: bool,
    pub login: bool,
    pub playback: bool,
}

/// 后端设置。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SettingsInfo {
    pub default_quality: String,
    pub cache_limit_bytes: u64,
    pub enabled_providers: Vec<String>,
    pub volume: f64,
    pub repeat: String,
    pub shuffle: bool,
    pub output_device_id: Option<String>,
    pub auto_play: bool,
}

/// 缓存占用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheInfo {
    pub audio_bytes: u64,
    pub audio_count: u64,
    pub cover_bytes: u64,
    pub cover_count: u64,
    pub limit_bytes: u64,
}

/// 一个平台的登录状态。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AuthItem {
    pub provider: String,
    pub label: String,
    pub logged_in: bool,
    pub nickname: String,
    pub vip: bool,
}

/// 一页结果。
#[derive(Debug, Clone, PartialEq)]
pub struct PageResult<T> {
    pub items: Vec<T>,
    pub has_more: bool,
}

impl<T> PageResult<T> {
    pub fn new(items: Vec<T>, has_more: bool) -> Self {
        Self { items, has_more }
    }
}

/// 单值查询的本地视图：每帧 `request` + `poll`，解析结果只在条目变化时重建。
#[derive(Debug)]
pub struct Query<T> {
    value: Option<T>,
    error: Option<String>,
    loading: bool,
    revision: u64,
}

impl<T> Default for Query<T> {
    fn default() -> Self {
        Self {
            value: None,
            error: None,
            loading: false,
            revision: 0,
        }
    }
}

impl<T> Query<T> {
    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn loading(&self) -> bool {
        self.loading
    }

    pub fn reset(&mut self) {
        self.value = None;
        self.error = None;
        self.loading = false;
        self.revision = 0;
    }

    /// 每帧调用。`demo` 是没有后端时的占位数据。
    pub fn load(
        &mut self,
        core: Option<&ModCore>,
        key: &str,
        method: &str,
        params: Value,
        options: RequestOptions,
        parse: impl FnOnce(&Value) -> T,
        demo: Option<T>,
    ) {
        let Some(core) = core else {
            if let Some(demo) = demo {
                self.value = Some(demo);
                self.error = None;
            }
            self.loading = false;
            return;
        };
        if !core.has_rpc() {
            self.loading = false;
            self.error = Some(i18n::t("backendUnavailable").to_owned());
            return;
        }
        core.request(key, method, params, options);
        match core.poll(key) {
            Poll::Ready(entry) => {
                self.loading = false;
                if entry.revision == self.revision {
                    return;
                }
                self.revision = entry.revision;
                match entry.value.as_ref() {
                    Some(value) => {
                        self.value = Some(parse(value));
                        self.error = None;
                    }
                    None => {
                        self.value = None;
                        self.error = entry.error.clone();
                    }
                }
            }
            Poll::Pending | Poll::Idle => self.loading = true,
        }
    }
}

/// 分页列表的本地视图：第 1 页替换，其余页追加。
#[derive(Debug)]
pub struct PageState<T> {
    pub items: Vec<T>,
    /// 已经合并进来的页码。
    pub page: u32,
    pub has_more: bool,
    pub loading: bool,
    pub error: Option<String>,
    revision: u64,
}

impl<T> Default for PageState<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            page: 0,
            has_more: false,
            loading: false,
            error: None,
            revision: 0,
        }
    }
}

impl<T> PageState<T> {
    pub fn reset(&mut self) {
        self.items.clear();
        self.page = 0;
        self.has_more = false;
        self.loading = false;
        self.error = None;
        self.revision = 0;
    }

    /// 每帧调用：请求 `page` 页并合并结果。`side` 在解析前拿到同一份结果，
    /// 用来顺带取出分页之外的字段（例如歌单详情）。
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        &mut self,
        core: Option<&ModCore>,
        key: &str,
        method: &str,
        params: Value,
        options: RequestOptions,
        page: u32,
        parse: impl FnOnce(&Value) -> PageResult<T>,
        side: impl FnOnce(&Value),
        demo: Option<PageResult<T>>,
    ) {
        let Some(core) = core else {
            if let Some(demo) = demo {
                if page <= 1 {
                    self.items = demo.items;
                    self.has_more = demo.has_more;
                    self.page = 1;
                    self.error = None;
                }
            }
            self.loading = false;
            return;
        };
        if !core.has_rpc() {
            self.loading = false;
            self.error = Some(i18n::t("backendUnavailable").to_owned());
            return;
        }
        core.request(key, method, params, options);
        match core.poll(key) {
            Poll::Ready(entry) => {
                self.loading = false;
                if entry.revision == self.revision {
                    return;
                }
                self.revision = entry.revision;
                match entry.value.as_ref() {
                    Some(value) => {
                        side(value);
                        let result = parse(value);
                        if page <= 1 {
                            self.items = result.items;
                        } else {
                            self.items.extend(result.items);
                        }
                        self.has_more = result.has_more;
                        self.page = page;
                        self.error = None;
                    }
                    None => self.error = entry.error.clone(),
                }
            }
            Poll::Pending | Poll::Idle => self.loading = true,
        }
    }
}

/// 一条在途的写命令。
#[derive(Debug, Clone)]
struct Pending {
    key: String,
    /// 成功后的提示（i18n 键）；空串表示静默。
    text: &'static str,
    /// 成功后需要作废的缓存前缀；空串表示不处理。
    invalidate: &'static str,
}

/// 通用写命令队列：入队、结算、反馈。
#[derive(Debug, Default)]
pub struct Commands {
    next: u64,
    pending: Vec<Pending>,
    feedback: Vec<Feedback>,
}

impl Commands {
    /// 入队一条写命令。`text` 是成功提示的 i18n 键（空串静默），
    /// `invalidate` 是成功后要作废的缓存前缀（空串不处理）。
    pub fn issue(
        &mut self,
        core: Option<&ModCore>,
        method: &str,
        params: Value,
        text: &'static str,
        invalidate: &'static str,
    ) -> bool {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            self.feedback
                .push(Feedback::error(Some(i18n::t("backendUnavailable"))));
            return false;
        };
        self.next = self.next.wrapping_add(1);
        let key = format!("cmd:{}", self.next);
        core.request(&key, method, params, RequestOptions::command());
        self.pending.push(Pending {
            key,
            text,
            invalidate,
        });
        true
    }

    /// 每帧结算：命令结果只读一次，读完就作废，不占缓存。
    pub fn settle(&mut self, core: Option<&ModCore>) {
        let Some(core) = core else {
            self.pending.clear();
            return;
        };
        let mut finished = Vec::new();
        for (index, item) in self.pending.iter().enumerate() {
            if let Poll::Ready(entry) = core.poll(&item.key) {
                finished.push((index, entry));
            }
        }
        for (index, entry) in finished.into_iter().rev() {
            let item = self.pending.remove(index);
            core.invalidate(&item.key);
            match entry.error.as_deref() {
                Some(error) => self.feedback.push(Feedback::error(Some(error))),
                None => {
                    if !item.text.is_empty() {
                        self.feedback.push(Feedback::success(i18n::t(item.text)));
                    }
                    if !item.invalidate.is_empty() {
                        core.invalidate_prefix(item.invalidate);
                    }
                }
            }
        }
    }

    /// 取走一条待呈现的反馈。
    pub fn take_feedback(&mut self) -> Option<Feedback> {
        if self.feedback.is_empty() {
            None
        } else {
            Some(self.feedback.remove(0))
        }
    }

    /// 推一条反馈（页面自己发的命令结算后用，例如排序失败回滚）。
    pub fn push(&mut self, feedback: Feedback) {
        self.feedback.push(feedback);
    }

    pub fn is_busy(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// 音源列表与当前选中的音源：目录浏览（发现 / 榜单 / 歌手）都按它选平台。
#[derive(Debug, Default)]
pub struct ProvidersState {
    pub query: Query<Vec<ProviderInfo>>,
    /// 选中的下标；`None` 表示还没选过，取第一个可用平台。
    pub selected: Option<usize>,
}

impl ProvidersState {
    /// 每帧请求音源列表（`system.hello`，60 s）。
    pub fn update(&mut self, core: Option<&ModCore>) {
        self.query.load(
            core,
            "system.hello",
            "system.hello",
            json!({}),
            RequestOptions::cached(60_000),
            parse_providers,
            Some(demo_providers()),
        );
    }

    pub fn items(&self) -> &[ProviderInfo] {
        self.query.value().map(Vec::as_slice).unwrap_or(&[])
    }

    /// 当前选中的音源；没有可用音源时返回 `None`。
    pub fn current(&self) -> Option<&ProviderInfo> {
        let items = self.items();
        if items.is_empty() {
            return None;
        }
        let index = self.selected.unwrap_or(0).min(items.len() - 1);
        items.get(index)
    }

    /// 当前选中的音源 id。
    pub fn current_id(&self) -> Option<String> {
        self.current().map(|provider| provider.id.clone())
    }

    /// 选中某个音源。
    pub fn select(&mut self, id: &str) {
        if let Some(index) = self.items().iter().position(|item| item.id == id) {
            self.selected = Some(index);
        }
    }
}

/// 后端信息（`system.hello`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HelloInfo {
    pub backend_version: String,
    pub rpc_version: String,
    pub platform: String,
}

/// 字节数格式化（缓存占用 / 上限）。
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else if value >= 10.0 {
        format!("{:.0} {}", value, UNITS[unit])
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

// ------------------------------------------------------------------ 解析

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn u64_of(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn bool_of(value: &Value, key: &str, default: bool) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// 解析一条曲目。
pub fn parse_track(value: &Value) -> Option<TrackItem> {
    let id = value.get("id").and_then(Value::as_str)?.to_owned();
    let artists = value.get("artists").and_then(Value::as_array);
    let mut names = Vec::new();
    let mut links = Vec::new();
    if let Some(artists) = artists {
        for artist in artists {
            let name = text_of(artist, "name");
            if name.is_empty() {
                continue;
            }
            let artist_id = text_of(artist, "id");
            if !artist_id.is_empty() {
                links.push((artist_id, name.clone()));
            }
            names.push(name);
        }
    }
    Some(TrackItem {
        raw: value.clone(),
        id,
        provider: text_of(value, "provider"),
        title: text_of(value, "title"),
        artists: names.join(" / "),
        album: value
            .get("album")
            .map(|album| text_of(album, "name"))
            .unwrap_or_default(),
        duration_ms: u64_of(value, "durationMs"),
        vip: bool_of(value, "vip", false),
        playable: bool_of(value, "playable", true),
        artist_links: links,
    })
}

/// 解析 `Page<Track>`。
pub fn parse_track_page(value: &Value) -> PageResult<TrackItem> {
    PageResult::new(
        value
            .get("items")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(parse_track).collect())
            .unwrap_or_default(),
        bool_of(value, "hasMore", false),
    )
}

/// 解析 `SearchPage`（字段与 `Page<Track>` 一致）。
pub fn parse_search_page(value: &Value) -> PageResult<TrackItem> {
    parse_track_page(value)
}

/// 解析歌单摘要 / 详情（详情多 `description`）。
pub fn parse_playlist(value: &Value) -> Option<CatalogPlaylist> {
    let id = value.get("id").and_then(Value::as_str)?.to_owned();
    Some(CatalogPlaylist {
        id,
        provider: value
            .get("provider")
            .and_then(Value::as_str)
            .map(str::to_owned),
        name: text_of(value, "name"),
        cover_url: text_of(value, "coverUrl"),
        track_count: u64_of(value, "trackCount"),
        creator: text_of(value, "creator"),
        description: text_of(value, "description"),
    })
}

/// 解析 `catalog.playlist` 的 `{playlist, tracks}`。
pub fn parse_playlist_bundle(value: &Value) -> (Option<CatalogPlaylist>, PageResult<TrackItem>) {
    let playlist = value.get("playlist").and_then(parse_playlist);
    let tracks = value
        .get("tracks")
        .map(parse_track_page)
        .unwrap_or_else(|| PageResult::new(Vec::new(), false));
    (playlist, tracks)
}

/// 一条「id + 名称」（歌单广场的排序项与标签）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IdName {
    pub id: String,
    pub name: String,
}

/// 解析 `{sorts}` / `{tags}` 这类 `IdName` 数组。
pub fn parse_id_names(value: &Value, key: &str) -> Vec<IdName> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = item.get("id").and_then(Value::as_str)?.to_owned();
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    Some(IdName { id, name })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 解析 `catalog.playlistSquare` 的 `{sorts, tags, items, hasMore}`。
pub fn parse_playlist_square(value: &Value) -> PageResult<CatalogPlaylist> {
    PageResult::new(
        value
            .get("items")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(parse_playlist).collect())
            .unwrap_or_default(),
        bool_of(value, "hasMore", false),
    )
}

/// 解析 `catalog.leaderboards` 的 `{boards}`。
pub fn parse_boards(value: &Value) -> Vec<Board> {
    value
        .get("boards")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(Board {
                        id: item.get("id")?.as_str()?.to_owned(),
                        title: text_of(item, "title"),
                        cover_url: text_of(item, "coverUrl"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 解析 `catalog.artist`。
pub fn parse_artist(value: &Value) -> ArtistDetailData {
    let artist = value.get("artist");
    ArtistDetailData {
        artist: ArtistInfo {
            id: artist.map(|item| text_of(item, "id")).unwrap_or_default(),
            name: artist.map(|item| text_of(item, "name")).unwrap_or_default(),
            avatar_url: artist
                .map(|item| text_of(item, "avatarUrl"))
                .unwrap_or_default(),
            bio: artist.map(|item| text_of(item, "bio")).unwrap_or_default(),
        },
        hot_songs: value
            .get("hotSongs")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(parse_track).collect())
            .unwrap_or_default(),
        albums: value
            .get("albums")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| AlbumItem {
                        id: text_of(item, "id"),
                        name: text_of(item, "name"),
                        cover_url: text_of(item, "coverUrl"),
                        track_count: u64_of(item, "trackCount"),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// 解析 `catalog.home` 的 `{sections}`。
pub fn parse_home(value: &Value) -> Vec<HomeSection> {
    value
        .get("sections")
        .and_then(Value::as_array)
        .map(|sections| {
            sections
                .iter()
                .map(|section| {
                    let tracks = section
                        .get("kind")
                        .and_then(Value::as_str)
                        .map(|kind| kind == "tracks")
                        .unwrap_or(true);
                    let items = section
                        .get("items")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| {
                                    if tracks {
                                        parse_track(item).map(HomeItem::Track)
                                    } else {
                                        parse_playlist(item).map(HomeItem::Playlist)
                                    }
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    HomeSection {
                        id: text_of(section, "id"),
                        title: text_of(section, "title"),
                        tracks,
                        items,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 解析 `system.hello` 的 `providers`。
pub fn parse_providers(value: &Value) -> Vec<ProviderInfo> {
    value
        .get("providers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let caps = item.get("capabilities");
                    let cap = |name: &str| {
                        caps.and_then(|caps| caps.get(name))
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                    };
                    ProviderInfo {
                        id: text_of(item, "id"),
                        label: text_of(item, "label"),
                        search: cap("search"),
                        charts: cap("charts"),
                        playlists: cap("playlists"),
                        artist: cap("artist"),
                        login: cap("login"),
                        playback: cap("playback"),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 解析 `system.hello` 的版本信息。
pub fn parse_hello(value: &Value) -> HelloInfo {
    HelloInfo {
        backend_version: text_of(value, "backendVersion"),
        rpc_version: text_of(value, "rpcVersion"),
        platform: text_of(value, "platform"),
    }
}

/// 解析 `settings.get`。
pub fn parse_settings(value: &Value) -> SettingsInfo {
    SettingsInfo {
        default_quality: text_of(value, "defaultQuality"),
        cache_limit_bytes: u64_of(value, "cacheLimitBytes"),
        enabled_providers: value
            .get("enabledProviders")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        volume: value.get("volume").and_then(Value::as_f64).unwrap_or(1.0),
        repeat: text_of(value, "repeat"),
        shuffle: bool_of(value, "shuffle", false),
        output_device_id: value
            .get("outputDeviceId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        auto_play: bool_of(value, "autoPlay", true),
    }
}

/// 解析 `cache.info`。
pub fn parse_cache(value: &Value) -> CacheInfo {
    CacheInfo {
        audio_bytes: u64_of(value, "audioBytes"),
        audio_count: u64_of(value, "audioCount"),
        cover_bytes: u64_of(value, "coverBytes"),
        cover_count: u64_of(value, "coverCount"),
        limit_bytes: u64_of(value, "limitBytes"),
    }
}

/// 解析 `auth.status`（数组）。
pub fn parse_auth(value: &Value, providers: &[ProviderInfo]) -> Vec<AuthItem> {
    let label_of = |id: &str| {
        providers
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.label.clone())
            .unwrap_or_else(|| id.to_owned())
    };
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let provider = text_of(item, "provider");
                    let account = item.get("account");
                    AuthItem {
                        label: label_of(&provider),
                        provider,
                        logged_in: bool_of(item, "loggedIn", false),
                        nickname: account
                            .map(|account| text_of(account, "nickname"))
                            .unwrap_or_default(),
                        vip: account
                            .map(|account| bool_of(account, "vip", false))
                            .unwrap_or(false),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 解析关键词列表（`{keywords}`）。
pub fn parse_keywords(value: &Value) -> Vec<String> {
    value
        .get("keywords")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .filter(|keyword| !keyword.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

// ------------------------------------------------------------------ 演示占位

/// 没有后端时的占位曲目（独立验证程序用）。
pub fn demo_tracks(count: usize) -> Vec<TrackItem> {
    const TITLES: [&str; 8] = [
        "星港", "潮汐", "旧城", "夜航", "铜色黎明", "回声", "长街", "雾中灯",
    ];
    const ARTISTS: [&str; 4] = ["铜傀儡乐队", "林深", "南屿", "白鹭"];
    (0..count)
        .map(|index| {
            let title = TITLES[index % TITLES.len()].to_owned();
            let artist = ARTISTS[index % ARTISTS.len()].to_owned();
            let provider = "wy".to_owned();
            let native = format!("{}", index + 1);
            TrackItem {
                raw: json!({
                    "id": format!("{provider}:{native}"),
                    "provider": provider,
                    "nativeId": native,
                    "title": title,
                    "artists": [{ "id": format!("{}", index % ARTISTS.len() + 1), "name": artist }],
                    "album": { "id": "1", "name": "夜航" },
                    "durationMs": 180_000 + index as u64 * 13_000,
                    "playable": true,
                    "vip": index % 5 == 4,
                }),
                id: format!("{provider}:{native}"),
                provider,
                title,
                artists: artist,
                album: "夜航".to_owned(),
                duration_ms: 180_000 + index as u64 * 13_000,
                vip: index % 5 == 4,
                playable: true,
                artist_links: vec![(format!("{}", index % ARTISTS.len() + 1), ARTISTS[index % ARTISTS.len()].to_owned())],
            }
        })
        .collect()
}

/// 没有后端时的占位平台歌单。
pub fn demo_catalog_playlists(count: usize) -> Vec<CatalogPlaylist> {
    const NAMES: [&str; 6] = ["夜航精选", "铜色黎明", "旧城记事", "通勤路上", "深夜电台", "周末歌单"];
    (0..count)
        .map(|index| CatalogPlaylist {
            id: format!("demo:playlist:{index}"),
            provider: Some("wy".to_owned()),
            name: NAMES[index % NAMES.len()].to_owned(),
            cover_url: demo_cover_url(),
            track_count: 18 + index as u64 * 5,
            creator: "铜傀儡".to_owned(),
            description: "独立验证程序的占位歌单。".to_owned(),
        })
        .collect()
}

/// 没有后端时的占位歌单广场排序项。
pub fn demo_square_sorts() -> Vec<IdName> {
    [("hot", "最热"), ("new", "最新"), ("trend", "上升")]
        .iter()
        .map(|(id, name)| IdName {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
        })
        .collect()
}

/// 没有后端时的占位歌单广场标签。
pub fn demo_square_tags() -> Vec<IdName> {
    [("pop", "流行"), ("rock", "摇滚"), ("folk", "民谣"), ("ost", "影视")]
        .iter()
        .map(|(id, name)| IdName {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
        })
        .collect()
}

/// 独立验证程序的占位封面地址：环境变量 `COPPER_DEMO_COVER` 给了地址就都用它，
/// 用来在没有后端的环境里自检封面流（拉取 → 解码 → 图集 → 绘制）。
pub fn demo_cover_url() -> String {
    static URL: OnceLock<String> = OnceLock::new();
    URL.get_or_init(|| std::env::var("COPPER_DEMO_COVER").unwrap_or_default())
        .clone()
}

/// 没有后端时的占位榜单。
pub fn demo_boards() -> Vec<Board> {
    ["热歌榜", "新歌榜", "飙升榜", "原创榜"]
        .iter()
        .enumerate()
        .map(|(index, title)| Board {
            id: format!("demo:board:{index}"),
            title: (*title).to_owned(),
            cover_url: String::new(),
        })
        .collect()
}

/// 没有后端时的占位首页分区。
pub fn demo_home() -> Vec<HomeSection> {
    vec![
        HomeSection {
            id: "board:hot".to_owned(),
            title: "热歌榜".to_owned(),
            tracks: true,
            items: demo_tracks(6).into_iter().map(HomeItem::Track).collect(),
        },
        HomeSection {
            id: "playlists".to_owned(),
            title: "推荐歌单".to_owned(),
            tracks: false,
            items: demo_catalog_playlists(6)
                .into_iter()
                .map(HomeItem::Playlist)
                .collect(),
        },
    ]
}

/// 没有后端时的占位音源。
pub fn demo_providers() -> Vec<ProviderInfo> {
    ["wy", "tx", "kg", "kw", "mg"]
        .iter()
        .map(|id| ProviderInfo {
            id: (*id).to_owned(),
            label: match *id {
                "wy" => "网易云".to_owned(),
                "tx" => "QQ 音乐".to_owned(),
                "kg" => "酷狗".to_owned(),
                "kw" => "酷我".to_owned(),
                _ => "咪咕".to_owned(),
            },
            search: true,
            charts: true,
            playlists: true,
            artist: *id == "wy",
            login: true,
            playback: true,
        })
        .collect()
}

/// 没有后端时的占位设置。
pub fn demo_settings() -> SettingsInfo {
    SettingsInfo {
        default_quality: "320k".to_owned(),
        cache_limit_bytes: 2 * 1024 * 1024 * 1024,
        enabled_providers: vec!["wy".to_owned(), "tx".to_owned()],
        volume: 0.72,
        repeat: "all".to_owned(),
        shuffle: false,
        output_device_id: None,
        auto_play: true,
    }
}

/// 没有后端时的占位缓存占用。
pub fn demo_cache() -> CacheInfo {
    CacheInfo {
        audio_bytes: 384 * 1024 * 1024,
        audio_count: 42,
        cover_bytes: 36 * 1024 * 1024,
        cover_count: 128,
        limit_bytes: 2 * 1024 * 1024 * 1024,
    }
}

/// 没有后端时的占位登录状态。
pub fn demo_auth(providers: &[ProviderInfo]) -> Vec<AuthItem> {
    providers
        .iter()
        .enumerate()
        .map(|(index, provider)| AuthItem {
            provider: provider.id.clone(),
            label: provider.label.clone(),
            logged_in: index == 0,
            nickname: if index == 0 {
                "铜傀儡用户".to_owned()
            } else {
                String::new()
            },
            vip: index == 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track_json() -> Value {
        json!({
            "id": "wy:1",
            "provider": "wy",
            "nativeId": "1",
            "title": "夜航",
            "artists": [{ "id": "7", "name": "林深" }, { "id": "", "name": "白鹭" }],
            "album": { "id": "9", "name": "铜色黎明" },
            "durationMs": 180_000,
            "vip": true,
            "playable": false
        })
    }

    #[test]
    fn parse_track_keeps_raw_and_artist_links() {
        let track = parse_track(&track_json()).expect("track");
        assert_eq!(track.id, "wy:1");
        assert_eq!(track.provider, "wy");
        assert_eq!(track.artists, "林深 / 白鹭");
        assert_eq!(track.album, "铜色黎明");
        assert_eq!(track.duration_ms, 180_000);
        assert!(track.vip);
        assert!(!track.playable);
        // 只有带平台 id 的艺人可以点进歌手页。
        assert_eq!(track.artist_links, vec![("7".to_owned(), "林深".to_owned())]);
        assert_eq!(track.raw, track_json());
    }

    #[test]
    fn parse_track_rejects_missing_id() {
        assert!(parse_track(&json!({ "title": "无 id" })).is_none());
    }

    #[test]
    fn parse_track_page_reads_items_and_has_more() {
        let page = json!({
            "items": [track_json(), { "id": "wy:2", "title": "潮汐" }],
            "page": 1,
            "limit": 30,
            "hasMore": true
        });
        let result = parse_track_page(&page);
        assert_eq!(result.items.len(), 2);
        assert!(result.has_more);
        // 缺字段的曲目也要能解析，只是字段为空。
        assert_eq!(result.items[1].title, "潮汐");
        assert_eq!(result.items[1].artists, "");
    }

    #[test]
    fn parse_playlist_bundle_splits_detail_and_tracks() {
        let value = json!({
            "playlist": {
                "id": "wy:pl1",
                "provider": "wy",
                "name": "夜航精选",
                "coverUrl": "https://example.invalid/a.png",
                "trackCount": 2,
                "creator": "铜傀儡",
                "description": "简介"
            },
            "tracks": { "items": [track_json()], "hasMore": false }
        });
        let (playlist, tracks) = parse_playlist_bundle(&value);
        let playlist = playlist.expect("playlist");
        assert_eq!(playlist.name, "夜航精选");
        assert_eq!(playlist.provider.as_deref(), Some("wy"));
        assert_eq!(playlist.track_count, 2);
        assert_eq!(playlist.creator, "铜傀儡");
        assert_eq!(tracks.items.len(), 1);
        assert!(!tracks.has_more);
    }

    #[test]
    fn parse_artist_reads_songs_and_albums() {
        let detail = parse_artist(&json!({
            "artist": { "id": "7", "name": "林深", "avatarUrl": "a", "bio": "b" },
            "hotSongs": [track_json()],
            "albums": [{ "id": "9", "name": "铜色黎明", "trackCount": 12 }]
        }));
        assert_eq!(detail.artist.name, "林深");
        assert_eq!(detail.hot_songs.len(), 1);
        assert_eq!(detail.albums[0].track_count, 12);
    }

    #[test]
    fn parse_keywords_drops_empty_entries() {
        let keywords = parse_keywords(&json!({ "keywords": ["夜航", "", "潮汐"] }));
        assert_eq!(keywords, vec!["夜航".to_owned(), "潮汐".to_owned()]);
    }

    #[test]
    fn parse_home_tells_tracks_from_playlists() {
        let sections = parse_home(&json!({
            "sections": [
                {
                    "id": "board:hot",
                    "title": "热歌榜",
                    "kind": "tracks",
                    "items": [track_json()]
                },
                {
                    "id": "playlists",
                    "title": "推荐歌单",
                    "kind": "playlists",
                    "items": [{ "id": "wy:pl1", "name": "夜航精选", "trackCount": 2 }]
                }
            ]
        }));
        assert_eq!(sections.len(), 2);
        assert!(sections[0].tracks);
        assert!(matches!(sections[0].items[0], HomeItem::Track(_)));
        assert!(!sections[1].tracks);
        assert!(matches!(sections[1].items[0], HomeItem::Playlist(_)));
    }

    #[test]
    fn parse_settings_and_cache_read_backend_fields() {
        let settings = parse_settings(&json!({
            "defaultQuality": "flac",
            "cacheLimitBytes": 1024,
            "enabledProviders": ["wy", "tx"],
            "volume": 0.5,
            "repeat": "all",
            "shuffle": true,
            "outputDeviceId": "",
            "autoPlay": false
        }));
        assert_eq!(settings.default_quality, "flac");
        assert_eq!(settings.enabled_providers, vec!["wy", "tx"]);
        assert!(settings.output_device_id.is_none());
        assert!(!settings.auto_play);
        let cache = parse_cache(&json!({
            "audioBytes": 10,
            "audioCount": 2,
            "coverBytes": 3,
            "coverCount": 4,
            "limitBytes": 5
        }));
        assert_eq!(cache.audio_bytes, 10);
        assert_eq!(cache.limit_bytes, 5);
    }

    #[test]
    fn parse_auth_uses_provider_labels() {
        let providers = vec![ProviderInfo {
            id: "wy".to_owned(),
            label: "网易云".to_owned(),
            ..ProviderInfo::default()
        }];
        let items = parse_auth(
            &json!([{ "provider": "wy", "loggedIn": true, "account": { "nickname": "铜傀儡", "vip": true } }]),
            &providers,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "网易云");
        assert!(items[0].logged_in);
        assert_eq!(items[0].nickname, "铜傀儡");
    }

    #[test]
    fn parse_playlist_square_reads_sorts_tags_and_items() {
        let value = json!({
            "sorts": [{ "id": "hot", "name": "最热" }],
            "tags": [{ "id": "pop", "name": "流行" }, { "name": "缺 id" }],
            "items": [{ "id": "wy:pl1", "provider": "wy", "name": "夜航精选", "trackCount": 2 }],
            "hasMore": true
        });
        let page = parse_playlist_square(&value);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].name, "夜航精选");
        assert!(page.has_more);
        assert_eq!(parse_id_names(&value, "sorts")[0].id, "hot");
        // 缺 id 的标签直接丢掉，不会变成空 id 的假选项。
        let tags = parse_id_names(&value, "tags");
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].name, "流行");
        assert!(parse_id_names(&value, "missing").is_empty());
    }

    #[test]
    fn demo_data_is_self_consistent() {
        let tracks = demo_tracks(5);
        assert_eq!(tracks.len(), 5);
        assert!(tracks.iter().all(|track| !track.artist_links.is_empty()));
        assert_eq!(demo_catalog_playlists(3).len(), 3);
        assert_eq!(demo_home().len(), 2);
        assert_eq!(demo_auth(&demo_providers()).len(), 5);
    }
}

