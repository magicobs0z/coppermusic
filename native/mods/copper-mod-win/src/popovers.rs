//! 弹层：队列、加入歌单、音质、输出设备。
//!
//! 弹层画在播放栏之上，锚定在触发按钮上方；点击弹层外部由场景装配层关闭。
//! 队列支持点击跳转、单行移除、拖动排序与清空；写操作先本地乐观更新，
//! 命令结果由 [`crate::overlay_data::RpcView`] 校正。

use crate::overlay_data::{format_time, Data, Intent, Popover, QueueView, RpcView};
use copper_mod_render::components::{controls, scroll, shell, UiCtx, ScrollState, WidgetId};
use copper_mod_render::icons::Icon;
use copper_mod_render::i18n;
use copper_mod_render::Rect;
use player_ipc::QueueItemSnapshot;

/// 弹层宽度（布局尺寸，不随主题变化）。
const POPOVER_WIDTH: f32 = 320.0;
/// 列表最多显示的行数；超出部分滚动。
const MAX_ROWS: f32 = 9.0;
/// 按下后移动超过该距离才算拖动，否则算点击。
const DRAG_THRESHOLD: f32 = 4.0;

const ID_PANEL: WidgetId = WidgetId::new(200);
const ID_CLOSE: WidgetId = WidgetId::new(201);
const ID_CLEAR: WidgetId = WidgetId::new(202);
const ID_QUEUE_LIST: WidgetId = WidgetId::new(203);
const ID_QUEUE_REMOVE: WidgetId = WidgetId::new(204);
const ID_ADD_LIST: WidgetId = WidgetId::new(205);
const ID_QUALITY_LIST: WidgetId = WidgetId::new(206);
const ID_DEVICE_LIST: WidgetId = WidgetId::new(207);

/// 弹层跨帧状态：三个列表的滚动位置与队列拖动。
#[derive(Debug, Default)]
pub struct Popovers {
    queue_scroll: ScrollState,
    add_scroll: ScrollState,
    device_scroll: ScrollState,
    /// 拖动源行；`None` 表示没有按下。
    drag_from: Option<usize>,
    /// 按下时的指针 y。
    drag_start_y: f32,
    /// 是否已进入拖动（移动超过阈值）。
    dragging: bool,
    /// 当前落点行。
    drag_to: usize,
}

impl Popovers {
    /// 弹层关闭时丢弃拖动状态，避免下次打开时残留。
    pub fn reset_drag(&mut self) {
        self.drag_from = None;
        self.dragging = false;
        self.drag_to = 0;
    }
}

