//! 覆盖层锚点：九宫格吸附 + 相对偏移 + 视口内夹紧。
//!
//! 除主界面外的所有覆盖层都可拖动：拖动期间自由定位，松手后按最近边吸附成
//! 「锚点 + 偏移」。视口尺寸变化（分辨率、全屏切换）时由 `resolve` 重新推导位置，
//! 因此不需要为每个分辨率单独存布局。

use crate::Rect;
use serde_json::{json, Value};

/// 水平锚点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Horizontal {
    Left,
    Center,
    Right,
}

/// 垂直锚点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vertical {
    Top,
    Middle,
    Bottom,
}

/// 覆盖层位置：锚点决定基准边，偏移相对基准边。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub horizontal: Horizontal,
    pub vertical: Vertical,
    pub offset_x: f32,
    pub offset_y: f32,
}

impl Anchor {
    pub const fn new(horizontal: Horizontal, vertical: Vertical) -> Self {
        Self {
            horizontal,
            vertical,
            offset_x: 0.0,
            offset_y: 0.0,
        }
    }

    pub const CENTER: Self = Self::new(Horizontal::Center, Vertical::Middle);
    pub const TOP_LEFT: Self = Self::new(Horizontal::Left, Vertical::Top);
    pub const TOP_RIGHT: Self = Self::new(Horizontal::Right, Vertical::Top);
    pub const BOTTOM_LEFT: Self = Self::new(Horizontal::Left, Vertical::Bottom);
    pub const BOTTOM_RIGHT: Self = Self::new(Horizontal::Right, Vertical::Bottom);

    pub const fn with_offset(mut self, x: f32, y: f32) -> Self {
        self.offset_x = x;
        self.offset_y = y;
        self
    }

    /// 由视口与覆盖层尺寸推导矩形，并夹紧在视口内（留 `margin`）。
    pub fn resolve(&self, viewport: Rect, size: (f32, f32), margin: f32) -> Rect {
        let x = base_x(self.horizontal, viewport, size.0, margin) + self.offset_x;
        let y = base_y(self.vertical, viewport, size.1, margin) + self.offset_y;
        clamp_rect(viewport, size, margin, x, y)
    }

    /// 松手后按最近边吸附：返回能复现当前位置的锚点。
    pub fn snap(rect: Rect, viewport: Rect, margin: f32) -> Self {
        let (width, height) = (rect.width(), rect.height());
        let candidates = [
            (Horizontal::Left, base_x(Horizontal::Left, viewport, width, margin)),
            (
                Horizontal::Center,
                base_x(Horizontal::Center, viewport, width, margin),
            ),
            (
                Horizontal::Right,
                base_x(Horizontal::Right, viewport, width, margin),
            ),
        ];
        let (horizontal, base) = nearest(candidates, rect.x);
        let candidates = [
            (Vertical::Top, base_y(Vertical::Top, viewport, height, margin)),
            (
                Vertical::Middle,
                base_y(Vertical::Middle, viewport, height, margin),
            ),
            (
                Vertical::Bottom,
                base_y(Vertical::Bottom, viewport, height, margin),
            ),
        ];
        let (vertical, base_y_value) = nearest(candidates, rect.y);
        Self {
            horizontal,
            vertical,
            offset_x: rect.x - base,
            offset_y: rect.y - base_y_value,
        }
    }

    /// 持久化：键名固定，缺字段时由 [`Anchor::from_json`] 回退。
    pub fn to_json(self) -> Value {
        json!({
            "horizontal": horizontal_key(self.horizontal),
            "vertical": vertical_key(self.vertical),
            "offsetX": self.offset_x,
            "offsetY": self.offset_y,
        })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let horizontal = match object.get("horizontal")?.as_str()? {
            "left" => Horizontal::Left,
            "center" => Horizontal::Center,
            "right" => Horizontal::Right,
            _ => return None,
        };
        let vertical = match object.get("vertical")?.as_str()? {
            "top" => Vertical::Top,
            "middle" => Vertical::Middle,
            "bottom" => Vertical::Bottom,
            _ => return None,
        };
        Some(Self {
            horizontal,
            vertical,
            offset_x: object.get("offsetX").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            offset_y: object.get("offsetY").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        })
    }
}

/// 拖动状态机：一次按下 → 移动 → 松手，松手时吸附。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragState {
    pub active: bool,
    grab_x: f32,
    grab_y: f32,
}

