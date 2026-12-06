//! 游戏内覆盖层场景装配：页面壳（浅色玻璃）+ 侧栏 / 内容区 / 播放栏（深色玻璃）
//! + 弹层 + Toast，以及「调整位置」模式下的四个可拖动小组件。
//!
//! 材质分档（参数全部来自内置令牌表）：
//! - 页面壳外层与「歌曲信息」「歌曲进度」小组件用浅色玻璃：高斯模糊 + 白纱，不叠黑；
//! - 侧栏、内容区、播放栏用深色玻璃：高斯模糊 + 轻度加深；
//! - 歌词与频谱条没有卡片，内容直接压在游戏画面上，只靠大面积浅阴影区分。
//!
//! 主页面打开时隐藏小组件；切到「调整位置」后隐藏主面板，页面壳收成顶部的
//! 紧凑条，小组件进入调整模式：可拖动，松手后按最近边吸附，位置持久化到
//! `ui-layout.json`。
//!
//! 所有播放控制都在底部常驻播放栏；队列、加入歌单、音质、输出设备是弹层。
//! 渲染线程只读状态：播放数据来自共享内存快照，其余来自异步 RPC 缓存。

use crate::now_playing;
use crate::overlay_data::{
    feedback_toast, sync_lyrics, Data, Intent, Lyrics, Popover, QueueView, RpcView,
};
use crate::player_bar::{self, BarAnchors, PlayBar};
use crate::popovers::{self, Popovers};
use copper_mod_core::ModCore;
use copper_mod_render::anchor::{Anchor, DragState, Horizontal, Vertical};
use copper_mod_render::anim::{Animator, SpringPreset};
use copper_mod_render::components::{
    controls, display, shell, toast, InputState, Pointer, Toast, UiCtx, WidgetId,
};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::theme::ThemeTokens;
use copper_mod_render::{DrawList, Rect};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MARGIN: f32 = 24.0;
/// 页面壳占游戏窗口的比例。
const SHELL_RATIO: f32 = 0.9;
/// 侧栏宽度（布局尺寸，不随主题变化）。
const RAIL_WIDTH: f32 = 176.0;
const SPECTRUM_BARS: usize = 24;
const LAYOUT_FILE: &str = "ui-layout.json";

/// 侧栏导航项；最后一项是位置调整入口。文案走 i18n 表。
fn tabs() -> [(Icon, &'static str); 2] {
    [
        (Icon::Disc3, i18n::t("tabPlaying")),
        (Icon::Move, i18n::t("adjustPosition")),
    ]
}
const TAB_ADJUST: usize = 1;

const ID_TABS: WidgetId = WidgetId::new(1);
const ID_SHELL: WidgetId = WidgetId::new(2);
const ID_MAIN_PAGE: WidgetId = WidgetId::new(3);
const ID_TOAST: WidgetId = WidgetId::new(4);
const ID_TRACK: WidgetId = WidgetId::new(10);
const ID_SPECTRUM: WidgetId = WidgetId::new(11);
const ID_LYRIC: WidgetId = WidgetId::new(12);
const ID_PROGRESS: WidgetId = WidgetId::new(13);
const ID_PROGRESS_BAR: WidgetId = WidgetId::new(14);
const ID_LYRIC_SCROLL: WidgetId = WidgetId::new(15);

/// 覆盖层模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// 主页面打开：只显示主面板，小组件隐藏。
    Main,
    /// 调整位置：隐藏主面板，小组件可拖动。
    Adjust,
}

/// 一个可调整位置的小组件。
#[derive(Debug, Clone, Copy)]
struct Widget {
    id: WidgetId,
    /// 布局文件里的键。
    key: &'static str,
    size: (f32, f32),
    anchor: Anchor,
    drag: DragState,
}

impl Widget {
    fn new(id: WidgetId, key: &'static str, size: (f32, f32), anchor: Anchor) -> Self {
        Self {
            id,
            key,
            size,
            anchor,
            drag: DragState::default(),
        }
    }
}

/// 绘制顺序即叠放顺序：后画的在上。
fn default_widgets() -> [Widget; 4] {
    [
        Widget::new(ID_TRACK, "track", (320.0, 96.0), Anchor::TOP_LEFT),
        Widget::new(ID_SPECTRUM, "spectrum", (320.0, 72.0), Anchor::TOP_RIGHT),
        Widget::new(ID_LYRIC, "lyric", (360.0, 168.0), Anchor::CENTER),
        Widget::new(
            ID_PROGRESS,
            "progress",
            (360.0, 72.0),
            Anchor::new(Horizontal::Center, Vertical::Bottom),
        ),
    ]
}