/// 画一个弹层，返回它的矩形（供下一帧判断「点击外部」）。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &mut UiCtx,
    popover: Popover,
    anchor: Rect,
    bounds: Rect,
    state: &mut Popovers,
    data: &Data,
    rpc: &RpcView,
    queue: &QueueView,
    intent: &mut Intent,
) -> Rect {
    let tokens = *ctx.tokens;
    let row_h = tokens.control.h;
    let head_h = tokens.control.h;
    let rows = row_count(popover, rpc, queue);
    let list_h = (rows as f32 * row_h).clamp(row_h * 3.0, row_h * MAX_ROWS);
    let height = (head_h + tokens.space.s2 + list_h + tokens.space.s4 * 2.0).min(bounds.h);
    let width = POPOVER_WIDTH.min(bounds.w);
    let x = (anchor.right() - width).clamp(bounds.x, (bounds.right() - width).max(bounds.x));
    let y = (anchor.y - tokens.space.s2 - height).max(bounds.y);
    let rect = Rect::new(x, y, width, height);
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return rect;
    }

    ctx.input.add_region(ID_PANEL, rect);
    // 弹层浮在内容区之上：要有投影与描边，并压暗背景保证白字可读。
    let style = tokens.glass_sidebar;
    shell::glass(ctx, rect, style, 1.0, |ctx, content| {
        let tokens = *ctx.tokens;
        let head = Rect::new(content.x, content.y, content.w, head_h);
        let title = match popover {
            Popover::Queue => i18n::t("queue"),
            Popover::AddToPlaylist => i18n::t("addToPlaylist"),
            Popover::Quality => i18n::t("defaultQuality"),
            Popover::Device => i18n::t("outputDevice"),
        };
        let note = match popover {
            Popover::Queue => i18n::t_with("queueCount", &[("count", &queue.items().len().to_string())]),
            Popover::AddToPlaylist => String::new(),
            Popover::Quality => data.quality_label().to_owned(),
            Popover::Device => String::new(),
        };
        let button = tokens.control.h_sm;
        let close = Rect::new(
            head.right() - button,
            head.y + (head_h - button) * 0.5,
            button,
            button,
        );
        // 标题与备注从右往左让位：关闭按钮 → 清空按钮 → 备注 → 标题。
        let mut right = close.x - tokens.space.s2;
        if popover == Popover::Queue {
            let clear = Rect::new(
                right - button,
                head.y + (head_h - button) * 0.5,
                button,
                button,
            );
            if controls::icon_button(
                ctx,
                ID_CLEAR,
                clear,
                Icon::Trash2,
                controls::ButtonKind::Ghost,
                false,
            ) {
                intent.clear_queue = true;
            }
            right = clear.x - tokens.space.s2;
        }
        if controls::icon_button(
            ctx,
            ID_CLOSE,
            close,
            Icon::X,
            controls::ButtonKind::Ghost,
            false,
        ) {
            intent.popover_toggle = Some(popover);
        }
        if !note.is_empty() {
            let note_w = ctx.text.measure(&note, tokens.font.xs).width;
            let note_rect = Rect::new(right - note_w, head.y, note_w, head.h);
            ctx.text_right(&note, note_rect, tokens.font.xs, tokens.text_disabled);
            right = note_rect.x - tokens.space.s2;
        }
        let title_w = (right - head.x).max(0.0);
        ctx.text_left(
            title,
            Rect::new(head.x, head.y, title_w, head.h),
            tokens.font.md,
            tokens.text,
            Some(title_w),
        );

        let body = Rect::new(
            content.x,
            head.bottom() + tokens.space.s2,
            content.w,
            (content.bottom() - head.bottom() - tokens.space.s2).max(0.0),
        );
        if body.h <= 0.0 {
            return;
        }
        match popover {
            Popover::Queue => draw_queue(ctx, body, state, queue, intent),
            Popover::AddToPlaylist => draw_add(ctx, body, state, rpc, intent),
            Popover::Quality => draw_quality(ctx, body, data, intent),
            Popover::Device => draw_device(ctx, body, state, rpc, intent),
        }
    });
    rect
}

/// 列表行数：决定弹层高度。
fn row_count(popover: Popover, rpc: &RpcView, queue: &QueueView) -> usize {
    match popover {
        Popover::Queue => queue.items().len(),
        Popover::AddToPlaylist => add_rows(rpc).len(),
        Popover::Quality => crate::overlay_data::QUALITIES.len(),
        Popover::Device => rpc.devices().len() + 1,
    }
}

/// 队列列表：点击跳转、单行移除、拖动排序。
fn draw_queue(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut Popovers,
    queue: &QueueView,
    intent: &mut Intent,
) {
    let tokens = *ctx.tokens;
    let items = queue.items();
    let current = queue.index();
    if items.is_empty() {
        ctx.text_centered(
            i18n::t("errorQueueEmpty"),
            rect,
            tokens.font.md,
            tokens.text_secondary,
        );
        state.reset_drag();
        return;
    }
    let rows = items.len();
    let row_h = tokens.control.h;
    let mut scroll_state = std::mem::take(&mut state.queue_scroll);
    let drag_from = state.drag_from;
    let dragging = state.dragging;
    let frame = scroll::scroll_view(
        ctx,
        ID_QUEUE_LIST,
        rect,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let Some(item) = items.get(index) else {
                    break;
                };
                let row = frame.row(index, row_h);
                if dragging && drag_from == Some(index) {
                    // 拖动中的源行只留一块占位，实际内容跟着指针画。
                    ctx.fill(row, tokens.radius.md, tokens.active);
                    continue;
                }
                draw_queue_row(ctx, index, row, item, index == current, intent);
            }
        },
    );
    state.queue_scroll = scroll_state;

    // 拖动状态机：按下记源行，移动超过阈值进入拖动，松手落到目标行。
    let pointer = ctx.pointer;
    let row_at = |y: f32| -> usize {
        (((y - rect.y + frame.offset) / row_h).floor().max(0.0) as usize).min(rows - 1)
    };
    if pointer.pressed && rect.contains(pointer.x, pointer.y) {
        let index = row_at(pointer.y);
        let row = frame.row(index, row_h);
        if !remove_rect(row, &tokens).contains(pointer.x, pointer.y) {
            state.drag_from = Some(index);
            state.drag_start_y = pointer.y;
            state.drag_to = index;
            state.dragging = false;
        }
    }
    if let Some(from) = state.drag_from {
        if pointer.down {
            if (pointer.y - state.drag_start_y).abs() > DRAG_THRESHOLD {
                state.dragging = true;
            }
            if state.dragging {
                state.drag_to = row_at(pointer.y);
            }
        } else {
            if state.dragging {
                if state.drag_to != from {
                    intent.move_in_queue = Some((from, state.drag_to));
                }
            } else {
                intent.jump = Some(from);
            }
            state.reset_drag();
        }
    }

    // 拖动中的行跟着指针走，画在列表最上层。
    if state.dragging {
        if let Some(from) = state.drag_from {
            if let Some(item) = items.get(from) {
                let row = Rect::new(
                    rect.x,
                    (pointer.y - row_h * 0.5).clamp(rect.y, rect.bottom() - row_h),
                    rect.w,
                    row_h,
                );
                ctx.clip_push(rect);
                ctx.fill(row, tokens.radius.md, tokens.surface_3);
                draw_queue_text(ctx, row, item, true);
                ctx.clip_pop();
            }
        }
    }
}

