//! 标准组件库：所有组件只从这里取令牌、圆角与动效。
//!
//! 约定：
//! - 颜色、圆角、间距、字号一律来自 [`ThemeTokens`]，组件内不写字面量；
//! - 页面壳与大型卡片 = 阴影 + 描边；内部承载内容的卡片 = 无阴影、无描边；
//! - 控件圆形优先（开关、滑块、按钮、图标按钮、徽标、进度条都是胶囊 / 圆形）；
//! - 动效只用四类标准动效与四个弹簧预设。

pub mod controls;
pub mod display;
pub mod shell;

use crate::anim::{AnimId, Animator};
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

/// 跨帧输入状态：命中区域 + 按下目标。
#[derive(Debug, Default)]
pub struct InputState {
    regions: Vec<HitRegion>,
    press_target: Option<WidgetId>,
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 每帧开始：清空上一帧的命中区域。
    pub fn begin_frame(&mut self) {
        self.regions.clear();
    }

    /// 每帧结束：松手后清掉按下目标。
    pub fn end_frame(&mut self, pointer: Pointer) {
        if pointer.released || !pointer.down {
            self.press_target = None;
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
}

impl UiCtx<'_> {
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
        self.text
            .draw(self.list, text, x, top, TextStyle { size, color }, max_width)
            .width
    }

    /// 在矩形内垂直居中画一行字，返回文字宽度。
    pub fn text_centered(&mut self, text: &str, rect: Rect, size: f32, color: Color) -> f32 {
        let metrics = self.text.measure(text, size);
        let top = rect.y + (rect.h - metrics.height) * 0.5;
        let x = rect.x + (rect.w - metrics.width) * 0.5;
        self.text_line(text, x, top, size, color, None)
    }

    /// 投影：用多层半透明圆角矩形近似（着色器阴影通道未启用）。
    pub fn shadow(&mut self, rect: Rect, radius: f32, offset_y: f32, blur: f32, alpha: f32) {
        const LAYERS: usize = 6;
        if alpha <= 0.0 || blur <= 0.0 {
            return;
        }
        for layer in 0..LAYERS {
            let t = (layer + 1) as f32 / LAYERS as f32;
            let grow = blur * t;
            let layer_alpha = alpha * (1.0 - t) * (1.0 - t) * 2.0 / LAYERS as f32;
            if layer_alpha <= 0.002 {
                continue;
            }
            self.list.push_rect(PaintRect::filled(
                Rect::new(
                    rect.x - grow,
                    rect.y - grow + offset_y,
                    rect.w + grow * 2.0,
                    rect.h + grow * 2.0,
                ),
                radius + grow,
                Color([0.0, 0.0, 0.0, layer_alpha]),
            ));
        }
    }

    /// 纯色圆角矩形。
    pub fn fill(&mut self, rect: Rect, radius: f32, color: Color) {
        self.list.push_rect(PaintRect::filled(rect, radius, color));
    }

    /// 描边：与填充同形状的圆角边框（着色器按边框宽度画内描边）。
    pub fn stroke(&mut self, rect: Rect, radius: f32, width: f32, color: Color) {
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
        });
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
    }

    impl Harness {
        pub fn new() -> Self {
            Self {
                tokens: ThemeTokens::dark(),
                list: DrawList::new(Rect::new(0.0, 0.0, 1280.0, 720.0)),
                anim: Animator::new(),
                text: TextRenderer::new(Box::new(StubRasterizer), 256),
                input: InputState::new(),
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
            }
        }

        /// 跑完一帧并推进动画。
        pub fn finish(&mut self, pointer: Pointer) {
            self.input.end_frame(pointer);
            self.anim.tick(1.0 / 60.0);
        }
    }

    /// 统计图元：返回 (阴影层数, 描边数)。
    pub fn count_shell_layers(list: &DrawList) -> (usize, usize) {
        let mut shadows = 0;
        let mut borders = 0;
        for primitive in list.primitives() {
            if let crate::Primitive::Rect(rect) = primitive {
                if rect.border_width > 0.0 {
                    borders += 1;
                } else if rect.color.0[0] == 0.0 && rect.color.0[1] == 0.0 && rect.color.0[2] == 0.0 && rect.color.0[3] > 0.0 {
                    shadows += 1;
                }
            }
        }
        (shadows, borders)
    }
}
