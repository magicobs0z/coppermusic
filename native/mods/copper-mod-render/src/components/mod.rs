//! 标准组件库：所有组件只从这里取令牌、圆角与动效。
//!
//! 约定：
//! - 颜色、圆角、间距、字号一律来自 [`ThemeTokens`]，组件内不写字面量；
//! - 页面壳与大型卡片 = 阴影 + 描边；内部承载内容的卡片 = 无阴影、无描边；
//! - 控件圆形优先（开关、滑块、按钮、图标按钮、徽标、进度条都是胶囊 / 圆形）；
//! - 动效只用四类标准动效与四个弹簧预设。

pub mod controls;
pub mod display;
pub mod input;
pub mod scroll;
pub mod shell;
pub mod toast;

pub use input::{InputOutcome, Key, KeyEvent, TextInput};
pub use scroll::{ScrollFrame, ScrollState};
pub use toast::{Toast, ToastKind};

use crate::anim::{AnimId, Animator};
use crate::icons::Icon;
use crate::text::{TextRenderer, TextStyle};
use crate::theme::ThemeTokens;
use crate::{Color, DrawList, PaintRect, Rect};

/// 组件实例标识：跨帧稳定，由调用方分配（常量 + 索引）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WidgetId(pub u64);

impl WidgetId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 同一控件下的子动画槽。
    pub const fn anim(self, slot: u64) -> AnimId {
        AnimId::new(self.0.wrapping_mul(1_000_003).wrapping_add(slot))
    }

    /// 同一控件下的子实例（例如标签页的第 `index` 项）。
    pub const fn child(self, index: u64) -> Self {
        Self(self.0.wrapping_mul(1_000_003).wrapping_add(index))
    }
}

/// 指针状态：位置与三个按键边沿。坐标是覆盖层逻辑像素。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pointer {
    pub x: f32,
    pub y: f32,
    /// 当前是否按住。
    pub down: bool,
    /// 本帧刚按下。
    pub pressed: bool,
    /// 本帧刚松开。
    pub released: bool,
    /// 本帧滚轮增量：正值向下滚动。
    pub wheel: f32,
}

impl Pointer {
    pub fn idle() -> Self {
        Self::default()
    }
}

/// 命中区域：每帧由组件登记，输入层据此判断光标与拖动。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitRegion {
    pub id: WidgetId,
    pub rect: Rect,
}

/// 跨帧输入状态：命中区域 + 按下目标 + 键盘焦点。
#[derive(Debug, Default)]
pub struct InputState {
    regions: Vec<HitRegion>,
    press_target: Option<WidgetId>,
    focus: Option<WidgetId>,
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 每帧开始：清空上一帧的命中区域（焦点跨帧保留）。
    pub fn begin_frame(&mut self) {
        self.regions.clear();
    }

    /// 每帧结束：松手后清掉按下目标；点到焦点控件之外时释放键盘焦点。
    pub fn end_frame(&mut self, pointer: Pointer) {
        if pointer.released || !pointer.down {
            self.press_target = None;
        }
        if pointer.pressed && self.top_at(pointer.x, pointer.y) != self.focus {
            self.focus = None;
        }
    }

    pub fn regions(&self) -> &[HitRegion] {
        &self.regions
    }

    /// 登记一个只参与命中测试的区域（可拖动面板等）。
    pub fn add_region(&mut self, id: WidgetId, rect: Rect) {
        self.regions.push(HitRegion { id, rect });
    }

    /// 指针处的最上层命中区域（后登记的在上）。
    pub fn top_at(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.regions
            .iter()
            .rev()
            .find(|region| region.rect.contains(x, y))
            .map(|region| region.id)
    }

    /// 指针是否落在任意组件上（用于切换光标 / 拦截输入）。
    pub fn pointer_over_ui(&self, pointer: Pointer) -> bool {
        self.top_at(pointer.x, pointer.y).is_some()
    }

    pub fn press_target(&self) -> Option<WidgetId> {
        self.press_target
    }

    /// 键盘焦点控件。
    pub fn focus(&self) -> Option<WidgetId> {
        self.focus
    }

    /// 设定键盘焦点（输入框被点击时由组件调用）。
    pub fn set_focus(&mut self, id: Option<WidgetId>) {
        self.focus = id;
    }
}

/// 组件的交互结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Interaction {
    pub hovered: bool,
    pub pressed: bool,
    pub clicked: bool,
}

/// 绘制上下文：组件的唯一入口。
pub struct UiCtx<'a> {
    pub tokens: &'a ThemeTokens,
    pub list: &'a mut DrawList,
    pub anim: &'a mut Animator,
    pub text: &'a mut TextRenderer,
    pub input: &'a mut InputState,
    pub pointer: Pointer,
    /// 累计时间（秒），用于玻璃扫光相位。
    pub time: f32,
    /// 本帧时间步长（秒），用于滚动惯性等自走动画。
    pub dt: f32,
    /// 本帧的按键事件（按下边沿），由平台输入层换算。
    pub keys: &'a [KeyEvent],
    /// 整块不透明度：所有图元的 alpha 都乘上它，用于整块淡入淡出。
    pub opacity: f32,
}