/// 队列行：序号 / 标题 / 艺人 / 时长，悬停时出现移除按钮。
fn draw_queue_row(
    ctx: &mut UiCtx,
    index: usize,
    rect: Rect,
    item: &QueueItemSnapshot,
    current: bool,
    intent: &mut Intent,
) {
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(ID_QUEUE_LIST.child(index as u64), rect);
    if current {
        ctx.fill(rect, tokens.radius.md, tokens.active);
    } else if interaction.hovered {
        ctx.fill(rect, tokens.radius.md, tokens.hover);
    }
    draw_queue_text(ctx, rect, item, current);

    let remove = remove_rect(rect, &tokens);
    let remove_interaction = ctx.interact(ID_QUEUE_REMOVE.child(index as u64), remove);
    if remove_interaction.hovered || interaction.hovered {
        ctx.icon(
            Icon::X,
            remove.inset(remove.h * 0.22),
            if remove_interaction.hovered {
                tokens.danger
            } else {
                tokens.text_secondary
            },
        );
    }
    if remove_interaction.clicked {
        intent.remove_from_queue = Some(index);
    }
}

/// 队列行的文字部分（拖动中的浮动行也用它）。
fn draw_queue_text(ctx: &mut UiCtx, rect: Rect, item: &QueueItemSnapshot, current: bool) {
    let tokens = *ctx.tokens;
    let index_w = tokens.space.s6;
    let duration_w = tokens.space.s6;
    let index_rect = Rect::new(rect.x + tokens.space.s2, rect.y, index_w, rect.h);
    if current {
        let icon_size = tokens.font.sm;
        ctx.icon(
            Icon::Play,
            Rect::new(
                index_rect.x,
                index_rect.y + (index_rect.h - icon_size) * 0.5,
                icon_size,
                icon_size,
            ),
            tokens.accent,
        );
    }
    ctx.text_right(
        &format_time(item.duration_ms as u64),
        Rect::new(rect.right() - duration_w, rect.y, duration_w, rect.h),
        tokens.font.xs,
        tokens.text_disabled,
    );
    let title_x = index_rect.right() + tokens.space.s2;
    let title_w = ((rect.right() - duration_w - tokens.space.s2 - title_x) * 0.58).max(0.0);
    ctx.text_left(
        &item.title,
        Rect::new(title_x, rect.y, title_w, rect.h),
        tokens.font.md,
        if current {
            tokens.text
        } else {
            tokens.text_secondary
        },
        Some(title_w),
    );
    let artist_x = title_x + title_w + tokens.space.s2;
    let artist_w = (rect.right() - duration_w - tokens.space.s2 - artist_x).max(0.0);
    ctx.text_left(
        &item.artists,
        Rect::new(artist_x, rect.y, artist_w, rect.h),
        tokens.font.sm,
        tokens.text_disabled,
        Some(artist_w),
    );
}

/// 行尾的移除按钮矩形。
fn remove_rect(row: Rect, tokens: &copper_mod_render::theme::ThemeTokens) -> Rect {
    let size = tokens.control.h_sm;
    Rect::new(
        row.right() - size - tokens.space.s1,
        row.y + (row.h - size) * 0.5,
        size,
        size,
    )
}

