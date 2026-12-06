//! 歌单详情页与歌手页。
//!
//! 平台歌单走 `catalog.playlist`（带详情与分页曲目），本地歌单走
//! `library.playlist.tracks`（后端不返回歌单详情，名称与曲目数由侧栏列表带入）。
//! 歌手页走 `catalog.artist`，目前只有网易云支持。

use crate::catalog::{self, CatalogPlaylist, Commands, PageState, Query, TrackItem};
use crate::images::CoverCache;
use crate::overlay_data::{Data, Intent, PlayMode};
use crate::pages::{self, Nav};
use copper_mod_core::{ModCore, Poll, RequestOptions};
use copper_mod_render::components::{controls, scroll, ScrollState, UiCtx, WidgetId};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;
use serde_json::{json, Value};

const ID_BACK: WidgetId = WidgetId::new(500);
const ID_PLAY_ALL: WidgetId = WidgetId::new(501);
const ID_SHUFFLE: WidgetId = WidgetId::new(502);
const ID_SAVE: WidgetId = WidgetId::new(503);
const ID_LIST: WidgetId = WidgetId::new(504);
const ID_ARTIST_BACK: WidgetId = WidgetId::new(510);
const ID_ARTIST_PLAY: WidgetId = WidgetId::new(511);
const ID_ARTIST_SONGS: WidgetId = WidgetId::new(512);
const ID_ARTIST_ALBUMS: WidgetId = WidgetId::new(513);

const PAGE_LIMIT: u32 = 50;

/// 歌单详情页跨帧状态。
#[derive(Debug, Default)]
pub struct PlaylistState {
    /// `None` 表示本地歌单。
    pub provider: Option<String>,
    pub id: String,
    pub name: String,
    pub track_count: u64,
    /// 平台歌单详情（名称 / 创建者 / 简介）。
    pub info: Option<CatalogPlaylist>,
    pub tracks: PageState<TrackItem>,
    pub want_page: u32,
    pub scroll: ScrollState,
    /// 正在保存到本地：歌单名。
    saving: Option<String>,
    /// 保存流程里「新建歌单」请求的 key。
    save_key: String,
    save_seq: u64,
}

impl PlaylistState {
    /// 打开一个歌单：换歌单时重置分页与滚动。
    pub fn open(&mut self, provider: Option<String>, id: String, name: String, count: u64) {
        if self.id == id && self.provider == provider {
            return;
        }
        self.provider = provider;
        self.id = id;
        self.name = name;
        self.track_count = count;
        self.info = None;
        self.tracks.reset();
        self.want_page = 1;
        self.scroll.scroll_to(0.0);
        self.saving = None;
    }

    /// 每帧请求数据。
    pub fn update(&mut self, core: Option<&ModCore>) {
        if self.id.is_empty() || self.want_page == 0 {
            return;
        }
        // 没有后端时补一份占位详情，方便独立验证程序检查创建者 / 简介排版。
        if core.is_none() && self.info.is_none() {
            self.info = Some(CatalogPlaylist {
                id: self.id.clone(),
                provider: self.provider.clone(),
                name: self.name.clone(),
                cover_url: catalog::demo_cover_url(),
                track_count: self.track_count,
                creator: i18n::t("demoCreator").to_owned(),
                description: i18n::t("demoDescription").to_owned(),
            });
        }
        let page = self.want_page;
        let key = match self.provider.as_deref() {
            Some(provider) => format!("catalog.playlist:{provider}:{}:{page}", self.id),
            None => format!("library.playlist.tracks:{}:{page}", self.id),
        };
        let method = match self.provider.as_deref() {
            Some(_) => "catalog.playlist",
            None => "library.playlist.tracks",
        };
        let params = match self.provider.as_deref() {
            Some(provider) => json!({
                "provider": provider,
                "playlistId": self.id,
                "page": page,
                "limit": PAGE_LIMIT,
            }),
            None => json!({ "playlistId": self.id, "page": page, "limit": PAGE_LIMIT }),
        };
        let demo = (page == 1).then(|| catalog::PageResult::new(catalog::demo_tracks(10), false));
        let info = &mut self.info;
        let name = &mut self.name;
        let count = &mut self.track_count;
        self.tracks.load(
            core,
            &key,
            method,
            params,
            RequestOptions::cached(300_000),
            page,
            |value| match value.get("tracks") {
                Some(tracks) => catalog::parse_track_page(tracks),
                None => catalog::parse_track_page(value),
            },
            |value| {
                if let Some(playlist) = value.get("playlist").and_then(catalog::parse_playlist) {
                    if !playlist.name.is_empty() {
                        *name = playlist.name.clone();
                    }
                    if playlist.track_count > 0 {
                        *count = playlist.track_count;
                    }
                    *info = Some(playlist);
                }
            },
            demo,
        );
        self.settle_save(core);
    }

