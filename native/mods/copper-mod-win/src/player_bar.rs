//! 底部常驻播放栏：封面、标题 / 艺人、红心、加入歌单、播放模式、上一首 /
//! 播放暂停 / 下一首、队列、音质、输出设备、音量与进度条。
//!
//! 播放栏是玻璃面板，与侧栏、内容区同级；弹层画在它之上，按钮矩形通过
//! [`BarAnchors`] 回传给场景装配层，供弹层定位与「点击外部关闭」判断。

use crate::images::CoverCache;
use crate::overlay_data::{format_time, Data, Intent, PlayMode, Popover, RpcView};
use copper_mod_render::components::{controls, display, UiCtx, WidgetId};
use copper_mod_render::icons::Icon;
use copper_mod_render::Rect;
use player_ipc::repeat;

const ID_HEART: WidgetId = WidgetId::new(101);
const ID_ADD: WidgetId = WidgetId::new(102);
const ID_MODE: WidgetId = WidgetId::new(103);
const ID_PREV: WidgetId = WidgetId::new(104);
const ID_PLAY: WidgetId = WidgetId::new(105);
const ID_NEXT: WidgetId = WidgetId::new(106);
const ID_QUEUE: WidgetId = WidgetId::new(107);
const ID_QUALITY: WidgetId = WidgetId::new(108);
const ID_DEVICE: WidgetId = WidgetId::new(109);
const ID_VOLUME: WidgetId = WidgetId::new(110);
const ID_VOLUME_MUTE: WidgetId = WidgetId::new(111);
const ID_SEEK: WidgetId = WidgetId::new(112);
const ID_PROGRESS: WidgetId = WidgetId::new(113);

/// 播放栏跨帧状态：拖动中的音量与进度。
#[derive(Debug, Default)]
pub struct PlayBar {
    /// 拖动中的音量；松手后清空。
    volume: Option<f32>,
    /// 上一次派发出去的音量，用于拖动时限流。
    volume_sent: f32,
    /// 静音前的音量，点静音按钮时恢复。
    last_volume: f32,
    /// 拖动中的进度比例；松手后换算成 seek 命令。
    seek: Option<f32>,
}

/// 各弹层按钮的矩形（当帧），弹层据此定位。
#[derive(Debug, Clone, Copy)]
pub struct BarAnchors {
    pub queue: Rect,
    pub add: Rect,
    pub quality: Rect,
    pub device: Rect,
}

impl Default for BarAnchors {
    fn default() -> Self {
        let empty = Rect::new(0.0, 0.0, 0.0, 0.0);
        Self {
            queue: empty,
            add: empty,
            quality: empty,
            device: empty,
        }
    }
}

impl BarAnchors {
    pub fn of(&self, popover: Popover) -> Rect {
        match popover {
            Popover::Queue => self.queue,
            Popover::AddToPlaylist => self.add,
            Popover::Quality => self.quality,
            Popover::Device => self.device,
        }
    }
}

/// 播放栏面板高度：面板内缩 × 2 + 控件行 + 间距 + 进度条行。
pub fn bar_height(tokens: &copper_mod_render::theme::ThemeTokens) -> f32 {
    tokens.space.s4 * 2.0
        + tokens.control.h_lg
        + tokens.space.s2
        + tokens.font.sm
        + tokens.space.s1
}

