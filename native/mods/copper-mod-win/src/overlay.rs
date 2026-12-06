//! 游戏内覆盖层场景：主界面（固定）+ 歌词浮层（可拖动、自适应锚点）。
//!
//! 所有视觉元素都通过标准组件库绘制，颜色与圆角来自内核令牌；主界面不可拖动，
//! 歌词浮层可拖动，松手后按最近边吸附，位置持久化到 `ui-layout.json`。

use copper_mod_core::ModCore;
use copper_mod_render::anchor::{Anchor, DragState};
use copper_mod_render::anim::Animator;
use copper_mod_render::components::{controls, display, shell, InputState, Pointer, UiCtx, WidgetId};
use copper_mod_render::theme::ThemeTokens;
use copper_mod_render::{DrawList, Rect};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MAIN_WIDTH: f32 = 520.0;
const MAIN_HEIGHT: f32 = 132.0;
const LYRIC_WIDTH: f32 = 360.0;
const LYRIC_HEIGHT: f32 = 64.0;
const MARGIN: f32 = 24.0;
const LAYOUT_FILE: &str = "ui-layout.json";

const ID_PLAY: WidgetId = WidgetId::new(1);
const ID_NEXT: WidgetId = WidgetId::new(2);
const ID_LYRIC_SWITCH: WidgetId = WidgetId::new(3);
const ID_VOLUME: WidgetId = WidgetId::new(4);
const ID_PROGRESS: WidgetId = WidgetId::new(5);
const ID_LYRIC_PANEL: WidgetId = WidgetId::new(6);

struct Overlay {
    tokens: ThemeTokens,
    theme_from: ThemeTokens,
    theme_to: ThemeTokens,
    theme_t: f32,
    anim: Animator,
    input: InputState,
    lyric_anchor: Anchor,
    lyric_drag: DragState,
    show_lyric: bool,
    volume: f32,
    layout_dirty: bool,
    clock: Instant,
    last: Instant,
}

static OVERLAY: OnceLock<Mutex<Overlay>> = OnceLock::new();

fn state() -> &'static Mutex<Overlay> {
    OVERLAY.get_or_init(|| {
        let now = Instant::now();
        Mutex::new(Overlay {
            tokens: ThemeTokens::dark(),
            theme_from: ThemeTokens::dark(),
            theme_to: ThemeTokens::dark(),
            theme_t: 1.0,
            anim: Animator::new(),
            input: InputState::new(),
            lyric_anchor: load_layout().unwrap_or(Anchor::TOP_LEFT),
            lyric_drag: DragState::default(),
            show_lyric: true,
            volume: 0.8,
            layout_dirty: false,
            clock: now,
            last: now,
        })
    })
}

/// 一帧需要的播放数据；没有后端时用占位值。
struct Data {
    title: String,
    artists: String,
    lyric: String,
    playing: bool,
    progress: f32,
    has_cover: bool,
}

impl Data {
    fn placeholder() -> Self {
        Self {
            title: "未连接播放器".into(),
            artists: "铜傀儡播放器".into(),
            lyric: "等待后端连接".into(),
            playing: false,
            progress: 0.0,
            has_cover: false,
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
            lyric: current_lyric(core, position).unwrap_or_default(),
            playing: snapshot
                .as_ref()
                .is_some_and(|item| item.status == player_ipc::status::PLAYING),
            progress,
            has_cover: core.cover().is_some(),
        }
    }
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
    update_theme(overlay, core, dt);

    if let Some(core) = core {
        core.refresh();
    }
    let data = core.map_or_else(Data::placeholder, Data::collect);

    // 歌词浮层的位置：拖动中跟随指针，否则由锚点推导。
    let size = (LYRIC_WIDTH, LYRIC_HEIGHT);
    let mut lyric_rect = if overlay.lyric_drag.active {
        overlay
            .lyric_drag
            .drag(viewport, size, MARGIN, (pointer.x, pointer.y))
    } else {
        overlay.lyric_anchor.resolve(viewport, size, MARGIN)
    };
    if pointer.pressed && lyric_rect.contains(pointer.x, pointer.y) {
        overlay.lyric_drag.begin(lyric_rect, (pointer.x, pointer.y));
    }
    if pointer.released && overlay.lyric_drag.active {
        overlay.lyric_anchor = overlay.lyric_drag.end(lyric_rect, viewport, MARGIN);
        overlay.layout_dirty = true;
        lyric_rect = overlay.lyric_anchor.resolve(viewport, size, MARGIN);
    }
    if overlay.show_lyric {
        overlay.input.add_region(ID_LYRIC_PANEL, lyric_rect);
    }

    let tokens = overlay.tokens;
    {
        let anim = &mut overlay.anim;
        let input = &mut overlay.input;
        let show_lyric = &mut overlay.show_lyric;
        let volume = &mut overlay.volume;
        crate::text_host::with_renderer(|text| {
            let mut ctx = UiCtx {
                tokens: &tokens,
                list: &mut list,
                anim,
                text,
                input,
                pointer,
                time,
            };
            // 主界面：固定在底部居中，不可拖动。
            let main_rect = Rect::new(
                (width - MAIN_WIDTH) * 0.5,
                height - MAIN_HEIGHT - MARGIN,
                MAIN_WIDTH,
                MAIN_HEIGHT,
            );
            draw_main(&mut ctx, main_rect, &data, core, volume, show_lyric);
            if *show_lyric {
                shell::glass_panel(&mut ctx, lyric_rect, 0.92, |ctx, content| {
                    let tokens = *ctx.tokens;
                    ctx.text_centered(&data.lyric, content, tokens.font.lg, tokens.text);
                });
            }
        });
    }

