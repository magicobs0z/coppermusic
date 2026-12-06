//! 搜索页：输入框在侧栏（与本页共用同一份状态），这里负责联想、热搜与分栏结果。
//!
//! 结果分三栏：单曲来自 `catalog.search`（分页）；艺人从已加载单曲里去重得到
//! （后端没有歌手搜索接口，只有网易云曲目的艺人带 id）；歌单按名称匹配本地歌单
//! （后端没有歌单搜索接口）。

use crate::catalog::{self, Commands, PageState, Query, TrackItem};
use crate::overlay_data::RpcView;
use crate::pages::{self, Nav};
use copper_mod_core::{ModCore, RequestOptions};
use copper_mod_render::components::{
    controls, scroll, ScrollState, TextInput, UiCtx, WidgetId,
};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;
use serde_json::{json, Value};

/// 侧栏搜索框（与搜索页共用同一份输入状态）。
pub const ID_INPUT: WidgetId = WidgetId::new(400);
const ID_HOT: WidgetId = WidgetId::new(401);
const ID_SUGGEST: WidgetId = WidgetId::new(402);
const ID_TABS: WidgetId = WidgetId::new(403);
const ID_LIST: WidgetId = WidgetId::new(404);
const ID_ARTIST_LIST: WidgetId = WidgetId::new(405);
const ID_PLAYLIST_LIST: WidgetId = WidgetId::new(406);

/// 每页条数。
const PAGE_LIMIT: u32 = 30;
/// 输入后等多久才请求联想（秒）。
const SUGGEST_DELAY: f32 = 0.3;
/// 胶囊区最多显示几行。
const CHIP_ROWS: f32 = 3.0;

/// 搜索页跨帧状态。
#[derive(Debug, Default)]
pub struct SearchState {
    /// 输入框：侧栏与搜索页共用。
    pub input: TextInput,
    /// 已提交的关键词。
    pub query: String,
    /// 结果分栏：0 单曲 / 1 艺人 / 2 歌单。
    pub tab: usize,
    pub hot: Query<Vec<String>>,
    pub suggest: Query<Vec<String>>,
    pub tracks: PageState<TrackItem>,
    /// 正在等待的第几页。
    pub want_page: u32,
    pub list_scroll: ScrollState,
    pub artist_scroll: ScrollState,
    pub playlist_scroll: ScrollState,
    debounce: f32,
    last_text: String,
}

impl SearchState {
    /// 提交一个关键词：清空旧结果并从第 1 页开始。
    pub fn submit(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if self.query != text {
            self.tracks.reset();
            self.list_scroll.scroll_to(0.0);
        }
        self.query = text.to_owned();
        self.want_page = 1;
    }

    /// 清空搜索（回到热搜 / 联想）。
    pub fn clear(&mut self) {
        self.query.clear();
        self.tracks.reset();
        self.want_page = 0;
        self.list_scroll.scroll_to(0.0);
    }
}

/// 每帧请求数据：热搜、联想与当前页结果。
pub fn update(state: &mut SearchState, core: Option<&ModCore>, dt: f32) {
    if state.input.text != state.last_text {
        state.last_text = state.input.text.clone();
        state.debounce = 0.0;
        state.suggest.reset();
    } else {
        state.debounce += dt;
    }

    state.hot.load(
        core,
        "catalog.hotKeywords",
        "catalog.hotKeywords",
        json!({}),
        RequestOptions::cached(30_000),
        catalog::parse_keywords,
        Some(demo_keywords()),
    );

    let text = state.input.text.trim().to_owned();
    if !text.is_empty() && state.debounce >= SUGGEST_DELAY {
        let key = format!("catalog.suggest:{text}");
        state.suggest.load(
            core,
            &key,
            "catalog.suggest",
            json!({ "query": text }),
            RequestOptions::cached(30_000),
            catalog::parse_keywords,
            Some(Vec::new()),
        );
    }

    if !state.query.is_empty() && state.want_page > 0 {
        let key = format!("catalog.search:{}:{}", state.query, state.want_page);
        let params = json!({
            "query": state.query,
            "page": state.want_page,
            "limit": PAGE_LIMIT,
        });
        let demo = (state.want_page == 1)
            .then(|| catalog::PageResult::new(catalog::demo_tracks(12), false));
        state.tracks.load(
            core,
            &key,
            "catalog.search",
            params,
            RequestOptions::cached(60_000),
            state.want_page,
            catalog::parse_search_page,
            |_| {},
            demo,
        );
    }
}