/// 独立验证程序要强制呈现的场景。
#[derive(Debug, Clone, Copy, Default)]
pub struct DemoScene {
    /// 侧栏导航项下标。
    pub page: usize,
    /// 是否切到「调整位置」模式。
    pub adjust: bool,
    /// 强制打开的弹层。
    pub popover: Option<Popover>,
}

/// 覆盖层跨帧状态。
struct Overlay {
    light: ThemeTokens,
    dark: ThemeTokens,
    anim: Animator,
    input: InputState,
    mode: Mode,
    /// 侧栏当前导航项。
    page: usize,
    widgets: [Widget; 4],
    lyrics: Lyrics,
    rpc: RpcView,
    queue: QueueView,
    bar: PlayBar,
    popovers: Popovers,
    /// 当前打开的弹层。
    popover: Option<Popover>,
    /// 上一帧弹层的矩形与触发按钮矩形（判断「点击外部关闭」）。
    popover_rect: Rect,
    popover_anchor: Rect,
    toast: Option<Toast>,
    intent: Intent,
    layout_dirty: bool,
    clock: Instant,
    last: Instant,
}

static OVERLAY: OnceLock<Mutex<Overlay>> = OnceLock::new();

fn state() -> &'static Mutex<Overlay> {
    OVERLAY.get_or_init(|| {
        let now = Instant::now();
        let mut widgets = default_widgets();
        if let Some(anchors) = load_layout() {
            for (widget, anchor) in widgets.iter_mut().zip(anchors) {
                widget.anchor = anchor;
            }
        }
        Mutex::new(Overlay {
            light: ThemeTokens::light(),
            dark: ThemeTokens::dark(),
            anim: Animator::new(),
            input: InputState::new(),
            mode: Mode::Main,
            page: 0,
            widgets,
            lyrics: Lyrics::default(),
            rpc: RpcView::default(),
            queue: QueueView::default(),
            bar: PlayBar::default(),
            popovers: Popovers::default(),
            popover: None,
            popover_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            popover_anchor: Rect::new(0.0, 0.0, 0.0, 0.0),
            toast: None,
            intent: Intent::default(),
            layout_dirty: false,
            clock: now,
            last: now,
        })
    })
}

/// 生成一帧绘制列表。`core` 为空时用占位数据（独立验证程序）。
pub fn build(core: Option<&ModCore>, width: f32, height: f32) -> DrawList {
    build_with(core, width, height, None)
}

/// 独立验证程序用：强制指定导航项、模式与弹层，便于逐页截图自检。
pub fn build_at(
    core: Option<&ModCore>,
    width: f32,
    height: f32,
    scene: DemoScene,
) -> DrawList {
    build_with(core, width, height, Some(scene))
}

