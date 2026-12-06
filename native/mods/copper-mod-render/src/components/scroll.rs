//! 滚动视图：虚拟列表 + 惯性 + 裁剪。
//!
//! 只负责「算出可视区间并压入裁剪」，行内容由调用方按区间绘制，
//! 因此千行列表的帧耗时与行数无关。
//!
//! 交互：滚轮推动并留下速度，松手后按指数衰减滑行；内容不足一屏时不可滚动。
//! 滚到底时 `at_bottom` 为真，调用方据此触发分页加载。

use super::{UiCtx, WidgetId};
use crate::Rect;

/// 惯性衰减系数（每秒保留的比例）。
const FRICTION: f32 = 0.002;
/// 滚轮一格对应的像素数。
const WHEEL_STEP: f32 = 48.0;
/// 低于该速度就停下，避免无限滑行。
const REST_SPEED: f32 = 4.0;

/// 跨帧滚动状态：每个滚动区域一份。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScrollState {
    /// 当前滚动偏移（像素）。
    pub offset: f32,
    /// 惯性速度（像素/秒，向下为正）。
    velocity: f32,
}

/// 一帧的滚动结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollFrame {
    /// 可视区第一行（含）。
    pub first: usize,
    /// 可视区最后一行的下一行（不含）。
    pub end: usize,
    /// 压入裁剪后的内容矩形。
    pub rect: Rect,
    /// 滚动偏移（像素）。
    pub offset: f32,
    /// 内容高度是否超过可视区。
    pub scrollable: bool,
    /// 是否已滚到底。
    pub at_bottom: bool,
}

impl ScrollFrame {
    /// 第 `index` 行（从 0 起）的矩形：行高固定为 `row_height`。
    pub fn row(&self, index: usize, row_height: f32) -> Rect {
        Rect::new(
            self.rect.x,
            self.rect.y + index as f32 * row_height - self.offset,
            self.rect.w,
            row_height,
        )
    }

    /// 可视行数。
    pub fn visible(&self) -> usize {
        self.end.saturating_sub(self.first)
    }
}

impl ScrollState {
    /// 推进一帧：处理滚轮与惯性，返回可视区间。
    ///
    /// 调用方必须成对使用 [`UiCtx::clip_push`] / [`UiCtx::clip_pop`]，
    /// 或直接用 [`scroll_view`] 包装。
    pub fn update(
        &mut self,
        ctx: &UiCtx,
        id: WidgetId,
        rect: Rect,
        content_height: f32,
        row_height: f32,
    ) -> ScrollFrame {
        let max_offset = (content_height - rect.h).max(0.0);
        let scrollable = max_offset > 0.5;
        let hovered = rect.contains(ctx.pointer.x, ctx.pointer.y);

        if !scrollable {
            self.offset = 0.0;
            self.velocity = 0.0;
        } else {
            if hovered && ctx.pointer.wheel != 0.0 {
                // 滚轮：直接位移并留下速度，松手后靠惯性滑行。
                let delta = ctx.pointer.wheel * WHEEL_STEP;
                self.offset += delta;
                self.velocity = delta / ctx.dt.max(1.0 / 240.0) * 0.35;
            } else if self.velocity.abs() > REST_SPEED {
                self.offset += self.velocity * ctx.dt;
                self.velocity *= FRICTION.powf(ctx.dt.max(0.0));
                if self.offset <= 0.0 || self.offset >= max_offset {
                    self.velocity = 0.0;
                }
            } else {
                self.velocity = 0.0;
            }
            self.offset = self.offset.clamp(0.0, max_offset);
        }

        let first = if row_height > 0.0 {
            (self.offset / row_height).floor().max(0.0) as usize
        } else {
            0
        };
        let total_rows = if row_height > 0.0 {
            (content_height / row_height).ceil().max(0.0) as usize
        } else {
            0
        };
        let end = if row_height > 0.0 {
            (((self.offset + rect.h) / row_height).ceil().max(0.0) as usize)
                .max(first + 1)
                .min(total_rows.max(first + 1))
        } else {
            first
        };
        let _ = id;
        ScrollFrame {
            first,
            end,
            rect,
            offset: self.offset,
            scrollable,
            at_bottom: scrollable && self.offset >= max_offset - 0.5,
        }
    }

    /// 跳到指定偏移（分页加载后保持位置、定位到某行时使用）。
    pub fn scroll_to(&mut self, offset: f32) {
        self.offset = offset.max(0.0);
        self.velocity = 0.0;
    }
}

/// 滚动视图：压入裁剪 → 回调绘制可视行 → 弹出裁剪，并画滚动条滑块。
///
/// `rows` 是总行数，`row_height` 是固定行高；回调只收到可视区间。
pub fn scroll_view(
    ctx: &mut UiCtx,
    id: WidgetId,
    rect: Rect,
    state: &mut ScrollState,
    rows: usize,
    row_height: f32,
    content: impl FnOnce(&mut UiCtx, ScrollFrame),
) -> ScrollFrame {
    let frame = state.update(ctx, id, rect, rows as f32 * row_height, row_height);
    ctx.clip_push(rect);
    content(ctx, frame);
    ctx.clip_pop();
    draw_scrollbar(ctx, rect, frame.offset, rows as f32 * row_height);
    frame
}

/// 变高内容的滚动视图（开始）：推进滚动并压入裁剪。
///
/// 调用方按 `frame.offset` 与 `rect` 自己判断哪些内容可见，画完后必须调用
/// [`scroll_end`] 弹出裁剪并画滚动条。
pub fn scroll_begin(
    ctx: &mut UiCtx,
    rect: Rect,
    state: &mut ScrollState,
    content_height: f32,
) -> ScrollFrame {
    // 行高给 1 像素：first / end 退化成像素区间，调用方不依赖行号。
    let frame = state.update(ctx, WidgetId::new(0), rect, content_height, 1.0);
    ctx.clip_push(rect);
    frame
}