/// 「加入歌单」弹层的一行：分组标题 / 本地歌单 / 平台歌单 / 提示。
#[derive(Debug, Clone, Copy)]
enum AddRow {
    LocalHead,
    Local(usize),
    LocalEmpty,
    LocalError,
    ProviderHead,
    Provider(usize),
    ProviderEmpty,
    ProviderError,
    ProviderLoading,
}

/// 按当前数据排出「加入歌单」弹层的行。
///
/// 平台歌单只有目标曲目带平台归属时才有这一段；没有归属（例如本地导入曲目）时
/// 只列本地歌单。
fn add_rows(rpc: &RpcView) -> Vec<AddRow> {
    let mut rows = Vec::new();
    if rpc.playlists_ready() {
        if rpc.playlists().is_empty() {
            rows.push(AddRow::LocalEmpty);
        } else {
            rows.push(AddRow::LocalHead);
            rows.extend((0..rpc.playlists().len()).map(AddRow::Local));
        }
    } else if rpc.playlists_error().is_some() {
        rows.push(AddRow::LocalError);
    }
    if !rpc.provider_playlists_key().is_empty() || rpc.provider_playlists_error().is_some() {
        rows.push(AddRow::ProviderHead);
        if rpc.provider_playlists_ready() {
            if rpc.provider_playlists().is_empty() {
                rows.push(AddRow::ProviderEmpty);
            } else {
                rows.extend((0..rpc.provider_playlists().len()).map(AddRow::Provider));
            }
        } else if rpc.provider_playlists_error().is_some() {
            rows.push(AddRow::ProviderError);
        } else {
            rows.push(AddRow::ProviderLoading);
        }
    }
    rows
}

/// 加入歌单：本地歌单 + 目标曲目所属平台的歌单，点击即加入。
fn draw_add(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut Popovers,
    rpc: &RpcView,
    intent: &mut Intent,
) {
    let tokens = *ctx.tokens;
    let rows = add_rows(rpc);
    if rows.is_empty() {
        // 两侧都还没有数据：加载中或本地歌单请求失败。
        match rpc.playlists_error() {
            Some(error) => draw_message(ctx, rect, i18n::t("loadFailed"), Some(error)),
            None => draw_message(ctx, rect, i18n::t("loading"), None),
        }
        return;
    }
    let row_h = tokens.control.h;
    let mut scroll_state = std::mem::take(&mut state.add_scroll);
    scroll::scroll_view(
        ctx,
        ID_ADD_LIST,
        rect,
        &mut scroll_state,
        rows.len(),
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows.len()) {
                let row = frame.row(index, row_h);
                match rows[index] {
                    AddRow::LocalHead => draw_add_head(ctx, row, i18n::t("localPlaylists")),
                    AddRow::ProviderHead => draw_add_head(ctx, row, i18n::t("providerPlaylists")),
                    AddRow::LocalEmpty => draw_add_note(ctx, row, i18n::t("noLocalPlaylists")),
                    AddRow::LocalError => draw_add_note(
                        ctx,
                        row,
                        rpc.playlists_error().unwrap_or(i18n::t("loadFailed")),
                    ),
                    AddRow::ProviderEmpty => {
                        draw_add_note(ctx, row, i18n::t("providerPlaylistsEmpty"))
                    }
                    AddRow::ProviderError => draw_add_note(
                        ctx,
                        row,
                        rpc.provider_playlists_error()
                            .unwrap_or(i18n::t("loadFailed")),
                    ),
                    AddRow::ProviderLoading => draw_add_note(ctx, row, i18n::t("loading")),
                    AddRow::Local(item) => {
                        let Some(playlist) = rpc.playlists().get(item) else {
                            continue;
                        };
                        if draw_add_item(ctx, index, row, &playlist.name, playlist.track_count) {
                            intent.add_to_playlist =
                                Some((playlist.id.clone(), playlist.name.clone()));
                            intent.popover_toggle = Some(Popover::AddToPlaylist);
                        }
                    }
                    AddRow::Provider(item) => {
                        let Some(playlist) = rpc.provider_playlists().get(item) else {
                            continue;
                        };
                        if draw_add_item(ctx, index, row, &playlist.name, playlist.track_count) {
                            intent.add_to_provider = Some((
                                rpc.provider_playlists_key().to_owned(),
                                playlist.id.clone(),
                                playlist.name.clone(),
                            ));
                            intent.popover_toggle = Some(Popover::AddToPlaylist);
                        }
                    }
                }
            }
        },
    );
    state.add_scroll = scroll_state;
}