impl Default for DragState {
    fn default() -> Self {
        Self {
            active: false,
            grab_x: 0.0,
            grab_y: 0.0,
        }
    }
}

impl DragState {
    /// 按下时记录指针与矩形左上角的偏移，避免覆盖层在按下瞬间跳到指针中心。
    pub fn begin(&mut self, rect: Rect, pointer: (f32, f32)) {
        self.active = true;
        self.grab_x = pointer.0 - rect.x;
        self.grab_y = pointer.1 - rect.y;
    }

    /// 拖动中：返回跟随指针、且夹紧在视口内的矩形。
    pub fn drag(&self, viewport: Rect, size: (f32, f32), margin: f32, pointer: (f32, f32)) -> Rect {
        clamp_rect(viewport, size, margin, pointer.0 - self.grab_x, pointer.1 - self.grab_y)
    }

    /// 松手：结束拖动并返回吸附后的锚点。
    pub fn end(&mut self, rect: Rect, viewport: Rect, margin: f32) -> Anchor {
        self.active = false;
        Anchor::snap(rect, viewport, margin)
    }

    pub fn cancel(&mut self) {
        self.active = false;
    }
}

fn base_x(horizontal: Horizontal, viewport: Rect, width: f32, margin: f32) -> f32 {
    match horizontal {
        Horizontal::Left => viewport.x + margin,
        Horizontal::Center => viewport.x + (viewport.width() - width) * 0.5,
        Horizontal::Right => viewport.x + viewport.width() - margin - width,
    }
}

fn base_y(vertical: Vertical, viewport: Rect, height: f32, margin: f32) -> f32 {
    match vertical {
        Vertical::Top => viewport.y + margin,
        Vertical::Middle => viewport.y + (viewport.height() - height) * 0.5,
        Vertical::Bottom => viewport.y + viewport.height() - margin - height,
    }
}

fn clamp_rect(viewport: Rect, size: (f32, f32), margin: f32, x: f32, y: f32) -> Rect {
    let min_x = viewport.x + margin;
    let min_y = viewport.y + margin;
    let max_x = viewport.x + viewport.width() - margin - size.0;
    let max_y = viewport.y + viewport.height() - margin - size.1;
    // 覆盖层比视口大时以左上对齐，避免夹紧区间反转。
    let x = if max_x < min_x { min_x } else { x.clamp(min_x, max_x) };
    let y = if max_y < min_y { min_y } else { y.clamp(min_y, max_y) };
    Rect::new(x, y, size.0, size.1)
}

fn nearest<T: Copy>(candidates: [(T, f32); 3], value: f32) -> (T, f32) {
    let mut best = candidates[0];
    for candidate in candidates.into_iter().skip(1) {
        if (candidate.1 - value).abs() < (best.1 - value).abs() {
            best = candidate;
        }
    }
    best
}

fn horizontal_key(horizontal: Horizontal) -> &'static str {
    match horizontal {
        Horizontal::Left => "left",
        Horizontal::Center => "center",
        Horizontal::Right => "right",
    }
}