impl<'a> UiCtx<'a> {
    /// 切换令牌表：同一帧里混用两套内置表（页面壳浅色、主页面深色）。
    pub fn set_tokens(&mut self, tokens: &'a ThemeTokens) {
        self.tokens = tokens;
    }

    /// 设定整块不透明度（0..1）。
    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
    }

    /// 登记命中区域并返回交互状态。
    pub fn interact(&mut self, id: WidgetId, rect: Rect) -> Interaction {
        self.input.regions.push(HitRegion { id, rect });
        let inside = rect.contains(self.pointer.x, self.pointer.y);
        let hovered = inside && self.input.top_at(self.pointer.x, self.pointer.y) == Some(id);
        if self.pointer.pressed && hovered {
            self.input.press_target = Some(id);
        }
        let pressed = hovered && self.pointer.down;
        let clicked =
            hovered && self.pointer.released && self.input.press_target == Some(id);
        Interaction {
            hovered,
            pressed,
            clicked,
        }
    }

    /// 画一行字；`top` 是行框顶边。
    pub fn text_line(&mut self, text: &str, x: f32, top: f32, size: f32, color: Color, max_width: Option<f32>) -> f32 {
        self.text.draw(
            self.list,
            text,
            x,
            top,
            TextStyle {
                size,
                color: self.faded(color),
            },
            max_width,
        )
        .width
    }

    /// 在矩形内垂直居中画一行字，返回文字宽度。
    pub fn text_centered(&mut self, text: &str, rect: Rect, size: f32, color: Color) -> f32 {
        let metrics = self.text.measure(text, size);
        let top = rect.y + (rect.h - metrics.height) * 0.5;
        let x = rect.x + (rect.w - metrics.width) * 0.5;
        self.text_line(text, x, top, size, color, None)
    }

    /// 在矩形内垂直居中、左对齐画一行字，返回文字宽度。
    pub fn text_left(&mut self, text: &str, rect: Rect, size: f32, color: Color, max_width: Option<f32>) -> f32 {
        let height = self.text.measure(text, size).height;
        let top = rect.y + (rect.h - height) * 0.5;
        self.text_line(text, rect.x, top, size, color, max_width)
    }

    /// 在矩形内垂直居中、右对齐画一行字，返回文字宽度。
    pub fn text_right(&mut self, text: &str, rect: Rect, size: f32, color: Color) -> f32 {
        let metrics = self.text.measure(text, size);
        let top = rect.y + (rect.h - metrics.height) * 0.5;
        self.text_line(text, rect.right() - metrics.width, top, size, color, None)
    }

    /// 压入一层裁剪矩形：之后画的图元只在这块区域内可见。
    pub fn clip_push(&mut self, rect: Rect) {
        self.list.push_clip(rect);
    }

    /// 弹出最近一层裁剪。
    pub fn clip_pop(&mut self) {
        self.list.pop_clip();
    }

    /// 投影：着色器按 SDF 只画在形状外侧，内部不会被压暗。
    pub fn shadow(&mut self, rect: Rect, radius: f32, offset_y: f32, blur: f32, alpha: f32) {
        let alpha = alpha * self.opacity;
        if alpha <= 0.0 || blur <= 0.0 {
            return;
        }
        self.list.push_rect(PaintRect {
            rect,
            radius: [radius; 4],
            color: Color::TRANSPARENT,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
            shadow: blur,
            shadow_alpha: alpha,
            shadow_offset: [0.0, offset_y],
            shadow_outside: true,
        });
    }

    /// 图标：在矩形内居中绘制，尺寸取短边。
    pub fn icon(&mut self, icon: Icon, rect: Rect, color: Color) {
        let size = rect.w.min(rect.h);
        if size <= 0.0 {
            return;
        }
        let metrics = self.text.icon_metrics(size);
        let x = rect.x + (rect.w - size) * 0.5;
        let top = rect.y + (rect.h - metrics.height) * 0.5;
        let color = self.faded(color);
        self.text.draw_icon(self.list, icon, x, top, size, color);
    }

    /// 纯色圆角矩形。
    pub fn fill(&mut self, rect: Rect, radius: f32, color: Color) {
        self.list
            .push_rect(PaintRect::filled(rect, radius, self.faded(color)));
    }

    /// 描边：与填充同形状的圆角边框（着色器按边框宽度画内描边）。
    pub fn stroke(&mut self, rect: Rect, radius: f32, width: f32, color: Color) {
        let color = self.faded(color);
        if width <= 0.0 || color.0[3] <= 0.0 {
            return;
        }
        self.list.push_rect(PaintRect {
            rect,
            radius: [radius; 4],
            color: Color::TRANSPARENT,
            border_width: width,
            border_color: color,
            shadow: 0.0,
            shadow_alpha: 0.0,
            shadow_offset: [0.0, 0.0],
            shadow_outside: true,
        });
    }

    /// 按当前整块不透明度衰减颜色。
    pub fn faded(&self, color: Color) -> Color {
        color.with_alpha(color.0[3] * self.opacity)
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::text::{GlyphRasterizer, RasterizedGlyph};
    use crate::theme::ThemeTokens;

    /// 测试用栅格化器：每个字符 4×4 位图，步进 = 字号的一半。
    pub struct StubRasterizer;

    impl GlyphRasterizer for StubRasterizer {
        fn rasterize(&mut self, _ch: char, size: f32) -> Option<RasterizedGlyph> {
            Some(RasterizedGlyph {
                width: 4,
                height: 4,
                offset_x: 0,
                offset_y: -(size as i32) / 2,
                coverage: vec![255; 16],
                advance: size * 0.5,
            })
        }

        fn line_height(&mut self, size: f32) -> f32 {
            size * 1.25
        }

        fn ascent(&mut self, size: f32) -> f32 {
            size
        }
    }

    pub struct Harness {
        pub tokens: ThemeTokens,
        pub list: DrawList,
        pub anim: Animator,
        pub text: TextRenderer,
        pub input: InputState,
        /// 本帧按键事件（测试用）。
        pub keys: Vec<KeyEvent>,
    }

    impl Harness {
        pub fn new() -> Self {
            Self {
                tokens: ThemeTokens::dark(),
                list: DrawList::new(Rect::new(0.0, 0.0, 1280.0, 720.0)),
                anim: Animator::new(),
                text: TextRenderer::new(Box::new(StubRasterizer), 256),
                input: InputState::new(),
                keys: Vec::new(),
            }
        }

        pub fn ctx(&mut self, pointer: Pointer) -> UiCtx<'_> {
            self.input.begin_frame();
            UiCtx {
                tokens: &self.tokens,
                list: &mut self.list,
                anim: &mut self.anim,
                text: &mut self.text,
                input: &mut self.input,
                pointer,
                time: 0.0,
                dt: 1.0 / 60.0,
                keys: &self.keys,
                opacity: 1.0,
            }
        }

        /// 跑完一帧并推进动画。
        pub fn finish(&mut self, pointer: Pointer) {
            self.input.end_frame(pointer);
            self.anim.tick(1.0 / 60.0);
        }
    }

    /// 统计图元：返回 (阴影环数, 描边数)。
    ///
    /// 投影是纯黑描边环，组件描边用的是令牌色（不会是纯黑），据此区分。
    pub fn count_shell_layers(list: &DrawList) -> (usize, usize) {
        let mut shadows = 0;
        let mut borders = 0;
        for primitive in list.primitives() {
            if let crate::Primitive::Rect(rect) = primitive {
                if rect.shadow > 0.0 && rect.shadow_alpha > 0.0 {
                    shadows += 1;
                }
                if rect.border_width > 0.0 {
                    borders += 1;
                }
            }
        }
        (shadows, borders)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Harness;
    use super::*;

    #[test]
    fn set_tokens_switches_the_active_table() {
        let mut harness = Harness::new();
        let light = ThemeTokens::light();
        {
            let mut ctx = harness.ctx(Pointer::idle());
            ctx.fill(Rect::new(0.0, 0.0, 10.0, 10.0), 0.0, ctx.tokens.surface);
            ctx.set_tokens(&light);
            ctx.fill(Rect::new(20.0, 0.0, 10.0, 10.0), 0.0, ctx.tokens.surface);
        }
        let colors: Vec<Color> = harness
            .list
            .primitives()
            .iter()
            .filter_map(|primitive| match primitive {
                crate::Primitive::Rect(rect) => Some(rect.color),
                _ => None,
            })
            .collect();
        assert_eq!(colors, vec![ThemeTokens::dark().surface, light.surface]);
    }

    #[test]
    fn opacity_scales_every_primitive_alpha() {
        let mut harness = Harness::new();
        let tokens = harness.tokens;
        {
            let mut ctx = harness.ctx(Pointer::idle());
            ctx.set_opacity(0.5);
            ctx.fill(Rect::new(0.0, 0.0, 10.0, 10.0), 0.0, tokens.surface);
            ctx.stroke(Rect::new(20.0, 0.0, 10.0, 10.0), 0.0, 1.0, tokens.border);
        }
        let rects: Vec<&PaintRect> = harness
            .list
            .primitives()
            .iter()
            .filter_map(|primitive| match primitive {
                crate::Primitive::Rect(rect) => Some(rect),
                _ => None,
            })
            .collect();
        assert_eq!(rects.len(), 2);
        assert!((rects[0].color.0[3] - tokens.surface.0[3] * 0.5).abs() < 1e-6);
        assert!((rects[1].border_color.0[3] - tokens.border.0[3] * 0.5).abs() < 1e-6);
    }

    #[test]
    fn zero_opacity_drops_strokes() {
        let mut harness = Harness::new();
        let tokens = harness.tokens;
        {
            let mut ctx = harness.ctx(Pointer::idle());
            ctx.set_opacity(0.0);
            ctx.stroke(Rect::new(0.0, 0.0, 10.0, 10.0), 0.0, 1.0, tokens.border);
        }
        assert!(harness.list.is_empty(), "完全透明时不应产生描边图元");
    }
}
