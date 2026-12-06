//! 游戏内覆盖层场景装配：页面壳（深色玻璃）+ 侧栏（直接压在壳上，没有卡片）/
//! 内容区 / 播放栏（壳内玻璃）+ 弹层 + Toast，以及关闭主界面后的小组件。
//!
//! 材质分档（参数全部来自内置令牌表）：
//! - 页面壳外层用窗口玻璃：压暗背景 + 大圆角 + 投影，壳上所有文字都是浅色；
//! - 内容区与播放栏用壳内面板玻璃：比壳亮一档，不投影；
//! - 「歌曲信息」「歌曲进度」小组件用浅色玻璃；歌词与频谱条没有卡片，只靠大面积浅阴影区分。
//!
//! 三种模式：
//! - 主页面：壳占视口九成，小组件隐藏；
//! - 调整位置：壳收成顶部的紧凑条，小组件可拖动，松手后按最近边吸附并持久化；
//! - 正常游戏：壳完全隐藏，小组件只显示不响应任何输入（快捷键或关闭按钮进入）。
//!
//! 所有播放控制都在底部常驻播放栏；队列、加入歌单、音质、输出设备是弹层。
//! 渲染线程只读状态：播放数据来自共享内存快照，目录 / 资料库来自异步 RPC 缓存，
//! 两条链路都不阻塞、不做网络 IO。

use crate::catalog::{Commands, ProvidersState};
use crate::images::CoverCache;
use crate::now_playing;
use crate::overlay_data::{
    feedback_toast, sync_lyrics, Data, Intent, Lyrics, Popover, QueueView, RpcView,
};
use crate::page_detail::{ArtistState, PlaylistState};
use crate::page_discover::{self, DiscoverState};
use crate::page_library::{self, LibraryState};
use crate::page_login::{self, LoginState};
use crate::page_search::{self, SearchState};
use crate::page_settings::{self, SettingsState};
use crate::pages::{Nav, Page};
use crate::player_bar::{self, BarAnchors, PlayBar};
use crate::popovers::{self, Popovers};
use crate::sidebar::{self, Sidebar};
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
const RAIL_WIDTH: f32 = 208.0;
const SPECTRUM_BARS: usize = 24;
const LAYOUT_FILE: &str = "ui-layout.json";
/// 侧栏里「调整位置」是最后一项。
const NAV_ADJUST: usize = 4;

const ID_SHELL: WidgetId = WidgetId::new(2);
const ID_MAIN_PAGE: WidgetId = WidgetId::new(3);
const ID_TOAST: WidgetId = WidgetId::new(4);
const ID_CLOSE: WidgetId = WidgetId::new(5);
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
    /// 正常游戏：主面板与壳都隐藏，小组件只显示、不响应输入。
    Game,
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

/// 独立验证程序要强制呈现的详情页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoPage {
    Search,
    Playlist,
    /// 本地歌单详情（可以拖动排序）。
    LocalPlaylist,
    Artist,
    Discover,
    /// 发现页的「歌单广场」分栏。
    Square,
    Library,
    Settings,
    Login,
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
    /// 强制打开的详情页。
    pub detail: Option<DemoPage>,
}

/// 页面状态：当前页面、返回栈、各页面的跨帧状态与写命令队列。
struct Pages {
    page: Page,
    back: Vec<Page>,
    search: SearchState,
    playlist: PlaylistState,
    artist: ArtistState,
    discover: DiscoverState,
    library: LibraryState,
    settings: SettingsState,
    login: LoginState,
    providers: ProvidersState,
    sidebar: Sidebar,
    commands: Commands,
    nav: Nav,
}

impl Default for Pages {
    fn default() -> Self {
        Self {
            page: Page::NowPlaying,
            back: Vec::new(),
            search: SearchState::default(),
            playlist: PlaylistState::default(),
            artist: ArtistState::default(),
            discover: DiscoverState::default(),
            library: LibraryState::default(),
            settings: SettingsState::default(),
            login: LoginState::default(),
            providers: ProvidersState::default(),
            sidebar: Sidebar::default(),
            commands: Commands::default(),
            nav: Nav::default(),
        }
    }
}

