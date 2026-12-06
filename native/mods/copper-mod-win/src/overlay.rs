//! 游戏内覆盖层场景：页面壳（浅色玻璃）+ 主页面（深色玻璃）+ 四个可拖动小组件。
//!
//! 材质分档（参数全部来自内置令牌表）：
//! - 页面壳外层与「歌曲信息」「歌曲进度」小组件用浅色玻璃：高斯模糊 + 白纱，不叠黑；
//! - 壳内主页面用深色玻璃：高斯模糊 + 轻度加深；
//! - 歌词与频谱条没有卡片，内容直接压在游戏画面上，只靠大面积浅阴影区分。
//!
//! 主页面打开时隐藏小组件；切到「调整位置」标签后隐藏主面板，页面壳收成顶部的
//! 紧凑条，小组件进入调整模式：可拖动，松手后按最近边吸附，位置持久化到
//! `ui-layout.json`。
//!
//! 主页面三个标签页都直接接后端：播放控制、seek、音量、播放模式、音质、队列跳转
//! 与清空都走 `ModCore` 的命令通道，结果由状态快照反映，本地不做假状态。

use copper_mod_core::ModCore;
use copper_mod_render::anchor::{Anchor, DragState, Horizontal, Vertical};
use copper_mod_render::anim::{Animator, SpringPreset};
use copper_mod_render::components::{
    controls, display, input, scroll, shell, toast, InputState, Pointer, ScrollState, TextInput,
    Toast, ToastKind, UiCtx, WidgetId,
};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::theme::ThemeTokens;
use copper_mod_render::{DrawList, Rect};
use player_ipc::{flags, quality as quality_code, repeat, status, QueueItemSnapshot};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MARGIN: f32 = 24.0;
/// 页面壳占游戏窗口的比例。
const SHELL_RATIO: f32 = 0.9;
const RAIL_WIDTH: f32 = 148.0;
const SPECTRUM_BARS: usize = 24;
const LAYOUT_FILE: &str = "ui-layout.json";