    /// 「保存到本地」：先新建同名歌单，再把已加载的曲目加进去。
    fn start_save(&mut self, core: Option<&ModCore>) {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            return;
        };
        self.save_seq = self.save_seq.wrapping_add(1);
        self.save_key = format!("cmd:save:{}", self.save_seq);
        self.saving = Some(self.name.clone());
        core.request(
            &self.save_key,
            "library.playlist.create",
            json!({ "name": self.name }),
            RequestOptions::command(),
        );
    }

    fn settle_save(&mut self, core: Option<&ModCore>) {
        let Some(core) = core else {
            self.saving = None;
            return;
        };
        if self.saving.is_none() || self.save_key.is_empty() {
            return;
        }
        let Poll::Ready(entry) = core.poll(&self.save_key) else {
            return;
        };
        core.invalidate(&self.save_key);
        self.save_key.clear();
        self.saving = None;
        let Some(value) = entry.value.as_ref() else {
            return;
        };
        let Some(id) = value
            .get("playlist")
            .and_then(|playlist| playlist.get("id"))
            .and_then(Value::as_str)
        else {
            return;
        };
        let tracks: Vec<Value> = self
            .tracks
            .items
            .iter()
            .map(|track| track.raw.clone())
            .collect();
        if tracks.is_empty() {
            return;
        }
        core.request(
            &format!("cmd:save-add:{}", self.save_seq),
            "library.playlist.add",
            json!({ "playlistId": id, "tracks": tracks }),
            RequestOptions::command(),
        );
        core.invalidate_prefix("library.playlists");
    }

    /// 画歌单详情页。
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ctx: &mut UiCtx,
        rect: Rect,
        core: Option<&ModCore>,
        commands: &mut Commands,
        nav: &mut Nav,
        intent: &mut Intent,
        data: &Data,
        covers: &mut CoverCache,
    ) {
        let tokens = *ctx.tokens;
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        // 头部：返回 + 名称 + 创建者 / 简介 + 动作按钮（按钮宽度按文案实测）。
        let button = tokens.control.h;
        let back = Rect::new(rect.x, rect.y, button, button);
        if controls::icon_button(
            ctx,
            ID_BACK,
            back,
            Icon::ArrowLeft,
            controls::ButtonKind::Ghost,
            false,
        ) {
            nav.back = true;
        }
        let play_label = i18n::t("playAll");
        let shuffle_label = i18n::t("shufflePlay");
        let save_label = if self.saving.is_some() {
            i18n::t("loading")
        } else {
            i18n::t("saveToLocal")
        };
        let pad = tokens.space.s5;
        let play_w = ctx.text.measure(play_label, tokens.font.md).width + pad;
        let shuffle_w = ctx.text.measure(shuffle_label, tokens.font.md).width + pad;
        let save_w = if self.provider.is_some() {
            ctx.text.measure(save_label, tokens.font.md).width + pad
        } else {
            0.0
        };
        let mut right = rect.right();
        if save_w > 0.0 {
            let save = Rect::new(right - save_w, rect.y, save_w, button);
            if controls::button(
                ctx,
                ID_SAVE,
                save,
                save_label,
                controls::ButtonKind::Secondary,
            ) {
                self.start_save(core);
            }
            right = save.x - tokens.space.s2;
        }
        let shuffle = Rect::new(right - shuffle_w, rect.y, shuffle_w, button);
        if controls::button(
            ctx,
            ID_SHUFFLE,
            shuffle,
            shuffle_label,
            controls::ButtonKind::Secondary,
        ) {
            crate::page_search::play_tracks(core, commands, &self.tracks.items, 0);
            intent.mode = Some(PlayMode::of(data.repeat, true));
        }
        right = shuffle.x - tokens.space.s2;
        let play_all = Rect::new(right - play_w, rect.y, play_w, button);
        if controls::button(
            ctx,
            ID_PLAY_ALL,
            play_all,
            play_label,
            controls::ButtonKind::Primary,
        ) {
            crate::page_search::play_tracks(core, commands, &self.tracks.items, 0);
        }

        // 标题行：返回 + 封面 + 名称 + 曲目数。
        let cover_rect = Rect::new(back.right() + tokens.space.s2, rect.y, button, button);
        let cover_url = self
            .info
            .as_ref()
            .map(|info| info.cover_url.clone())
            .unwrap_or_default();
        pages::cover_image(ctx, cover_rect, &cover_url, covers, Icon::ListMusic);
        let title_rect = Rect::new(
            cover_rect.right() + tokens.space.s2,
            rect.y,
            (play_all.x - tokens.space.s3 - cover_rect.right() - tokens.space.s2).max(0.0),
            button,
        );
        let count = i18n::t_with("trackCount", &[("count", &self.track_count.to_string())]);
        pages::section_title(ctx, title_rect, &self.name, &count);

        let mut top = rect.y + button + tokens.space.s2;
        if let Some(info) = self.info.as_ref() {
            if !info.creator.is_empty() {
                let creator_rect = Rect::new(
                    rect.x,
                    top,
                    rect.w,
                    tokens.font.xs + tokens.space.s1,
                );
                ctx.text_left(
                    &info.creator,
                    creator_rect,
                    tokens.font.xs,
                    tokens.text_secondary,
                    Some(rect.w),
                );
                top = creator_rect.bottom();
            }
            if !info.description.is_empty() {
                let description = pages::ellipsize(
                    ctx,
                    &info.description,
                    tokens.font.xs,
                    rect.w,
                );
                let description_rect = Rect::new(
                    rect.x,
                    top,
                    rect.w,
                    tokens.font.xs + tokens.space.s2,
                );
                ctx.text_left(
                    &description,
                    description_rect,
                    tokens.font.xs,
                    tokens.text_disabled,
                    None,
                );
                top = description_rect.bottom();
            }
        }

        let body = Rect::new(rect.x, top, rect.w, (rect.bottom() - top).max(0.0));
        if body.h <= 0.0 {
            return;
        }
        if self.tracks.items.is_empty() {
            pages::state_message(
                ctx,
                body,
                self.tracks.loading,
                self.tracks.error.as_deref(),
                i18n::t("playlistEmpty"),
                Some(i18n::t("playlistEmptyHint")),
            );
            return;
        }

        let removable = self.provider.is_none();
        let row_h = tokens.control.h;
        let rows = self.tracks.items.len() + usize::from(self.tracks.has_more);
        let mut scroll_state = std::mem::take(&mut self.scroll);
        let frame = scroll::scroll_view(
            ctx,
            ID_LIST,
            body,
            &mut scroll_state,
            rows,
            row_h,
            |ctx, frame| {
                for index in frame.first..frame.end.min(rows) {
                    let row = frame.row(index, row_h);
                    if index >= self.tracks.items.len() {
                        let label = if self.tracks.loading {
                            i18n::t("loading")
                        } else {
                            i18n::t("loadMore")
                        };
                        ctx.text_centered(label, row, tokens.font.sm, tokens.text_disabled);
                        continue;
                    }
                    let track = &self.tracks.items[index];
                    let hit = pages::track_row(
                        ctx,
                        ID_LIST,
                        index,
                        row,
                        track,
                        track.id == data.track_id,
                        removable,
                        false,
                    );
                    if hit.idle() {
                        continue;
                    }
                    if hit.play {
                        crate::page_search::play_tracks(core, commands, &self.tracks.items, index);
                    }
                    if hit.enqueue {
                        commands.issue(
                            core,
                            "playback.enqueue",
                            json!({ "tracks": [track.raw.clone()] }),
                            "addedToQueue",
                            "",
                        );
                    }
                    if hit.add {
                        nav.add_track = Some(track.raw.clone());
                    }
                    if hit.remove {
                        commands.issue(
                            core,
                            "library.playlist.remove",
                            json!({ "playlistId": self.id, "trackIds": [track.id.clone()] }),
                            "removedFromPlaylist",
                            "library.playlist",
                        );
                        self.tracks.items.remove(index);
                        break;
                    }
                    if let Some(artist) = hit.artist {
                        nav.artist = Some(artist);
                    }
                }
            },
        );
        self.scroll = scroll_state;
        if frame.at_bottom && self.tracks.has_more && !self.tracks.loading {
            self.want_page = self.tracks.page + 1;
        }
    }
}