fn build_with(
    core: Option<&ModCore>,
    width: f32,
    height: f32,
    forced: Option<DemoScene>,
) -> DrawList {
    let viewport = Rect::new(0.0, 0.0, width, height);
    let mut list = DrawList::new(viewport);
    let pointer = crate::input::pointer(width, height).unwrap_or(Pointer::idle());
    let keys = crate::input::take_keys();
    let mut guard = state().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let overlay = &mut *guard;

    let now = Instant::now();
    let dt = now.duration_since(overlay.last).as_secs_f32();
    overlay.last = now;
    let time = now.duration_since(overlay.clock).as_secs_f32();
    overlay.anim.tick(dt);
    overlay.input.begin_frame();

    if let Some(core) = core {
        core.refresh();
    }
    sync_lyrics(&mut overlay.lyrics, core);
    let data = core.map_or_else(Data::placeholder, Data::collect);

    // RPC 视图与队列视图：先结算在途命令，再与快照对齐。
    overlay.rpc.update(core, &data);
    let (settled, failed) = overlay.rpc.take_queue_settled();
    for _ in 0..settled {
        overlay.queue.settle();
    }
    if failed {
        overlay.queue.invalidate();
    }
    overlay.queue.sync(&data, false);
    if let Some(feedback) = overlay.rpc.take_feedback() {
        overlay.toast = Some(feedback_toast(feedback, time));
    }

    if let Some(scene) = forced {
        overlay.page = scene.page.min(tabs().len() - 1);
        overlay.mode = if scene.adjust { Mode::Adjust } else { Mode::Main };
        overlay.popover = if scene.adjust { None } else { scene.popover };
    }

    // 点击弹层外部（且不在触发按钮上）关闭弹层：用上一帧的矩形判断。
    if overlay.popover.is_some()
        && pointer.pressed
        && !overlay.popover_rect.contains(pointer.x, pointer.y)
        && !overlay.popover_anchor.contains(pointer.x, pointer.y)
    {
        overlay.popover = None;
        overlay.popovers.reset_drag();
    }

    let mode = overlay.mode;
    let adjusting = mode == Mode::Adjust;
    let shell = animated_shell(overlay, viewport);
    let over_shell = shell.contains(pointer.x, pointer.y);

    // 小组件：调整模式下可拖动；主页面打开时隐藏。
    let mut rects = [Rect::new(0.0, 0.0, 0.0, 0.0); 4];
    if adjusting {
        let mut grabbed = false;
        for index in (0..overlay.widgets.len()).rev() {
            let widget = &mut overlay.widgets[index];
            let mut rect = if widget.drag.active {
                widget
                    .drag
                    .drag(viewport, widget.size, MARGIN, (pointer.x, pointer.y))
            } else {
                widget.anchor.resolve(viewport, widget.size, MARGIN)
            };
            if !grabbed && !over_shell && pointer.pressed && rect.contains(pointer.x, pointer.y) {
                widget.drag.begin(rect, (pointer.x, pointer.y));
                grabbed = true;
            }
            if pointer.released && widget.drag.active {
                widget.anchor = widget.drag.end(rect, viewport, MARGIN);
                overlay.layout_dirty = true;
                rect = widget.anchor.resolve(viewport, widget.size, MARGIN);
            }
            rects[index] = rect;
        }
    }

    // 弹层需要的数据在画之前请求：命中缓存不会重复发。
    match overlay.popover {
        Some(Popover::AddToPlaylist) => overlay.rpc.request_playlists(core),
        Some(Popover::Device) => overlay.rpc.request_devices(core),
        _ => {}
    }

    let mut next_mode = mode;
    let mut next_popover = overlay.popover;
    let mut popover_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
    let mut popover_anchor = Rect::new(0.0, 0.0, 0.0, 0.0);
    {
        let anim = &mut overlay.anim;
        let input = &mut overlay.input;
        let widgets = &overlay.widgets;
        let lyrics = &overlay.lyrics;
        let rpc = &overlay.rpc;
        let queue = &overlay.queue;
        let bar = &mut overlay.bar;
        let popovers = &mut overlay.popovers;
        let intent = &mut overlay.intent;
        let toast = &mut overlay.toast;
        let light = &overlay.light;
        let dark = &overlay.dark;
        let page = &mut overlay.page;
        let active_popover = overlay.popover;
        crate::text_host::with_renderer(|text| {
            let mut ctx = UiCtx {
                tokens: dark,
                list: &mut list,
                anim,
                text,
                input,
                pointer,
                time,
                dt,
                keys: &keys,
                opacity: 1.0,
            };
            for (index, widget) in widgets.iter().enumerate() {
                let target = if adjusting { 1.0 } else { 0.0 };
                let alpha = ctx
                    .anim
                    .appear(widget.id.anim(1), 0.0, target, SpringPreset::GENTLE);
                if alpha <= 0.01 {
                    continue;
                }
                ctx.set_opacity(alpha);
                let rect = rects[index];
                ctx.input.add_region(widget.id, rect);
                let hovered = !over_shell && rect.contains(pointer.x, pointer.y);
                draw_widget(
                    &mut ctx,
                    light,
                    dark,
                    index,
                    rect,
                    &data,
                    lyrics,
                    hovered || widget.drag.active,
                );
            }
            ctx.set_opacity(1.0);
            let (changed, anchors) = draw_shell(
                &mut ctx,
                shell,
                light,
                dark,
                mode,
                page,
                &data,
                lyrics,
                rpc,
                bar,
                intent,
                active_popover,
            );
            if changed {
                next_mode = if *page == TAB_ADJUST {
                    Mode::Adjust
                } else {
                    Mode::Main
                };
            }

            // 弹层按钮的开关意图：同一个按钮再点一次关闭。
            if let Some(kind) = intent.popover_toggle {
                next_popover = if active_popover == Some(kind) {
                    None
                } else {
                    Some(kind)
                };
            }
            if next_popover != active_popover {
                popovers.reset_drag();
            }
            if let Some(kind) = next_popover {
                popover_anchor = anchors.of(kind);
                // 弹层压在深色内容区上：切到深色令牌，否则文字是浅色表里的深灰。
                ctx.set_tokens(dark);
                popover_rect = popovers::draw(
                    &mut ctx,
                    kind,
                    popover_anchor,
                    shell,
                    popovers,
                    &data,
                    rpc,
                    queue,
                    intent,
                );
                ctx.set_tokens(light);
            }

            if let Some(item) = toast.as_ref() {
                let tokens = *ctx.tokens;
                let width = toast::toast_width(&mut ctx, item).min(shell.w - tokens.space.s4 * 2.0);
                let rect = Rect::new(
                    shell.x + (shell.w - width) * 0.5,
                    shell.y + tokens.space.s4 + tokens.control.h_sm + tokens.space.s2,
                    width,
                    tokens.control.h_sm,
                );
                if !toast::toast(&mut ctx, ID_TOAST.anim(1), rect, item) {
                    *toast = None;
                }
            }
        });
    }
    overlay.mode = next_mode;
    overlay.popover = next_popover;
    overlay.popover_rect = popover_rect;
    overlay.popover_anchor = popover_anchor;

    let over_ui = overlay.input.pointer_over_ui(pointer)
        || overlay.widgets.iter().any(|widget| widget.drag.active);
    crate::input::set_pointer_over_ui(over_ui);
    // 有输入框持有焦点时才让键盘钩子吞按键，否则游戏照常收到按键。
    crate::input::set_text_focus(overlay.input.focus().is_some());
    overlay.input.end_frame(pointer);
    crate::input::clear_edges();

    if overlay.layout_dirty {
        overlay.layout_dirty = false;
        save_layout(&overlay.widgets);
    }

    // 画完一帧后统一派发意图：先取需要 Toast 的反馈，再派发命令。
    let intent = std::mem::take(&mut overlay.intent);
    if let Some(mode) = intent.mode {
        overlay.toast = Some(Toast::new(
            i18n::t_with("playModeChanged", &[("mode", mode.label())]),
            toast::ToastKind::Info,
            time,
        ));
    } else if intent.quality.is_some() {
        overlay.toast = Some(Toast::new(
            i18n::t("qualityChanged"),
            toast::ToastKind::Info,
            time,
        ));
    } else if intent.clear_queue {
        overlay.toast = Some(Toast::new(
            i18n::t("queueCleared"),
            toast::ToastKind::Info,
            time,
        ));
    }
    intent.apply(core, &mut overlay.rpc, &mut overlay.queue);
    list
}