/// 标签页；最后一项是位置调整入口。文案走 i18n 表。
fn tabs() -> [(Icon, &'static str); 4] {
    [
        (Icon::Disc3, i18n::t("tabPlaying")),
        (Icon::ListMusic, i18n::t("tabPlaylists")),
        (Icon::Settings, i18n::t("tabSettings")),
        (Icon::Move, i18n::t("adjustPosition")),
    ]
}
const TAB_ADJUST: usize = 3;
const TAB_QUEUE: usize = 1;
const TAB_SETTINGS: usize = 2;

/// 音质档位：显示名与后端码一一对应。
const QUALITIES: [(&str, u8); 5] = [
    ("128k", quality_code::K128),
    ("320k", quality_code::K320),
    ("FLAC", quality_code::FLAC),
    ("FLAC 24", quality_code::FLAC24),
    ("Hi-Res", quality_code::HIRES),
];
/// `set_quality` 接受的字符串。
const QUALITY_KEYS: [&str; 5] = ["128k", "320k", "flac", "flac24bit", "hires"];
/// 播放模式：与 `repeat` 码一一对应。
fn modes() -> [&'static str; 3] {
    [
        i18n::t("modeSequential"),
        i18n::t("modeLoopAll"),
        i18n::t("modeLoopOne"),
    ]
}

/// 独立验证程序的占位歌词（修订号固定，只在无后端时使用）。
const DEMO_LYRIC_HASH: u64 = 1;
const DEMO_LYRICS: [(&str, u32); 6] = [
    ("把夜色折成一条河", 0),
    ("铜色的灯在窗外沉默", 18_000),
    ("我们踩着同一段节拍", 42_000),
    ("直到潮水退回海岸", 66_000),
    ("旧城的钟敲了又停", 96_000),
    ("天亮之前再唱一遍", 128_000),
];

const ID_TABS: WidgetId = WidgetId::new(1);
const ID_SHELL: WidgetId = WidgetId::new(2);
const ID_MAIN_PAGE: WidgetId = WidgetId::new(3);
const ID_TRACK: WidgetId = WidgetId::new(10);
const ID_SPECTRUM: WidgetId = WidgetId::new(11);
const ID_LYRIC: WidgetId = WidgetId::new(12);
const ID_PROGRESS: WidgetId = WidgetId::new(13);
const ID_PROGRESS_BAR: WidgetId = WidgetId::new(14);
const ID_LYRIC_SCROLL: WidgetId = WidgetId::new(15);
const ID_PLAY: WidgetId = WidgetId::new(20);
const ID_PREV: WidgetId = WidgetId::new(21);
const ID_NEXT: WidgetId = WidgetId::new(22);
const ID_SHUFFLE: WidgetId = WidgetId::new(23);
const ID_REPEAT: WidgetId = WidgetId::new(24);
const ID_SEEK: WidgetId = WidgetId::new(25);
const ID_VOLUME: WidgetId = WidgetId::new(26);
const ID_QUALITY: WidgetId = WidgetId::new(27);
const ID_MODE: WidgetId = WidgetId::new(28);
const ID_SHUFFLE_SWITCH: WidgetId = WidgetId::new(29);
const ID_QUEUE: WidgetId = WidgetId::new(30);
const ID_CLEAR: WidgetId = WidgetId::new(31);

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

/// 一帧需要的播放数据。
struct Data {
    /// 是否连上了后端（没有后端时是独立验证程序的占位数据）。
    connected: bool,
    title: String,
    artists: String,
    progress: f32,
    position_ms: u64,
    duration_ms: u64,
    has_cover: bool,
    /// 频谱电平（0..1）。后端 IPC 目前没有频谱数据，恒为空，频谱条保持静止。
    spectrum: Vec<f32>,
    status: u8,
    repeat: u8,
    shuffle: bool,
    quality: u8,
    volume: f32,
    can_seek: bool,
    queue: Vec<QueueItemSnapshot>,
    queue_index: usize,
}

impl Data {
    /// 独立验证程序（`glass-demo`）的占位数据：只在没有后端时使用，用于检查排版。
    fn placeholder() -> Self {
        let queue = ["星港", "潮汐", "旧城", "夜航", "铜色黎明", "回声"]
            .iter()
            .enumerate()
            .map(|(index, title)| QueueItemSnapshot {
                id: format!("demo:{index}"),
                title: (*title).to_owned(),
                artists: "铜傀儡播放器".to_owned(),
                duration_ms: 180_000 + index as u32 * 24_000,
            })
            .collect();
        Self {
            connected: false,
            title: "未连接播放器".into(),
            artists: "铜傀儡播放器".into(),
            progress: 0.36,
            position_ms: 64_000,
            duration_ms: 178_000,
            has_cover: false,
            spectrum: Vec::new(),
            status: status::PAUSED,
            repeat: repeat::ALL,
            shuffle: false,
            quality: quality_code::FLAC,
            volume: 0.72,
            can_seek: true,
            queue,
            queue_index: 1,
        }
    }

    fn collect(core: &ModCore) -> Self {
        let snapshot = core.snapshot();
        let position = core.position_ms();
        let Some(snapshot) = snapshot else {
            return Self {
                connected: true,
                title: String::new(),
                artists: String::new(),
                progress: 0.0,
                position_ms: 0,
                duration_ms: 0,
                has_cover: false,
                spectrum: Vec::new(),
                status: status::IDLE,
                repeat: repeat::OFF,
                shuffle: false,
                quality: quality_code::K320,
                volume: 1.0,
                can_seek: false,
                queue: Vec::new(),
                queue_index: 0,
            };
        };
        let duration = snapshot.duration_ms;
        let progress = if duration > 0 {
            (position as f32 / duration as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            connected: true,
            title: snapshot.title.clone(),
            artists: snapshot.artists.clone(),
            progress,
            position_ms: position,
            duration_ms: duration,
            has_cover: core.cover().is_some(),
            spectrum: Vec::new(),
            status: snapshot.status,
            repeat: snapshot.repeat,
            shuffle: snapshot.shuffle,
            quality: snapshot.quality,
            volume: snapshot.volume.clamp(0.0, 1.0),
            can_seek: snapshot.flags & flags::CAN_SEEK != 0,
            queue: snapshot.queue.clone(),
            queue_index: snapshot.queue_index as usize,
        }
    }

    fn playing(&self) -> bool {
        self.status == status::PLAYING
    }
}

/// 主页面交互攒下的命令；画完一帧后统一派发，避免在绘制闭包里持有后端引用。
#[derive(Debug, Default)]
struct Actions {
    toggle: bool,
    next: bool,
    previous: bool,
    seek_ms: Option<u64>,
    volume: Option<f32>,
    repeat: Option<u8>,
    shuffle: Option<bool>,
    quality: Option<usize>,
    jump: Option<usize>,
    clear: bool,
}

impl Actions {
    fn apply(self, core: Option<&ModCore>) {
        let Some(core) = core else {
            return;
        };
        if self.toggle {
            core.toggle();
        }
        if self.next {
            core.next();
        }
        if self.previous {
            core.previous();
        }
        if let Some(position) = self.seek_ms {
            core.seek(position);
        }
        if let Some(volume) = self.volume {
            core.set_volume(volume);
        }
        if self.repeat.is_some() || self.shuffle.is_some() {
            core.set_mode(self.repeat, self.shuffle);
        }
        if let Some(index) = self.quality {
            if let Some(key) = QUALITY_KEYS.get(index) {
                core.set_quality(key);
            }
        }
        if let Some(index) = self.jump {
            core.jump(index);
        }
        if self.clear {
            core.clear_queue();
        }
    }
}

/// 主页面跨帧状态：标签页、队列滚动、拖动中的滑块与待派发命令。
#[derive(Debug, Default)]
struct PageState {
    tab: usize,
    /// 队列列表滚动状态。
    queue_scroll: ScrollState,
    /// 拖动中的音量；松手后清空。
    volume: Option<f32>,
    /// 上一次派发出去的音量，用于拖动时限流。
    volume_sent: f32,
    /// 拖动中的进度比例；松手后换算成 seek 命令。
    seek: Option<f32>,
    actions: Actions,
}

struct Overlay {
    light: ThemeTokens,
    dark: ThemeTokens,
    anim: Animator,
    input: InputState,
    mode: Mode,
    widgets: [Widget; 4],
    lyrics: Lyrics,
    page: PageState,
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
            widgets,
            lyrics: Lyrics::default(),
            page: PageState::default(),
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

/// 独立验证程序用：强制指定标签页与模式，便于逐页截图自检。
pub fn build_at(
    core: Option<&ModCore>,
    width: f32,
    height: f32,
    tab: usize,
    adjust: bool,
) -> DrawList {
    build_with(core, width, height, Some((tab, adjust)))
}

/// 基础设施自检页（仅独立验证程序使用）：文本输入 + 长列表滚动 + Toast。
///
/// 产品界面不暴露这一页；它只用来在 `glass-demo` 里验证阶段 0 的基础设施：
/// 键盘输入、选区与剪贴板、裁剪通道、虚拟列表、图标、i18n 与 Toast。
pub fn build_infra_demo(width: f32, height: f32) -> DrawList {
    static DEMO: OnceLock<Mutex<InfraDemo>> = OnceLock::new();
    let demo = DEMO.get_or_init(|| {
        Mutex::new(InfraDemo {
            input: TextInput::default(),
            scroll: ScrollState::default(),
            toast: None,
            anim: Animator::new(),
            input_state: InputState::new(),
            clock: Instant::now(),
            last: Instant::now(),
            script_frames: 0,
        })
    });
    let viewport = Rect::new(0.0, 0.0, width, height);
    let mut list = DrawList::new(viewport);
    let pointer = crate::input::pointer(width, height).unwrap_or(Pointer::idle());
    let mut keys = crate::input::take_keys();
    let script = infra_script();
    let mut guard = demo.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let demo = &mut *guard;
    // 合成按键只在最初两帧注入，避免每帧重复插入同一段文本。
    if demo.script_frames < 2 {
        keys.extend(script.keys.iter().copied());
        demo.script_frames += 1;
    }
    if script.focus && demo.script_frames <= 2 {
        demo.input.focused = true;
        demo.input_state.set_focus(Some(ID_DEMO_INPUT));
    }
    if script.scroll > 0.0 {
        demo.scroll.scroll_to(script.scroll);
    }
    let now = Instant::now();
    let dt = now.duration_since(demo.last).as_secs_f32();
    demo.last = now;
    let time = now.duration_since(demo.clock).as_secs_f32();
    demo.anim.tick(dt);
    demo.input_state.begin_frame();

    let light = ThemeTokens::light();
    let panel = Rect::new(width * 0.08, height * 0.08, width * 0.84, height * 0.84);
    let mut clipboard_copy: Option<String> = None;
    let mut want_paste = false;
    crate::text_host::with_renderer(|text| {
        let mut ctx = UiCtx {
            tokens: &light,
            list: &mut list,
            anim: &mut demo.anim,
            text,
            input: &mut demo.input_state,
            pointer,
            time,
            dt,
            keys: &keys,
            opacity: 1.0,
        };
        shell::page_shell(&mut ctx, panel, |ctx, inner| {
            let tokens = *ctx.tokens;
            let input_rect = Rect::new(inner.x, inner.y, inner.w, tokens.control.h);
            let outcome = input::text_input(
                ctx,
                ID_DEMO_INPUT,
                input_rect,
                &mut demo.input,
                i18n::t("searchPlaceholder"),
                Icon::Search,
                &keys,
            );
            clipboard_copy = outcome.copy.clone();
            want_paste = outcome.paste;
            if outcome.submitted {
                demo.toast = Some(Toast::new(
                    format!("{}：{}", i18n::t("search"), demo.input.text),
                    ToastKind::Info,
                    time,
                ));
            }
            if outcome.cancelled {
                demo.toast = Some(Toast::new(
                    i18n::t("cancel").to_owned(),
                    ToastKind::Warning,
                    time,
                ));
            }

            let toast_h = tokens.control.h_sm;
            let body = Rect::new(
                inner.x,
                input_rect.bottom() + tokens.space.s3,
                inner.w,
                (inner.bottom() - input_rect.bottom() - toast_h - tokens.space.s3).max(0.0),
            );
            let row_h = tokens.control.h;
            let rows = DEMO_ROWS;
            scroll::scroll_view(
                ctx,
                ID_DEMO_LIST,
                body,
                &mut demo.scroll,
                rows,
                row_h,
                |ctx, frame| {
                    let tokens = *ctx.tokens;
                    for index in frame.first..frame.end.min(rows) {
                        let row = frame.row(index, row_h);
                        let hovered =
                            ctx.interact(ID_DEMO_LIST.child(index as u64), row).hovered;
                        if hovered {
                            ctx.fill(row, tokens.radius.md, tokens.hover);
                        }
                        let label = format!("{:03}  {}", index + 1, i18n::t("colTitle"));
                        ctx.text_left(&label, row, tokens.font.sm, tokens.text, None);
                    }
                },
            );

            if let Some(item) = demo.toast.as_ref() {
                let toast_w = toast::toast_width(ctx, item).min(inner.w);
                let rect = Rect::new(
                    inner.x + (inner.w - toast_w) * 0.5,
                    inner.bottom() - toast_h,
                    toast_w,
                    toast_h,
                );
                if !toast::toast(ctx, ID_DEMO_TOAST.anim(1), rect, item) {
                    demo.toast = None;
                }
            }
        });
    });

    // 剪贴板是平台能力：在绘制回调之外落地。
    if let Some(text) = clipboard_copy {
        crate::input::set_clipboard_text(&text);
    }
    if want_paste {
        if let Some(text) = crate::input::clipboard_text() {
            demo.input.insert(&text);
        }
    }

    crate::input::set_pointer_over_ui(demo.input_state.pointer_over_ui(pointer));
    crate::input::set_text_focus(demo.input_state.focus().is_some());
    demo.input_state.end_frame(pointer);
    crate::input::clear_edges();
    list
}

/// 基础设施自检页的跨帧状态。
struct InfraDemo {
    input: TextInput,
    scroll: ScrollState,
    toast: Option<Toast>,
    anim: Animator,
    input_state: InputState,
    clock: Instant,
    last: Instant,
    /// 已注入合成按键的帧数。
    script_frames: u32,
}

/// 自检页的长列表行数：远超一屏，用于验证虚拟列表与裁剪。
const DEMO_ROWS: usize = 500;
const ID_DEMO_INPUT: WidgetId = WidgetId::new(900);
const ID_DEMO_LIST: WidgetId = WidgetId::new(901);
const ID_DEMO_TOAST: WidgetId = WidgetId::new(902);

/// 自检脚本：无桌面会话里发不出真实输入，用环境变量注入合成按键与滚动量。
struct InfraScript {
    keys: Vec<copper_mod_render::components::KeyEvent>,
    focus: bool,
    scroll: f32,
}

fn infra_script() -> &'static InfraScript {
    static SCRIPT: OnceLock<InfraScript> = OnceLock::new();
    SCRIPT.get_or_init(|| {
        use copper_mod_render::components::{Key, KeyEvent};
        let text = std::env::var("COPPER_DEMO_INFRA_KEYS").unwrap_or_default();
        let mut keys: Vec<KeyEvent> = text
            .chars()
            .map(|ch| KeyEvent::new(Key::Char(ch)))
            .collect();
        if std::env::var("COPPER_DEMO_INFRA_ENTER").is_ok() {
            keys.push(KeyEvent::new(Key::Enter));
        }
        if std::env::var("COPPER_DEMO_INFRA_SELECT").is_ok() {
            keys.push(KeyEvent::with_mods(Key::Char('a'), true, false));
        }
        InfraScript {
            keys,
            focus: std::env::var("COPPER_DEMO_INFRA_FOCUS").is_ok(),
            scroll: std::env::var("COPPER_DEMO_INFRA_SCROLL")
                .ok()
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(0.0),
        }
    })
}

fn build_with(
    core: Option<&ModCore>,
    width: f32,
    height: f32,
    forced: Option<(usize, bool)>,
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

    if let Some((tab, adjust)) = forced {
        overlay.page.tab = tab.min(tabs().len() - 1);
        overlay.mode = if adjust { Mode::Adjust } else { Mode::Main };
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

    let mut next_mode = mode;
    {
        let anim = &mut overlay.anim;
        let input = &mut overlay.input;
        let widgets = &overlay.widgets;
        let lyrics = &overlay.lyrics;
        let page = &mut overlay.page;
        let light = &overlay.light;
        let dark = &overlay.dark;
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
            next_mode = draw_shell(&mut ctx, shell, light, dark, mode, page, &data, lyrics);
        });
    }
    overlay.mode = next_mode;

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
    let actions = std::mem::take(&mut overlay.page.actions);
    actions.apply(core);
    list
}

/// 歌词块换了才重建行文本；每帧只做一次修订号比较。
///
/// 独立验证程序（没有后端）用一组占位歌词检查排版，真实运行时只会用后端的歌词块。
fn sync_lyrics(lyrics: &mut Lyrics, core: Option<&ModCore>) {
    let source = core.and_then(ModCore::lyrics);
    let hash = match source.as_ref() {
        Some(item) => item.0,
        None if core.is_none() => DEMO_LYRIC_HASH,
        None => 0,
    };
    if hash == lyrics.hash {
        return;
    }
    lyrics.hash = hash;
    lyrics.lines.clear();
    lyrics.starts.clear();
    if let Some(source) = source {
        for line in source.2.iter() {
            let text = line.text.split('\0').next().unwrap_or_default().trim();
            if text.is_empty() {
                continue;
            }
            lyrics.lines.push(text.to_owned());
            lyrics.starts.push(line.start_ms);
        }
        return;
    }
    if core.is_none() {
        for (text, start) in DEMO_LYRICS {
            lyrics.lines.push(text.to_owned());
            lyrics.starts.push(start);
        }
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

/// 页面壳：外层浅色玻璃 + 顶部紧凑条 + 左侧图标标签栏 + 深色玻璃主页面。
/// 返回切换后的模式。
#[allow(clippy::too_many_arguments)]
fn draw_shell<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    light: &'a ThemeTokens,
    dark: &'a ThemeTokens,
    mode: Mode,
    page: &mut PageState,
    data: &Data,
    lyrics: &Lyrics,
) -> Mode {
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
    // 整个壳都吃掉点击，避免点面板时游戏也收到点击；标签项后登记，优先级更高。
    ctx.input.add_region(ID_SHELL, rect);
    let outer = tokens.glass_window;
    shell::glass(ctx, rect, outer, 0.96, |ctx, content| {
        let top = Rect::new(content.x, content.y, content.w, tokens.control.h_sm);
        draw_topbar(ctx, top, mode, data);

        let rail_rect = Rect::new(
            content.x,
            top.bottom() + tokens.space.s3,
            RAIL_WIDTH.min(content.w),
            rail_height(&tokens),
        );
        changed = controls::tab_rail(ctx, ID_TABS, rail_rect, &tabs(), &mut page.tab);

        if main_alpha > 0.01 {
            let main_rect = Rect::new(
                rail_rect.right() + tokens.space.s3,
                rail_rect.y,
                (content.right() - rail_rect.right() - tokens.space.s3).max(0.0),
                (content.bottom() - rail_rect.y).max(0.0),
            );
            if main_rect.w > 0.0 && main_rect.h > 0.0 {
                ctx.set_tokens(dark);
                ctx.set_opacity(main_alpha);
                let inner = ctx.tokens.glass_sidebar;
                shell::glass_inset(ctx, main_rect, inner, 1.0, |ctx, page_rect| {
                    draw_page(ctx, page_rect, page, data, lyrics);
                });
                ctx.set_opacity(1.0);
                ctx.set_tokens(light);
            }
        }
    });
    if changed {
        if page.tab == TAB_ADJUST {
            Mode::Adjust
        } else {
            Mode::Main
        }
    } else {
        mode
    }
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
        ctx.text_right(&status_text(data), rect, tokens.font.xs, tokens.text_secondary);
    }
}

/// 顶栏右侧的状态文字。
fn status_text(data: &Data) -> &'static str {
    if !data.connected {
        return i18n::t("backendUnavailable");
    }
    match data.status {
        status::PLAYING => i18n::t("statusPlaying"),
        status::PAUSED => i18n::t("statusPaused"),
        status::LOADING => i18n::t("statusLoading"),
        status::ERROR => i18n::t("statusError"),
        _ => i18n::t("statusIdle"),
    }
}