/// 覆盖层跨帧状态。
struct Overlay {
    dark: ThemeTokens,
    anim: Animator,
    input: InputState,
    /// 上一帧的模式（当前模式每帧由「主界面开关 + 是否在调整位置」推出）。
    mode: Mode,
    /// 侧栏当前导航项。
    nav: usize,
    /// 是否处在「调整位置」模式（由侧栏最后一项切换）。
    adjusting: bool,
    pages: Pages,
    widgets: [Widget; 4],
    lyrics: Lyrics,
    /// 封面图集缓存：每帧把后台解码结果写进图集。
    covers: CoverCache,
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
            dark: ThemeTokens::dark(),
            anim: Animator::new(),
            input: InputState::new(),
            mode: Mode::Main,
            nav: 0,
            adjusting: false,
            pages: Pages::default(),
            widgets,
            lyrics: Lyrics::default(),
            covers: CoverCache::new(),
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

/// 独立验证程序用：强制指定导航项、模式、弹层与详情页，便于逐页截图自检。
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
    let has_lyric_block = sync_lyrics(&mut overlay.lyrics, core);
    overlay.covers.update();
    let data = core.map_or_else(Data::placeholder, Data::collect);

    // RPC 视图与队列视图：先结算在途命令，再与快照对齐。
    overlay.rpc.update(core, &data);
    // 歌词块 / 封面块缺失时回退到 RPC；块一到就以块为准。
    overlay
        .rpc
        .update_lyrics(core, &data, has_lyric_block, &mut overlay.lyrics);
    overlay.rpc.update_cover(core, &data);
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

    // 页面数据：每帧请求 + 读缓存，都不阻塞。
    overlay.pages.commands.settle(core);
    if let Some(feedback) = overlay.pages.commands.take_feedback() {
        overlay.toast = Some(feedback_toast(feedback, time));
    }
    page_search::update(&mut overlay.pages.search, core, dt);
    overlay
        .pages
        .playlist
        .update(core, &mut overlay.pages.commands);
    overlay.pages.artist.update(core);
    overlay.pages.providers.update(core);
    overlay.pages.discover.update(core, &overlay.pages.providers);
    overlay.pages.library.update(core);
    overlay.pages.settings.update(core);
    overlay
        .pages
        .login
        .update(core, &overlay.pages.providers, dt);
    if let Some(text) = overlay.pages.login.take_toast() {
        overlay.toast = Some(Toast::new(
            i18n::t(text),
            toast::ToastKind::Success,
            time,
        ));
    }
    // 侧栏常驻「我的歌单」：命中缓存时不会重复请求。
    overlay.rpc.request_playlists(core);

