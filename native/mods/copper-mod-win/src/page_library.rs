//! 资料库页：本地歌单（新建 / 重命名 / 删除）、喜欢、最近播放。
//!
//! 歌单列表复用 `RpcView` 的 `library.playlists` 缓存（侧栏与搜索的歌单栏共用），
//! 写操作成功后由 `Commands` 作废该缓存前缀。

use crate::catalog::{self, Commands, PageState, TrackItem};
use crate::overlay_data::{PlaylistItem, RpcView};
use crate::page_search::play_values;
use crate::pages::{self, Nav};
use copper_mod_core::{ModCore, RequestOptions};
use copper_mod_render::components::{
    controls, input, scroll, ScrollState, TextInput, UiCtx, WidgetId,
};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;
use serde_json::{json, Value};

const ID_TABS: WidgetId = WidgetId::new(800);
const ID_CREATE_INPUT: WidgetId = WidgetId::new(801);
const ID_CREATE: WidgetId = WidgetId::new(802);
const ID_PLAYLISTS: WidgetId = WidgetId::new(803);
const ID_FAVORITES: WidgetId = WidgetId::new(804);
const ID_HISTORY: WidgetId = WidgetId::new(805);
const ID_CLEAR_HISTORY: WidgetId = WidgetId::new(806);
const ID_RENAME_INPUT: WidgetId = WidgetId::new(807);

const PAGE_LIMIT: u32 = 50;

/// 资料库页跨帧状态。
#[derive(Debug, Default)]
pub struct LibraryState {
    /// 0 歌单 / 1 喜欢 / 2 最近播放。
    pub tab: usize,
    pub favorites: PageState<TrackItem>,
    pub favorites_page: u32,
    pub favorites_scroll: ScrollState,
    pub history: PageState<TrackItem>,
    pub history_page: u32,
    pub history_scroll: ScrollState,
    pub playlists_scroll: ScrollState,
    /// 新建歌单的输入框。
    pub create_input: TextInput,
    /// 正在重命名的歌单 id。
    pub rename_id: Option<String>,
    pub rename_input: TextInput,
}

impl LibraryState {
    /// 每帧请求数据。
    pub fn update(&mut self, core: Option<&ModCore>) {
        if self.tab == 1 {
            if self.favorites_page == 0 {
                self.favorites_page = 1;
            }
            let key = format!("library.favorites.list:{}", self.favorites_page);
            let params = json!({ "page": self.favorites_page, "limit": PAGE_LIMIT });
            let demo = (self.favorites_page == 1)
                .then(|| catalog::PageResult::new(catalog::demo_tracks(8), false));
            self.favorites.load(
                core,
                &key,
                "library.favorites.list",
                params,
                RequestOptions::cached(60_000),
                self.favorites_page,
                catalog::parse_track_page,
                |_| {},
                demo,
            );
        }
        if self.tab == 2 {
            if self.history_page == 0 {
                self.history_page = 1;
            }
            let key = format!("library.history.list:{}", self.history_page);
            let params = json!({ "page": self.history_page, "limit": PAGE_LIMIT });
            let demo = (self.history_page == 1)
                .then(|| catalog::PageResult::new(catalog::demo_tracks(6), false));
            self.history.load(
                core,
                &key,
                "library.history.list",
                params,
                RequestOptions::cached(30_000),
                self.history_page,
                catalog::parse_track_page,
                |_| {},
                demo,
            );
        }
    }
}