/// 画搜索页；`rect` 是内容区（已内缩）。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut SearchState,
    rpc: &RpcView,
    commands: &mut Commands,
    nav: &mut Nav,
    current_track: &str,
) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    if state.query.is_empty() {
        draw_idle(ctx, rect, state);
        return;
    }

    // 结果头：关键词 + 分栏控件。
    let tabs_w = (tokens.space.s6 * 8.0).min(rect.w);
    let tabs = Rect::new(rect.x, rect.y, tabs_w, tokens.control.h);
    let labels = [
        i18n::t("searchSongs"),
        i18n::t("searchArtists"),
        i18n::t("searchPlaylists"),
    ];
    controls::segmented(ctx, ID_TABS, tabs, &labels, &mut state.tab);

    let count = state.tracks.items.len();
    let note = i18n::t_with("resultCount", &[("count", &count.to_string())]);
    let title_rect = Rect::new(
        tabs.right() + tokens.space.s3,
        rect.y,
        (rect.right() - tabs.right() - tokens.space.s3).max(0.0),
        tokens.control.h,
    );
    pages::section_title(ctx, title_rect, &state.query, &note);

    let body = Rect::new(
        rect.x,
        tabs.bottom() + tokens.space.s3,
        rect.w,
        (rect.bottom() - tabs.bottom() - tokens.space.s3).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }
    match state.tab {
        0 => draw_tracks(ctx, body, core, state, commands, nav, current_track),
        1 => draw_artists(ctx, body, state, nav),
        _ => draw_playlists(ctx, body, state, rpc, nav),
    }
}

/// 没有提交关键词时：热搜 + 联想。
fn draw_idle(ctx: &mut UiCtx, rect: Rect, state: &mut SearchState) {
    let tokens = *ctx.tokens;
    let title_h = tokens.font.md + tokens.space.s2;
    let chip_h = tokens.control.h_sm + tokens.space.s2;
    let block_h = title_h + chip_h * CHIP_ROWS + tokens.space.s3;

    let hot_title = Rect::new(rect.x, rect.y, rect.w, title_h);
    pages::section_title(ctx, hot_title, i18n::t("hotKeywords"), "");
    let hot_rect = Rect::new(
        rect.x,
        hot_title.bottom(),
        rect.w,
        (block_h - title_h).max(0.0),
    );
    if let Some(hot) = state.hot.value() {
        if hot.is_empty() {
            pages::message(ctx, hot_rect, i18n::t("hotKeywordsEmpty"), None);
        } else if let Some(index) = pages::chips(ctx, ID_HOT, hot_rect, hot, None) {
            let keyword = hot[index].clone();
            state.input = TextInput::new(keyword.clone());
            state.submit(&keyword);
        }
    } else {
        pages::state_message(
            ctx,
            hot_rect,
            state.hot.loading(),
            state.hot.error(),
            "",
            None,
        );
    }

    let text = state.input.text.trim();
    if text.is_empty() {
        return;
    }
    let suggest_title = Rect::new(rect.x, rect.y + block_h, rect.w, title_h);
    if suggest_title.y + title_h > rect.bottom() {
        return;
    }
    pages::section_title(ctx, suggest_title, i18n::t("searchSuggest"), "");
    let suggest_rect = Rect::new(
        rect.x,
        suggest_title.bottom(),
        rect.w,
        (rect.bottom() - suggest_title.bottom()).max(0.0),
    );
    if let Some(suggest) = state.suggest.value() {
        if suggest.is_empty() {
            pages::message(ctx, suggest_rect, i18n::t("searchSuggestEmpty"), None);
        } else if let Some(index) = pages::chips(ctx, ID_SUGGEST, suggest_rect, suggest, None) {
            let keyword = suggest[index].clone();
            state.input = TextInput::new(keyword.clone());
            state.submit(&keyword);
        }
    } else {
        pages::state_message(
            ctx,
            suggest_rect,
            state.suggest.loading(),
            state.suggest.error(),
            "",
            None,
        );
    }
}