/// 分组标题行。
fn draw_add_head(ctx: &mut UiCtx, rect: Rect, title: &str) {
    let tokens = *ctx.tokens;
    ctx.text_left(
        title,
        Rect::new(rect.x + tokens.space.s2, rect.y, rect.w - tokens.space.s4, rect.h),
        tokens.font.xs,
        tokens.text_secondary,
        None,
    );
}

/// 提示行（空列表 / 出错 / 加载中）。
fn draw_add_note(ctx: &mut UiCtx, rect: Rect, text: &str) {
    let tokens = *ctx.tokens;
    ctx.text_left(
        text,
        Rect::new(rect.x + tokens.space.s2, rect.y, rect.w - tokens.space.s4, rect.h),
        tokens.font.sm,
        tokens.text_secondary,
        Some(rect.w - tokens.space.s4),
    );
}

/// 歌单行：名称 + 曲目数；返回是否被点击。
fn draw_add_item(ctx: &mut UiCtx, index: usize, rect: Rect, name: &str, count: u64) -> bool {
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(ID_ADD_LIST.child(index as u64), rect);
    if interaction.hovered {
        ctx.fill(rect, tokens.radius.md, tokens.hover);
    }
    let count = i18n::t_with("trackCount", &[("count", &count.to_string())]);
    let count_w = ctx.text.measure(&count, tokens.font.xs).width;
    ctx.text_right(
        &count,
        Rect::new(rect.right() - count_w - tokens.space.s2, rect.y, count_w, rect.h),
        tokens.font.xs,
        tokens.text_disabled,
    );
    let name_w = (rect.w - count_w - tokens.space.s4).max(0.0);
    ctx.text_left(
        name,
        Rect::new(rect.x + tokens.space.s2, rect.y, name_w, rect.h),
        tokens.font.md,
        tokens.text,
        Some(name_w),
    );
    interaction.clicked
}

/// 音质：五档单选。
fn draw_quality(ctx: &mut UiCtx, rect: Rect, data: &Data, intent: &mut Intent) {
    let tokens = *ctx.tokens;
    let selected = data.quality_index();
    let row_h = tokens.control.h;
    let rows = crate::overlay_data::QUALITIES.len();
    scroll::scroll_view(
        ctx,
        ID_QUALITY_LIST,
        rect,
        &mut ScrollState::default(),
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                let interaction = ctx.interact(ID_QUALITY_LIST.child(index as u64), row);
                if index == selected {
                    ctx.fill(row, tokens.radius.md, tokens.active);
                } else if interaction.hovered {
                    ctx.fill(row, tokens.radius.md, tokens.hover);
                }
                let label = crate::overlay_data::QUALITIES[index].0;
                ctx.text_left(
                    label,
                    Rect::new(row.x + tokens.space.s2, row.y, row.w * 0.6, row.h),
                    tokens.font.md,
                    if index == selected {
                        tokens.text
                    } else {
                        tokens.text_secondary
                    },
                    None,
                );
                if index == selected {
                    let size = tokens.font.md;
                    ctx.icon(
                        Icon::Check,
                        Rect::new(
                            row.right() - size - tokens.space.s2,
                            row.y + (row.h - size) * 0.5,
                            size,
                            size,
                        ),
                        tokens.accent,
                    );
                }
                if interaction.clicked {
                    intent.quality = Some(index);
                    intent.popover_toggle = Some(Popover::Quality);
                }
            }
        },
    );
}

