//! 控件：圆形优先。按钮、开关、滑块、分段控件全部是胶囊 / 圆形。

use super::{UiCtx, WidgetId};
use crate::anim::{motion, SpringPreset};
use crate::icons::Icon;
use crate::{Color, Rect};

/// 按钮层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// 强调色填充，主操作。
    Primary,
    /// 次级填充。
    Secondary,
    /// 无填充，只有文字与悬停层。
    Ghost,
}

/// 胶囊按钮：返回本帧是否被点击。
pub fn button(ctx: &mut UiCtx, id: WidgetId, rect: Rect, label: &str, kind: ButtonKind) -> bool {
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(id, rect);
    let scale = ctx.anim.appear(
        id.anim(1),
        1.0,
        if interaction.pressed { motion::PRESS_SCALE } else { 1.0 },
        SpringPreset::STIFF,
    );
    let rect = scale_around_center(rect, scale);
    let (fill, text_color) = match kind {
        ButtonKind::Primary => (tokens.accent, tokens.accent_foreground),
        ButtonKind::Secondary => (tokens.surface_2, tokens.text),
        ButtonKind::Ghost => (Color::TRANSPARENT, tokens.text_secondary),
    };
    ctx.fill(rect, tokens.radius.full, fill);
    if interaction.hovered {
        ctx.fill(rect, tokens.radius.full, tokens.hover);
    }
    ctx.text_centered(label, rect, tokens.font.md, text_color);
    interaction.clicked
}

/// 圆形图标按钮：返回本帧是否被点击。
///
/// `active` 为真时按强调色填充（开关型按钮的「已开启」状态）。
pub fn icon_button(
    ctx: &mut UiCtx,
    id: WidgetId,
    rect: Rect,
    icon: Icon,
    kind: ButtonKind,
    active: bool,
) -> bool {
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(id, rect);
    let scale = ctx.anim.appear(
        id.anim(1),
        1.0,
        if interaction.pressed { motion::PRESS_SCALE } else { 1.0 },
        SpringPreset::STIFF,
    );
    let rect = scale_around_center(rect, scale);
    let diameter = rect.w.min(rect.h);
    let circle = Rect::new(
        rect.x + (rect.w - diameter) * 0.5,
        rect.y + (rect.h - diameter) * 0.5,
        diameter,
        diameter,
    );
    let (fill, color) = if active {
        (tokens.accent, tokens.accent_foreground)
    } else {
        match kind {
            ButtonKind::Primary => (tokens.accent, tokens.accent_foreground),
            ButtonKind::Secondary => (tokens.surface_2, tokens.text),
            ButtonKind::Ghost => (Color::TRANSPARENT, tokens.text_secondary),
        }
    };
    ctx.fill(circle, tokens.radius.full, fill);
    if interaction.hovered {
        ctx.fill(circle, tokens.radius.full, tokens.hover);
    }
    ctx.icon(icon, circle.inset(diameter * 0.26), color);
    interaction.clicked
}

/// 开关：胶囊轨道 + 圆形滑块，点击切换。
pub fn switch(ctx: &mut UiCtx, id: WidgetId, rect: Rect, value: &mut bool) {
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(id, rect);
    if interaction.clicked {
        *value = !*value;
    }
    let target = if *value { 1.0 } else { 0.0 };
    let t = ctx
        .anim
        .appear(id.anim(1), target, target, SpringPreset::BOUNCY)
        .clamp(-0.15, 1.15);
    ctx.fill(rect, tokens.radius.full, tokens.segment_track);
    ctx.fill(rect, tokens.radius.full, tokens.accent.with_alpha(t.clamp(0.0, 1.0)));
    let inset = tokens.space.s1 * 0.5;
    let diameter = (rect.h - inset * 2.0).max(0.0);
    let travel = rect.w - diameter - inset * 2.0;
    let thumb = Rect::new(
        rect.x + inset + travel * t,
        rect.y + inset,
        diameter,
        diameter,
    );
    ctx.fill(thumb, tokens.radius.full, tokens.segment_thumb);
    ctx.stroke(thumb, tokens.radius.full, 1.0, tokens.segment_thumb_ring);
}