/// 歌手页跨帧状态。
#[derive(Debug, Default)]
pub struct ArtistState {
    pub provider: String,
    pub id: String,
    pub name: String,
    pub detail: Query<catalog::ArtistDetailData>,
    pub songs_scroll: ScrollState,
    pub albums_scroll: ScrollState,
}

impl ArtistState {
    pub fn open(&mut self, provider: String, id: String, name: String) {
        if self.id == id && self.provider == provider {
            return;
        }
        self.provider = provider;
        self.id = id;
        self.name = name;
        self.detail.reset();
        self.songs_scroll.scroll_to(0.0);
        self.albums_scroll.scroll_to(0.0);
    }

    pub fn update(&mut self, core: Option<&ModCore>) {
        if self.id.is_empty() {
            return;
        }
        let key = format!("catalog.artist:{}:{}", self.provider, self.id);
        let params = json!({
            "provider": self.provider,
            "artistId": self.id,
            "page": 1,
            "limit": PAGE_LIMIT,
        });
        let demo = catalog::ArtistDetailData {
            artist: catalog::ArtistInfo {
                id: self.id.clone(),
                name: self.name.clone(),
                avatar_url: catalog::demo_cover_url(),
                bio: "独立验证程序的占位歌手简介。".to_owned(),
            },
            hot_songs: catalog::demo_tracks(8),
            albums: vec![
                catalog::AlbumItem {
                    id: "1".to_owned(),
                    name: "夜航".to_owned(),
                    cover_url: catalog::demo_cover_url(),
                    track_count: 12,
                },
                catalog::AlbumItem {
                    id: "2".to_owned(),
                    name: "铜色黎明".to_owned(),
                    cover_url: catalog::demo_cover_url(),
                    track_count: 9,
                },
            ],
        };
        self.detail.load(
            core,
            &key,
            "catalog.artist",
            params,
            RequestOptions::cached(300_000),
            catalog::parse_artist,
            Some(demo),
        );
    }

