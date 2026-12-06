//! 容器组件：页面壳、标题栏、主页面、大型卡片、内部卡片、液态玻璃面板。
//!
//! 卡片分级是硬规则：
//! - 页面壳 / 大型卡片 = 阴影 + 描边；
//! - 内部承载内容的卡片 = 无阴影、无描边，只靠微色阶区分。

use super::UiCtx;
use crate::theme::Glass;
use crate::PaintBlur;
use crate::Rect;

/// 页面壳：整页唯一的外框。阴影 + 描边 + 表面色。
///
/// 内容回调拿到的是同一个 `UiCtx<'a>`，因此可以在回调里用 [`UiCtx::set_tokens`]
/// 换一套内置令牌表（壳浅色、内部深色）。
pub fn page_shell<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    content: impl FnOnce(&mut UiCtx<'a>, Rect),
) {
    let tokens = *ctx.tokens;
    let radius = tokens.radius.lg;
    ctx.shadow(
        rect,
        radius,
        tokens.shadow.offset_y,
        tokens.shadow.blur,
        tokens.shadow.alpha,
    );
    ctx.fill(rect, radius, tokens.surface);
    ctx.stroke(rect, radius, 1.0, tokens.border);
    content(ctx, rect.inset(tokens.space.s4));
}

/// 标题栏：页面壳顶部的一行，左标题、右说明。无阴影、无描边。
pub fn title_bar(ctx: &mut UiCtx, rect: Rect, title: &str, note: &str) {
    let tokens = *ctx.tokens;
    ctx.fill(rect, tokens.radius.md, tokens.surface_2);
    let inner = rect.inset(tokens.space.s3);
    let note_width = if note.is_empty() {
        0.0
    } else {
        ctx.text.measure(note, tokens.font.sm).width + tokens.space.s3
    };
    let title_rect = Rect::new(inner.x, inner.y, (inner.w - note_width).max(0.0), inner.h);
    ctx.text_left(title, title_rect, tokens.font.xl, tokens.text, Some(title_rect.w));
    if note_width > 0.0 {
        let note_rect = Rect::new(title_rect.right(), inner.y, note_width, inner.h);
        ctx.text_right(note, note_rect, tokens.font.sm, tokens.text_secondary);
    }
}

/// 主页面：页面壳里承载内容的深色面板。无阴影、无描边，只靠微色阶区分。
pub fn main_page<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    content: impl FnOnce(&mut UiCtx<'a>, Rect),
) {
    let tokens = *ctx.tokens;
    ctx.fill(rect, tokens.radius.lg, tokens.bg);
    content(ctx, rect.inset(tokens.space.s4));
}

/// 大型卡片：承载一组内容的卡片。阴影（双层）+ 描边 + 表面色。
pub fn large_card<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    content: impl FnOnce(&mut UiCtx<'a>, Rect),
) {
    let tokens = *ctx.tokens;
    let radius = tokens.radius.lg;
    for layer in tokens.shadow_raised {
        ctx.shadow(rect, radius, layer.offset_y, layer.blur, layer.alpha);
    }
    ctx.fill(rect, radius, tokens.surface);
    ctx.stroke(rect, radius, 1.0, tokens.border);
    content(ctx, rect.inset(tokens.space.s3));
}

/// 内部卡片：壳里的内容分组。无阴影、无描边，只用 `surface_2`。
pub fn inner_card<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    content: impl FnOnce(&mut UiCtx<'a>, Rect),
) {
    let tokens = *ctx.tokens;
    ctx.fill(rect, tokens.radius.md, tokens.surface_2);
    content(ctx, rect.inset(tokens.space.s3));
}

/// 内部卡片的次级分组（卡中卡）：用 `surface_3` 再提一档。
pub fn inner_card_raised<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    content: impl FnOnce(&mut UiCtx<'a>, Rect),
) {
    let tokens = *ctx.tokens;
    ctx.fill(rect, tokens.radius.md, tokens.surface_3);
    content(ctx, rect.inset(tokens.space.s2));
}