fn vertical_key(vertical: Vertical) -> &'static str {
    match vertical {
        Vertical::Top => "top",
        Vertical::Middle => "middle",
        Vertical::Bottom => "bottom",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);

    #[test]
    fn anchors_place_all_nine_cells() {
        let size = (300.0, 200.0);
        let margin = 24.0;
        let center = Anchor::CENTER.resolve(VIEWPORT, size, margin);
        assert_eq!(center.x, (1920.0 - 300.0) / 2.0);
        assert_eq!(center.y, (1080.0 - 200.0) / 2.0);

        let top_left = Anchor::TOP_LEFT.resolve(VIEWPORT, size, margin);
        assert_eq!((top_left.x, top_left.y), (margin, margin));

        let bottom_right = Anchor::BOTTOM_RIGHT.resolve(VIEWPORT, size, margin);
        assert_eq!(
            (bottom_right.x, bottom_right.y),
            (1920.0 - margin - 300.0, 1080.0 - margin - 200.0)
        );
    }

    #[test]
    fn offsets_are_clamped_into_the_viewport() {
        let size = (300.0, 200.0);
        let margin = 24.0;
        let pushed_out = Anchor::TOP_LEFT.with_offset(-500.0, -500.0).resolve(VIEWPORT, size, margin);
        assert_eq!((pushed_out.x, pushed_out.y), (margin, margin));
        let pushed_far = Anchor::BOTTOM_RIGHT.with_offset(500.0, 500.0).resolve(VIEWPORT, size, margin);
        assert_eq!(
            (pushed_far.x, pushed_far.y),
            (1920.0 - margin - 300.0, 1080.0 - margin - 200.0)
        );
    }

    #[test]
    fn snap_roundtrips_through_resolve() {
        let size = (320.0, 240.0);
        let margin = 24.0;
        for (x, y) in [
            (40.0, 60.0),
            (900.0, 500.0),
            (1500.0, 760.0),
            (60.0, 800.0),
            (1500.0, 40.0),
        ] {
            let rect = Rect::new(x, y, size.0, size.1);
            let anchor = Anchor::snap(rect, VIEWPORT, margin);
            let resolved = anchor.resolve(VIEWPORT, size, margin);
            assert!(
                (resolved.x - rect.x).abs() < 0.01 && (resolved.y - rect.y).abs() < 0.01,
                "吸附后应复现原位置: {rect:?} -> {anchor:?} -> {resolved:?}"
            );
        }
    }

    #[test]
    fn snap_picks_the_nearest_edge() {
        let size = (200.0, 100.0);
        let margin = 16.0;
        let left = Anchor::snap(Rect::new(30.0, 40.0, size.0, size.1), VIEWPORT, margin);
        assert_eq!(left.horizontal, Horizontal::Left);
        assert_eq!(left.vertical, Vertical::Top);
        let right = Anchor::snap(Rect::new(1700.0, 980.0, size.0, size.1), VIEWPORT, margin);
        assert_eq!(right.horizontal, Horizontal::Right);
        assert_eq!(right.vertical, Vertical::Bottom);
        let middle = Anchor::snap(Rect::new(860.0, 490.0, size.0, size.1), VIEWPORT, margin);
        assert_eq!(middle.horizontal, Horizontal::Center);
        assert_eq!(middle.vertical, Vertical::Middle);
    }

    #[test]
    fn anchor_survives_viewport_resize() {
        let size = (300.0, 200.0);
        let margin = 24.0;
        let anchor = Anchor::BOTTOM_RIGHT.with_offset(-40.0, -20.0);
        let large = anchor.resolve(Rect::new(0.0, 0.0, 1920.0, 1080.0), size, margin);
        let small = anchor.resolve(Rect::new(0.0, 0.0, 1280.0, 720.0), size, margin);
        assert_eq!(large.x - 1920.0, small.x - 1280.0);
        assert_eq!(large.y - 1080.0, small.y - 720.0);
    }

    #[test]
    fn drag_follows_pointer_without_jumping() {
        let size = (300.0, 200.0);
        let margin = 24.0;
        let mut drag = DragState::default();
        let start = Rect::new(400.0, 300.0, size.0, size.1);
        drag.begin(start, (450.0, 340.0));
        assert!(drag.active);
        let moved = drag.drag(VIEWPORT, size, margin, (550.0, 440.0));
        assert_eq!((moved.x, moved.y), (500.0, 400.0));
        let clamped = drag.drag(VIEWPORT, size, margin, (-100.0, -100.0));
        assert_eq!((clamped.x, clamped.y), (margin, margin));
        let anchor = drag.end(moved, VIEWPORT, margin);
        assert!(!drag.active);
        assert_eq!(anchor.horizontal, Horizontal::Center);
    }

    #[test]
    fn json_roundtrip_and_rejection() {
        let anchor = Anchor::new(Horizontal::Right, Vertical::Bottom).with_offset(-12.5, 8.0);
        let json = anchor.to_json();
        assert_eq!(Anchor::from_json(&json), Some(anchor));
        assert_eq!(Anchor::from_json(&json!({ "horizontal": "left", "vertical": "top" })), Some(Anchor::TOP_LEFT));
        assert_eq!(Anchor::from_json(&json!({ "horizontal": "up" })), None);
        assert_eq!(Anchor::from_json(&json!({})), None);
    }

    #[test]
    fn oversized_overlay_aligns_to_top_left() {
        let rect = Anchor::CENTER.resolve(VIEWPORT, (4000.0, 3000.0), 24.0);
        assert_eq!((rect.x, rect.y), (24.0, 24.0));
    }
}
