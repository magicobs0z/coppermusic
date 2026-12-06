//! 游戏内覆盖层场景：页面壳（亮色）+ 主页面（深色）+ 四个可拖动小组件。
//!
//! 所有视觉元素都通过标准组件库绘制，颜色与圆角来自模组内置令牌表：
//! 页面壳为液态玻璃面板，标题栏、标签页、主页面与小组件统一走深色表，
//! 玻璃负责模糊背景、加深与描边，内部层级只靠微色阶区分。
//!
//! 主页面打开时隐藏小组件、只显示主面板；切到「调整位置」标签后隐藏主面板，
//! 页面壳收成顶部的紧凑条，小组件进入调整模式：可拖动，松手后按最近边吸附，
//! 位置持久化到 `ui-layout.json`。

use copper_mod_core::ModCore;
use copper_mod_render::anchor::{Anchor, DragState, Horizontal, Vertical};
use copper_mod_render::anim::{Animator, SpringPreset};
use copper_mod_render::components::{
    controls, display, shell, InputState, Pointer, UiCtx, WidgetId,
};
use copper_mod_render::theme::ThemeTokens;
use copper_mod_render::{DrawList, Rect};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MARGIN: f32 = 24.0;
const SHELL_MAX_WIDTH: f32 = 960.0;
const SHELL_MAX_HEIGHT: f32 = 600.0;
const RAIL_WIDTH: f32 = 168.0;
const SPECTRUM_BARS: usize = 24;
const LAYOUT_FILE: &str = "ui-layout.json";

/// 标签页；最后一项是位置调整入口。
const TABS: [&str; 4] = ["播放", "歌单", "设置", "调整位置"];
const TAB_ADJUST: usize = 3;

const ID_TABS: WidgetId = WidgetId::new(1);
const ID_SHELL: WidgetId = WidgetId::new(2);
const ID_MAIN_PAGE: WidgetId = WidgetId::new(3);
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

/// 当前歌词：按歌词块修订号缓存，行文本只在换词时重建。
#[derive(Debug, Default)]
struct Lyrics {
    hash: u64,
    lines: Vec<String>,
    starts: Vec<u32>,
}

/// 一帧需要的播放数据；没有后端时用占位值。
struct Data {
    title: String,
    artists: String,
    progress: f32,
    position_ms: u64,
    duration_ms: u64,
    has_cover: bool,
    /// 频谱电平（0..1）。后端 IPC 目前没有频谱数据，恒为空，频谱条保持静止。
    spectrum: Vec<f32>,
}

impl Data {
    fn placeholder() -> Self {
        Self {
            title: "未连接播放器".into(),
            artists: "铜傀儡播放器".into(),
            progress: 0.0,
            position_ms: 0,
            duration_ms: 0,
            has_cover: false,
            spectrum: Vec::new(),
        }
    }

    fn collect(core: &ModCore) -> Self {
        let snapshot = core.snapshot();
        let position = core.position_ms();
        let duration = snapshot.as_ref().map(|item| item.duration_ms).unwrap_or(0);
        let progress = if duration > 0 {
            (position as f32 / duration as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            title: snapshot
                .as_ref()
                .map(|item| item.title.clone())
                .unwrap_or_default(),
            artists: snapshot
                .as_ref()
                .map(|item| item.artists.clone())
                .unwrap_or_default(),
            progress,
            position_ms: position,
            duration_ms: duration,
            has_cover: core.cover().is_some(),
            spectrum: Vec::new(),
        }
    }
}

struct Overlay {
    light: ThemeTokens,
    dark: ThemeTokens,
    anim: Animator,
    input: InputState,
    mode: Mode,
    tab: usize,
    widgets: [Widget; 4],
    lyrics: Lyrics,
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
            tab: 0,
            widgets,
            lyrics: Lyrics::default(),
            layout_dirty: false,
            clock: now,
            last: now,
        })
    })
}