/// 单曲结果：虚拟列表 + 到底加载下一页。
#[allow(clippy::too_many_arguments)]
fn draw_tracks(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut SearchState,
    commands: &mut Commands,
    nav: &mut Nav,
    current_track: &str,
) {
    let tokens = *ctx.tokens;
    if state.tracks.items.is_empty() {
        pages::state_message(
            ctx,
            rect,
            state.tracks.loading,
            state.tracks.error.as_deref(),
            i18n::t("searchEmpty"),
            Some(i18n::t("searchEmptyHint")),
        );
        return;
    }
    let row_h = tokens.control.h;
    let rows = state.tracks.items.len() + usize::from(state.tracks.has_more);
    let mut scroll_state = std::mem::take(&mut state.list_scroll);
    let frame = scroll::scroll_view(
        ctx,
        ID_LIST,
        rect,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                if index >= state.tracks.items.len() {
                    // 末行：加载更多。
                    let label = if state.tracks.loading {
                        i18n::t("loading")
                    } else {
                        i18n::t("loadMore")
                    };
                    ctx.text_centered(label, row, tokens.font.sm, tokens.text_disabled);
                    continue;
                }
                let track = &state.tracks.items[index];
                let hit = pages::track_row(
                    ctx,
                    ID_LIST,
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
                    play_tracks(core, commands, &state.tracks.items, index);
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
    state.list_scroll = scroll_state;
    // 滚到底且还有下一页：请求下一页。
    if frame.at_bottom && state.tracks.has_more && !state.tracks.loading {
        state.want_page = state.tracks.page + 1;
    }
}

/// 艺人结果：从已加载单曲里去重。
fn draw_artists(ctx: &mut UiCtx, rect: Rect, state: &mut SearchState, nav: &mut Nav) {
    let tokens = *ctx.tokens;
    let mut artists: Vec<(String, String, String)> = Vec::new();
    for track in &state.tracks.items {
        for (id, name) in &track.artist_links {
            if !artists.iter().any(|item| item.1 == *id) {
                artists.push((track.provider.clone(), id.clone(), name.clone()));
            }
        }
    }
    if artists.is_empty() {
        let hint = if state.tracks.items.is_empty() {
            i18n::t("searchEmpty")
        } else {
            i18n::t("artistUnsupported")
        };
        pages::message(ctx, rect, hint, Some(i18n::t("searchArtistsHint")));
        return;
    }
    let row_h = tokens.control.h;
    let rows = artists.len();
    let mut scroll_state = std::mem::take(&mut state.artist_scroll);
    scroll::scroll_view(
        ctx,
        ID_ARTIST_LIST,
        rect,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                let (provider, id, name) = &artists[index];
                let state_hit = ctx.interact(ID_ARTIST_LIST.child(index as u64), row);
                if state_hit.hovered {
                    ctx.fill(row, tokens.radius.md, tokens.hover);
                }
                let size = tokens.font.lg;
                ctx.icon(
                    Icon::MicVocal,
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
                ctx.text_left(name, text_rect, tokens.font.md, tokens.text, Some(text_rect.w));
                if state_hit.clicked {
                    nav.artist = Some((provider.clone(), id.clone(), name.clone()));
                }
            }
        },
    );
    state.artist_scroll = scroll_state;
}

/// 歌单结果：按名称匹配本地歌单（后端没有歌单搜索接口）。
fn draw_playlists(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut SearchState,
    rpc: &RpcView,
    nav: &mut Nav,
) {
    let tokens = *ctx.tokens;
    if !rpc.playlists_ready() {
        pages::state_message(
            ctx,
            rect,
            !rpc.playlists_error().is_some(),
            rpc.playlists_error(),
            "",
            None,
        );
        return;
    }
    let needle = state.query.to_lowercase();
    let matched: Vec<_> = rpc
        .playlists()
        .iter()
        .filter(|item| item.name.to_lowercase().contains(&needle))
        .collect();
    if matched.is_empty() {
        pages::message(
            ctx,
            rect,
            i18n::t("searchPlaylistsEmpty"),
            Some(i18n::t("searchPlaylistsHint")),
        );
        return;
    }
    let row_h = tokens.control.h;
    let rows = matched.len();
    let mut scroll_state = std::mem::take(&mut state.playlist_scroll);
    scroll::scroll_view(
        ctx,
        ID_PLAYLIST_LIST,
        rect,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                let item = matched[index];
                let state_hit = ctx.interact(ID_PLAYLIST_LIST.child(index as u64), row);
                if state_hit.hovered {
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
                let count = i18n::t_with(
                    "trackCount",
                    &[("count", &item.track_count.to_string())],
                );
                let count_w = ctx.text.measure(&count, tokens.font.xs).width;
                ctx.text_right(
                    &count,
                    Rect::new(row.right() - count_w - tokens.space.s3, row.y, count_w, row.h),
                    tokens.font.xs,
                    tokens.text_disabled,
                );
                let text_rect = Rect::new(
                    row.x + tokens.space.s3 + size + tokens.space.s2,
                    row.y,
                    (row.w - size - count_w - tokens.space.s5).max(0.0),
                    row.h,
                );
                ctx.text_left(
                    &item.name,
                    text_rect,
                    tokens.font.md,
                    tokens.text,
                    Some(text_rect.w),
                );
                if state_hit.clicked {
                    nav.playlist = Some((
                        None,
                        item.id.clone(),
                        item.name.clone(),
                        item.track_count,
                    ));
                }
            }
        },
    );
    state.playlist_scroll = scroll_state;
}

/// 播放一组曲目：从 `start` 开始。
pub fn play_tracks(
    core: Option<&ModCore>,
    commands: &mut Commands,
    tracks: &[TrackItem],
    start: usize,
) {
    let list: Vec<Value> = tracks.iter().map(|track| track.raw.clone()).collect();
    play_values(core, commands, list, start);
}

/// 播放一组原始 Track JSON：从 `start` 开始。
pub fn play_values(
    core: Option<&ModCore>,
    commands: &mut Commands,
    tracks: Vec<Value>,
    start: usize,
) {
    commands.issue(
        core,
        "playback.play",
        json!({ "tracks": tracks, "startIndex": start }),
        "",
        "",
    );
}

/// 没有后端时的占位热搜。
fn demo_keywords() -> Vec<String> {
    ["周杰伦", "夜航", "铜色黎明", "林深", "通勤", "白鹭"]
        .iter()
        .map(|value| (*value).to_owned())
        .collect()
}