    if let Some(scene) = forced {
        overlay.nav = scene.page.min(sidebar::nav_items().len() - 1);
        overlay.adjusting = scene.adjust;
        overlay.popover = if scene.adjust { None } else { scene.popover };
        if let Some(detail) = scene.detail {
            overlay.adjusting = false;
            overlay.pages.back.clear();
            match detail {
                DemoPage::Search => {
                    overlay.pages.page = Page::Search;
                    overlay.pages.search.submit("夜航");
                }
                DemoPage::Playlist => {
                    overlay.pages.page = Page::Playlist;
                    overlay.pages.playlist.open(
                        Some("wy".to_owned()),
                        "demo:playlist:0".to_owned(),
                        "夜航精选".to_owned(),
                        12,
                    );
                }
                DemoPage::LocalPlaylist => {
                    overlay.pages.page = Page::Playlist;
                    overlay.pages
                        .playlist
                        .open(None, "demo:playlist:0".to_owned(), "夜航".to_owned(), 10);
                }
                DemoPage::Artist => {
                    overlay.pages.page = Page::Artist;
                    overlay.pages.artist.open(
                        "wy".to_owned(),
                        "1".to_owned(),
                        "铜傀儡乐队".to_owned(),
                    );
                }
                DemoPage::Discover => {
                    overlay.pages.page = Page::Discover;
                    overlay.nav = 1;
                }
                DemoPage::Square => {
                    overlay.pages.page = Page::Discover;
                    overlay.nav = 1;
                    overlay.pages.discover.tab = 2;
                }
                DemoPage::Library => {
                    overlay.pages.page = Page::Library;
                    overlay.nav = 2;
                }
                DemoPage::Settings => {
                    overlay.pages.page = Page::Settings;
                    overlay.nav = 3;
                }
                DemoPage::Login => {
                    overlay.pages.page = Page::Login;
                    overlay.pages.login.demo_session();
                }
            }
        }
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

    // 模式由「主界面开关 + 是否在调整位置」推出：快捷键与关闭按钮都只写开关。
    let open = crate::hotkey::main_open();
    let mode = if !open {
        Mode::Game
    } else if overlay.adjusting {
        Mode::Adjust
    } else {
        Mode::Main
    };
    if mode == Mode::Game && overlay.mode != Mode::Game {
        // 刚关掉主界面：丢掉焦点、弹层与拖动状态，钩子也立刻放行。
        overlay.popover = None;
        overlay.popovers.reset_drag();
        overlay.input.set_focus(None);
        crate::input::reset();
        // 提示怎么把主界面叫回来：关掉之后屏幕上只剩小组件。
        overlay.toast = Some(Toast::new(
            i18n::t_with("reopenHint", &[("key", &crate::hotkey::label())]),
            toast::ToastKind::Info,
            time,
        ));
    }
    overlay.mode = mode;
    let adjusting = mode == Mode::Adjust;
    let shell = animated_shell(overlay, viewport);
    let over_shell = shell.contains(pointer.x, pointer.y);

    // 小组件：调整模式下可拖动；正常游戏模式下只显示，不登记命中区域。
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
    } else {
        for (index, widget) in overlay.widgets.iter().enumerate() {
            rects[index] = widget.anchor.resolve(viewport, widget.size, MARGIN);
        }
    }

    // 弹层需要的数据在画之前请求：命中缓存不会重复发。
    if overlay.popover == Some(Popover::Device) {
        overlay.rpc.request_devices(core);
    }
    if overlay.popover == Some(Popover::AddToPlaylist) {
        overlay.rpc.request_provider_playlists(core);
    }