/// 标签栏高度：标签数 × 控件高度 + 间距。
fn rail_height(tokens: &ThemeTokens) -> f32 {
    let count = tabs().len() as f32;
    count * tokens.control.h + (count - 1.0) * tokens.space.s2
}

/// 页面壳目标矩形：主页面模式占视口九成并居中，调整模式收成顶部的紧凑条。
fn shell_target(viewport: Rect, mode: Mode, tokens: &ThemeTokens) -> Rect {
    match mode {
        Mode::Main => {
            let w = viewport.w * SHELL_RATIO;
            let h = viewport.h * SHELL_RATIO;
            Rect::new(
                viewport.x + (viewport.w - w) * 0.5,
                viewport.y + (viewport.h - h) * 0.5,
                w,
                h,
            )
        }
        Mode::Adjust => {
            let w = tokens.space.s4 * 2.0 + RAIL_WIDTH;
            let h = tokens.space.s4 * 2.0
                + tokens.control.h_sm
                + tokens.space.s3
                + rail_height(tokens);
            Rect::new(viewport.x + (viewport.w - w) * 0.5, viewport.y + MARGIN, w, h)
        }
    }
}

/// 页面壳矩形：四条边各一条弹簧，模式切换时整体形变。
fn animated_shell(overlay: &mut Overlay, viewport: Rect) -> Rect {
    let target = shell_target(viewport, overlay.mode, &overlay.light);
    let mut value = [0.0f32; 4];
    for (slot, target_value) in [target.x, target.y, target.w, target.h].into_iter().enumerate() {
        let id = ID_SHELL.anim(slot as u64);
        overlay.anim.set(id, target_value, SpringPreset::SNAPPY);
        value[slot] = overlay.anim.value_or(id, target_value);
    }
    Rect::new(value[0], value[1], value[2], value[3])
}

