//! 展示组件：进度条、徽标、封面、文本。

use super::{UiCtx, WidgetId};
use crate::PaintImage;
use crate::{Color, Rect};

/// 胶囊进度条：`value` 取 0..1，填充用 `duration.fast` 线性过渡。
pub fn progress(ctx: &mut UiCtx, id: WidgetId, rect: Rect, value: f32) {
    let tokens = *ctx.tokens;
    let target = value.clamp(0.0, 1.0);
    let ratio = ctx
        .anim
        .tween(id.anim(1), target, target, tokens.duration.fast)
        .clamp(0.0, 1.0);
    ctx.fill(rect, tokens.radius.full, tokens.segment_track);
    if ratio > 0.0 {
        ctx.fill(
            Rect::new(rect.x, rect.y, (rect.w * ratio).max(rect.h), rect.h),
            tokens.radius.full,
            tokens.accent,
        );
    }
}

/// 胶囊徽标：底色为 `color` 的低透明度，文字用 `color` 本身。
pub fn badge(ctx: &mut UiCtx, rect: Rect, text: &str, color: Color) {
    let tokens = *ctx.tokens;
    ctx.fill(rect, tokens.radius.full, color.with_alpha(0.16));
    ctx.text_centered(text, rect, tokens.font.xs, color);
}

/// 封面图：圆角裁切，纹理由调用方提供（0 号纹理）。
pub fn cover(ctx: &mut UiCtx, rect: Rect, texture: u32, opacity: f32) {
    let tokens = *ctx.tokens;
    ctx.list.push_image(PaintImage {
        rect,
        uv: [0.0, 0.0, 1.0, 1.0],
        radius: tokens.radius.md,
        tint: Color::WHITE,
        opacity: opacity * ctx.opacity,
        texture,
    });
}

/// 贴图的一块区域（`uv` 是图集里的归一化矩形），用于封面图集。
pub fn cover_uv(ctx: &mut UiCtx, rect: Rect, texture: u32, uv: [f32; 4], opacity: f32) {
    let tokens = *ctx.tokens;
    ctx.list.push_image(PaintImage {
        rect,
        uv,
        radius: tokens.radius.md,
        tint: Color::WHITE,
        opacity: opacity * ctx.opacity,
        texture,
    });
}

/// 标题文本。
pub fn title(ctx: &mut UiCtx, text: &str, x: f32, top: f32, max_width: Option<f32>) -> f32 {
    let tokens = *ctx.tokens;
    ctx.text_line(text, x, top, tokens.font.lg, tokens.text, max_width)
}

/// 次要文本。
pub fn subtitle(ctx: &mut UiCtx, text: &str, x: f32, top: f32, max_width: Option<f32>) -> f32 {
    let tokens = *ctx.tokens;
    ctx.text_line(text, x, top, tokens.font.sm, tokens.text_secondary, max_width)
}

/// 分隔线：1 像素高的微色阶条，无描边。
pub fn divider(ctx: &mut UiCtx, rect: Rect) {
    let tokens = *ctx.tokens;
    ctx.fill(rect, 0.0, tokens.surface_3);
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use crate::components::Pointer;

    #[test]
    fn progress_tweens_towards_target() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 200.0, 6.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            progress(&mut ctx, WidgetId::new(1), rect, 1.0);
        }
        harness.finish(Pointer::idle());
        {
            let mut ctx = harness.ctx(Pointer::idle());
            progress(&mut ctx, WidgetId::new(1), rect, 0.0);
        }
        let first = harness.anim.tween_value(WidgetId::new(1).anim(1)).unwrap();
        assert_eq!(first, 1.0, "改目标的那一帧还没推进");
        harness.anim.tick(1.0 / 60.0);
        let second = harness.anim.tween_value(WidgetId::new(1).anim(1)).unwrap();
        assert!(second < 1.0 && second > 0.0, "应从当前值开始过渡，实际 {second}");
        for _ in 0..30 {
            harness.anim.tick(1.0 / 60.0);
        }
        assert_eq!(harness.anim.tween_value(WidgetId::new(1).anim(1)).unwrap(), 0.0);
    }

    #[test]
    fn badge_and_cover_emit_primitives() {
        let mut harness = Harness::new();
        {
            let info = harness.tokens.info;
            let mut ctx = harness.ctx(Pointer::idle());
            badge(&mut ctx, Rect::new(0.0, 0.0, 60.0, 20.0), "FLAC", info);
            cover(&mut ctx, Rect::new(0.0, 30.0, 60.0, 60.0), 0, 1.0);
            divider(&mut ctx, Rect::new(0.0, 100.0, 60.0, 1.0));
        }
        harness.finish(Pointer::idle());
        let images = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::Image(_)))
            .count();
        assert_eq!(images, 1);
        assert!(!harness.list.is_empty());
    }

    #[test]
    fn title_and_subtitle_use_token_sizes() {
        let mut harness = Harness::new();
        {
            let mut ctx = harness.ctx(Pointer::idle());
            title(&mut ctx, "标题", 0.0, 0.0, None);
            subtitle(&mut ctx, "副标题", 0.0, 30.0, None);
        }
        harness.finish(Pointer::idle());
        let texts = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::Text(_)))
            .count();
        assert_eq!(texts, 2);
    }
}