/// 变高内容的滚动视图（结束）：弹出裁剪并画滚动条。
pub fn scroll_end(ctx: &mut UiCtx, rect: Rect, frame: ScrollFrame, content_height: f32) {
    ctx.clip_pop();
    draw_scrollbar(ctx, rect, frame.offset, content_height);
}

/// 画滚动条滑块：内容不足一屏时不画。
fn draw_scrollbar(ctx: &mut UiCtx, rect: Rect, offset: f32, content_height: f32) {
    let tokens = *ctx.tokens;
    if content_height - rect.h <= 0.5 {
        return;
    }
    let track = Rect::new(
        rect.right() - tokens.space.s1,
        rect.y,
        tokens.space.s1,
        rect.h,
    );
    let ratio = (rect.h / content_height).clamp(0.06, 1.0);
    let thumb_h = (track.h * ratio).max(tokens.space.s5);
    let travel = (track.h - thumb_h).max(0.0);
    let max_offset = (content_height - rect.h).max(1.0);
    let thumb = Rect::new(
        track.x,
        track.y + travel * (offset / max_offset).clamp(0.0, 1.0),
        track.w,
        thumb_h,
    );
    ctx.fill(thumb, tokens.radius.full, tokens.scrollbar_thumb);
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use crate::components::Pointer;

    fn wheel(over: bool) -> Pointer {
        Pointer {
            x: if over { 50.0 } else { 500.0 },
            y: 50.0,
            down: false,
            pressed: false,
            released: false,
            wheel: 1.0,
        }
    }

    #[test]
    fn wheel_scrolls_only_inside_the_view() {
        let mut harness = Harness::new();
        let mut state = ScrollState::default();
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            let frame = state.update(&mut ctx, WidgetId::new(1), rect, 1_000.0, 20.0);
            assert!(frame.scrollable);
            assert_eq!(frame.first, 0);
            assert_eq!(frame.end, 5);
            assert!(!frame.at_bottom);
        }
        harness.finish(Pointer::idle());
        {
            let mut ctx = harness.ctx(wheel(false));
            state.update(&mut ctx, WidgetId::new(1), rect, 1_000.0, 20.0);
        }
        assert_eq!(state.offset, 0.0, "指针在视图外时滚轮不生效");
        {
            let mut ctx = harness.ctx(wheel(true));
            state.update(&mut ctx, WidgetId::new(1), rect, 1_000.0, 20.0);
        }
        assert!(state.offset > 0.0, "指针在视图内时滚轮应推动内容");
    }

    #[test]
    fn inertia_glides_then_rests() {
        let mut harness = Harness::new();
        let mut state = ScrollState::default();
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        {
            let mut ctx = harness.ctx(wheel(true));
            state.update(&mut ctx, WidgetId::new(1), rect, 1_000.0, 20.0);
        }
        let after_wheel = state.offset;
        for _ in 0..10 {
            {
                let mut ctx = harness.ctx(Pointer::idle());
                state.update(&mut ctx, WidgetId::new(1), rect, 1_000.0, 20.0);
            }
            harness.finish(Pointer::idle());
        }
        assert!(state.offset > after_wheel, "松手后应继续滑行");
        for _ in 0..600 {
            {
                let mut ctx = harness.ctx(Pointer::idle());
                state.update(&mut ctx, WidgetId::new(1), rect, 1_000.0, 20.0);
            }
            harness.finish(Pointer::idle());
        }
        assert_eq!(state.velocity, 0.0, "最终应停下");
    }

    #[test]
    fn short_content_is_not_scrollable() {
        let mut harness = Harness::new();
        let mut state = ScrollState::default();
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        let mut ctx = harness.ctx(wheel(true));
        let frame = state.update(&mut ctx, WidgetId::new(1), rect, 60.0, 20.0);
        assert!(!frame.scrollable);
        assert!(!frame.at_bottom);
        assert_eq!(state.offset, 0.0);
        assert_eq!(frame.end, 3);
    }

    #[test]
    fn offset_is_clamped_and_reports_bottom() {
        let mut harness = Harness::new();
        let mut state = ScrollState::default();
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        state.scroll_to(10_000.0);
        let mut ctx = harness.ctx(Pointer::idle());
        let frame = state.update(&mut ctx, WidgetId::new(1), rect, 200.0, 20.0);
        assert_eq!(frame.offset, 100.0);
        assert!(frame.at_bottom);
        assert_eq!(frame.first, 5);
    }

    #[test]
    fn scroll_view_pushes_and_pops_clip() {
        let mut harness = Harness::new();
        let mut state = ScrollState::default();
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        {
            let mut ctx = harness.ctx(Pointer::idle());
            let color = ctx.tokens.surface_2;
            let mut drawn = 0usize;
            scroll_view(&mut ctx, WidgetId::new(1), rect, &mut state, 100, 20.0, |ctx, frame| {
                for index in frame.first..frame.end {
                    ctx.fill(frame.row(index, 20.0), 0.0, color);
                    drawn += 1;
                }
                assert_eq!(drawn, frame.end - frame.first);
            });
        }
        let clips = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::Clip(_)))
            .count();
        let pops = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::PopClip))
            .count();
        assert_eq!(clips, 1);
        assert_eq!(pops, 1, "裁剪必须成对弹出");
        let rects = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::Rect(_)))
            .count();
        assert!(rects <= 8, "只应画可视行与滚动条，实际 {rects}");
    }
}
