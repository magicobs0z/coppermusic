//! 容器组件：页面壳、大型卡片、内部卡片、液态玻璃面板。
//!
//! 卡片分级是硬规则：
//! - 页面壳 / 大型卡片 = 阴影 + 描边；
//! - 内部承载内容的卡片 = 无阴影、无描边，只靠微色阶区分。

use super::UiCtx;
use crate::PaintBlur;
use crate::Rect;

/// 页面壳：整页唯一的外框。阴影 + 描边 + 表面色。
pub fn page_shell(ctx: &mut UiCtx, rect: Rect, content: impl FnOnce(&mut UiCtx, Rect)) {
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

/// 大型卡片：承载一组内容的卡片。阴影（双层）+ 描边 + 表面色。
pub fn large_card(ctx: &mut UiCtx, rect: Rect, content: impl FnOnce(&mut UiCtx, Rect)) {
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
pub fn inner_card(ctx: &mut UiCtx, rect: Rect, content: impl FnOnce(&mut UiCtx, Rect)) {
    let tokens = *ctx.tokens;
    ctx.fill(rect, tokens.radius.md, tokens.surface_2);
    content(ctx, rect.inset(tokens.space.s3));
}

/// 内部卡片的次级分组（卡中卡）：用 `surface_3` 再提一档。
pub fn inner_card_raised(ctx: &mut UiCtx, rect: Rect, content: impl FnOnce(&mut UiCtx, Rect)) {
    let tokens = *ctx.tokens;
    ctx.fill(rect, tokens.radius.md, tokens.surface_3);
    content(ctx, rect.inset(tokens.space.s2));
}

/// 液态玻璃面板：游戏内浮层用。模糊背景 + 描边 + 轻阴影。
pub fn glass_panel(ctx: &mut UiCtx, rect: Rect, opacity: f32, content: impl FnOnce(&mut UiCtx, Rect)) {
    let tokens = *ctx.tokens;
    let radius = tokens.radius.lg;
    ctx.shadow(
        rect,
        radius,
        tokens.shadow.offset_y,
        tokens.shadow.blur,
        tokens.shadow.alpha,
    );
    ctx.list.push_blur(PaintBlur {
        rect,
        radius,
        frost: 0.55,
        refraction: 14.0,
        darken: if tokens.is_dark() { 0.34 } else { 0.12 },
        tint: tokens.surface,
        opacity,
        highlight: 0.0,
    });
    ctx.stroke(rect, radius, 1.0, tokens.border);
    content(ctx, rect.inset(tokens.space.s4));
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
            match what {
                "shell" => page_shell(&mut ctx, rect, |_, inner| content_rect = inner),
                "large" => large_card(&mut ctx, rect, |_, inner| content_rect = inner),
                "inner" => inner_card(&mut ctx, rect, |_, inner| content_rect = inner),
                "raised" => inner_card_raised(&mut ctx, rect, |_, inner| content_rect = inner),
                _ => glass_panel(&mut ctx, rect, 1.0, |_, inner| content_rect = inner),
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
        for what in ["inner", "raised"] {
            let (shadows, borders, _) = build(what);
            assert_eq!(shadows, 0, "{what} 不应有阴影");
            assert_eq!(borders, 0, "{what} 不应有描边");
        }
    }

    #[test]
    fn glass_panel_draws_blur_with_border() {
        let mut harness = Harness::new();
        let rect = Rect::new(10.0, 10.0, 200.0, 120.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            glass_panel(&mut ctx, rect, 0.9, |_, _| {});
        }
        harness.finish(Pointer::idle());
        let blur = harness
            .list
            .primitives()
            .iter()
            .find(|primitive| matches!(primitive, crate::Primitive::Blur(_)));
        assert!(blur.is_some(), "玻璃面板应产生模糊图元");
        let (_, borders) = count_shell_layers(&harness.list);
        assert_eq!(borders, 1);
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