    let mut next_adjusting = overlay.adjusting;
    let mut next_popover = overlay.popover;
    let mut popover_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
    let mut popover_anchor = Rect::new(0.0, 0.0, 0.0, 0.0);
    let active_popover = overlay.popover;
    {
        let Overlay {
            anim,
            input,
            widgets,
            lyrics,
            covers,
            rpc,
            queue,
            bar,
            popovers,
            intent,
            toast,
            dark,
            nav,
            pages,
            ..
        } = &mut *overlay;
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
            // 小组件：主页面打开时隐藏；调整位置与正常游戏模式下都显示。
            let widget_target = if mode == Mode::Main { 0.0 } else { 1.0 };
            for (index, widget) in widgets.iter().enumerate() {
                let alpha = ctx
                    .anim
                    .appear(widget.id.anim(1), 0.0, widget_target, SpringPreset::GENTLE);
                if alpha <= 0.01 {
                    continue;
                }
                ctx.set_opacity(alpha);
                let rect = rects[index];
                // 只有调整位置模式才登记命中区域：正常游戏模式下小组件不响应触控。
                if adjusting {
                    ctx.input.add_region(widget.id, rect);
                }
                let hovered = adjusting && !over_shell && rect.contains(pointer.x, pointer.y);
                draw_widget(
                    &mut ctx,
                    dark,
                    index,
                    rect,
                    &data,
                    lyrics,
                    rpc,
                    covers,
                    hovered || widget.drag.active,
                );
            }
            ctx.set_opacity(1.0);

            // 页面壳：正常游戏模式下整块淡出，淡完就不再画（也不登记命中区域）。
            let shell_alpha = ctx.anim.appear(
                ID_SHELL.anim(5),
                1.0,
                if mode == Mode::Game { 0.0 } else { 1.0 },
                SpringPreset::GENTLE,
            );
            let mut anchors = BarAnchors::default();
            let mut changed = false;
            let mut closed = false;
            if shell_alpha > 0.01 {
                ctx.set_opacity(shell_alpha);
                let result = draw_shell(
                    &mut ctx,
                    shell,
                    mode,
                    core,
                    &data,
                    lyrics,
                    covers,
                    rpc,
                    queue,
                    bar,
                    popovers,
                    intent,
                    nav,
                    pages,
                    active_popover,
                );
                changed = result.changed;
                closed = result.closed;
                anchors = result.anchors;
                ctx.set_opacity(1.0);
            }
            if changed {
                next_adjusting = *nav == NAV_ADJUST;
            }
            if closed {
                crate::hotkey::set_main_open(false);
                next_adjusting = false;
                next_popover = None;
                popovers.reset_drag();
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
            }

            if let Some(item) = toast.as_ref() {
                let tokens = *ctx.tokens;
                // 正常游戏模式下壳已经收起：提示挂在视口顶部居中，其余模式挂在壳内。
                let (anchor_x, anchor_w, top) = if mode == Mode::Game {
                    (viewport.x, viewport.w, viewport.y + MARGIN)
                } else {
                    (
                        shell.x,
                        shell.w,
                        shell.y + tokens.space.s4 + tokens.control.h_sm + tokens.space.s2,
                    )
                };
                let width =
                    toast::toast_width(&mut ctx, item).min((anchor_w - tokens.space.s4 * 2.0).max(0.0));
                let rect = Rect::new(
                    anchor_x + (anchor_w - width) * 0.5,
                    top,
                    width,
                    tokens.control.h_sm,
                );
                if !toast::toast(&mut ctx, ID_TOAST.anim(1), rect, item) {
                    *toast = None;
                }
            }
        });
    }
    // 侧栏的搜索框与歌单列表也会提出导航请求：与页面请求一起落地。
    apply_nav(&mut overlay.pages, &mut overlay.rpc, &mut next_popover);
    // 离开登录页时结束二维码会话，避免后台继续轮询。
    if overlay.pages.page != Page::Login && overlay.pages.login.provider.is_some() {
        overlay.pages.login.cancel(core);
    }
    overlay.adjusting = next_adjusting;
    overlay.popover = next_popover;
    overlay.popover_rect = popover_rect;
    overlay.popover_anchor = popover_anchor;

    // 正常游戏模式下不吞任何输入：指针覆盖与键盘焦点都按「没有」上报。
    let interactive = mode != Mode::Game;
    let over_ui = interactive
        && (overlay.input.pointer_over_ui(pointer)
            || overlay.widgets.iter().any(|widget| widget.drag.active));
    crate::input::set_pointer_over_ui(over_ui);
    // 有输入框持有焦点时才让键盘钩子吞按键，否则游戏照常收到按键。
    crate::input::set_text_focus(interactive && overlay.input.focus().is_some());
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

/// 落地一帧里提出的导航请求。
fn apply_nav(pages: &mut Pages, rpc: &mut RpcView, popover: &mut Option<Popover>) {
    let nav = std::mem::take(&mut pages.nav);
    if let Some(page) = nav.page {
        pages.page = page;
        pages.back.clear();
    }
    if nav.back {
        pages.page = pages.back.pop().unwrap_or(Page::NowPlaying);
    }
    if let Some((provider, id, name, count)) = nav.playlist {
        if pages.page != Page::Playlist {
            pages.back.push(pages.page);
        }
        pages.playlist.open(provider, id, name, count);
        pages.page = Page::Playlist;
    }
    if let Some((provider, id, name)) = nav.artist {
        if pages.page != Page::Artist {
            pages.back.push(pages.page);
        }
        pages.artist.open(provider, id, name);
        pages.page = Page::Artist;
    }
    if let Some(track) = nav.add_track {
        rpc.set_add_target(Some(track));
        *popover = Some(Popover::AddToPlaylist);
    }
}

/// 页面壳目标矩形：主页面模式占视口九成并居中，其余模式收成顶部的紧凑条。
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
        Mode::Adjust | Mode::Game => {
            let w = tokens.space.s5 * 2.0 + RAIL_WIDTH;
            let h = tokens.space.s5 * 2.0
                + tokens.control.h
                + tokens.space.s3
                + sidebar::nav_height(tokens);
            Rect::new(viewport.x + (viewport.w - w) * 0.5, viewport.y + MARGIN, w, h)
        }
    }
}