/// 输出设备：系统默认 + 后端枚举到的设备。
fn draw_device(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut Popovers,
    rpc: &RpcView,
    intent: &mut Intent,
) {
    let tokens = *ctx.tokens;
    if let Some(error) = rpc.devices_error() {
        draw_message(ctx, rect, i18n::t("loadFailed"), Some(error));
        return;
    }
    if !rpc.devices_ready() {
        draw_message(ctx, rect, i18n::t("loading"), None);
        return;
    }
    let devices = rpc.devices();
    if devices.is_empty() {
        draw_message(ctx, rect, i18n::t("devicesEmpty"), None);
        return;
    }
    let current = rpc.device_current();
    let rows = devices.len() + 1;
    let row_h = tokens.control.h;
    let mut scroll_state = std::mem::take(&mut state.device_scroll);
    scroll::scroll_view(
        ctx,
        ID_DEVICE_LIST,
        rect,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let row = frame.row(index, row_h);
                let interaction = ctx.interact(ID_DEVICE_LIST.child(index as u64), row);
                let (label, selected, is_default) = if index == 0 {
                    (
                        i18n::t("defaultDevice").to_owned(),
                        current.is_none(),
                        false,
                    )
                } else {
                    let device = &devices[index - 1];
                    (
                        device.name.clone(),
                        current == Some(device.id.as_str()),
                        device.is_default,
                    )
                };
                if selected {
                    ctx.fill(row, tokens.radius.md, tokens.active);
                } else if interaction.hovered {
                    ctx.fill(row, tokens.radius.md, tokens.hover);
                }
                // 右侧从外到内：选中对勾 → 「系统默认」徽标 → 设备名。
                let check_w = if selected { tokens.font.md } else { 0.0 };
                let check_x = row.right() - check_w - tokens.space.s2;
                let badge_text = i18n::t("defaultDevice");
                let badge_w = if is_default {
                    ctx.text.measure(badge_text, tokens.font.xs).width + tokens.space.s3 * 2.0
                } else {
                    0.0
                };
                let badge_x = check_x - if is_default { badge_w + tokens.space.s2 } else { 0.0 };
                if is_default {
                    copper_mod_render::components::display::badge(
                        ctx,
                        Rect::new(
                            badge_x,
                            row.y + (row.h - tokens.control.h_sm) * 0.5,
                            badge_w,
                            tokens.control.h_sm,
                        ),
                        badge_text,
                        tokens.info,
                    );
                }
                let label_w = (badge_x - tokens.space.s2 - row.x - tokens.space.s2).max(0.0);
                ctx.text_left(
                    &label,
                    Rect::new(row.x + tokens.space.s2, row.y, label_w, row.h),
                    tokens.font.md,
                    if selected {
                        tokens.text
                    } else {
                        tokens.text_secondary
                    },
                    Some(label_w),
                );
                if selected {
                    ctx.icon(
                        Icon::Check,
                        Rect::new(
                            check_x,
                            row.y + (row.h - check_w) * 0.5,
                            check_w,
                            check_w,
                        ),
                        tokens.accent,
                    );
                }
                if interaction.clicked {
                    if index == 0 {
                        intent.set_device = Some((None, i18n::t("defaultDevice").to_owned()));
                    } else {
                        let device = &devices[index - 1];
                        intent.set_device =
                            Some((Some(device.id.clone()), device.name.clone()));
                    }
                    intent.popover_toggle = Some(Popover::Device);
                }
            }
        },
    );
    state.device_scroll = scroll_state;
}

/// 空态 / 加载态 / 错误态：主文案居中，副文案在下方。
fn draw_message(ctx: &mut UiCtx, rect: Rect, title: &str, detail: Option<&str>) {
    let tokens = *ctx.tokens;
    let title_h = tokens.font.md + tokens.space.s2;
    let detail_h = if detail.is_some() {
        tokens.font.xs + tokens.space.s2
    } else {
        0.0
    };
    let top = rect.y + (rect.h - title_h - detail_h) * 0.5;
    ctx.text_centered(
        title,
        Rect::new(rect.x, top, rect.w, title_h),
        tokens.font.md,
        tokens.text_secondary,
    );
    if let Some(detail) = detail {
        ctx.text_centered(
            detail,
            Rect::new(rect.x, top + title_h, rect.w, detail_h),
            tokens.font.xs,
            tokens.text_disabled,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目标曲目有平台归属时才出现平台歌单分组；请求出错时分组仍在，下面跟一行错误。
    #[test]
    fn add_rows_sections_follow_available_data() {
        let mut rpc = RpcView::default();
        // 本地歌单还在加载、目标曲目没有平台归属：一行都没有，弹层显示加载中。
        assert!(add_rows(&rpc).is_empty());

        rpc.set_provider_playlists_for_test(Vec::new(), true, None, "wy");
        let rows = add_rows(&rpc);
        assert!(matches!(
            rows.as_slice(),
            [AddRow::ProviderHead, AddRow::ProviderEmpty]
        ));

        // 平台请求出错：分组仍在，下面跟一行错误。
        rpc.set_provider_playlists_for_test(
            Vec::new(),
            false,
            Some("登录后才能查看".to_owned()),
            "",
        );
        let rows = add_rows(&rpc);
        assert!(matches!(
            rows.as_slice(),
            [AddRow::ProviderHead, AddRow::ProviderError]
        ));
    }
}