    let over_ui = overlay.input.pointer_over_ui(pointer) || overlay.lyric_drag.active;
    crate::input::set_pointer_over_ui(over_ui);
    overlay.input.end_frame(pointer);
    crate::input::clear_edges();

    if overlay.layout_dirty {
        overlay.layout_dirty = false;
        save_layout(overlay.lyric_anchor);
    }
    list
}

fn current_lyric(core: &ModCore, position_ms: u64) -> Option<String> {
    let lyrics = core.lyrics()?;
    let line = lyrics
        .2
        .iter()
        .rev()
        .find(|line| position_ms >= line.start_ms as u64)?;
    let text = line.text.split('\0').next().unwrap_or_default().trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn draw_main(
    ctx: &mut UiCtx,
    rect: Rect,
    data: &Data,
    core: Option<&ModCore>,
    volume: &mut f32,
    show_lyric: &mut bool,
) {
    shell::glass_panel(ctx, rect, 0.94, |ctx, content| {
        let tokens = *ctx.tokens;
        // 内容分组：内部卡片，无阴影无描边。
        let card = Rect::new(content.x, content.y, content.w, 72.0);
        shell::inner_card(ctx, card, |ctx, inner| {
            let tokens = *ctx.tokens;
            let cover_rect = Rect::new(inner.x, inner.y, inner.h, inner.h);
            if data.has_cover {
                display::cover(ctx, cover_rect, 0, 1.0);
            } else {
                ctx.fill(cover_rect, tokens.radius.md, tokens.surface_3);
            }
            let text_x = inner.x + inner.h + tokens.space.s3;
            let text_width = (inner.w - inner.h - tokens.space.s3).max(0.0);
            display::title(ctx, &data.title, text_x, inner.y + 2.0, Some(text_width));
            display::subtitle(
                ctx,
                &data.artists,
                text_x,
                inner.y + 2.0 + tokens.font.lg + 6.0,
                Some(text_width),
            );
            display::progress(
                ctx,
                ID_PROGRESS,
                Rect::new(text_x, inner.y + inner.h - 10.0, text_width, 6.0),
                data.progress,
            );
        });

        // 控件行：胶囊按钮 + 开关 + 滑块。
        let row_y = content.y + 72.0 + tokens.space.s2;
        let row_height = (content.h - 72.0 - tokens.space.s2).max(0.0);
        let play_label = if data.playing { "暂停" } else { "播放" };
        if controls::button(
            ctx,
            ID_PLAY,
            Rect::new(content.x, row_y, 72.0, row_height),
            play_label,
            controls::ButtonKind::Primary,
        ) {
            if let Some(core) = core {
                core.toggle();
            }
        }
        if controls::button(
            ctx,
            ID_NEXT,
            Rect::new(content.x + 80.0, row_y, 72.0, row_height),
            "下一首",
            controls::ButtonKind::Secondary,
        ) {
            if let Some(core) = core {
                core.next();
            }
        }
        let switch_x = content.x + content.w - 44.0;
        controls::switch(
            ctx,
            ID_LYRIC_SWITCH,
            Rect::new(switch_x, row_y, 44.0, row_height),
            show_lyric,
        );
        let slider_x = content.x + 160.0;
        let slider_width = (switch_x - slider_x - tokens.space.s3).max(0.0);
        if slider_width > 0.0 {
            let dragging = controls::slider(
                ctx,
                ID_VOLUME,
                Rect::new(slider_x, row_y, slider_width, row_height),
                volume,
                0.0,
                1.0,
            );
            if dragging {
                if let Some(core) = core {
                    core.set_volume(*volume);
                }
            }
        }
    });
}

fn update_theme(overlay: &mut Overlay, core: Option<&ModCore>, dt: f32) {
    let target = core
        .and_then(ModCore::theme)
        .and_then(|payload| ThemeTokens::from_kernel(&payload.json))
        .unwrap_or(overlay.theme_to);
    if target != overlay.theme_to {
        overlay.theme_from = overlay.tokens;
        overlay.theme_to = target;
        overlay.theme_t = 0.0;
    }
    if overlay.theme_t < 1.0 {
        let duration = (overlay.theme_to.duration.base / 1000.0).max(0.016);
        overlay.theme_t = (overlay.theme_t + dt / duration).min(1.0);
        overlay.tokens = overlay.theme_from.lerp(&overlay.theme_to, overlay.theme_t);
    } else {
        overlay.tokens = overlay.theme_to;
    }
}

fn layout_path() -> Option<PathBuf> {
    crate::module_data_dir().map(|dir| dir.join(LAYOUT_FILE))
}

fn load_layout() -> Option<Anchor> {
    let path = layout_path()?;
    let content = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&content).ok()?;
    Anchor::from_json(value.get("overlays")?.get("lyric")?)
}

fn save_layout(anchor: Anchor) {
    let Some(path) = layout_path() else {
        return;
    };
    let value = serde_json::json!({
        "version": 1,
        "overlays": { "lyric": anchor.to_json() },
    });
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(error) = std::fs::write(&path, value.to_string()) {
        crate::diag::log(&format!("布局持久化失败: {error}"));
    }
}