/// 页面壳矩形：四条边各一条弹簧，模式切换时整体形变。
fn animated_shell(overlay: &mut Overlay, viewport: Rect) -> Rect {
    let target = shell_target(viewport, overlay.mode, &overlay.dark);
    let mut value = [0.0f32; 4];
    for (slot, target_value) in [target.x, target.y, target.w, target.h].into_iter().enumerate() {
        let id = ID_SHELL.anim(slot as u64);
        overlay.anim.set(id, target_value, SpringPreset::SNAPPY);
        value[slot] = overlay.anim.value_or(id, target_value);
    }
    Rect::new(value[0], value[1], value[2], value[3])
}

/// 一帧里页面壳产生的结果。
#[derive(Debug, Default)]
struct ShellResult {
    /// 侧栏导航项变了。
    changed: bool,
    /// 点了右上角的关闭按钮。
    closed: bool,
    /// 各弹层按钮的矩形（当帧）。
    anchors: BarAnchors,
}

/// 页面壳：外层窗口玻璃 + 顶部紧凑条 + 侧栏（直接压在壳上）+ 内容区 / 播放栏两块面板。
#[allow(clippy::too_many_arguments)]
fn draw_shell<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    mode: Mode,
    core: Option<&ModCore>,
    data: &Data,
    lyrics: &Lyrics,
    covers: &mut CoverCache,
    rpc: &RpcView,
    queue: &QueueView,
    bar: &mut PlayBar,
    popovers: &mut Popovers,
    intent: &mut Intent,
    nav: &mut usize,
    pages: &mut Pages,
    active_popover: Option<Popover>,
) -> ShellResult {
    let tokens = *ctx.tokens;
    let mut result = ShellResult::default();
    let main_alpha = ctx.anim.appear(
        ID_MAIN_PAGE.anim(1),
        1.0,
        if mode == Mode::Main { 1.0 } else { 0.0 },
        SpringPreset::GENTLE,
    );
    let _ = (queue, popovers);
    // 整个壳都吃掉点击，避免点面板时游戏也收到点击；子控件后登记，优先级更高。
    ctx.input.add_region(ID_SHELL, rect);
    shell::glass_padded(
        ctx,
        rect,
        tokens.glass_window,
        0.96,
        tokens.space.s5,
        |ctx, content| {
            let tokens = *ctx.tokens;
            let top = Rect::new(content.x, content.y, content.w, tokens.control.h);
            result.closed = draw_topbar(ctx, top, mode, data);

            if main_alpha <= 0.01 {
                // 调整位置模式：紧凑条里直接放导航项。
                let rail = Rect::new(
                    content.x,
                    top.bottom() + tokens.space.s3,
                    RAIL_WIDTH.min(content.w),
                    sidebar::nav_height(&tokens),
                );
                let mut selected = *nav;
                if controls::tab_rail(
                    ctx,
                    WidgetId::new(700),
                    rail,
                    &sidebar::nav_items(),
                    &mut selected,
                ) {
                    *nav = selected;
                    result.changed = true;
                }
                return;
            }

            ctx.set_opacity(ctx.opacity * main_alpha);
            let bar_h = player_bar::bar_height(&tokens);
            let body_y = top.bottom() + tokens.space.s4;
            let body_h = (content.bottom() - body_y - tokens.space.s4 - bar_h).max(0.0);
            let sidebar_rect = Rect::new(content.x, body_y, RAIL_WIDTH.min(content.w), body_h);
            let main_x = sidebar_rect.right() + tokens.space.s4;
            let main_w = (content.right() - main_x).max(0.0);
            let page_rect = Rect::new(main_x, body_y, main_w, body_h);
            let bar_rect = Rect::new(
                content.x,
                body_y + body_h + tokens.space.s4,
                content.w,
                bar_h,
            );

            if sidebar_rect.w > 0.0 && sidebar_rect.h > 0.0 {
                let account = pages
                    .login
                    .status
                    .value()
                    .and_then(|items| items.iter().find(|item| item.logged_in));
                let account_label = account
                    .map(|item| {
                        if item.nickname.is_empty() {
                            item.label.clone()
                        } else {
                            item.nickname.clone()
                        }
                    })
                    .unwrap_or_else(|| i18n::t("loggedOut").to_owned());
                let hit = sidebar::draw(
                    ctx,
                    sidebar_rect,
                    &mut pages.sidebar,
                    &mut pages.search,
                    nav,
                    rpc.playlists(),
                    rpc.playlists_ready(),
                    rpc.playlists_error(),
                    &account_label,
                    account.is_some(),
                );
                if let Some(index) = hit.nav {
                    result.changed = true;
                    pages.nav.page = Some(nav_page(index));
                }
                if hit.account {
                    pages.nav.page = Some(Page::Login);
                }
                if let Some((id, name, count)) = hit.playlist {
                    pages.nav.playlist = Some((None, id, name, count));
                }
                if hit.search_active {
                    pages.nav.page = Some(Page::Search);
                }
                if let Some(text) = hit.submitted.as_deref() {
                    pages.search.submit(text);
                }
                if let Some(text) = hit.copy.as_deref() {
                    crate::input::set_clipboard_text(text);
                }
                if hit.paste {
                    if let Some(text) = crate::input::clipboard_text() {
                        pages.search.input.insert(&text);
                    }
                }
            }
            let style = ctx.tokens.glass_sidebar;
            if page_rect.w > 0.0 && page_rect.h > 0.0 {
                shell::glass_inset(ctx, page_rect, style, 1.0, |ctx, inner| {
                    draw_page(ctx, inner, core, data, lyrics, covers, rpc, intent, pages);
                });
            }
            if bar_rect.w > 0.0 && bar_rect.h > 0.0 {
                shell::glass(ctx, bar_rect, style, 1.0, |ctx, inner| {
                    result.anchors = player_bar::draw(
                        ctx,
                        inner,
                        bar,
                        data,
                        rpc,
                        intent,
                        active_popover,
                        covers,
                    );
                });
            }
        },
    );
    result
}

