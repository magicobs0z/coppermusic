//! 基础设施自检页（仅独立验证程序使用）：文本输入 + 长列表滚动 + Toast。
//!
//! 产品界面不暴露这一页；它只用来在 `glass-demo` 里验证阶段 0 的基础设施：
//! 键盘输入、选区与剪贴板、裁剪通道、虚拟列表、图标、i18n 与 Toast。

use copper_mod_render::components::{
    input, scroll, shell, toast, InputState, Key, KeyEvent, Pointer, ScrollState, TextInput, Toast,
    ToastKind, UiCtx, WidgetId,
};
use copper_mod_render::i18n;
use copper_mod_render::icons::Icon;
use copper_mod_render::theme::ThemeTokens;
use copper_mod_render::{DrawList, Rect};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// 自检页的长列表行数：远超一屏，用于验证虚拟列表与裁剪。
const DEMO_ROWS: usize = 500;
const ID_DEMO_INPUT: WidgetId = WidgetId::new(900);
const ID_DEMO_LIST: WidgetId = WidgetId::new(901);
const ID_DEMO_TOAST: WidgetId = WidgetId::new(902);

/// 基础设施自检页的跨帧状态。
struct InfraDemo {
    input: TextInput,
    scroll: ScrollState,
    toast: Option<Toast>,
    anim: copper_mod_render::anim::Animator,
    input_state: InputState,
    clock: Instant,
    last: Instant,
    /// 已注入合成按键的帧数。
    script_frames: u32,
}

/// 自检脚本：无桌面会话里发不出真实输入，用环境变量注入合成按键与滚动量。
struct InfraScript {
    keys: Vec<KeyEvent>,
    focus: bool,
    scroll: f32,
}

fn infra_script() -> &'static InfraScript {
    static SCRIPT: OnceLock<InfraScript> = OnceLock::new();
    SCRIPT.get_or_init(|| {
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

/// 生成自检页的一帧绘制列表。
pub fn build(width: f32, height: f32) -> DrawList {
    static DEMO: OnceLock<Mutex<InfraDemo>> = OnceLock::new();
    let demo = DEMO.get_or_init(|| {
        Mutex::new(InfraDemo {
            input: TextInput::default(),
            scroll: ScrollState::default(),
            toast: None,
            anim: copper_mod_render::anim::Animator::new(),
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