/// 页面壳：外层浅色玻璃 + 顶部紧凑条 + 侧栏 / 内容区 / 播放栏三块深色玻璃。
///
/// 返回（导航项是否变化，各弹层按钮的矩形）。
#[allow(clippy::too_many_arguments)]
fn draw_shell<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    light: &'a ThemeTokens,
    dark: &'a ThemeTokens,
    mode: Mode,
    page: &mut usize,
    data: &Data,
    lyrics: &Lyrics,
    rpc: &RpcView,
    bar: &mut PlayBar,
    intent: &mut Intent,
    active_popover: Option<Popover>,
) -> (bool, BarAnchors) {
    ctx.set_tokens(light);
    ctx.set_opacity(1.0);
    let tokens = *ctx.tokens;
    let main_alpha = ctx.anim.appear(
        ID_MAIN_PAGE.anim(1),
        1.0,
        if mode == Mode::Main { 1.0 } else { 0.0 },
        SpringPreset::GENTLE,
    );
    let mut changed = false;
    let mut anchors = BarAnchors::default();
    // 整个壳都吃掉点击，避免点面板时游戏也收到点击；子控件后登记，优先级更高。
    ctx.input.add_region(ID_SHELL, rect);
    let outer = tokens.glass_window;
    shell::glass(ctx, rect, outer, 0.96, |ctx, content| {
        let tokens = *ctx.tokens;
        let top = Rect::new(content.x, content.y, content.w, tokens.control.h_sm);
        draw_topbar(ctx, top, mode, data);

        if main_alpha <= 0.01 {
            // 调整位置模式：紧凑条里直接放导航项。
            let rail = Rect::new(
                content.x,
                top.bottom() + tokens.space.s3,
                RAIL_WIDTH.min(content.w),
                rail_height(&tokens),
            );
            changed = controls::tab_rail(ctx, ID_TABS, rail, &tabs(), page);
            return;
        }

        ctx.set_tokens(dark);
        ctx.set_opacity(main_alpha);
        let bar_h = player_bar::bar_height(ctx.tokens);
        let sidebar = Rect::new(
            content.x,
            top.bottom() + tokens.space.s3,
            RAIL_WIDTH.min(content.w),
            (content.bottom() - top.bottom() - tokens.space.s3).max(0.0),
        );
        let main_x = sidebar.right() + tokens.space.s3;
        let main_w = (content.right() - main_x).max(0.0);
        let main_h = (sidebar.h - bar_h - tokens.space.s3).max(0.0);
        let page_rect = Rect::new(main_x, sidebar.y, main_w, main_h);
        let bar_rect = Rect::new(
            main_x,
            page_rect.bottom() + tokens.space.s3,
            main_w,
            bar_h,
        );

        let style = ctx.tokens.glass_sidebar;
        if sidebar.w > 0.0 && sidebar.h > 0.0 {
            shell::glass_inset(ctx, sidebar, style, 1.0, |ctx, inner| {
                changed = controls::tab_rail(ctx, ID_TABS, inner, &tabs(), page);
            });
        }
        if page_rect.w > 0.0 && page_rect.h > 0.0 {
            shell::glass_inset(ctx, page_rect, style, 1.0, |ctx, inner| {
                now_playing::draw(ctx, inner, data, lyrics);
            });
        }
        if bar_rect.w > 0.0 && bar_rect.h > 0.0 {
            shell::glass(ctx, bar_rect, style, 1.0, |ctx, inner| {
                anchors = player_bar::draw(ctx, inner, bar, data, rpc, intent, active_popover);
            });
        }
        ctx.set_opacity(1.0);
        ctx.set_tokens(light);
    });
    (changed, anchors)
}

