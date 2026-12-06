//! Toast 状态条：短时反馈（加载失败、已加入歌单、模式切换）。
//!
//! 一条 Toast 由调用方持有（[`Toast`]），这里只负责按生命周期算透明度并画出来：
//! 淡入 → 停留 → 淡出，过期后不画，调用方据此丢弃。

use super::UiCtx;
use crate::anim::{AnimId, SpringPreset};
use crate::icons::Icon;
use crate::Rect;

/// Toast 类型：决定图标与强调色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

/// 一条 Toast。
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    /// 出现时刻（秒，累计时间）。
    pub born: f32,
    /// 总时长（秒）。
    pub duration: f32,
}

impl Toast {
    pub fn new(text: impl Into<String>, kind: ToastKind, now: f32) -> Self {
        Self {
            text: text.into(),
            kind,
            born: now,
            duration: match kind {
                // 错误需要更长的阅读时间。
                ToastKind::Error => 4.0,
                _ => 2.4,
            },
        }
    }

    pub fn expired(&self, now: f32) -> bool {
        now - self.born >= self.duration
    }

    /// 生命周期进度 0..1。
    pub fn progress(&self, now: f32) -> f32 {
        ((now - self.born) / self.duration.max(0.001)).clamp(0.0, 1.0)
    }
}

/// 画一条 Toast：在 `rect` 内垂直居中，左侧图标 + 文案，胶囊底。
///
/// 返回本帧是否画了（已过期则不画）。
pub fn toast(ctx: &mut UiCtx, id: AnimId, rect: Rect, toast: &Toast) -> bool {
    if toast.expired(ctx.time) {
        return false;
    }
    let tokens = *ctx.tokens;
    let base = ctx.opacity;
    let progress = toast.progress(ctx.time);
    // 淡入占前 12%，淡出占最后 20%。
    let fade = (progress / 0.12).clamp(0.0, 1.0) * ((1.0 - progress) / 0.2).clamp(0.0, 1.0);
    let rise = ctx
        .anim
        .appear(id, 0.0, 1.0, SpringPreset::SNAPPY)
        .clamp(0.0, 1.0);
    let rect = Rect::new(rect.x, rect.y + (1.0 - rise) * tokens.space.s3, rect.w, rect.h);
    ctx.set_opacity(base * fade);
    let (icon, color) = match toast.kind {
        ToastKind::Info => (Icon::CircleAlert, tokens.info),
        ToastKind::Success => (Icon::Check, tokens.success),
        ToastKind::Warning => (Icon::CircleAlert, tokens.warning),
        ToastKind::Error => (Icon::CircleAlert, tokens.danger),
    };
    ctx.fill(rect, tokens.radius.full, tokens.surface_3);
    let icon_size = tokens.font.lg;
    let icon_rect = Rect::new(
        rect.x + tokens.space.s3,
        rect.y + (rect.h - icon_size) * 0.5,
        icon_size,
        icon_size,
    );
    ctx.icon(icon, icon_rect, color);
    let text_rect = Rect::new(
        icon_rect.right() + tokens.space.s2,
        rect.y,
        (rect.right() - icon_rect.right() - tokens.space.s2 - tokens.space.s3).max(0.0),
        rect.h,
    );
    ctx.text_left(
        &toast.text,
        text_rect,
        tokens.font.sm,
        tokens.text,
        Some(text_rect.w),
    );
    ctx.set_opacity(base);
    true
}

/// Toast 的宽度：图标 + 文案 + 两侧留白。
pub fn toast_width(ctx: &mut UiCtx, toast: &Toast) -> f32 {
    let tokens = *ctx.tokens;
    ctx.text.measure(&toast.text, tokens.font.sm).width
        + tokens.font.lg
        + tokens.space.s2
        + tokens.space.s3 * 2.0
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use crate::components::Pointer;

    #[test]
    fn toast_expires_and_reports_progress() {
        let toast = Toast::new("已加入歌单", ToastKind::Success, 10.0);
        assert!(!toast.expired(10.5));
        assert!(toast.expired(13.0));
        assert_eq!(toast.progress(10.0), 0.0);
        assert!((toast.progress(12.4) - 1.0).abs() < 1e-5);
        assert!(Toast::new("x", ToastKind::Error, 0.0).duration > toast.duration);
    }

    #[test]
    fn live_toast_draws_icon_and_text() {
        let mut harness = Harness::new();
        let item = Toast::new("加载失败", ToastKind::Error, 0.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            ctx.time = 1.0;
            assert!(toast(
                &mut ctx,
                AnimId::new(1),
                Rect::new(0.0, 0.0, 240.0, 32.0),
                &item
            ));
        }
        let texts = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::Text(_)))
            .count();
        assert_eq!(texts, 2, "图标与文案各一条文本批次");
    }

    #[test]
    fn expired_toast_draws_nothing() {
        let mut harness = Harness::new();
        let item = Toast::new("加载失败", ToastKind::Error, 0.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            ctx.time = 9.0;
            assert!(!toast(
                &mut ctx,
                AnimId::new(1),
                Rect::new(0.0, 0.0, 240.0, 32.0),
                &item
            ));
        }
        assert!(harness.list.is_empty());
    }

    #[test]
    fn width_covers_icon_and_padding() {
        let mut harness = Harness::new();
        let item = Toast::new("已加入歌单", ToastKind::Success, 0.0);
        let tokens = harness.tokens;
        let width = {
            let mut ctx = harness.ctx(Pointer::idle());
            toast_width(&mut ctx, &item)
        };
        assert!(width > tokens.font.lg + tokens.space.s3 * 2.0);
    }
}
