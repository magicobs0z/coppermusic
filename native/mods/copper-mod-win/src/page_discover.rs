//! 发现页：音源切换 + 主页推荐（`catalog.home`）+ 排行榜（`catalog.leaderboards` /
//! `catalog.leaderboard`）。
//!
//! 主页分区的高度不固定（标题行、曲目行、歌单卡片网格混排），所以这里用变高滚动：
//! 先算出每一行的矩形，再只画与可视区相交的部分。

use crate::catalog::{
    self, Board, CatalogPlaylist, Commands, HomeItem, HomeSection, IdName, PageState,
    ProvidersState, Query, TrackItem,
};
use crate::images::CoverCache;
use crate::page_search::play_values;
use crate::pages::{self, Nav};
use copper_mod_core::{ModCore, RequestOptions};
use copper_mod_render::components::{controls, scroll, ScrollState, UiCtx, WidgetId};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;
use serde_json::{json, Value};

const ID_PROVIDERS: WidgetId = WidgetId::new(700);
const ID_TABS: WidgetId = WidgetId::new(701);
const ID_HOME: WidgetId = WidgetId::new(702);
const ID_BOARDS: WidgetId = WidgetId::new(703);
const ID_BOARD_BACK: WidgetId = WidgetId::new(704);
const ID_BOARD_LIST: WidgetId = WidgetId::new(705);
const ID_SQUARE_SORTS: WidgetId = WidgetId::new(706);
const ID_SQUARE_TAGS: WidgetId = WidgetId::new(707);
const ID_SQUARE: WidgetId = WidgetId::new(708);

/// 歌单卡片宽度与高度（布局常量）。
const CARD_W: f32 = 176.0;
const CARD_H: f32 = 64.0;
/// 榜单每页条数。
const BOARD_LIMIT: u32 = 50;
/// 歌单广场每页条数。
const SQUARE_LIMIT: u32 = 30;
/// 广场标签最多显示两行（后端把全部分类展平，太多时只露出前两行）。
const TAG_ROWS: f32 = 2.0;

/// 发现页跨帧状态。
#[derive(Debug, Default)]
pub struct DiscoverState {
    /// 0 推荐 / 1 榜单 / 2 歌单广场。
    pub tab: usize,
    pub home: Query<Vec<HomeSection>>,
    pub home_scroll: ScrollState,
    pub boards: Query<Vec<Board>>,
    pub boards_scroll: ScrollState,
    /// 选中的榜单 id；`None` 表示在榜单列表。
    pub board_id: Option<String>,
    pub board_title: String,
    pub board_tracks: PageState<TrackItem>,
    pub board_page: u32,
    pub board_scroll: ScrollState,
    /// 歌单广场：分页歌单 + 后端给的排序项与标签。
    pub square: PageState<CatalogPlaylist>,
    pub square_page: u32,
    pub square_scroll: ScrollState,
    pub square_sorts: Vec<IdName>,
    pub square_tags: Vec<IdName>,
    /// 选中的排序项 / 标签 id；`None` 表示后端默认排序 / 全部标签。
    pub square_sort: Option<String>,
    pub square_tag: Option<String>,
    /// 上一次请求用的音源 id：换音源时重置列表。
    provider: String,
}