/// 顶部紧凑条：应用图标 + 名称 + 右侧状态文字。不加卡片，占用面积保持最小。
fn draw_topbar(ctx: &mut UiCtx, rect: Rect, mode: Mode, data: &Data) {
    let tokens = *ctx.tokens;
    let icon_size = tokens.font.lg;
    let icon_rect = Rect::new(
        rect.x,
        rect.y + (rect.h - icon_size) * 0.5,
        icon_size,
        icon_size,
    );
    ctx.icon(Icon::Music, icon_rect, tokens.accent);
    let title_rect = Rect::new(
        icon_rect.right() + tokens.space.s2,
        rect.y,
        (rect.w - icon_size - tokens.space.s2).max(0.0),
        rect.h,
    );
    ctx.text_left(
        i18n::t("title"),
        title_rect,
        tokens.font.md,
        tokens.text,
        Some(title_rect.w),
    );
    // 紧凑条（调整位置模式）宽度放不下状态文字，只在主页面模式画右侧说明。
    if mode == Mode::Main {
        ctx.text_right(
            data.status_text(),
            rect,
            tokens.font.xs,
            tokens.text_secondary,
        );
    }
}

/// 小组件：歌词与频谱条没有卡片，只有大面积浅阴影；歌曲信息与进度用浅色玻璃。
#[allow(clippy::too_many_arguments)]
fn draw_widget<'a>(
    ctx: &mut UiCtx<'a>,
    light: &'a ThemeTokens,
    dark: &'a ThemeTokens,
    index: usize,
    rect: Rect,
    data: &Data,
    lyrics: &Lyrics,
    highlight: bool,
) {
    match index {
        0 => {
            ctx.set_tokens(light);
            draw_track(ctx, rect, data);
        }
        1 => {
            ctx.set_tokens(dark);
            draw_spectrum(ctx, rect, data);
        }
        2 => {
            ctx.set_tokens(dark);
            draw_lyric(ctx, rect, data, lyrics);
        }
        _ => {
            ctx.set_tokens(light);
            draw_progress(ctx, rect, data);
        }
    }
    if highlight {
        let tokens = *ctx.tokens;
        ctx.stroke(rect, tokens.glass_window.radius, 1.0, tokens.accent);
    }
}

/// 歌曲信息：浅色玻璃 + 封面 + 标题 + 艺人。
fn draw_track(ctx: &mut UiCtx, rect: Rect, data: &Data) {
    let style = ctx.tokens.glass_window;
    shell::glass(ctx, rect, style, 0.95, |ctx, content| {
        let tokens = *ctx.tokens;
        let cover = Rect::new(content.x, content.y, content.h, content.h);
        if data.has_cover {
            display::cover(ctx, cover, 0, 1.0);
        } else {
            ctx.fill(cover, tokens.radius.md, tokens.surface_3);
            ctx.icon(Icon::Music, cover.inset(cover.h * 0.3), tokens.text_disabled);
        }
        let text_x = cover.right() + tokens.space.s3;
        let text_width = (content.right() - text_x).max(0.0);
        let title_rect = Rect::new(
            text_x,
            content.y,
            text_width,
            tokens.font.lg + tokens.space.s2,
        );
        ctx.text_left(
            data.title_or_placeholder(),
            title_rect,
            tokens.font.lg,
            tokens.text,
            Some(text_width),
        );
        let artist_rect = Rect::new(
            text_x,
            title_rect.bottom(),
            text_width,
            tokens.font.sm + tokens.space.s2,
        );
        ctx.text_left(
            data.artists_or_placeholder(),
            artist_rect,
            tokens.font.sm,
            tokens.text_secondary,
            Some(text_width),
        );
    });
}