    /// 画歌手页：头部 + 热门歌曲（左） + 专辑（右）。
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ctx: &mut UiCtx,
        rect: Rect,
        core: Option<&ModCore>,
        commands: &mut Commands,
        nav: &mut Nav,
        data: &Data,
        covers: &mut CoverCache,
    ) {
        let tokens = *ctx.tokens;
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let button = tokens.control.h;
        let back = Rect::new(rect.x, rect.y, button, button);
        if controls::icon_button(
            ctx,
            ID_ARTIST_BACK,
            back,
            Icon::ArrowLeft,
            controls::ButtonKind::Ghost,
            false,
        ) {
            nav.back = true;
        }
        let play_label = i18n::t("playAll");
        let play_w = ctx.text.measure(play_label, tokens.font.md).width + tokens.space.s5;
        let play = Rect::new(rect.right() - play_w, rect.y, play_w, button);
        // 标题行：返回 + 头像 + 名称。
        let avatar_rect = Rect::new(back.right() + tokens.space.s2, rect.y, button, button);
        let avatar_url = self
            .detail
            .value()
            .map(|detail| detail.artist.avatar_url.clone())
            .unwrap_or_default();
        pages::cover_image(ctx, avatar_rect, &avatar_url, covers, Icon::User);
        let title_rect = Rect::new(
            avatar_rect.right() + tokens.space.s2,
            rect.y,
            (play.x - tokens.space.s3 - avatar_rect.right() - tokens.space.s2).max(0.0),
            button,
        );
        let name = self
            .detail
            .value()
            .map(|detail| detail.artist.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.name.clone());
        pages::section_title(ctx, title_rect, &name, "");

        let mut top = rect.y + button + tokens.space.s2;
        let bio = self
            .detail
            .value()
            .map(|detail| detail.artist.bio.clone())
            .unwrap_or_default();
        if !bio.is_empty() {
            let text = pages::ellipsize(ctx, &bio, tokens.font.xs, rect.w);
            let bio_rect = Rect::new(rect.x, top, rect.w, tokens.font.xs + tokens.space.s2);
            ctx.text_left(&text, bio_rect, tokens.font.xs, tokens.text_disabled, None);
            top = bio_rect.bottom();
        }

        let body = Rect::new(rect.x, top, rect.w, (rect.bottom() - top).max(0.0));
        if body.h <= 0.0 {
            return;
        }
        let Some(detail) = self.detail.value().cloned() else {
            pages::state_message(
                ctx,
                body,
                self.detail.loading(),
                self.detail.error(),
                i18n::t("artistUnsupported"),
                None,
            );
            return;
        };

        if !detail.hot_songs.is_empty()
            && controls::button(
                ctx,
                ID_ARTIST_PLAY,
                play,
                play_label,
                controls::ButtonKind::Primary,
            )
        {
            crate::page_search::play_tracks(core, commands, &detail.hot_songs, 0);
        }

        let gap = tokens.space.s4;
        let songs_w = ((body.w - gap) * 0.62).max(0.0);
        let songs = Rect::new(body.x, body.y, songs_w, body.h);
        let albums = Rect::new(songs.right() + gap, body.y, (body.right() - songs.right() - gap).max(0.0), body.h);

        draw_artist_songs(ctx, songs, self, &detail, core, commands, nav, data);
        draw_artist_albums(ctx, albums, self, &detail, covers);
    }
}