impl DiscoverState {
    /// 每帧请求数据。
    pub fn update(&mut self, core: Option<&ModCore>, providers: &ProvidersState) {
        let Some(provider) = providers.current_id() else {
            return;
        };
        if provider != self.provider {
            self.provider = provider.clone();
            self.home.reset();
            self.boards.reset();
            self.board_id = None;
            self.board_title.clear();
            self.board_tracks.reset();
            self.board_page = 0;
            self.home_scroll.scroll_to(0.0);
            self.boards_scroll.scroll_to(0.0);
            self.board_scroll.scroll_to(0.0);
            self.reset_square();
        }

        let home_key = format!("catalog.home:{provider}");
        self.home.load(
            core,
            &home_key,
            "catalog.home",
            json!({ "provider": provider }),
            RequestOptions::cached(120_000),
            catalog::parse_home,
            Some(catalog::demo_home()),
        );

        let boards_key = format!("catalog.leaderboards:{provider}");
        self.boards.load(
            core,
            &boards_key,
            "catalog.leaderboards",
            json!({ "provider": provider }),
            RequestOptions::cached(120_000),
            catalog::parse_boards,
            Some(catalog::demo_boards()),
        );

        if self.square_page == 0 {
            self.square_page = 1;
        }
        let sort = self.square_sort.clone().unwrap_or_default();
        let tag = self.square_tag.clone().unwrap_or_default();
        let key = format!(
            "catalog.playlistSquare:{provider}:{sort}:{tag}:{}",
            self.square_page
        );
        let mut params = json!({
            "provider": provider,
            "page": self.square_page,
            "limit": SQUARE_LIMIT,
        });
        if !sort.is_empty() {
            params["sortId"] = json!(sort);
        }
        if !tag.is_empty() {
            params["tagId"] = json!(tag);
        }
        let demo = (self.square_page == 1).then(|| {
            catalog::PageResult::new(catalog::demo_catalog_playlists(12), false)
        });
        // 排序项与标签只在响应里给：解析时顺手取出来，页面据此画筛选胶囊。
        let mut sorts = std::mem::take(&mut self.square_sorts);
        let mut tags = std::mem::take(&mut self.square_tags);
        let demo_sorts = catalog::demo_square_sorts();
        let demo_tags = catalog::demo_square_tags();
        let is_demo = core.is_none();
        self.square.load(
            core,
            &key,
            "catalog.playlistSquare",
            params,
            RequestOptions::cached(120_000),
            self.square_page,
            catalog::parse_playlist_square,
            |value| {
                sorts = catalog::parse_id_names(value, "sorts");
                tags = catalog::parse_id_names(value, "tags");
            },
            demo,
        );
        if is_demo {
            sorts = demo_sorts;
            tags = demo_tags;
        }
        self.square_sorts = sorts;
        self.square_tags = tags;

        let Some(board_id) = self.board_id.clone() else {
            return;
        };
        if self.board_page == 0 {
            self.board_page = 1;
        }
        let key = format!("catalog.leaderboard:{provider}:{board_id}:{}", self.board_page);
        let params = json!({
            "provider": provider,
            "boardId": board_id,
            "page": self.board_page,
            "limit": BOARD_LIMIT,
        });
        let demo =
            (self.board_page == 1).then(|| catalog::PageResult::new(catalog::demo_tracks(10), false));
        self.board_tracks.load(
            core,
            &key,
            "catalog.leaderboard",
            params,
            RequestOptions::cached(120_000),
            self.board_page,
            catalog::parse_track_page,
            |_| {},
            demo,
        );
    }

    /// 打开某个榜单。
    pub fn open_board(&mut self, id: String, title: String) {
        self.board_id = Some(id);
        self.board_title = title;
        self.board_tracks.reset();
        self.board_page = 1;
        self.board_scroll.scroll_to(0.0);
    }

    /// 回到榜单列表。
    pub fn close_board(&mut self) {
        self.board_id = None;
        self.board_title.clear();
        self.board_tracks.reset();
        self.board_page = 0;
    }

    /// 歌单广场换筛选条件：清空已加载的页并回到顶部。
    fn reset_square(&mut self) {
        self.square.reset();
        self.square_page = 0;
        self.square_scroll.scroll_to(0.0);
    }

    /// 选中广场的排序项（`None` 回到后端默认排序）。
    pub fn select_square_sort(&mut self, id: Option<String>) {
        if self.square_sort == id {
            return;
        }
        self.square_sort = id;
        self.reset_square();
    }

    /// 选中广场的标签（`None` 表示全部标签）。
    pub fn select_square_tag(&mut self, id: Option<String>) {
        if self.square_tag == id {
            return;
        }
        self.square_tag = id;
        self.reset_square();
    }
}