/// 液态玻璃面板：游戏内浮层用。材质参数（圆角、染色、亮度上限、饱和度、磨砂、
/// 折射、斜面、色散、高光、投影）全部来自 [`Glass`]，组件只负责图元顺序。
pub fn glass<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    style: Glass,
    opacity: f32,
    content: impl FnOnce(&mut UiCtx<'a>, Rect),
) {
    let padding = ctx.tokens.space.s4;
    glass_padded(ctx, rect, style, opacity, padding, content);
}

/// 同 [`glass`]，但内容区内缩量由调用方给（页面壳用更大的留白）。
pub fn glass_padded<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    style: Glass,
    opacity: f32,
    padding: f32,
    content: impl FnOnce(&mut UiCtx<'a>, Rect),
) {
    let radius = style.radius;
    let shadow = style.shadow;
    ctx.shadow(rect, radius, shadow.offset_y, shadow.blur, shadow.alpha);
    ctx.list.push_blur(PaintBlur {
        rect,
        radius,
        frost: style.frost,
        refraction: style.refraction,
        bevel: style.bevel,
        dispersion: style.dispersion,
        max_luma: style.max_luma,
        saturation: style.saturation,
        tint: style.tint,
        opacity: opacity * ctx.opacity,
        highlight: style.highlight,
    });
    ctx.stroke(rect, radius, 1.0, style.border);
    content(ctx, rect.inset(padding));
}

/// 壳内玻璃面板：模糊 + 染色 + 描边，但不投影（投影属于外层壳）。
pub fn glass_inset<'a>(
    ctx: &mut UiCtx<'a>,
    rect: Rect,
    style: Glass,
    opacity: f32,
    content: impl FnOnce(&mut UiCtx<'a>, Rect),
) {
    let tokens = *ctx.tokens;
    let radius = style.radius;
    ctx.list.push_blur(PaintBlur {
        rect,
        radius,
        frost: style.frost,
        refraction: style.refraction,
        bevel: style.bevel,
        dispersion: style.dispersion,
        max_luma: style.max_luma,
        saturation: style.saturation,
        tint: style.tint,
        opacity: opacity * ctx.opacity,
        highlight: style.highlight,
    });
    ctx.stroke(rect, radius, 1.0, style.border);
    content(ctx, rect.inset(tokens.space.s4));
}

/// 无卡片内容的大面积浅阴影：歌词、频谱这类直接压在游戏画面上的内容用它
/// 与背景分开（不画面板、不叠黑）。
pub fn soft_backdrop(ctx: &mut UiCtx, rect: Rect) {
    let tokens = *ctx.tokens;
    let shadow = tokens.shadow_soft;
    ctx.shadow(rect, tokens.radius.lg, shadow.offset_y, shadow.blur, shadow.alpha);
}

#[cfg(test)]
mod tests {
    use super::super::testing::{count_shell_layers, Harness};
    use super::*;
    use crate::components::Pointer;