/// 侧栏导航项对应的页面；最后一项是「调整位置」（只切模式，不换页面）。
fn nav_page(index: usize) -> Page {
    match index {
        1 => Page::Discover,
        2 => Page::Library,
        3 => Page::Settings,
        _ => Page::NowPlaying,
    }
}

/// 内容区：按当前页面分派。
#[allow(clippy::too_many_arguments)]
fn draw_page(
    ctx: &mut UiCtx,
    rect: Rect,
    core: Option<&ModCore>,
    data: &Data,
    lyrics: &Lyrics,
    covers: &mut CoverCache,
    rpc: &RpcView,
    intent: &mut Intent,
    pages: &mut Pages,
) {
    match pages.page {
        Page::NowPlaying => now_playing::draw(ctx, rect, data, lyrics, rpc, covers, intent),
        Page::Search => page_search::draw(
            ctx,
            rect,
            core,
            &mut pages.search,
            rpc,
            &mut pages.commands,
            &mut pages.nav,
            &data.track_id,
        ),
        Page::Playlist => pages.playlist.draw(
            ctx,
            rect,
            core,
            &mut pages.commands,
            &mut pages.nav,
            intent,
            data,
            covers,
        ),
        Page::Artist => pages.artist.draw(
            ctx,
            rect,
            core,
            &mut pages.commands,
            &mut pages.nav,
            data,
            covers,
        ),
        Page::Discover => page_discover::draw(
            ctx,
            rect,
            core,
            &mut pages.discover,
            &mut pages.providers,
            &mut pages.commands,
            &mut pages.nav,
            &data.track_id,
            covers,
        ),
        Page::Library => page_library::draw(
            ctx,
            rect,
            core,
            &mut pages.library,
            rpc,
            &mut pages.commands,
            &mut pages.nav,
            &data.track_id,
        ),
        Page::Settings => page_settings::draw(
            ctx,
            rect,
            core,
            &mut pages.settings,
            &mut pages.commands,
            &mut pages.nav,
        ),
        Page::Login => page_login::draw(
            ctx,
            rect,
            core,
            &mut pages.login,
            &pages.providers,
            &mut pages.commands,
            &mut pages.nav,
        ),
    }
}

