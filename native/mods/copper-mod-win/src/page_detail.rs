//! 歌单详情页与歌手页。
//!
//! 平台歌单走 `catalog.playlist`（带详情与分页曲目），本地歌单走
//! `library.playlist.tracks`（后端不返回歌单详情，名称与曲目数由侧栏列表带入）。
//! 歌手页走 `catalog.artist`，目前只有网易云支持。

use crate::catalog::{self, CatalogPlaylist, Commands, PageState, Query, TrackItem};
use crate::images::CoverCache;
use crate::overlay_data::{Data, Feedback, Intent, PlayMode};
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
/// 按下后移动超过该距离才算拖动，否则算点击。
const DRAG_THRESHOLD: f32 = 4.0;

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
    /// 拖动排序的源行；`None` 表示没有按下。
    drag_from: Option<usize>,
    /// 按下时的指针 y。
    drag_start_y: f32,
    /// 是否已进入拖动（移动超过阈值）。
    dragging: bool,
    /// 当前落点行。
    drag_to: usize,
    /// 在途的排序命令 key。
    reorders: Vec<String>,
    /// 换歌单后作废上一张歌单在途的排序命令。
    stale_keys: Vec<String>,
    /// 第一条排序命令发出前的曲目顺序：命令失败时整体回滚。
    reorder_snapshot: Option<Vec<TrackItem>>,
    reorder_seq: u64,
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
        // 上一张歌单在途的排序命令结果已经用不上：挪进待作废列表，不回滚到新歌单上。
        self.stale_keys.append(&mut self.reorders);
        self.reorder_snapshot = None;
        self.reset_drag();
    }

    fn reset_drag(&mut self) {
        self.drag_from = None;
        self.dragging = false;
        self.drag_to = 0;
    }

    /// 每帧请求数据。
    pub fn update(&mut self, core: Option<&ModCore>, commands: &mut Commands) {
        if let Some(core) = core {
            for key in std::mem::take(&mut self.stale_keys) {
                core.invalidate(&key);
            }
        } else {
            self.stale_keys.clear();
        }
        self.settle_reorder(core, commands);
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

    /// 拖动结束后落一次排序：先本地乐观调整顺序，再发 `library.playlist.reorder`。
    ///
    /// 只有本地歌单能排序（平台歌单的顺序由平台决定）。命令失败时整体回滚到
    /// 第一条排序命令发出前的顺序。
    fn start_reorder(
        &mut self,
        core: Option<&ModCore>,
        commands: &mut Commands,
        from: usize,
        to: usize,
    ) {
        let len = self.tracks.items.len();
        if from >= len || to >= len || from == to {
            return;
        }
        if self.reorder_snapshot.is_none() {
            self.reorder_snapshot = Some(self.tracks.items.clone());
        }
        let item = self.tracks.items.remove(from);
        self.tracks.items.insert(to, item);
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            if let Some(snapshot) = self.reorder_snapshot.take() {
                self.tracks.items = snapshot;
            }
            commands.push(Feedback::error(Some(i18n::t("backendUnavailable"))));
            return;
        };
        self.reorder_seq = self.reorder_seq.wrapping_add(1);
        let key = format!("cmd:reorder:{}", self.reorder_seq);
        core.request(
            &key,
            "library.playlist.reorder",
            json!({ "playlistId": self.id, "from": from, "to": to }),
            RequestOptions::command(),
        );
        self.reorders.push(key);
    }

    /// 结算在途的排序命令：失败整体回滚，成功后作废本地歌单曲目缓存并回到第 1 页，
    /// 让列表以后端顺序为准。
    fn settle_reorder(&mut self, core: Option<&ModCore>, commands: &mut Commands) {
        if self.reorders.is_empty() {
            return;
        }
        let Some(core) = core else {
            self.reorders.clear();
            self.reorder_snapshot = None;
            return;
        };
        let mut finished = Vec::new();
        for (index, key) in self.reorders.iter().enumerate() {
            if let Poll::Ready(entry) = core.poll(key) {
                finished.push((index, entry.error.clone()));
            }
        }
        for (index, error) in finished.into_iter().rev() {
            let key = self.reorders.remove(index);
            core.invalidate(&key);
            match error {
                Some(error) => {
                    if let Some(snapshot) = self.reorder_snapshot.take() {
                        self.tracks.items = snapshot;
                    }
                    self.reorders.clear();
                    commands.push(Feedback::error(Some(&error)));
                }
                None => {
                    if self.reorders.is_empty() {
                        self.reorder_snapshot = None;
                        core.invalidate_prefix("library.playlist.tracks");
                        self.want_page = 1;
                        commands.push(Feedback::success(i18n::t("playlistReordered")));
                    }
                }
            }
        }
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
        let cover_side = tokens.control.h_lg;
        let cover_rect = Rect::new(
            back.right() + tokens.space.s2,
            rect.y,
            cover_side,
            cover_side,
        );
        let cover_url = self
            .info
            .as_ref()
            .map(|info| info.cover_url.clone())
            .unwrap_or_default();
        pages::cover_image(ctx, cover_rect, &cover_url, covers, Icon::ListMusic);
        let title_w =
            (play_all.x - tokens.space.s3 - cover_rect.right() - tokens.space.s2).max(0.0);
        let title_h = tokens.font.xl + tokens.space.s1;
        let title_rect = Rect::new(
            cover_rect.right() + tokens.space.s3,
            rect.y,
            title_w,
            title_h,
        );
        ctx.text_left(
            &self.name,
            title_rect,
            tokens.font.xl,
            tokens.text,
            Some(title_w),
        );
        let count = i18n::t_with("trackCount", &[("count", &self.track_count.to_string())]);
        let count_rect = Rect::new(
            title_rect.x,
            title_rect.bottom(),
            title_w,
            tokens.font.sm + tokens.space.s1,
        );
        ctx.text_left(
            &count,
            count_rect,
            tokens.font.sm,
            tokens.text_secondary,
            Some(title_w),
        );

        let mut top = cover_rect.bottom() + tokens.space.s3;
        if let Some(info) = self.info.as_ref() {
            if !info.creator.is_empty() {
                let creator_rect = Rect::new(
                    rect.x,
                    top,
                    rect.w,
                    tokens.font.sm + tokens.space.s1,
                );
                ctx.text_left(
                    &info.creator,
                    creator_rect,
                    tokens.font.sm,
                    tokens.text_secondary,
                    Some(rect.w),
                );
                top = creator_rect.bottom();
            }
            if !info.description.is_empty() {
                let description = pages::ellipsize(
                    ctx,
                    &info.description,
                    tokens.font.sm,
                    rect.w,
                );
                let description_rect = Rect::new(
                    rect.x,
                    top,
                    rect.w,
                    tokens.font.sm + tokens.space.s2,
                );
                ctx.text_left(
                    &description,
                    description_rect,
                    tokens.font.sm,
                    tokens.text_secondary,
                    None,
                );
                top = description_rect.bottom();
            }
        }

        let removable = self.provider.is_none();
        // 只有本地歌单能拖动排序；平台歌单的顺序由平台决定。
        let sortable = removable && self.tracks.items.len() > 1;
        if sortable {
            let hint_rect = Rect::new(
                rect.x,
                top,
                rect.w,
                tokens.font.xs + tokens.space.s2,
            );
            ctx.text_left(
                i18n::t("reorderHint"),
                hint_rect,
                tokens.font.xs,
                tokens.text_disabled,
                None,
            );
            top = hint_rect.bottom();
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

        let row_h = tokens.control.h;
        let rows = self.tracks.items.len() + usize::from(self.tracks.has_more);
        let drag_from = self.drag_from;
        let dragging = self.dragging;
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
                    if dragging && drag_from == Some(index) {
                        // 拖动中的源行只留一块占位，实际内容跟着指针画。
                        ctx.fill(row, tokens.radius.md, tokens.active);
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
                    // 拖动期间整张列表都不响应点击，避免松手时误触发播放。
                    if hit.idle() || dragging {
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

        // 拖动状态机：按下记源行，移动超过阈值进入拖动，松手落到目标行。
        let item_rows = self.tracks.items.len();
        if sortable && item_rows > 1 {
            let pointer = ctx.pointer;
            let row_at = |y: f32| -> usize {
                (((y - body.y + frame.offset) / row_h).floor().max(0.0) as usize)
                    .min(item_rows - 1)
            };
            if pointer.pressed && body.contains(pointer.x, pointer.y) {
                let index = row_at(pointer.y);
                let row = frame.row(index, row_h);
                // 行尾是按钮区（移除 / 加入歌单 / 加入队列），不在那里启动拖动。
                let buttons_left = row.right() - tokens.control.h_sm * 4.0 - tokens.space.s4;
                if pointer.x < buttons_left {
                    self.drag_from = Some(index);
                    self.drag_start_y = pointer.y;
                    self.drag_to = index;
                    self.dragging = false;
                }
            }
            if let Some(from) = self.drag_from {
                if pointer.down {
                    if (pointer.y - self.drag_start_y).abs() > DRAG_THRESHOLD {
                        self.dragging = true;
                    }
                    if self.dragging {
                        self.drag_to = row_at(pointer.y);
                    }
                } else {
                    let to = self.drag_to;
                    if self.dragging && to != from {
                        self.start_reorder(core, commands, from, to);
                    }
                    self.reset_drag();
                }
            }
        } else {
            self.reset_drag();
        }

        // 拖动中的行跟着指针走，画在列表最上层。
        if self.dragging {
            if let Some(from) = self.drag_from {
                if let Some(track) = self.tracks.items.get(from) {
                    let row = Rect::new(
                        body.x,
                        (ctx.pointer.y - row_h * 0.5).clamp(body.y, body.bottom() - row_h),
                        body.w,
                        row_h,
                    );
                    ctx.clip_push(body);
                    ctx.fill(row, tokens.radius.md, tokens.surface_3);
                    draw_drag_text(ctx, row, from, track);
                    ctx.clip_pop();
                }
            }
        }
    }
}

/// 拖动中的浮动行：只画序号、标题与艺人，不带按钮，避免和点击混在一起。
fn draw_drag_text(ctx: &mut UiCtx, rect: Rect, index: usize, track: &TrackItem) {
    let tokens = *ctx.tokens;
    let index_rect = Rect::new(rect.x + tokens.space.s2, rect.y, tokens.space.s5, rect.h);
    ctx.text_left(
        &format!("{}", index + 1),
        index_rect,
        tokens.font.xs,
        tokens.text_disabled,
        None,
    );
    let text_x = index_rect.right() + tokens.space.s2;
    let text_w = (rect.right() - tokens.space.s3 - text_x).max(0.0);
    let title_w = text_w * 0.5;
    ctx.text_left(
        track.title_or_placeholder(),
        Rect::new(text_x, rect.y, title_w, rect.h),
        tokens.font.md,
        tokens.text,
        Some(title_w),
    );
    let artist_x = text_x + title_w + tokens.space.s2;
    let artist_w = (rect.right() - tokens.space.s3 - artist_x).max(0.0);
    ctx.text_left(
        track.artists_or_placeholder(),
        Rect::new(artist_x, rect.y, artist_w, rect.h),
        tokens.font.sm,
        tokens.text_disabled,
        Some(artist_w),
    );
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
        let avatar_side = tokens.control.h_lg;
        let avatar_rect = Rect::new(
            back.right() + tokens.space.s2,
            rect.y,
            avatar_side,
            avatar_side,
        );
        let avatar_url = self
            .detail
            .value()
            .map(|detail| detail.artist.avatar_url.clone())
            .unwrap_or_default();
        pages::cover_image(ctx, avatar_rect, &avatar_url, covers, Icon::User);
        let title_w = (play.x - tokens.space.s3 - avatar_rect.right() - tokens.space.s3).max(0.0);
        let title_rect = Rect::new(
            avatar_rect.right() + tokens.space.s3,
            rect.y,
            title_w,
            tokens.font.xl + tokens.space.s1,
        );
        let name = self
            .detail
            .value()
            .map(|detail| detail.artist.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.name.clone());
        ctx.text_left(&name, title_rect, tokens.font.xl, tokens.text, Some(title_w));

        let mut top = avatar_rect.bottom() + tokens.space.s3;
        let bio = self
            .detail
            .value()
            .map(|detail| detail.artist.bio.clone())
            .unwrap_or_default();
        if !bio.is_empty() {
            let text = pages::ellipsize(ctx, &bio, tokens.font.sm, rect.w);
            let bio_rect = Rect::new(rect.x, top, rect.w, tokens.font.sm + tokens.space.s2);
            ctx.text_left(&text, bio_rect, tokens.font.sm, tokens.text_secondary, None);
            top = bio_rect.bottom() + tokens.space.s2;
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