/// 滚动歌词：无卡片，内容直接压在游戏画面上，靠大面积浅阴影区分。
fn draw_lyric(ctx: &mut UiCtx, rect: Rect, data: &Data, lyrics: &Lyrics) {
    let tokens = *ctx.tokens;
    shell::soft_backdrop(ctx, rect);
    let content = rect.inset(tokens.space.s3);
    if lyrics.lines.is_empty() {
        ctx.text_centered(
            i18n::t("lyricsEmpty"),
            content,
            tokens.font.md,
            tokens.text_secondary,
        );
        return;
    }
    let line_height = tokens.font.lg + tokens.space.s3;
    let visible = (content.h / line_height).floor().max(1.0);
    let total = lyrics.lines.len() as f32 * line_height;
    let max_offset = (total - content.h).max(0.0);
    let current = crate::overlay_data::current_line(lyrics, data.position_ms);
    let target = (current as f32 * line_height - (visible - 1.0) * 0.5 * line_height)
        .clamp(0.0, max_offset);
    let offset = ctx.anim.appear(
        ID_LYRIC_SCROLL.anim(1),
        target,
        target,
        SpringPreset::GENTLE,
    );
    let first = (offset / line_height).floor().max(0.0) as usize;
    // 裁剪通道：行可以画到内容区外，由后端 scissor 裁掉。
    ctx.clip_push(content);
    for index in first..lyrics.lines.len() {
        let top = content.y + index as f32 * line_height - offset;
        if top + line_height < content.y || top > content.bottom() {
            continue;
        }
        let (size, color) = if index == current {
            (tokens.font.lg, tokens.text)
        } else {
            (tokens.font.md, tokens.text_secondary)
        };
        let line_rect = Rect::new(content.x, top, content.w, line_height);
        ctx.text_left(&lyrics.lines[index], line_rect, size, color, Some(content.w));
    }
    ctx.clip_pop();
}

/// 歌曲进度：浅色玻璃 + 当前时间 / 总时长 + 胶囊进度条。
fn draw_progress(ctx: &mut UiCtx, rect: Rect, data: &Data) {
    let style = ctx.tokens.glass_window;
    shell::glass(ctx, rect, style, 0.95, |ctx, content| {
        let tokens = *ctx.tokens;
        let label_rect = Rect::new(
            content.x,
            content.y,
            content.w,
            tokens.font.xs + tokens.space.s2,
        );
        ctx.text_left(
            &crate::overlay_data::format_time(data.position_ms),
            label_rect,
            tokens.font.xs,
            tokens.text_secondary,
            None,
        );
        ctx.text_right(
            &crate::overlay_data::format_time(data.duration_ms),
            label_rect,
            tokens.font.xs,
            tokens.text_secondary,
        );
        let bar = Rect::new(
            content.x,
            content.bottom() - tokens.space.s2,
            content.w,
            tokens.space.s2,
        );
        display::progress(ctx, ID_PROGRESS_BAR, bar, data.progress);
    });
}

/// 频谱条：无卡片，每个频段一根胶囊柱；没有数据时停在基线，不做假动画。
fn draw_spectrum(ctx: &mut UiCtx, rect: Rect, data: &Data) {
    let tokens = *ctx.tokens;
    shell::soft_backdrop(ctx, rect);
    let content = rect.inset(tokens.space.s2);
    let gap = tokens.space.s1;
    let count = SPECTRUM_BARS as f32;
    let bar_width = ((content.w - gap * (count - 1.0)) / count).max(1.0);
    for index in 0..SPECTRUM_BARS {
        let level = data
            .spectrum
            .get(index)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let height = (content.h * level).max(tokens.space.s1);
        let bar = Rect::new(
            content.x + (bar_width + gap) * index as f32,
            content.bottom() - height,
            bar_width,
            height,
        );
        let color = if level > 0.0 {
            tokens.accent
        } else {
            tokens.text_secondary
        };
        ctx.fill(bar, tokens.radius.full, color);
    }
}

fn layout_path() -> Option<PathBuf> {
    crate::module_data_dir().map(|dir| dir.join(LAYOUT_FILE))
}

fn load_layout() -> Option<[Anchor; 4]> {
    let path = layout_path()?;
    let content = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&content).ok()?;
    let overlays = value.get("overlays")?;
    let mut anchors = default_widgets().map(|widget| widget.anchor);
    for (index, widget) in default_widgets().iter().enumerate() {
        if let Some(anchor) = overlays.get(widget.key).and_then(Anchor::from_json) {
            anchors[index] = anchor;
        }
    }
    Some(anchors)
}

fn save_layout(widgets: &[Widget; 4]) {
    let Some(path) = layout_path() else {
        return;
    };
    let mut overlays = serde_json::Map::new();
    for widget in widgets {
        overlays.insert(widget.key.to_owned(), widget.anchor.to_json());
    }
    let value = serde_json::json!({ "version": 2, "overlays": overlays });
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(error) = std::fs::write(&path, value.to_string()) {
        crate::diag::log(&format!("布局持久化失败: {error}"));
    }
}