/// 画播放栏；`rect` 是玻璃面板的内容区。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut PlayBar,
    data: &Data,
    rpc: &RpcView,
    intent: &mut Intent,
    active: Option<Popover>,
    covers: &mut CoverCache,
) -> BarAnchors {
    let tokens = *ctx.tokens;
    let button = tokens.control.h;
    let big = tokens.control.h_lg;
    let gap = tokens.space.s2;
    let row = Rect::new(rect.x, rect.y, rect.w, big);
    let progress = Rect::new(
        rect.x,
        row.bottom() + gap,
        rect.w,
        (rect.bottom() - row.bottom() - gap).max(0.0),
    );
    let mut anchors = BarAnchors::default();
    if row.w <= 0.0 || row.h <= 0.0 {
        return anchors;
    }

    // 封面：封面块优先，缺失时走 `catalog.cover` 回退，再没有才画占位图标。
    let cover = Rect::new(row.x, row.y, big, big);
    if data.has_cover {
        display::cover(ctx, cover, 0, 1.0);
    } else {
        crate::pages::cover_image(ctx, cover, rpc.cover_url(), covers, Icon::Music);
    }
    // 从右往左排固定宽度的控件，剩下的宽度留给标题 / 艺人。
    let mut x = row.right();
    let slider_w = tokens.space.s6 * 3.0;
    x -= slider_w;
    let slider = Rect::new(x, row.y + (big - button) * 0.5, slider_w, button);
    x -= gap + button;
    let mute = Rect::new(x, row.y + (big - button) * 0.5, button, button);
    x -= gap + button;
    let device = Rect::new(x, row.y + (big - button) * 0.5, button, button);
    x -= gap;
    let quality_w = (ctx.text.measure(data.quality_label(), tokens.font.sm).width
        + tokens.space.s3 * 2.0)
        .max(button);
    x -= quality_w;
    let quality = Rect::new(x, row.y + (big - button) * 0.5, quality_w, button);
    x -= gap + button;
    let queue = Rect::new(x, row.y + (big - button) * 0.5, button, button);
    x -= gap + button;
    let next = Rect::new(x, row.y + (big - button) * 0.5, button, button);
    x -= gap + big;
    let play = Rect::new(x, row.y, big, big);
    x -= gap + button;
    let previous = Rect::new(x, row.y + (big - button) * 0.5, button, button);
    x -= gap + button;
    let mode = Rect::new(x, row.y + (big - button) * 0.5, button, button);
    x -= gap + button;
    let add = Rect::new(x, row.y + (big - button) * 0.5, button, button);
    x -= gap + button;
    let heart = Rect::new(x, row.y + (big - button) * 0.5, button, button);

    anchors.queue = queue;
    anchors.add = add;
    anchors.quality = quality;
    anchors.device = device;

    // 标题 / 艺人：宽度不够时整块隐藏，控件优先。
    let text_x = cover.right() + tokens.space.s3;
    let text_w = (x - gap - text_x).max(0.0);
    if text_w >= tokens.space.s6 {
        let title_h = tokens.font.md + tokens.space.s1;
        let artist_h = tokens.font.sm;
        let block_y = row.y + (big - title_h - artist_h) * 0.5;
        let title_rect = Rect::new(text_x, block_y, text_w, title_h);
        ctx.text_left(
            data.title_or_placeholder(),
            title_rect,
            tokens.font.md,
            tokens.text,
            Some(text_w),
        );
        let artist_rect = Rect::new(text_x, title_rect.bottom(), text_w, artist_h);
        ctx.text_left(
            data.artists_or_placeholder(),
            artist_rect,
            tokens.font.sm,
            tokens.text_secondary,
            Some(text_w),
        );
    }

    // 红心：喜欢状态来自 RPC，未知时按未喜欢显示。
    let liked = rpc.liked().unwrap_or(false);
    let heart_clicked = controls::icon_button(
        ctx,
        ID_HEART,
        heart,
        if liked { Icon::HeartFilled } else { Icon::Heart },
        controls::ButtonKind::Ghost,
        liked,
    );
    if heart_clicked {
        intent.like = true;
    }

    if controls::icon_button(
        ctx,
        ID_ADD,
        add,
        Icon::ListPlus,
        controls::ButtonKind::Ghost,
        active == Some(Popover::AddToPlaylist),
    ) {
        intent.popover_toggle = Some(Popover::AddToPlaylist);
    }

    let current_mode = data.mode();
    let (mode_icon, mode_active) = mode_icon(current_mode);
    if controls::icon_button(
        ctx,
        ID_MODE,
        mode,
        mode_icon,
        controls::ButtonKind::Ghost,
        mode_active,
    ) {
        intent.mode = Some(current_mode.next());
    }

    if controls::icon_button(
        ctx,
        ID_PREV,
        previous,
        Icon::SkipBack,
        controls::ButtonKind::Secondary,
        false,
    ) {
        intent.previous = true;
    }
    if controls::icon_button(
        ctx,
        ID_PLAY,
        play,
        if data.playing() { Icon::Pause } else { Icon::Play },
        controls::ButtonKind::Primary,
        false,
    ) {
        intent.toggle = true;
    }
    if controls::icon_button(
        ctx,
        ID_NEXT,
        next,
        Icon::SkipForward,
        controls::ButtonKind::Secondary,
        false,
    ) {
        intent.next = true;
    }

    if controls::icon_button(
        ctx,
        ID_QUEUE,
        queue,
        Icon::ListMusic,
        controls::ButtonKind::Ghost,
        active == Some(Popover::Queue),
    ) {
        intent.popover_toggle = Some(Popover::Queue);
    }

    // 音质：胶囊按钮，直接显示当前档位。
    let quality_interaction = ctx.interact(ID_QUALITY, quality);
    if quality_interaction.hovered || active == Some(Popover::Quality) {
        ctx.fill(quality, tokens.radius.full, tokens.active);
    }
    ctx.text_centered(
        data.quality_label(),
        quality,
        tokens.font.sm,
        if active == Some(Popover::Quality) {
            tokens.accent
        } else {
            tokens.text_secondary
        },
    );
    if quality_interaction.clicked {
        intent.popover_toggle = Some(Popover::Quality);
    }

    if controls::icon_button(
        ctx,
        ID_DEVICE,
        device,
        Icon::Speaker,
        controls::ButtonKind::Ghost,
        active == Some(Popover::Device),
    ) {
        intent.popover_toggle = Some(Popover::Device);
    }

    draw_volume(ctx, mute, slider, state, data, intent);
    draw_seek(ctx, progress, state, data, intent);
    anchors
}