/// 生成一帧绘制列表。`core` 为空时用占位数据（独立验证程序）。
pub fn build(core: Option<&ModCore>, width: f32, height: f32) -> DrawList {
    let viewport = Rect::new(0.0, 0.0, width, height);
    let mut list = DrawList::new(viewport);
    let pointer = crate::input::pointer(width, height).unwrap_or(Pointer::idle());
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

    let light = overlay.light;
    let dark = overlay.dark;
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

    let mut next_mode = mode;
    {
        let anim = &mut overlay.anim;
        let input = &mut overlay.input;
        let tab = &mut overlay.tab;
        let widgets = &overlay.widgets;
        let lyrics = &overlay.lyrics;
        crate::text_host::with_renderer(|text| {
            let mut ctx = UiCtx {
                tokens: &dark,
                list: &mut list,
                anim,
                text,
                input,
                pointer,
                time,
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
                    index,
                    rect,
                    &data,
                    lyrics,
                    hovered || widget.drag.active,
                );
            }
            ctx.set_opacity(1.0);
            next_mode = draw_shell(&mut ctx, shell, &light, &dark, mode, tab);
        });
    }
    overlay.mode = next_mode;

    let over_ui = overlay.input.pointer_over_ui(pointer)
        || overlay.widgets.iter().any(|widget| widget.drag.active);
    crate::input::set_pointer_over_ui(over_ui);
    overlay.input.end_frame(pointer);
    crate::input::clear_edges();

    if overlay.layout_dirty {
        overlay.layout_dirty = false;
        save_layout(&overlay.widgets);
    }
    list
}

/// 歌词块换了才重建行文本；每帧只做一次修订号比较。
fn sync_lyrics(lyrics: &mut Lyrics, core: Option<&ModCore>) {
    let source = core.and_then(ModCore::lyrics);
    let hash = source.as_ref().map_or(0, |item| item.0);
    if hash == lyrics.hash {
        return;
    }
    lyrics.hash = hash;
    lyrics.lines.clear();
    lyrics.starts.clear();
    let Some(source) = source else {
        return;
    };
    for line in source.2.iter() {
        let text = line.text.split('\0').next().unwrap_or_default().trim();
        if text.is_empty() {
            continue;
        }
        lyrics.lines.push(text.to_owned());
        lyrics.starts.push(line.start_ms);
    }
}

/// 当前行：最后一行起始时间不晚于播放位置。
fn current_line(lyrics: &Lyrics, position_ms: u64) -> usize {
    let index = lyrics
        .starts
        .partition_point(|start| (*start as u64) <= position_ms);
    index.saturating_sub(1)
}

/// 标签栏高度：标签数 × 控件高度 + 间距。
fn rail_height(tokens: &ThemeTokens) -> f32 {
    let count = TABS.len() as f32;
    count * tokens.control.h + (count - 1.0) * tokens.space.s2
}