    fn build(what: &str) -> (usize, usize, Rect) {
        let mut harness = Harness::new();
        let rect = Rect::new(100.0, 100.0, 400.0, 300.0);
        let mut content_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            let style = ctx.tokens.glass_window;
            match what {
                "shell" => page_shell(&mut ctx, rect, |_, inner| content_rect = inner),
                "large" => large_card(&mut ctx, rect, |_, inner| content_rect = inner),
                "inner" => inner_card(&mut ctx, rect, |_, inner| content_rect = inner),
                "raised" => inner_card_raised(&mut ctx, rect, |_, inner| content_rect = inner),
                "page" => main_page(&mut ctx, rect, |_, inner| content_rect = inner),
                "title" => title_bar(&mut ctx, rect, "标题", "说明"),
                "soft" => soft_backdrop(&mut ctx, rect),
                _ => glass(&mut ctx, rect, style, 1.0, |_, inner| content_rect = inner),
            }
        }
        harness.finish(Pointer::idle());
        let (shadows, borders) = count_shell_layers(&harness.list);
        (shadows, borders, content_rect)
    }

    #[test]
    fn shell_and_large_card_have_shadow_and_border() {
        for what in ["shell", "large"] {
            let (shadows, borders, content) = build(what);
            assert!(shadows > 0, "{what} 应有阴影层");
            assert_eq!(borders, 1, "{what} 应有且只有一条描边");
            assert!(content.w < 400.0 && content.h < 300.0, "{what} 应内缩内容区");
        }
    }

    #[test]
    fn inner_cards_have_neither_shadow_nor_border() {
        for what in ["inner", "raised", "page", "title"] {
            let (shadows, borders, _) = build(what);
            assert_eq!(shadows, 0, "{what} 不应有阴影");
            assert_eq!(borders, 0, "{what} 不应有描边");
        }
    }

    #[test]
    fn soft_backdrop_is_shadow_only() {
        let (shadows, borders, _) = build("soft");
        assert!(shadows > 0, "无卡片内容应有大面积阴影");
        assert_eq!(borders, 0, "无卡片内容不应有描边");
    }

    #[test]
    fn main_page_uses_the_dark_background_token() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            main_page(&mut ctx, rect, |_, _| {});
        }
        let tokens = harness.tokens;
        let filled = harness
            .list
            .primitives()
            .iter()
            .find_map(|primitive| match primitive {
                crate::Primitive::Rect(rect) => Some(rect.color),
                _ => None,
            })
            .unwrap();
        assert_eq!(filled, tokens.bg);
    }

    #[test]
    fn title_bar_draws_title_and_note() {
        let mut harness = Harness::new();
        {
            let mut ctx = harness.ctx(Pointer::idle());
            title_bar(&mut ctx, Rect::new(0.0, 0.0, 300.0, 44.0), "标题", "说明");
        }
        let texts = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::Text(_)))
            .count();
        assert_eq!(texts, 2);
    }

    #[test]
    fn glass_draws_blur_with_border() {
        let mut harness = Harness::new();
        let rect = Rect::new(10.0, 10.0, 200.0, 120.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            let style = ctx.tokens.glass_window;
            glass(&mut ctx, rect, style, 0.9, |_, _| {});
        }
        harness.finish(Pointer::idle());
        let blur = harness
            .list
            .primitives()
            .iter()
            .find_map(|primitive| match primitive {
                crate::Primitive::Blur(blur) => Some(*blur),
                _ => None,
            })
            .expect("玻璃面板应产生模糊图元");
        assert_eq!(blur.frost, 0.85, "窗口玻璃应是磨砂层");
        assert!(blur.dispersion >= 0.2, "色散参数应透传到图元");
        assert!(blur.bevel > 0.0 && blur.max_luma > 0.0);
        assert!((blur.opacity - 0.9).abs() < 1e-6);
        let (shadows, borders) = count_shell_layers(&harness.list);
        assert_eq!(borders, 1);
        assert!(shadows > 0, "玻璃面板应带投影");
    }

    #[test]
    fn sidebar_glass_caps_the_backdrop_luma() {
        let mut harness = Harness::new();
        let rect = Rect::new(10.0, 10.0, 200.0, 120.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            let style = ctx.tokens.glass_sidebar;
            glass(&mut ctx, rect, style, 1.0, |_, _| {});
        }
        let blur = harness
            .list
            .primitives()
            .iter()
            .find_map(|primitive| match primitive {
                crate::Primitive::Blur(blur) => Some(*blur),
                _ => None,
            })
            .expect("玻璃面板应产生模糊图元");
        assert!(
            blur.max_luma <= 0.40,
            "侧栏玻璃应压低背景亮度上限，白字才清楚"
        );
        assert!(blur.saturation >= 1.3, "侧栏玻璃应提升饱和度");
    }

    #[test]
    fn content_never_uses_hardcoded_colors() {
        // 壳的填充色必须等于令牌 surface，内部卡片等于 surface_2。
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            inner_card(&mut ctx, rect, |_, _| {});
        }
        let tokens = harness.tokens;
        let filled = harness
            .list
            .primitives()
            .iter()
            .find_map(|primitive| match primitive {
                crate::Primitive::Rect(rect) => Some(rect.color),
                _ => None,
            })
            .unwrap();
        assert_eq!(filled, tokens.surface_2);
    }
}