/// 播放模式图标与「是否点亮」。
fn mode_icon(mode: PlayMode) -> (Icon, bool) {
    if mode.shuffle {
        return (Icon::Shuffle, true);
    }
    match mode.repeat {
        repeat::ONE => (Icon::Repeat1, true),
        repeat::ALL => (Icon::Repeat, true),
        _ => (Icon::Repeat, false),
    }
}

/// 音量：静音按钮 + 滑块。拖动时限流派发，松手补发最终值。
fn draw_volume(
    ctx: &mut UiCtx,
    mute: Rect,
    slider: Rect,
    state: &mut PlayBar,
    data: &Data,
    intent: &mut Intent,
) {
    let mut value = state.volume.unwrap_or(data.volume);
    if slider.w > 0.0 {
        let dragging = controls::slider(ctx, ID_VOLUME, slider, &mut value, 0.0, 1.0);
        if dragging {
            state.volume = Some(value);
            if (value - state.volume_sent).abs() >= 0.02 {
                state.volume_sent = value;
                intent.volume = Some(value);
            }
        } else if let Some(final_value) = state.volume.take() {
            state.volume_sent = final_value;
            intent.volume = Some(final_value);
        }
    }
    let shown = state.volume.unwrap_or(data.volume);
    if shown > 0.001 {
        state.last_volume = shown;
    }
    let muted = shown <= 0.001;
    if controls::icon_button(
        ctx,
        ID_VOLUME_MUTE,
        mute,
        if muted { Icon::VolumeX } else { Icon::Volume2 },
        controls::ButtonKind::Ghost,
        false,
    ) {
        let target = if muted {
            state.last_volume.max(0.05)
        } else {
            0.0
        };
        state.volume = None;
        state.volume_sent = target;
        intent.volume = Some(target);
    }
}

/// 进度条：拖动时本地预览，松手后发一次 seek。
fn draw_seek(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut PlayBar,
    data: &Data,
    intent: &mut Intent,
) {
    if rect.h <= 0.0 {
        return;
    }
    let tokens = *ctx.tokens;
    let label_w = tokens.space.s6;
    // 可拖动的热区是整行，轨道本身只占中间一条，视觉上更细。
    let track_h = tokens.space.s2;
    let bar = Rect::new(
        rect.x + label_w,
        rect.y + (rect.h - track_h) * 0.5,
        (rect.w - label_w * 2.0).max(0.0),
        track_h,
    );
    if bar.w <= 0.0 {
        return;
    }
    let interaction = ctx.interact(ID_SEEK, bar);
    let dragging = interaction.pressed
        || (ctx.pointer.down && ctx.input.press_target() == Some(ID_SEEK));
    if dragging {
        let ratio = ((ctx.pointer.x - bar.x) / bar.w).clamp(0.0, 1.0);
        state.seek = Some(ratio);
    } else if let Some(ratio) = state.seek.take() {
        if data.duration_ms > 0 && data.can_seek {
            intent.seek_ms = Some((ratio * data.duration_ms as f32) as u64);
        }
    }
    let ratio = state.seek.unwrap_or(data.progress);
    let position = match state.seek {
        Some(ratio) => (ratio * data.duration_ms as f32) as u64,
        None => data.position_ms,
    };
    ctx.text_left(
        &format_time(position),
        Rect::new(rect.x, rect.y, label_w, rect.h),
        tokens.font.xs,
        tokens.text_secondary,
        None,
    );
    ctx.text_right(
        &format_time(data.duration_ms),
        Rect::new(bar.right(), rect.y, label_w, rect.h),
        tokens.font.xs,
        tokens.text_secondary,
    );
    display::progress(ctx, ID_PROGRESS, bar, ratio);
}