/// 顶部紧凑条：应用图标 + 名称 + 右侧状态文字。不加卡片，占用面积保持最小。
fn draw_topbar(ctx: &mut UiCtx, rect: Rect, mode: Mode, data: &Data) -> bool {
    let tokens = *ctx.tokens;
    let icon_size = tokens.font.xl;
    let icon_rect = Rect::new(
        rect.x,
        rect.y + (rect.h - icon_size) * 0.5,
        icon_size,
        icon_size,
    );
    ctx.icon(Icon::Music, icon_rect, tokens.accent);
    // 关闭按钮固定在右上角：点击后进入正常游戏模式。
    let close_rect = Rect::new(
        rect.right() - tokens.control.h,
        rect.y,
        tokens.control.h,
        rect.h,
    );
    let closed = controls::icon_button(
        ctx,
        ID_CLOSE,
        close_rect,
        Icon::X,
        controls::ButtonKind::Ghost,
        false,
    );
    let text_w = (close_rect.x - tokens.space.s3 - icon_rect.right() - tokens.space.s3).max(0.0);
    let title_rect = Rect::new(
        icon_rect.right() + tokens.space.s3,
        rect.y,
        text_w,
        rect.h,
    );
    // 紧凑条（调整位置模式）放不下标题，只留图标与关闭按钮。
    if mode != Mode::Main {
        return closed;
    }
    ctx.text_left(
        i18n::t("title"),
        title_rect,
        tokens.font.lg,
        tokens.text,
        Some(title_rect.w),
    );
    let status_rect = Rect::new(title_rect.x + text_w * 0.5, rect.y, text_w * 0.5, rect.h);
    ctx.text_right(
        data.status_text(),
        status_rect,
        tokens.font.sm,
        tokens.text_secondary,
    );
    closed
}

/// 小组件：歌词与频谱条没有卡片，只有大面积浅阴影；歌曲信息与进度用浅色玻璃。
#[allow(clippy::too_many_arguments)]
fn draw_widget<'a>(
    ctx: &mut UiCtx<'a>,
    dark: &'a ThemeTokens,
    index: usize,
    rect: Rect,
    data: &Data,
    lyrics: &Lyrics,
    rpc: &RpcView,
    covers: &mut CoverCache,
    highlight: bool,
) {
    match index {
        0 => {
            ctx.set_tokens(dark);
            draw_track(ctx, rect, data, rpc, covers);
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
            ctx.set_tokens(dark);
            draw_progress(ctx, rect, data);
        }
    }
    if highlight {
        let tokens = *ctx.tokens;
        ctx.stroke(rect, tokens.glass_popover.radius, 1.0, tokens.accent);
    }
}

/// 歌曲信息：深色玻璃 + 封面 + 标题 + 艺人。
fn draw_track(
    ctx: &mut UiCtx,
    rect: Rect,
    data: &Data,
    rpc: &RpcView,
    covers: &mut CoverCache,
) {
    let style = ctx.tokens.glass_popover;
    shell::glass(ctx, rect, style, 0.95, |ctx, content| {
        let tokens = *ctx.tokens;
        let cover = Rect::new(content.x, content.y, content.h, content.h);
        if data.has_cover {
            display::cover(ctx, cover, 0, 1.0);
        } else {
            // 封面块缺失：走 `catalog.cover` 回退的地址，没有地址时画占位图标。
            crate::pages::cover_image(ctx, cover, rpc.cover_url(), covers, Icon::Music);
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
    crate::pages::draw_lyrics(ctx, content, ID_LYRIC_SCROLL, lyrics, data.position_ms);
}

/// 歌曲进度：深色玻璃 + 当前时间 / 总时长 + 胶囊进度条。
fn draw_progress(ctx: &mut UiCtx, rect: Rect, data: &Data) {
    let style = ctx.tokens.glass_popover;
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