/// 滑块：胶囊轨道 + 圆形滑块，按住拖动。返回本帧是否在拖动。
pub fn slider(ctx: &mut UiCtx, id: WidgetId, rect: Rect, value: &mut f32, min: f32, max: f32) -> bool {
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(id, rect);
    let dragging = interaction.pressed
        || (ctx.pointer.down && ctx.input.press_target() == Some(id));
    if dragging {
        let span = (max - min).max(f32::EPSILON);
        let ratio = ((ctx.pointer.x - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0);
        *value = min + span * ratio;
    }
    let ratio = if max > min {
        ((*value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let track_height = (rect.h * 0.25).max(4.0);
    let track = Rect::new(
        rect.x,
        rect.y + (rect.h - track_height) * 0.5,
        rect.w,
        track_height,
    );
    ctx.fill(track, tokens.radius.full, tokens.segment_track);
    ctx.fill(
        Rect::new(track.x, track.y, track.w * ratio, track.h),
        tokens.radius.full,
        tokens.accent,
    );
    let diameter = rect.h.min(20.0).max(track_height + 6.0);
    let thumb = Rect::new(
        rect.x + rect.w * ratio - diameter * 0.5,
        rect.y + (rect.h - diameter) * 0.5,
        diameter,
        diameter,
    );
    ctx.fill(thumb, tokens.radius.full, tokens.segment_thumb);
    ctx.stroke(thumb, tokens.radius.full, 1.0, tokens.accent);
    dragging
}

/// 分段控件：胶囊容器 + 滑动选中块。返回本帧选中的索引变化。
pub fn segmented(
    ctx: &mut UiCtx,
    id: WidgetId,
    rect: Rect,
    labels: &[&str],
    selected: &mut usize,
) -> bool {
    if labels.is_empty() {
        return false;
    }
    let tokens = *ctx.tokens;
    let interaction = ctx.interact(id, rect);
    let count = labels.len();
    let segment_width = rect.w / count as f32;
    let mut changed = false;
    if interaction.clicked {
        let index = (((ctx.pointer.x - rect.x) / segment_width) as usize).min(count - 1);
        if index != *selected {
            *selected = index;
            changed = true;
        }
    }
    ctx.fill(rect, tokens.radius.full, tokens.segment_track);
    let target = *selected as f32;
    let t = ctx.anim.appear(id.anim(1), target, target, SpringPreset::SNAPPY);
    let inset = tokens.space.s1 * 0.5;
    let thumb = Rect::new(
        rect.x + inset + (segment_width - inset * 2.0) * t,
        rect.y + inset,
        segment_width - inset * 2.0,
        rect.h - inset * 2.0,
    );
    ctx.fill(thumb, tokens.radius.full, tokens.segment_thumb);
    for (index, label) in labels.iter().enumerate() {
        let cell = Rect::new(
            rect.x + segment_width * index as f32,
            rect.y,
            segment_width,
            rect.h,
        );
        let color = if index == *selected {
            tokens.text
        } else {
            tokens.text_secondary
        };
        ctx.text_centered(label, cell, tokens.font.sm, color);
    }
    changed
}

/// 竖排标签页：图标 + 文本，选中项是一枚强调色胶囊，选中块在标签之间滑动。
/// 返回选中项是否变化。
pub fn tab_rail(
    ctx: &mut UiCtx,
    id: WidgetId,
    rect: Rect,
    items: &[(Icon, &str)],
    selected: &mut usize,
) -> bool {
    if items.is_empty() {
        return false;
    }
    let tokens = *ctx.tokens;
    let item_height = tokens.control.h;
    let step = item_height + tokens.space.s2;
    let mut changed = false;
    for index in 0..items.len() {
        let item = Rect::new(rect.x, rect.y + step * index as f32, rect.w, item_height);
        let interaction = ctx.interact(id.child(index as u64), item);
        if interaction.clicked && *selected != index {
            *selected = index;
            changed = true;
        }
        if interaction.hovered && *selected != index {
            ctx.fill(item, tokens.radius.full, tokens.hover);
        }
    }
    let target = *selected as f32;
    let t = ctx.anim.appear(id.anim(1), target, target, SpringPreset::SNAPPY);
    let pill = Rect::new(rect.x, rect.y + step * t, rect.w, item_height);
    ctx.fill(pill, tokens.radius.full, tokens.accent);
    let icon_size = tokens.font.lg;
    for (index, (icon, label)) in items.iter().enumerate() {
        let top = rect.y + step * index as f32;
        let color = if index == *selected {
            tokens.accent_foreground
        } else {
            tokens.text_secondary
        };
        let icon_rect = Rect::new(
            rect.x + tokens.space.s3,
            top + (item_height - icon_size) * 0.5,
            icon_size,
            icon_size,
        );
        ctx.icon(*icon, icon_rect, color);
        let text_rect = Rect::new(
            icon_rect.right() + tokens.space.s2,
            top,
            (rect.right() - icon_rect.right() - tokens.space.s2 - tokens.space.s3).max(0.0),
            item_height,
        );
        ctx.text_left(label, text_rect, tokens.font.md, color, Some(text_rect.w));
    }
    changed
}

fn scale_around_center(rect: Rect, scale: f32) -> Rect {
    let (cx, cy) = rect.center();
    let (w, h) = (rect.w * scale, rect.h * scale);
    Rect::new(cx - w * 0.5, cy - h * 0.5, w, h)
}

#[cfg(test)]
mod tests {
    use super::super::testing::Harness;
    use super::*;
    use crate::components::Pointer;

    fn click(harness: &mut Harness, rect: Rect) -> bool {
        let inside = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        let mut clicked = false;
        {
            let mut ctx = harness.ctx(Pointer {
                x: inside.0,
                y: inside.1,
                down: true,
                pressed: true,
                released: false,
                wheel: 0.0,
            });
            clicked = button(&mut ctx, WidgetId::new(1), rect, "播放", ButtonKind::Primary);
        }
        harness.finish(Pointer {
            x: inside.0,
            y: inside.1,
            down: true,
            pressed: true,
            released: false,
            wheel: 0.0,
        });
        {
            let mut ctx = harness.ctx(Pointer {
                x: inside.0,
                y: inside.1,
                down: false,
                pressed: false,
                released: true,
                wheel: 0.0,
            });
            clicked = button(&mut ctx, WidgetId::new(1), rect, "播放", ButtonKind::Primary);
        }
        harness.finish(Pointer {
            x: inside.0,
            y: inside.1,
            down: false,
            pressed: false,
            released: true,
            wheel: 0.0,
        });
        clicked
    }

    #[test]
    fn button_click_fires_on_release_inside() {
        let mut harness = Harness::new();
        let rect = Rect::new(10.0, 10.0, 120.0, 34.0);
        assert!(click(&mut harness, rect));
        assert!(!harness.list.is_empty());
    }

    #[test]
    fn switch_toggles_on_click() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 48.0, 28.0);
        let mut value = false;
        let inside = (rect.x + 4.0, rect.y + 4.0);
        {
            let mut ctx = harness.ctx(Pointer {
                x: inside.0,
                y: inside.1,
                down: true,
                pressed: true,
                released: false,
                wheel: 0.0,
            });
            switch(&mut ctx, WidgetId::new(2), rect, &mut value);
        }
        harness.finish(Pointer {
            x: inside.0,
            y: inside.1,
            down: true,
            pressed: true,
            released: false,
            wheel: 0.0,
        });
        {
            let mut ctx = harness.ctx(Pointer {
                x: inside.0,
                y: inside.1,
                down: false,
                pressed: false,
                released: true,
                wheel: 0.0,
            });
            switch(&mut ctx, WidgetId::new(2), rect, &mut value);
        }
        harness.finish(Pointer::idle());
        assert!(value);
    }

    #[test]
    fn slider_follows_pointer_while_dragging() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 200.0, 20.0);
        let mut value = 0.0;
        {
            let mut ctx = harness.ctx(Pointer {
                x: 150.0,
                y: 10.0,
                down: true,
                pressed: true,
                released: false,
                wheel: 0.0,
            });
            assert!(slider(&mut ctx, WidgetId::new(3), rect, &mut value, 0.0, 100.0));
        }
        harness.finish(Pointer {
            x: 150.0,
            y: 10.0,
            down: true,
            pressed: true,
            released: false,
            wheel: 0.0,
        });
        assert!((value - 75.0).abs() < 0.5, "value = {value}");
    }

    #[test]
    fn segmented_selects_the_clicked_cell() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 300.0, 32.0);
        let mut selected = 0usize;
        {
            let mut ctx = harness.ctx(Pointer {
                x: 250.0,
                y: 16.0,
                down: true,
                pressed: true,
                released: false,
                wheel: 0.0,
            });
            segmented(&mut ctx, WidgetId::new(4), rect, &["顺序", "循环", "随机"], &mut selected);
        }
        harness.finish(Pointer {
            x: 250.0,
            y: 16.0,
            down: true,
            pressed: true,
            released: false,
            wheel: 0.0,
        });
        {
            let mut ctx = harness.ctx(Pointer {
                x: 250.0,
                y: 16.0,
                down: false,
                pressed: false,
                released: true,
                wheel: 0.0,
            });
            assert!(segmented(
                &mut ctx,
                WidgetId::new(4),
                rect,
                &["顺序", "循环", "随机"],
                &mut selected
            ));
        }
        harness.finish(Pointer::idle());
        assert_eq!(selected, 2);
    }

    #[test]
    fn press_scale_animates_towards_press_target() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 100.0, 34.0);
        {
            let mut ctx = harness.ctx(Pointer {
                x: 50.0,
                y: 17.0,
                down: true,
                pressed: true,
                released: false,
                wheel: 0.0,
            });
            button(&mut ctx, WidgetId::new(9), rect, "x", ButtonKind::Secondary);
        }
        harness.finish(Pointer {
            x: 50.0,
            y: 17.0,
            down: true,
            pressed: true,
            released: false,
            wheel: 0.0,
        });
        for _ in 0..30 {
            let mut ctx = harness.ctx(Pointer {
                x: 50.0,
                y: 17.0,
                down: true,
                pressed: false,
                released: false,
                wheel: 0.0,
            });
            button(&mut ctx, WidgetId::new(9), rect, "x", ButtonKind::Secondary);
            harness.finish(Pointer {
                x: 50.0,
                y: 17.0,
                down: true,
                pressed: false,
                released: false,
                wheel: 0.0,
            });
        }
        let scale = harness.anim.value(WidgetId::new(9).anim(1)).unwrap();
        assert!(scale < 1.0, "按压应缩放，实际 {scale}");
    }

    #[test]
    fn tab_rail_selects_the_clicked_item() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 160.0, 160.0);
        let items = [
            (Icon::Disc3, "播放"),
            (Icon::ListMusic, "歌单"),
            (Icon::Settings, "设置"),
            (Icon::Move, "调整位置"),
        ];
        let mut selected = 0usize;
        let step = harness.tokens.control.h + harness.tokens.space.s2;
        let inside = (rect.x + 20.0, rect.y + step * 2.0 + 10.0);
        {
            let mut ctx = harness.ctx(Pointer {
                x: inside.0,
                y: inside.1,
                down: true,
                pressed: true,
                released: false,
                wheel: 0.0,
            });
            assert!(!tab_rail(&mut ctx, WidgetId::new(5), rect, &items, &mut selected));
        }
        harness.finish(Pointer {
            x: inside.0,
            y: inside.1,
            down: true,
            pressed: true,
            released: false,
            wheel: 0.0,
        });
        {
            let mut ctx = harness.ctx(Pointer {
                x: inside.0,
                y: inside.1,
                down: false,
                pressed: false,
                released: true,
                wheel: 0.0,
            });
            assert!(tab_rail(&mut ctx, WidgetId::new(5), rect, &items, &mut selected));
        }
        harness.finish(Pointer::idle());
        assert_eq!(selected, 2);
        assert_eq!(harness.input.regions().len(), items.len(), "每个标签都应登记命中区域");
    }

    #[test]
    fn tab_rail_ignores_empty_labels() {
        let mut harness = Harness::new();
        let mut selected = 0usize;
        {
            let mut ctx = harness.ctx(Pointer::idle());
            assert!(!tab_rail(
                &mut ctx,
                WidgetId::new(6),
                Rect::new(0.0, 0.0, 100.0, 100.0),
                &[],
                &mut selected
            ));
        }
        assert!(harness.list.is_empty());
    }

    #[test]
    fn icon_button_draws_a_glyph_and_reports_clicks() {
        let mut harness = Harness::new();
        let rect = Rect::new(0.0, 0.0, 36.0, 36.0);
        let inside = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        {
            let mut ctx = harness.ctx(Pointer {
                x: inside.0,
                y: inside.1,
                down: true,
                pressed: true,
                released: false,
                wheel: 0.0,
            });
            assert!(!icon_button(
                &mut ctx,
                WidgetId::new(7),
                rect,
                Icon::Play,
                ButtonKind::Primary,
                false
            ));
        }
        harness.finish(Pointer {
            x: inside.0,
            y: inside.1,
            down: true,
            pressed: true,
            released: false,
            wheel: 0.0,
        });
        {
            let mut ctx = harness.ctx(Pointer {
                x: inside.0,
                y: inside.1,
                down: false,
                pressed: false,
                released: true,
                wheel: 0.0,
            });
            assert!(icon_button(
                &mut ctx,
                WidgetId::new(7),
                rect,
                Icon::Play,
                ButtonKind::Primary,
                false
            ));
        }
        harness.finish(Pointer::idle());
        let texts = harness
            .list
            .primitives()
            .iter()
            .filter(|primitive| matches!(primitive, crate::Primitive::Text(_)))
            .count();
        assert!(texts > 0, "图标应走文本批次");
    }
}