/// 主页面内容：按标签页分派。
fn draw_page(
    ctx: &mut UiCtx,
    rect: Rect,
    page: &mut PageState,
    data: &Data,
    lyrics: &Lyrics,
) {
    match page.tab {
        TAB_QUEUE => draw_queue(ctx, rect, page, data),
        TAB_SETTINGS => draw_settings(ctx, rect, page, data),
        TAB_ADJUST => {}
        _ => draw_now_playing(ctx, rect, page, data, lyrics),
    }
}

/// 正在播放：封面 + 标题/艺人 + 歌词预览 + 进度 + 传输控制 + 音量。
fn draw_now_playing(
    ctx: &mut UiCtx,
    rect: Rect,
    page: &mut PageState,
    data: &Data,
    lyrics: &Lyrics,
) {
    let tokens = *ctx.tokens;
    let cover_side = rect.h.min(rect.w * 0.42).max(0.0);
    let cover = Rect::new(
        rect.x,
        rect.y + (rect.h - cover_side) * 0.5,
        cover_side,
        cover_side,
    );
    if cover_side > 0.0 {
        if data.has_cover {
            display::cover(ctx, cover, 0, 1.0);
        } else {
            ctx.fill(cover, tokens.radius.md, tokens.surface_2);
            ctx.icon(Icon::Music, cover.inset(cover_side * 0.32), tokens.text_disabled);
        }
    }

    let left = cover.right() + tokens.space.s5;
    let right = Rect::new(left, rect.y, (rect.right() - left).max(0.0), rect.h);
    if right.w <= 0.0 || right.h <= 0.0 {
        return;
    }

    // 底部三行：进度、音量、传输控制。
    let transport_h = tokens.control.h_lg;
    let volume_h = tokens.control.h;
    let seek_h = tokens.space.s3;
    let transport = Rect::new(
        right.x,
        right.bottom() - transport_h,
        right.w,
        transport_h,
    );
    let volume = Rect::new(
        right.x,
        transport.y - tokens.space.s2 - volume_h,
        right.w,
        volume_h,
    );
    let seek = Rect::new(
        right.x,
        volume.y - tokens.space.s3 - seek_h,
        right.w,
        seek_h,
    );

    // 顶部：标题、艺人、歌词预览。
    let mut top = right.y;
    let title_h = tokens.font.xl + tokens.space.s2;
    ctx.text_left(
        title_or_placeholder(data),
        Rect::new(right.x, top, right.w, title_h),
        tokens.font.xl,
        tokens.text,
        Some(right.w),
    );
    top += title_h;
    let artist_h = tokens.font.sm + tokens.space.s3;
    ctx.text_left(
        artists_or_placeholder(data),
        Rect::new(right.x, top, right.w, artist_h),
        tokens.font.sm,
        tokens.text_secondary,
        Some(right.w),
    );
    top += artist_h;
    let lyric_bottom = seek.y - tokens.space.s3;
    let line_h = tokens.font.lg + tokens.space.s2;
    if !lyrics.lines.is_empty() && lyric_bottom - top >= line_h {
        let current = current_line(lyrics, data.position_ms);
        let mut line_top = top;
        // 当前行 + 后面两行，够多少行画多少行。
        for offset in 0..3usize {
            let Some(line) = lyrics.lines.get(current + offset) else {
                break;
            };
            if line_top + line_h > lyric_bottom {
                break;
            }
            let (size, color) = if offset == 0 {
                (tokens.font.lg, tokens.text)
            } else {
                (tokens.font.sm, tokens.text_secondary)
            };
            ctx.text_left(
                line,
                Rect::new(right.x, line_top, right.w, line_h),
                size,
                color,
                Some(right.w),
            );
            line_top += line_h;
        }
    }

    draw_seek(ctx, seek, page, data);
    draw_volume(ctx, volume, page, data);
    draw_transport(ctx, transport, page, data);
}