/// 画发现页。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut DiscoverState,
    providers: &mut ProvidersState,
    commands: &mut Commands,
    nav: &mut Nav,
    current_track: &str,
    covers: &mut CoverCache,
) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }

    // 音源切换。
    let labels: Vec<String> = providers
        .items()
        .iter()
        .map(|item| item.label.clone())
        .collect();
    let chip_rect = Rect::new(rect.x, rect.y, rect.w, tokens.control.h_sm);
    let selected = providers
        .current()
        .and_then(|current| labels.iter().position(|label| *label == current.label));
    if let Some(index) = pages::chips(ctx, ID_PROVIDERS, chip_rect, &labels, selected) {
        if let Some(item) = providers.items().get(index) {
            let id = item.id.clone();
            providers.select(&id);
        }
    }

    // 分栏：推荐 / 榜单 / 歌单广场。
    let tabs_w = (tokens.space.s6 * 7.5).min(rect.w);
    let tabs = Rect::new(
        rect.x,
        chip_rect.bottom() + tokens.space.s3,
        tabs_w,
        tokens.control.h,
    );
    let labels = [
        i18n::t("discoverRecommend"),
        i18n::t("discoverCharts"),
        i18n::t("discoverSquare"),
    ];
    controls::segmented(ctx, ID_TABS, tabs, &labels, &mut state.tab);

    let body = Rect::new(
        rect.x,
        tabs.bottom() + tokens.space.s3,
        rect.w,
        (rect.bottom() - tabs.bottom() - tokens.space.s3).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }
    if providers.items().is_empty() {
        pages::state_message(
            ctx,
            body,
            providers.query.loading(),
            providers.query.error(),
            i18n::t("noProviders"),
            Some(i18n::t("noProvidersHint")),
        );
        return;
    }
    match state.tab {
        0 => draw_home(
            ctx,
            body,
            core,
            state,
            providers,
            commands,
            nav,
            current_track,
            covers,
        ),
        1 => draw_charts(ctx, body, core, state, providers, commands, nav, current_track),
        _ => draw_square(ctx, body, state, providers, nav, covers),
    }
}