/// 歌手热门歌曲。
#[allow(clippy::too_many_arguments)]
fn draw_artist_songs(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut ArtistState,
    detail: &catalog::ArtistDetailData,
    core: Option<&ModCore>,
    commands: &mut Commands,
    nav: &mut Nav,
    data: &Data,
) {
    let tokens = *ctx.tokens;
    let title_h = tokens.font.md + tokens.space.s2;
    pages::section_title(
        ctx,
        Rect::new(rect.x, rect.y, rect.w, title_h),
        i18n::t("hotSongs"),
        "",
    );
    let body = Rect::new(
        rect.x,
        rect.y + title_h,
        rect.w,
        (rect.bottom() - rect.y - title_h).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }
    if detail.hot_songs.is_empty() {
        pages::message(ctx, body, i18n::t("hotSongsEmpty"), None);
        return;
    }
    let row_h = tokens.control.h;
    let rows = detail.hot_songs.len();
    let mut scroll_state = std::mem::take(&mut state.songs_scroll);
    scroll::scroll_view(
        ctx,
        ID_ARTIST_SONGS,
        body,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                let track = &detail.hot_songs[index];
                let hit = pages::track_row(
                    ctx,
                    ID_ARTIST_SONGS,
                    index,
                    row,
                    track,
                    track.id == data.track_id,
                    false,
                    false,
                );
                if hit.idle() {
                    continue;
                }
                if hit.play {
                    crate::page_search::play_tracks(core, commands, &detail.hot_songs, index);
                }
                if hit.enqueue {
                    commands.issue(
                        core,
                        "playback.enqueue",
                        json!({ "tracks": [track.raw.clone()] }),
                        "addedToQueue",
                        "",
                    );
                }
                if hit.add {
                    nav.add_track = Some(track.raw.clone());
                }
            }
        },
    );
    state.songs_scroll = scroll_state;
}

/// 歌手专辑：后端没有专辑详情接口，只展示。
fn draw_artist_albums(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut ArtistState,
    detail: &catalog::ArtistDetailData,
    covers: &mut CoverCache,
) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 {
        return;
    }
    let title_h = tokens.font.md + tokens.space.s2;
    pages::section_title(
        ctx,
        Rect::new(rect.x, rect.y, rect.w, title_h),
        i18n::t("albums"),
        "",
    );
    let body = Rect::new(
        rect.x,
        rect.y + title_h,
        rect.w,
        (rect.bottom() - rect.y - title_h).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }
    if detail.albums.is_empty() {
        pages::message(ctx, body, i18n::t("albumsEmpty"), None);
        return;
    }
    let row_h = tokens.control.h;
    let rows = detail.albums.len();
    let mut scroll_state = std::mem::take(&mut state.albums_scroll);
    scroll::scroll_view(
        ctx,
        ID_ARTIST_ALBUMS,
        body,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                let album = &detail.albums[index];
                let size = tokens.font.lg;
                pages::cover_image(
                    ctx,
                    Rect::new(
                        row.x + tokens.space.s2,
                        row.y + (row.h - size) * 0.5,
                        size,
                        size,
                    ),
                    &album.cover_url,
                    covers,
                    Icon::Disc3,
                );
                let count = i18n::t_with(
                    "trackCount",
                    &[("count", &album.track_count.to_string())],
                );
                let count_w = ctx.text.measure(&count, tokens.font.xs).width;
                ctx.text_right(
                    &count,
                    Rect::new(row.right() - count_w - tokens.space.s2, row.y, count_w, row.h),
                    tokens.font.xs,
                    tokens.text_disabled,
                );
                let text_rect = Rect::new(
                    row.x + tokens.space.s2 + size + tokens.space.s2,
                    row.y,
                    (row.w - size - count_w - tokens.space.s5).max(0.0),
                    row.h,
                );
                ctx.text_left(
                    &album.name,
                    text_rect,
                    tokens.font.md,
                    tokens.text_secondary,
                    Some(text_rect.w),
                );
            }
        },
    );
    state.albums_scroll = scroll_state;
}