/// 页面壳目标矩形：主页面模式居中铺开，调整模式收成顶部的紧凑条。
fn shell_target(viewport: Rect, mode: Mode, tokens: &ThemeTokens) -> Rect {
    match mode {
        Mode::Main => {
            let w = (viewport.w - MARGIN * 2.0).clamp(0.0, SHELL_MAX_WIDTH);
            let h = (viewport.h - MARGIN * 2.0).clamp(0.0, SHELL_MAX_HEIGHT);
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
                + tokens.control.h_lg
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

/// 页面壳：标题栏 + 左侧标签页 + 深色主页面。返回切换后的模式。
fn draw_shell<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    _light: &'a ThemeTokens,
    dark: &'a ThemeTokens,
    mode: Mode,
    tab: &mut usize,
) -> Mode {
    // 玻璃质感：页面壳改用液态玻璃面板，令牌统一走深色表。
    ctx.set_tokens(dark);
    ctx.set_opacity(1.0);
    let tokens = *ctx.tokens;
    let main_alpha = ctx.anim.appear(
        ID_MAIN_PAGE.anim(1),
        1.0,
        if mode == Mode::Main { 1.0 } else { 0.0 },
        SpringPreset::GENTLE,
    );
    let mut changed = false;
    // 整个壳都吃掉点击，避免点面板时游戏也收到点击；标签项后登记，优先级更高。
    ctx.input.add_region(ID_SHELL, rect);
    shell::glass_panel(ctx, rect, 0.94, |ctx, content| {
        let title_rect = Rect::new(content.x, content.y, content.w, tokens.control.h_lg);
        let note = if mode == Mode::Main { "游戏内遥控" } else { "" };
        shell::title_bar(ctx, title_rect, "铜傀儡播放器", note);

        let rail_rect = Rect::new(
            content.x,
            title_rect.bottom() + tokens.space.s3,
            RAIL_WIDTH.min(content.w),
            rail_height(&tokens),
        );
        changed = controls::tab_rail(ctx, ID_TABS, rail_rect, &TABS, tab);

        if main_alpha > 0.01 {
            let main_rect = Rect::new(
                rail_rect.right() + tokens.space.s3,
                rail_rect.y,
                (content.right() - rail_rect.right() - tokens.space.s3).max(0.0),
                (content.bottom() - rail_rect.y).max(0.0),
            );
            if main_rect.w > 0.0 && main_rect.h > 0.0 {
                ctx.set_opacity(main_alpha);
                // 主页面内部内容待接入。
                shell::main_page(ctx, main_rect, |_, _| {});
                ctx.set_opacity(1.0);
            }
        }
    });
    if changed {
        if *tab == TAB_ADJUST {
            Mode::Adjust
        } else {
            Mode::Main
        }
    } else {
        mode
    }
}

fn draw_widget(
    ctx: &mut UiCtx,
    index: usize,
    rect: Rect,
    data: &Data,
    lyrics: &Lyrics,
    highlight: bool,
) {
    match index {
        0 => draw_track(ctx, rect, data),
        1 => draw_spectrum(ctx, rect, data),
        2 => draw_lyric(ctx, rect, data, lyrics),
        _ => draw_progress(ctx, rect, data),
    }
    if highlight {
        let tokens = *ctx.tokens;
        ctx.stroke(rect, tokens.radius.lg, 1.0, tokens.accent);
    }
}

/// 歌曲信息：封面 + 标题 + 艺人。
fn draw_track(ctx: &mut UiCtx, rect: Rect, data: &Data) {
    shell::glass_panel(ctx, rect, 0.92, |ctx, content| {
        let tokens = *ctx.tokens;
        let cover = Rect::new(content.x, content.y, content.h, content.h);
        if data.has_cover {
            display::cover(ctx, cover, 0, 1.0);
        } else {
            ctx.fill(cover, tokens.radius.md, tokens.surface_3);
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
            &data.title,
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
            &data.artists,
            artist_rect,
            tokens.font.sm,
            tokens.text_secondary,
            Some(text_width),
        );
    });
}

/// 滚动歌词：当前行居中并高亮，滚动位置用弹簧跟随。
fn draw_lyric(ctx: &mut UiCtx, rect: Rect, data: &Data, lyrics: &Lyrics) {
    shell::glass_panel(ctx, rect, 0.92, |ctx, content| {
        let tokens = *ctx.tokens;
        if lyrics.lines.is_empty() {
            ctx.text_centered("暂无歌词", content, tokens.font.md, tokens.text_secondary);
            return;
        }
        let line_height = tokens.font.lg + tokens.space.s3;
        let visible = (content.h / line_height).floor().max(1.0);
        let total = lyrics.lines.len() as f32 * line_height;
        let max_offset = (total - content.h).max(0.0);
        let current = current_line(lyrics, data.position_ms);
        let target = (current as f32 * line_height - (visible - 1.0) * 0.5 * line_height)
            .clamp(0.0, max_offset);
        let offset = ctx.anim.appear(
            ID_LYRIC_SCROLL.anim(1),
            target,
            target,
            SpringPreset::GENTLE,
        );
        let first = (offset / line_height).floor().max(0.0) as usize;
        for index in first..lyrics.lines.len() {
            let top = content.y + index as f32 * line_height - offset;
            // 没有裁剪通道：只画完整落在内容区里的行。
            if top < content.y - 0.5 || top + line_height > content.bottom() + 0.5 {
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
    });
}

/// 歌曲进度：当前时间 / 总时长 + 胶囊进度条。
fn draw_progress(ctx: &mut UiCtx, rect: Rect, data: &Data) {
    shell::glass_panel(ctx, rect, 0.92, |ctx, content| {
        let tokens = *ctx.tokens;
        let label_rect = Rect::new(
            content.x,
            content.y,
            content.w,
            tokens.font.xs + tokens.space.s2,
        );
        ctx.text_left(
            &format_time(data.position_ms),
            label_rect,
            tokens.font.xs,
            tokens.text_secondary,
            None,
        );
        ctx.text_right(
            &format_time(data.duration_ms),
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

/// 频谱条：每个频段一根胶囊柱；没有数据时停在基线，不做假动画。
fn draw_spectrum(ctx: &mut UiCtx, rect: Rect, data: &Data) {
    shell::glass_panel(ctx, rect, 0.92, |ctx, content| {
        let tokens = *ctx.tokens;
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
                tokens.segment_track
            };
            ctx.fill(bar, tokens.radius.full, color);
        }
    });
}

fn format_time(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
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