/// 主页推荐：变高滚动。
#[allow(clippy::too_many_arguments)]
fn draw_home(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut DiscoverState,
    providers: &ProvidersState,
    commands: &mut Commands,
    nav: &mut Nav,
    current_track: &str,
    covers: &mut CoverCache,
) {
    let tokens = *ctx.tokens;
    let Some(sections) = state.home.value() else {
        pages::state_message(
            ctx,
            rect,
            state.home.loading(),
            state.home.error(),
            i18n::t("homeEmpty"),
            Some(i18n::t("homeEmptyHint")),
        );
        return;
    };
    if sections.is_empty() {
        pages::message(ctx, rect, i18n::t("homeEmpty"), Some(i18n::t("homeEmptyHint")));
        return;
    }
    let provider = providers.current_id().unwrap_or_default();

    // 先排版：每一行的类型与高度。
    let title_h = tokens.font.md + tokens.space.s2;
    let row_h = tokens.control.h;
    let gap = tokens.space.s2;
    let columns = ((rect.w + gap) / (CARD_W + gap)).floor().max(1.0) as usize;
    let card_row_h = CARD_H + gap;
    let section_gap = tokens.space.s4;

    enum Line {
        Title(usize),
        Track(usize, usize),
        Cards(usize, usize, usize),
    }
    let mut lines: Vec<(Line, f32)> = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        lines.push((Line::Title(index), title_h));
        if section.tracks {
            for item in 0..section.items.len() {
                lines.push((Line::Track(index, item), row_h));
            }
        } else {
            let mut start = 0;
            while start < section.items.len() {
                let len = (section.items.len() - start).min(columns);
                lines.push((Line::Cards(index, start, len), card_row_h));
                start += len;
            }
        }
        lines.push((Line::Title(usize::MAX), section_gap));
    }
    let content_height: f32 = lines.iter().map(|(_, height)| *height).sum();

    let mut scroll_state = std::mem::take(&mut state.home_scroll);
    let frame = scroll::scroll_begin(ctx, rect, &mut scroll_state, content_height);
    let mut y = rect.y - frame.offset;
    for (line, height) in &lines {
        let top = y;
        y += *height;
        if top + *height < rect.y || top > rect.bottom() {
            continue;
        }
        let line_rect = Rect::new(rect.x, top, rect.w, *height);
        match line {
            Line::Title(index) => {
                if *index != usize::MAX {
                    pages::section_title(ctx, line_rect, &sections[*index].title, "");
                }
            }
            Line::Track(section, item) => {
                let HomeItem::Track(track) = &sections[*section].items[*item] else {
                    continue;
                };
                let hit = pages::track_row(
                    ctx,
                    ID_HOME,
                    *item,
                    line_rect,
                    track,
                    track.id == current_track,
                    false,
                    false,
                );
                if hit.idle() {
                    continue;
                }
                if hit.play {
                    let list: Vec<Value> = sections[*section]
                        .items
                        .iter()
                        .filter_map(|item| match item {
                            HomeItem::Track(track) => Some(track.raw.clone()),
                            HomeItem::Playlist(_) => None,
                        })
                        .collect();
                    play_values(core, commands, list, *item);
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
                if let Some(artist) = hit.artist {
                    nav.artist = Some(artist);
                }
            }
            Line::Cards(section, start, len) => {
                for offset in 0..*len {
                    let HomeItem::Playlist(playlist) = &sections[*section].items[*start + offset]
                    else {
                        continue;
                    };
                    let card = Rect::new(
                        rect.x + (CARD_W + gap) * offset as f32,
                        top,
                        CARD_W,
                        CARD_H,
                    );
                    let id = ID_HOME.child(10_000 + (*start + offset) as u64);
                    if pages::playlist_card(ctx, id, card, playlist, covers) {
                        nav.playlist = Some((
                            Some(provider.clone()),
                            playlist.id.clone(),
                            playlist.name.clone(),
                            playlist.track_count,
                        ));
                    }
                }
            }
        }
    }
    scroll::scroll_end(ctx, rect, frame, content_height);
    state.home_scroll = scroll_state;
}