/// 画资料库页。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut LibraryState,
    rpc: &RpcView,
    commands: &mut Commands,
    nav: &mut Nav,
    current_track: &str,
) {
    let tokens = *ctx.tokens;
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let tabs_w = (tokens.space.s6 * 8.0).min(rect.w);
    let tabs = Rect::new(rect.x, rect.y, tabs_w, tokens.control.h);
    let labels = [
        i18n::t("localPlaylists"),
        i18n::t("favorites"),
        i18n::t("recentPlayed"),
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
    match state.tab {
        0 => draw_playlists(ctx, body, core, state, rpc, commands, nav),
        1 => {
            let (more, unlike) = draw_tracks(
                ctx,
                body,
                core,
                commands,
                nav,
                current_track,
                &state.favorites,
                &mut state.favorites_scroll,
                ID_FAVORITES,
                true,
            );
            if let Some(index) = unlike {
                state.favorites.items.remove(index);
            }
            if more {
                state.favorites_page = state.favorites.page + 1;
            }
        }
        _ => draw_history(ctx, body, core, state, commands, nav, current_track),
    }
}

/// 本地歌单：新建输入框 + 列表（重命名 / 删除）。
fn draw_playlists(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut LibraryState,
    rpc: &RpcView,
    commands: &mut Commands,
    nav: &mut Nav,
) {
    let tokens = *ctx.tokens;
    // 新建：输入框 + 按钮。
    let create_label = i18n::t("createPlaylist");
    let create_w = ctx.text.measure(create_label, tokens.font.md).width + tokens.space.s5;
    let button = Rect::new(rect.right() - create_w, rect.y, create_w, tokens.control.h);
    let input_rect = Rect::new(
        rect.x,
        rect.y,
        (button.x - tokens.space.s2 - rect.x).max(0.0),
        tokens.control.h,
    );
    let keys = ctx.keys;
    let outcome = input::text_input(
        ctx,
        ID_CREATE_INPUT,
        input_rect,
        &mut state.create_input,
        i18n::t("newPlaylistName"),
        Icon::Plus,
        keys,
    );
    let submitted = outcome.submitted;
    if submitted || controls::button(ctx, ID_CREATE, button, create_label, controls::ButtonKind::Primary)
    {
        let name = state.create_input.text.trim().to_owned();
        if !name.is_empty() {
            commands.issue(
                core,
                "library.playlist.create",
                json!({ "name": name }),
                "playlistCreated",
                "library.playlists",
            );
            state.create_input = TextInput::new(String::new());
        }
    }

    let body = Rect::new(
        rect.x,
        input_rect.bottom() + tokens.space.s3,
        rect.w,
        (rect.bottom() - input_rect.bottom() - tokens.space.s3).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }
    if let Some(error) = rpc.playlists_error() {
        pages::message(ctx, body, i18n::t("loadFailed"), Some(error));
        return;
    }
    if !rpc.playlists_ready() {
        pages::message(ctx, body, i18n::t("loading"), None);
        return;
    }
    let playlists = rpc.playlists();
    if playlists.is_empty() {
        pages::message(
            ctx,
            body,
            i18n::t("noLocalPlaylists"),
            Some(i18n::t("noLocalPlaylistsHint")),
        );
        return;
    }

    let row_h = tokens.control.h;
    let rows = playlists.len();
    let mut scroll_state = std::mem::take(&mut state.playlists_scroll);
    scroll::scroll_view(
        ctx,
        ID_PLAYLISTS,
        body,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                let item = &playlists[index];
                if state.rename_id.as_deref() == Some(item.id.as_str()) {
                    draw_rename_row(ctx, row, core, state, commands, item);
                    continue;
                }
                let hit = ctx.interact(ID_PLAYLISTS.child(index as u64), row);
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
                // 行尾：删除 / 重命名。
                let button_size = tokens.control.h_sm;
                let button_y = row.y + (row.h - button_size) * 0.5;
                let delete = Rect::new(
                    row.right() - button_size - tokens.space.s2,
                    button_y,
                    button_size,
                    button_size,
                );
                let delete_hit = ctx.interact(ID_PLAYLISTS.child(1_000 + index as u64), delete);
                ctx.icon(
                    Icon::Trash2,
                    delete.inset(button_size * 0.2),
                    if delete_hit.hovered {
                        tokens.danger
                    } else {
                        tokens.text_secondary
                    },
                );
                let rename = Rect::new(
                    delete.x - button_size - tokens.space.s1,
                    button_y,
                    button_size,
                    button_size,
                );
                let rename_hit = ctx.interact(ID_PLAYLISTS.child(2_000 + index as u64), rename);
                ctx.icon(
                    Icon::Pencil,
                    rename.inset(button_size * 0.2),
                    if rename_hit.hovered {
                        tokens.accent
                    } else {
                        tokens.text_secondary
                    },
                );
                let count = i18n::t_with(
                    "trackCount",
                    &[("count", &item.track_count.to_string())],
                );
                let count_w = ctx.text.measure(&count, tokens.font.xs).width;
                ctx.text_right(
                    &count,
                    Rect::new(
                        rename.x - count_w - tokens.space.s2,
                        row.y,
                        count_w,
                        row.h,
                    ),
                    tokens.font.xs,
                    tokens.text_disabled,
                );
                let text_rect = Rect::new(
                    row.x + tokens.space.s3 + size + tokens.space.s2,
                    row.y,
                    (rename.x - count_w - tokens.space.s4 - row.x - size - tokens.space.s3)
                        .max(0.0),
                    row.h,
                );
                ctx.text_left(
                    &item.name,
                    text_rect,
                    tokens.font.md,
                    tokens.text,
                    Some(text_rect.w),
                );
                if delete_hit.clicked {
                    commands.issue(
                        core,
                        "library.playlist.delete",
                        json!({ "playlistId": item.id }),
                        "playlistDeleted",
                        "library.playlists",
                    );
                } else if rename_hit.clicked {
                    state.rename_id = Some(item.id.clone());
                    state.rename_input = TextInput::new(item.name.clone());
                } else if hit.clicked {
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
    state.playlists_scroll = scroll_state;
}

/// 重命名行：输入框 + 确定 / 取消。
fn draw_rename_row(
    ctx: &mut UiCtx,
    row: Rect,
    core: Option<&ModCore>,
    state: &mut LibraryState,
    commands: &mut Commands,
    item: &PlaylistItem,
) {
    let tokens = *ctx.tokens;
    let confirm_label = i18n::t("confirm");
    let cancel_label = i18n::t("cancel");
    let confirm_w = ctx.text.measure(confirm_label, tokens.font.sm).width + tokens.space.s4;
    let cancel_w = ctx.text.measure(cancel_label, tokens.font.sm).width + tokens.space.s4;
    let cancel = Rect::new(row.right() - cancel_w, row.y, cancel_w, row.h);
    let confirm = Rect::new(cancel.x - confirm_w - tokens.space.s2, row.y, confirm_w, row.h);
    let input_rect = Rect::new(
        row.x,
        row.y,
        (confirm.x - tokens.space.s2 - row.x).max(0.0),
        row.h,
    );
    let keys = ctx.keys;
    let outcome = input::text_input(
        ctx,
        ID_RENAME_INPUT,
        input_rect,
        &mut state.rename_input,
        i18n::t("newPlaylistName"),
        Icon::Pencil,
        keys,
    );
    let confirm_clicked = controls::button(
        ctx,
        ID_RENAME_INPUT.child(1),
        confirm,
        confirm_label,
        controls::ButtonKind::Primary,
    );
    let cancel_clicked = controls::button(
        ctx,
        ID_RENAME_INPUT.child(2),
        cancel,
        cancel_label,
        controls::ButtonKind::Ghost,
    );
    let name = state.rename_input.text.trim().to_owned();
    if (confirm_clicked || outcome.submitted) && !name.is_empty() {
        commands.issue(
            core,
            "library.playlist.rename",
            json!({ "playlistId": item.id, "name": name }),
            "playlistRenamed",
            "library.playlists",
        );
        state.rename_id = None;
    } else if cancel_clicked || outcome.cancelled {
        state.rename_id = None;
    }
}

/// 曲目列表（喜欢 / 最近播放共用）。返回（是否要加载下一页，要取消喜欢的行下标）。
#[allow(clippy::too_many_arguments)]
fn draw_tracks(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    commands: &mut Commands,
    nav: &mut Nav,
    current_track: &str,
    list: &PageState<TrackItem>,
    scroll_state: &mut ScrollState,
    id: WidgetId,
    favorites: bool,
) -> (bool, Option<usize>) {
    let tokens = *ctx.tokens;
    if list.items.is_empty() {
        let (title, hint) = if favorites {
            (i18n::t("favoritesEmpty"), i18n::t("favoritesEmptyHint"))
        } else {
            (i18n::t("historyEmpty"), i18n::t("historyEmptyHint"))
        };
        pages::state_message(
            ctx,
            rect,
            list.loading,
            list.error.as_deref(),
            title,
            Some(hint),
        );
        return (false, None);
    }
    let row_h = tokens.control.h;
    let rows = list.items.len() + usize::from(list.has_more);
    let mut unlike_index = None;
    let frame = scroll::scroll_view(ctx, id, rect, scroll_state, rows, row_h, |ctx, frame| {
        for index in frame.first..frame.end.min(rows) {
            let row = frame.row(index, row_h);
            if index >= list.items.len() {
                let label = if list.loading {
                    i18n::t("loading")
                } else {
                    i18n::t("loadMore")
                };
                ctx.text_centered(label, row, tokens.font.sm, tokens.text_disabled);
                continue;
            }
            let track = &list.items[index];
            let hit = pages::track_row(
                ctx,
                id,
                index,
                row,
                track,
                track.id == current_track,
                false,
                favorites,
            );
            if hit.idle() {
                continue;
            }
            if hit.play {
                let values: Vec<Value> = list.items.iter().map(|track| track.raw.clone()).collect();
                play_values(core, commands, values, index);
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
            if hit.unlike {
                commands.issue(
                    core,
                    "library.favorites.set",
                    json!({ "track": track.raw.clone(), "liked": false }),
                    "removedFromFavorites",
                    "library.favorites",
                );
                unlike_index = Some(index);
            }
            if let Some(artist) = hit.artist {
                nav.artist = Some(artist);
            }
        }
    });
    let more = frame.at_bottom && list.has_more && !list.loading;
    (more, unlike_index)
}

/// 最近播放：标题栏带「清空记录」。
#[allow(clippy::too_many_arguments)]
fn draw_history(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    state: &mut LibraryState,
    commands: &mut Commands,
    nav: &mut Nav,
    current_track: &str,
) {
    let tokens = *ctx.tokens;
    let clear_label = i18n::t("clearHistory");
    let clear_w = ctx.text.measure(clear_label, tokens.font.sm).width + tokens.space.s4;
    let clear = Rect::new(
        rect.right() - clear_w,
        rect.y,
        clear_w,
        tokens.control.h_sm,
    );
    if controls::button(
        ctx,
        ID_CLEAR_HISTORY,
        clear,
        clear_label,
        controls::ButtonKind::Secondary,
    ) {
        commands.issue(
            core,
            "library.history.clear",
            json!({}),
            "historyCleared",
            "library.history",
        );
        state.history.reset();
        state.history_page = 0;
    }
    let body = Rect::new(
        rect.x,
        clear.bottom() + tokens.space.s2,
        rect.w,
        (rect.bottom() - clear.bottom() - tokens.space.s2).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }
    let (more, _) = draw_tracks(
        ctx,
        body,
        core,
        commands,
        nav,
        current_track,
        &state.history,
        &mut state.history_scroll,
        ID_HISTORY,
        false,
    );
    if more {
        state.history_page = state.history.page + 1;
    }
}