fn title_or_placeholder(data: &Data) -> &str {
    if data.title.is_empty() {
        i18n::t("nothingPlaying")
    } else {
        &data.title
    }
}

fn artists_or_placeholder(data: &Data) -> &str {
    if data.artists.is_empty() {
        i18n::t("unknownArtist")
    } else {
        &data.artists
    }
}

/// 进度条：拖动时本地预览，松手后发一次 seek。
fn draw_seek(ctx: &mut UiCtx, rect: Rect, page: &mut PageState, data: &Data) {
    let tokens = *ctx.tokens;
    let label_w = tokens.space.s6;
    let bar = Rect::new(
        rect.x + label_w,
        rect.y,
        (rect.w - label_w * 2.0).max(0.0),
        rect.h,
    );
    if bar.w <= 0.0 {
        return;
    }
    let interaction = ctx.interact(ID_SEEK, bar);
    let dragging = interaction.pressed
        || (ctx.pointer.down && ctx.input.press_target() == Some(ID_SEEK));
    if dragging {
        let ratio = ((ctx.pointer.x - bar.x) / bar.w).clamp(0.0, 1.0);
        page.seek = Some(ratio);
    } else if let Some(ratio) = page.seek.take() {
        if data.duration_ms > 0 && data.can_seek {
            page.actions.seek_ms = Some((ratio * data.duration_ms as f32) as u64);
        }
    }
    let ratio = page.seek.unwrap_or(data.progress);
    let position = match page.seek {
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
    display::progress(ctx, ID_PROGRESS_BAR, bar, ratio);
}

/// 传输控制：随机、上一首、播放/暂停、下一首、循环。
fn draw_transport(ctx: &mut UiCtx, rect: Rect, page: &mut PageState, data: &Data) {
    let tokens = *ctx.tokens;
    let big = rect.h;
    let small = tokens.control.h;
    let gap = tokens.space.s3;
    let total = small * 4.0 + big + gap * 4.0;
    if rect.w < total {
        return;
    }
    let mut x = rect.x + (rect.w - total) * 0.5;
    let small_y = rect.y + (rect.h - small) * 0.5;
    let big_y = rect.y;

    let shuffle = Rect::new(x, small_y, small, small);
    if controls::icon_button(
        ctx,
        ID_SHUFFLE,
        shuffle,
        Icon::Shuffle,
        controls::ButtonKind::Ghost,
        data.shuffle,
    ) {
        page.actions.shuffle = Some(!data.shuffle);
    }
    x += small + gap;

    let previous = Rect::new(x, small_y, small, small);
    if controls::icon_button(
        ctx,
        ID_PREV,
        previous,
        Icon::SkipBack,
        controls::ButtonKind::Secondary,
        false,
    ) {
        page.actions.previous = true;
    }
    x += small + gap;

    let play = Rect::new(x, big_y, big, big);
    let icon = if data.playing() {
        Icon::Pause
    } else {
        Icon::Play
    };
    if controls::icon_button(
        ctx,
        ID_PLAY,
        play,
        icon,
        controls::ButtonKind::Primary,
        false,
    ) {
        page.actions.toggle = true;
    }
    x += big + gap;

    let next = Rect::new(x, small_y, small, small);
    if controls::icon_button(
        ctx,
        ID_NEXT,
        next,
        Icon::SkipForward,
        controls::ButtonKind::Secondary,
        false,
    ) {
        page.actions.next = true;
    }
    x += small + gap;

    let repeat = Rect::new(x, small_y, small, small);
    let repeat_icon = if data.repeat == repeat::ONE {
        Icon::Repeat1
    } else {
        Icon::Repeat
    };
    if controls::icon_button(
        ctx,
        ID_REPEAT,
        repeat,
        repeat_icon,
        controls::ButtonKind::Ghost,
        data.repeat != repeat::OFF,
    ) {
        let next = match data.repeat {
            repeat::OFF => repeat::ALL,
            repeat::ALL => repeat::ONE,
            _ => repeat::OFF,
        };
        page.actions.repeat = Some(next);
    }
}

/// 音量：图标 + 滑块 + 百分比。拖动时限流派发，松手补发最终值。
fn draw_volume(ctx: &mut UiCtx, rect: Rect, page: &mut PageState, data: &Data) {
    let tokens = *ctx.tokens;
    let icon_size = tokens.font.lg;
    let icon_rect = Rect::new(
        rect.x,
        rect.y + (rect.h - icon_size) * 0.5,
        icon_size,
        icon_size,
    );
    let label_w = tokens.space.s6;
    let slider = Rect::new(
        icon_rect.right() + tokens.space.s2,
        rect.y,
        (rect.w - icon_size - tokens.space.s2 - label_w).max(0.0),
        rect.h,
    );
    if slider.w <= 0.0 {
        return;
    }
    let mut value = page.volume.unwrap_or(data.volume);
    let dragging = controls::slider(ctx, ID_VOLUME, slider, &mut value, 0.0, 1.0);
    if dragging {
        page.volume = Some(value);
        if (value - page.volume_sent).abs() >= 0.02 {
            page.volume_sent = value;
            page.actions.volume = Some(value);
        }
    } else if let Some(final_value) = page.volume.take() {
        page.volume_sent = final_value;
        page.actions.volume = Some(final_value);
    }
    let shown = page.volume.unwrap_or(data.volume);
    ctx.icon(
        if shown <= 0.001 {
            Icon::VolumeX
        } else {
            Icon::Volume2
        },
        icon_rect,
        tokens.text_secondary,
    );
    ctx.text_right(
        &format!("{:.0}%", shown * 100.0),
        Rect::new(slider.right(), rect.y, label_w, rect.h),
        tokens.font.xs,
        tokens.text_secondary,
    );
}

/// 歌单（待播清单）：滚轮滚动（带惯性），点击行跳转。
fn draw_queue(ctx: &mut UiCtx, rect: Rect, page: &mut PageState, data: &Data) {
    let tokens = *ctx.tokens;
    let head_h = tokens.control.h;
    let head = Rect::new(rect.x, rect.y, rect.w, head_h);
    ctx.text_left(
        i18n::t("queue"),
        head,
        tokens.font.lg,
        tokens.text,
        None,
    );

    let button = tokens.control.h_sm;
    let clear = Rect::new(
        rect.right() - button,
        rect.y + (head_h - button) * 0.5,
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
        page.actions.clear = true;
    }

    let body = Rect::new(
        rect.x,
        head.bottom() + tokens.space.s2,
        rect.w,
        (rect.bottom() - head.bottom() - tokens.space.s2).max(0.0),
    );
    if body.h <= 0.0 {
        return;
    }
    if data.queue.is_empty() {
        ctx.text_centered(
            i18n::t("errorQueueEmpty"),
            body,
            tokens.font.md,
            tokens.text_secondary,
        );
        return;
    }

    let row_h = tokens.control.h;
    let rows = data.queue.len();
    let queue_index = data.queue_index;
    // 滚动状态先取出来：回调里还要借用 page 记录跳转命令。
    let mut scroll_state = std::mem::take(&mut page.queue_scroll);
    scroll::scroll_view(
        ctx,
        ID_QUEUE,
        body,
        &mut scroll_state,
        rows,
        row_h,
        |ctx, frame| {
            for index in frame.first..frame.end.min(rows) {
                let Some(item) = data.queue.get(index) else {
                    break;
                };
                let row_rect = frame.row(index, row_h);
                draw_queue_row(ctx, index, row_rect, item, index == queue_index, page);
            }
        },
    );
    page.queue_scroll = scroll_state;
}

/// 队列行：序号 / 标题 / 艺人 / 时长；当前行高亮，点击跳转。
fn draw_queue_row(
    ctx: &mut UiCtx,
    index: usize,
    rect: Rect,
    item: &QueueItemSnapshot,
    current: bool,
    page: &mut PageState,
) {
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(ID_QUEUE.child(index as u64), rect);
    if interaction.clicked {
        page.actions.jump = Some(index);
    }
    if current {
        ctx.fill(rect, tokens.radius.md, tokens.active);
    } else if interaction.hovered {
        ctx.fill(rect, tokens.radius.md, tokens.hover);
    }
    let color = if current {
        tokens.text
    } else {
        tokens.text_secondary
    };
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
    } else {
        ctx.text_left(
            &format!("{}", index + 1),
            index_rect,
            tokens.font.xs,
            tokens.text_disabled,
            None,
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
        if current { tokens.text } else { color },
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

/// 设置：音质、播放模式、随机播放。
fn draw_settings(ctx: &mut UiCtx, rect: Rect, page: &mut PageState, data: &Data) {
    let tokens = *ctx.tokens;
    let row_h = tokens.control.h_lg;
    let label_w = (rect.w * 0.28).clamp(0.0, 160.0);
    let mut top = rect.y;

    // 音质
    if top + row_h <= rect.bottom() {
        draw_setting_label(
            ctx,
            Rect::new(rect.x, top, label_w, row_h),
            i18n::t("defaultQuality"),
        );
        let control = Rect::new(rect.x + label_w, top, (rect.w - label_w).max(0.0), row_h);
        let labels: Vec<&str> = QUALITIES.iter().map(|item| item.0).collect();
        let mut selected = QUALITIES
            .iter()
            .position(|item| item.1 == data.quality)
            .unwrap_or(1);
        if controls::segmented(ctx, ID_QUALITY, control, &labels, &mut selected) {
            page.actions.quality = Some(selected);
        }
        top += row_h + tokens.space.s3;
    }

    // 播放模式
    if top + row_h <= rect.bottom() {
        draw_setting_label(
            ctx,
            Rect::new(rect.x, top, label_w, row_h),
            i18n::t("repeat"),
        );
        let control = Rect::new(rect.x + label_w, top, (rect.w - label_w).max(0.0), row_h);
        let mode_labels = modes();
        let mut selected = (data.repeat as usize).min(mode_labels.len() - 1);
        if controls::segmented(ctx, ID_MODE, control, &mode_labels, &mut selected) {
            page.actions.repeat = Some(selected as u8);
        }
        top += row_h + tokens.space.s3;
    }

    // 随机播放
    if top + row_h <= rect.bottom() {
        draw_setting_label(
            ctx,
            Rect::new(rect.x, top, label_w, row_h),
            i18n::t("shuffle"),
        );
        let switch_w = tokens.space.s6 * 1.5;
        let switch = Rect::new(rect.right() - switch_w, top + (row_h - tokens.control.h_sm) * 0.5, switch_w, tokens.control.h_sm);
        let mut value = data.shuffle;
        controls::switch(ctx, ID_SHUFFLE_SWITCH, switch, &mut value);
        if value != data.shuffle {
            page.actions.shuffle = Some(value);
        }
        top += row_h + tokens.space.s3;
    }

    // 连接方式
    let note = if data.connected {
        i18n::t("modConnected")
    } else {
        i18n::t("modDisconnectedHint")
    };
    if top < rect.bottom() {
        ctx.text_left(
            note,
            Rect::new(rect.x, top, rect.w, tokens.font.sm + tokens.space.s2),
            tokens.font.xs,
            tokens.text_disabled,
            Some(rect.w),
        );
    }
}

fn draw_setting_label(ctx: &mut UiCtx, rect: Rect, label: &str) {
    let tokens = *ctx.tokens;
    ctx.text_left(label, rect, tokens.font.md, tokens.text, Some(rect.w));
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
            title_or_placeholder(data),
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
            artists_or_placeholder(data),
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