/// 榜单：先列榜单，点进去看曲目（分页）。
#[allow(clippy::too_many_arguments)]
fn draw_charts(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut DiscoverState,
    providers: &ProvidersState,
    commands: &mut Commands,
    nav: &mut Nav,
    current_track: &str,
) {
    let tokens = *ctx.tokens;
    if state.board_id.is_none() {
        let Some(boards) = state.boards.value() else {
            pages::state_message(
                ctx,
                rect,
                state.boards.loading(),
                state.boards.error(),
                i18n::t("chartsEmpty"),
                Some(i18n::t("chartsEmptyHint")),
            );
            return;
        };
        if boards.is_empty() {
            pages::message(ctx, rect, i18n::t("chartsEmpty"), Some(i18n::t("chartsEmptyHint")));
            return;
        }
        let row_h = tokens.control.h;
        let rows = boards.len();
        let mut clicked = None;
        let mut scroll_state = std::mem::take(&mut state.boards_scroll);
        scroll::scroll_view(
            ctx,
            ID_BOARDS,
            rect,
            &mut scroll_state,
            rows,
            row_h,
            |ctx, frame| {
                for index in frame.first..frame.end.min(rows) {
                    let row = frame.row(index, row_h);
                    let board = &boards[index];
                    let hit = ctx.interact(ID_BOARDS.child(index as u64), row);
                    if hit.hovered {
                        ctx.fill(row, tokens.radius.md, tokens.hover);
                    }
                    let size = tokens.font.lg;
                    ctx.icon(
                        Icon::ListMusic,
                        Rect::new(
                            row.x + tokens.space.s3,
                            row.y + (row.h - size) * 0.5,
                            size,
                            size,
                        ),
                        tokens.text_secondary,
                    );
                    let text_rect = Rect::new(
                        row.x + tokens.space.s3 + size + tokens.space.s2,
                        row.y,
                        (row.w - size - tokens.space.s5).max(0.0),
                        row.h,
                    );
                    ctx.text_left(
                        &board.title,
                        text_rect,
                        tokens.font.md,
                        tokens.text,
                        Some(text_rect.w),
                    );
                    if hit.clicked {
                        clicked = Some((board.id.clone(), board.title.clone()));
                    }
                }
            },
        );
        state.boards_scroll = scroll_state;
        if let Some((id, title)) = clicked {
            state.open_board(id, title);
        }
        return;
    }

    // 榜单详情：返回 + 标题 + 曲目列表。
    let button = tokens.control.h;
    let back = Rect::new(rect.x, rect.y, button, button);
    if controls::icon_button(
        ctx,
        ID_BOARD_BACK,
        back,
        Icon::ArrowLeft,
        controls::ButtonKind::Ghost,
        false,
    ) {
        state.close_board();
        return;
    }
    let title_rect = Rect::new(
        back.right() + tokens.space.s2,
        rect.y,
        (rect.right() - back.right() - tokens.space.s2).max(0.0),
        button,
    );
    let count = state.board_tracks.items.len();
    let note = i18n::t_with("resultCount", &[("count", &count.to_string())]);
    pages::section_title(ctx, title_rect, &state.board_title, &note);

    let body = Rect::new(
        rect.x,
        back.bottom() + tokens.space.s2,
        rect.w,
        (rect.bottom() - back.bottom() - tokens.space.s2).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }
    if state.board_tracks.items.is_empty() {
        pages::state_message(
            ctx,
            body,
            state.board_tracks.loading,
            state.board_tracks.error.as_deref(),
            i18n::t("chartsEmpty"),
            Some(i18n::t("chartsEmptyHint")),
        );
        return;
    }
    let row_h = tokens.control.h;
    let rows = state.board_tracks.items.len() + usize::from(state.board_tracks.has_more);
    let mut scroll_state = std::mem::take(&mut state.board_scroll);
    let frame = scroll::scroll_view(
        ctx,
        ID_BOARD_LIST,
        body,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                if index >= state.board_tracks.items.len() {
                    let label = if state.board_tracks.loading {
                        i18n::t("loading")
                    } else {
                        i18n::t("loadMore")
                    };
                    ctx.text_centered(label, row, tokens.font.sm, tokens.text_disabled);
                    continue;
                }
                let track = &state.board_tracks.items[index];
                let hit = pages::track_row(
                    ctx,
                    ID_BOARD_LIST,
                    index,
                    row,
                    track,
                    track.id == current_track,
                    false,
                    false,
                );
                if hit.idle() {
                    continue;
                }
                if hit.play {
                    let list: Vec<Value> = state
                        .board_tracks
                        .items
                        .iter()
                        .map(|track| track.raw.clone())
                        .collect();
                    play_values(core, commands, list, index);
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
                if let Some(artist) = hit.artist {
                    nav.artist = Some(artist);
                }
            }
        },
    );
    state.board_scroll = scroll_state;
    if frame.at_bottom && state.board_tracks.has_more && !state.board_tracks.loading {
        state.board_page = state.board_tracks.page + 1;
    }
    let _ = providers;
}

/// 歌单广场：排序 / 标签胶囊（都来自响应）+ 分页歌单卡片网格。
///
/// 后端 `catalog.playlistSquare` 一次返回排序项、标签与当前页歌单，
/// 换筛选条件时清空已加载的页重新从第 1 页拉。
fn draw_square(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut DiscoverState,
    providers: &ProvidersState,
    nav: &mut Nav,
    covers: &mut CoverCache,
) {
    let tokens = *ctx.tokens;
    let provider = providers.current_id().unwrap_or_default();

    // 排序胶囊：后端默认取第一项，所以未选中时高亮第一项。
    let mut top = rect.y;
    if !state.square_sorts.is_empty() {
        let labels: Vec<String> = state
            .square_sorts
            .iter()
            .map(|item| item.name.clone())
            .collect();
        let selected = state
            .square_sort
            .as_ref()
            .and_then(|id| state.square_sorts.iter().position(|item| item.id == *id))
            .or(Some(0));
        let row = Rect::new(rect.x, top, rect.w, tokens.control.h_sm);
        if let Some(index) = pages::chips(ctx, ID_SQUARE_SORTS, row, &labels, selected) {
            let id = state.square_sorts.get(index).map(|item| item.id.clone());
            state.select_square_sort(id);
        }
        top = row.bottom() + tokens.space.s2;
    }

    // 标签胶囊：第一项是「全部」（不传 tagId）。
    if !state.square_tags.is_empty() {
        let mut labels: Vec<String> = Vec::with_capacity(state.square_tags.len() + 1);
        labels.push(i18n::t("squareAllTags").to_owned());
        labels.extend(state.square_tags.iter().map(|item| item.name.clone()));
        let selected = match state.square_tag.as_ref() {
            Some(id) => state
                .square_tags
                .iter()
                .position(|item| item.id == *id)
                .map(|index| index + 1),
            None => Some(0),
        };
        let height = tokens.control.h_sm * TAG_ROWS + tokens.space.s2 * (TAG_ROWS - 1.0);
        let row = Rect::new(rect.x, top, rect.w, height);
        if let Some(index) = pages::chips(ctx, ID_SQUARE_TAGS, row, &labels, selected) {
            let id = if index == 0 {
                None
            } else {
                state.square_tags.get(index - 1).map(|item| item.id.clone())
            };
            state.select_square_tag(id);
        }
        top = row.bottom() + tokens.space.s2;
    }

    let body = Rect::new(rect.x, top, rect.w, (rect.bottom() - top).max(0.0));
    if body.h <= 0.0 {
        return;
    }
    if state.square.items.is_empty() {
        pages::state_message(
            ctx,
            body,
            state.square.loading,
            state.square.error.as_deref(),
            i18n::t("squareEmpty"),
            Some(i18n::t("squareEmptyHint")),
        );
        return;
    }

    let gap = tokens.space.s2;
    let columns = ((body.w + gap) / (CARD_W + gap)).floor().max(1.0) as usize;
    let row_h = CARD_H + gap;
    let item_rows = (state.square.items.len() + columns - 1) / columns;
    let rows = item_rows + usize::from(state.square.has_more);
    let mut scroll_state = std::mem::take(&mut state.square_scroll);
    let frame = scroll::scroll_view(
        ctx,
        ID_SQUARE,
        body,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                if index >= item_rows {
                    let label = if state.square.loading {
                        i18n::t("loading")
                    } else {
                        i18n::t("loadMore")
                    };
                    ctx.text_centered(label, row, tokens.font.sm, tokens.text_disabled);
                    continue;
                }
                for column in 0..columns {
                    let Some(playlist) = state.square.items.get(index * columns + column) else {
                        break;
                    };
                    let card = Rect::new(
                        row.x + (CARD_W + gap) * column as f32,
                        row.y,
                        CARD_W,
                        CARD_H,
                    );
                    let id = ID_SQUARE.child((index * columns + column) as u64);
                    if pages::playlist_card(ctx, id, card, playlist, covers) {
                        nav.playlist = Some((
                            Some(provider.clone()),
                            playlist.id.clone(),
                            playlist.name.clone(),
                            playlist.track_count,
                        ));
                    }
                }
            }
        },
    );
    state.square_scroll = scroll_state;
    if frame.at_bottom && state.square.has_more && !state.square.loading {
        state.square_page = state.square.page + 1;
    }
}

