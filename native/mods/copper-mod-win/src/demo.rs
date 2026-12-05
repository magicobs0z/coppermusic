//! 液态玻璃技术验证场景：主播放卡、灵动岛、玻璃按钮、滑入提示条。
//!
//! 所有动效使用欠阻尼弹簧积分，带轻微过冲；界面本身由 DrawList 描述，
//! 模糊/折射/色散由 D3D11 玻璃管线完成。

use copper_mod_render::{Color, DrawList, PaintBlur, PaintImage, PaintRect, Rect};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const STIFFNESS: f32 = 220.0;
const DAMPING: f32 = 18.0;

#[derive(Clone, Copy)]
struct Spring {
    value: f32,
    velocity: f32,
}

impl Spring {
    const fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    fn step(&mut self, target: f32, dt: f32, stiffness: f32, damping: f32) {
        let acceleration = (target - self.value) * stiffness - self.velocity * damping;
        self.velocity += acceleration * dt;
        self.value += self.velocity * dt;
    }

    fn advance(&mut self, target: f32, dt: f32) {
        // 固定小步长，避免窗口卡顿后的宽 dt 让弹簧发散。
        let steps = (dt / (1.0 / 240.0)).ceil().clamp(1.0, 12.0) as u32;
        let step = dt / steps as f32;
        for _ in 0..steps {
            self.step(target, step, STIFFNESS, DAMPING);
        }
    }
}

struct Demo {
    started: Instant,
    last: Instant,
    island_y: Spring,
    card_scale: Spring,
    toast_x: Spring,
    knob: Spring,
    equalizer: [Spring; 4],
    chips: [Spring; 2],
    pulse: Spring,
}

impl Demo {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last: now,
            island_y: Spring::new(-84.0),
            card_scale: Spring::new(0.88),
            toast_x: Spring::new(72.0),
            knob: Spring::new(0.0),
            equalizer: [Spring::new(0.2); 4],
            chips: [Spring::new(0.84); 2],
            pulse: Spring::new(0.0),
        }
    }

    fn update(&mut self) -> f32 {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().clamp(0.0, 0.08);
        self.last = now;
        let t = (now - self.started).as_secs_f32();

        let island_target = 26.0 + (t * 1.8).sin() * 6.0;
        let card_target = 1.0 + (t * 1.1).sin() * 0.014;
        let toast_target = if t % 7.0 < 5.2 { 0.0 } else { 76.0 };
        let knob_target = if ((t / 2.4) as i32) % 2 == 0 { 0.0 } else { 1.0 };
        let pulse_target = if t % 1.8 < 0.35 { 1.0 } else { 0.0 };

        self.island_y.advance(island_target, dt);
        self.card_scale.advance(card_target, dt);
        self.toast_x.advance(toast_target, dt);
        self.knob.advance(knob_target, dt);
        self.pulse.advance(pulse_target, dt);
        for (index, spring) in self.equalizer.iter_mut().enumerate() {
            let target = 0.28 + 0.72 * (0.5 + 0.5 * (t * 2.3 + index as f32 * 0.8).sin());
            spring.advance(target, dt);
        }
        for (index, spring) in self.chips.iter_mut().enumerate() {
            let target = if (t * 0.7 + index as f32 * 1.4).sin() > 0.15 {
                1.02
            } else {
                0.86
            };
            spring.advance(target, dt);
        }
        t
    }
}

/// 演示场景需要的播放状态子集；独立验证程序与游戏内模组共用同一套绘制代码。
#[derive(Clone, Copy, Default)]
pub struct DemoData {
    pub accent_rgb: u32,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub has_cover: bool,
}

static DEMO: OnceLock<Mutex<Demo>> = OnceLock::new();

pub fn build(data: DemoData, list: &mut DrawList, width: f32, height: f32) {
    let demo = DEMO.get_or_init(|| Mutex::new(Demo::new()));
    let mut demo = demo.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let time = demo.update();

    let accent = if data.accent_rgb == 0 {
        Color::rgba(255, 122, 107, 255)
    } else {
        Color::from(data.accent_rgb)
    };
    let accent_soft = Color(
        [
            (accent.0[0] * 0.55 + 0.18).min(1.0),
            (accent.0[1] * 0.55 + 0.10).min(1.0),
            (accent.0[2] * 0.55 + 0.10).min(1.0),
            0.9,
        ],
    );
    let white = |alpha: u8| Color::rgba(255, 255, 255, alpha);

    island(
        list,
        &demo,
        width,
        accent,
        accent_soft,
        white,
    );
    player_card(
        list,
        data,
        &demo,
        width,
        height,
        accent,
        accent_soft,
        white,
        time,
    );
    side_chips(list, &demo, width, height, accent, white);
    toast(list, &demo, width, accent, white);
}

fn glass(
    list: &mut DrawList,
    rect: Rect,
    radius: f32,
    frost: f32,
    refraction: f32,
    darken: f32,
    tint: Color,
    opacity: f32,
    highlight: f32,
) {
    list.push_blur(PaintBlur {
        rect,
        radius,
        frost,
        refraction,
        darken,
        tint,
        opacity,
        highlight,
    });
    let mut border = PaintRect::filled(rect, radius, Color::rgba(255, 255, 255, 26));
    border.border_width = 1.0;
    border.border_color = Color::rgba(255, 255, 255, 88);
    list.push_rect(border);
}

fn bar(list: &mut DrawList, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    list.push_rect(PaintRect::filled(
        Rect::new(x, y, w, h),
        radius,
        color,
    ));
}

fn circle(list: &mut DrawList, cx: f32, cy: f32, radius: f32, color: Color) {
    bar(
        list,
        cx - radius,
        cy - radius,
        radius * 2.0,
        radius * 2.0,
        radius,
        color,
    );
}

fn island(
    list: &mut DrawList,
    demo: &Demo,
    width: f32,
    accent: Color,
    accent_soft: Color,
    white: impl Fn(u8) -> Color,
) {
    let island_width = (width * 0.34).clamp(360.0, 520.0);
    let island_height = 66.0;
    let x = (width - island_width) * 0.5;
    let y = demo.island_y.value;
    glass(
        list,
        Rect::new(x, y, island_width, island_height),
        33.0,
        0.28,
        15.0,
        0.14,
        Color::rgba(16, 18, 26, 78),
        0.97,
        0.16,
    );

    let dot_x = x + 31.0;
    let dot_y = y + island_height * 0.5;
    let pulse = demo.pulse.value;
    circle(list, dot_x, dot_y, 10.0 + pulse * 5.0, Color(accent.0.map(|c| c * 0.35)));
    circle(list, dot_x, dot_y, 6.0, accent);
    circle(list, dot_x - 1.5, dot_y - 1.5, 2.0, white(150));

    let mut bar_x = x + 52.0;
    let baseline = y + island_height * 0.5 + 14.0;
    for spring in &demo.equalizer {
        let bar_height = 6.0 + spring.value * 22.0;
        bar(
            list,
            bar_x,
            baseline - bar_height,
            3.5,
            bar_height,
            1.75,
            if spring.value > 0.7 {
                accent
            } else {
                accent_soft
            },
        );
        bar_x += 9.0;
    }

    let text_x = bar_x + 12.0;
    bar(list, text_x, y + 20.0, 118.0, 8.0, 4.0, white(210));
    bar(list, text_x, y + 36.0, 78.0, 6.0, 3.0, white(96));

    let pill_x = x + island_width - 146.0;
    bar(
        list,
        pill_x,
        y + 20.0,
        46.0,
        26.0,
        13.0,
        white(28),
    );
    bar(
        list,
        pill_x + 24.0 * demo.knob.value + 3.0,
        y + 23.0,
        20.0,
        20.0,
        10.0,
        accent,
    );
    bar(
        list,
        pill_x + 58.0,
        y + 24.0,
        4.0,
        18.0,
        2.0,
        white(210),
    );
    bar(
        list,
        pill_x + 66.0,
        y + 24.0,
        4.0,
        18.0,
        2.0,
        white(210),
    );
}

#[allow(clippy::too_many_arguments)]
fn player_card(
    list: &mut DrawList,
    data: DemoData,
    demo: &Demo,
    width: f32,
    height: f32,
    accent: Color,
    accent_soft: Color,
    white: impl Fn(u8) -> Color,
    time: f32,
) {
    let margin = 40.0;
    let base_width = (width * 0.40).clamp(430.0, 570.0);
    let base_height = 184.0;
    let scale = demo.card_scale.value;
    let card_width = base_width * scale;
    let card_height = base_height * scale;
    let x = margin;
    let y = height - card_height - margin;

    glass(
        list,
        Rect::new(x, y, card_width, card_height),
        28.0,
        0.55,
        22.0,
        0.18,
        Color::rgba(18, 20, 28, 70),
        0.97,
        0.12,
    );

    let padding = 22.0 * scale;
    let cover_size = 122.0 * scale;
    let cover = Rect::new(x + padding, y + padding, cover_size, cover_size);
    if data.has_cover {
        list.push_image(PaintImage {
            rect: cover,
            uv: [0.0, 0.0, 1.0, 1.0],
            radius: 20.0 * scale,
            tint: Color::WHITE,
            opacity: 1.0,
            texture: 1,
        });
    } else {
        bar(
                list,
                cover.x,
                cover.y,
                cover.w,
                cover.h,
                20.0 * scale,
                accent,
            );
            bar(
                list,
                cover.x,
                cover.y + cover.h * 0.55,
                cover.w,
                cover.h * 0.45,
                16.0 * scale,
                Color(accent_soft.0),
            );
            circle(
                list,
                cover.x + cover.w * 0.5,
                cover.y + cover.h * 0.5,
                cover.w * 0.22,
                Color::rgba(255, 255, 255, 40),
            );
            circle(
                list,
                cover.x + cover.w * 0.5,
                cover.y + cover.h * 0.5,
                cover.w * 0.10,
                Color::rgba(255, 255, 255, 120),
            );
    }

    let text_x = cover.x + cover.w + 20.0 * scale;
    let text_width = x + card_width - padding - text_x;
    bar(
        list,
        text_x,
        y + 34.0 * scale,
        text_width * 0.66,
        10.0 * scale,
        5.0 * scale,
        white(224),
    );
    bar(
        list,
        text_x,
        y + 54.0 * scale,
        text_width * 0.44,
        7.0 * scale,
        3.5 * scale,
        white(104),
    );

    let progress_width = card_width - padding * 2.0;
    let progress_y = y + card_height - 46.0 * scale;
    let progress = if data.duration_ms > 0 {
        ((data.position_ms as f32 / data.duration_ms as f32) + time * 0.01).fract()
    } else {
        (time * 0.18).fract()
    };
    bar(
        list,
        x + padding,
        progress_y,
        progress_width,
        4.0 * scale,
        2.0 * scale,
        white(34),
    );
    bar(
        list,
        x + padding,
        progress_y,
        progress_width * progress,
        4.0 * scale,
        2.0 * scale,
        accent,
    );
    circle(
        list,
        x + padding + progress_width * progress,
        progress_y + 2.0 * scale,
        5.0 * scale,
        white(230),
    );

    let controls_y = y + card_height - 22.0 * scale;
    circle(
        list,
        x + card_width * 0.5 - 34.0 * scale,
        controls_y,
        7.0 * scale,
        white(160),
    );
    circle(
        list,
        x + card_width * 0.5,
        controls_y,
        14.0 * scale,
        white(34),
    );
    bar(
        list,
        x + card_width * 0.5 - 5.0 * scale,
        controls_y - 6.0 * scale,
        3.5 * scale,
        12.0 * scale,
        1.75 * scale,
        white(220),
    );
    bar(
        list,
        x + card_width * 0.5 + 1.5 * scale,
        controls_y - 6.0 * scale,
        3.5 * scale,
        12.0 * scale,
        1.75 * scale,
        white(220),
    );
    circle(
        list,
        x + card_width * 0.5 + 34.0 * scale,
        controls_y,
        7.0 * scale,
        white(160),
    );
}

fn side_chips(
    list: &mut DrawList,
    demo: &Demo,
    width: f32,
    height: f32,
    accent: Color,
    white: impl Fn(u8) -> Color,
) {
    let margin = 40.0;
    let base_size = 54.0;
    for (index, spring) in demo.chips.iter().enumerate() {
        let size = base_size * spring.value;
        let x = width - margin - size;
        let y = height * 0.40 + index as f32 * (base_size + 14.0);
        glass(
            list,
            Rect::new(x, y, size, size),
            18.0,
            0.5,
            16.0,
            0.16,
            Color::rgba(18, 20, 28, 68),
            0.96,
            0.10 + index as f32 * 0.2,
        );
        if index == 0 {
            circle(
                list,
                x + size * 0.5,
                y + size * 0.5,
                size * 0.17,
                accent,
            );
        } else {
            bar(
                list,
                x + size * 0.30,
                y + size * 0.34,
                size * 0.40,
                3.0,
                1.5,
                white(220),
            );
            bar(
                list,
                x + size * 0.30,
                y + size * 0.48,
                size * 0.40,
                3.0,
                1.5,
                white(160),
            );
            bar(
                list,
                x + size * 0.30,
                y + size * 0.62,
                size * 0.26,
                3.0,
                1.5,
                white(110),
            );
        }
    }
}

fn toast(
    list: &mut DrawList,
    demo: &Demo,
    width: f32,
    accent: Color,
    white: impl Fn(u8) -> Color,
) {
    let toast_width = 236.0;
    let toast_height = 58.0;
    let x = width - 40.0 - toast_width + demo.toast_x.value;
    let y = 96.0;
    let opacity = 1.0 - (demo.toast_x.value / 76.0).clamp(0.0, 1.0);
    glass(
        list,
        Rect::new(x, y, toast_width, toast_height),
        20.0,
        0.34,
        14.0,
        0.14,
        Color::rgba(16, 18, 26, 76),
        0.95 * opacity,
        0.08,
    );
    bar(
        list,
        x + 18.0,
        y + 18.0,
        3.0,
        toast_height - 36.0,
        1.5,
        accent,
    );
    bar(list, x + 30.0, y + 18.0, 112.0, 7.0, 3.5, white(214));
    bar(list, x + 30.0, y + 33.0, 76.0, 6.0, 3.0, white(96));
}

#[cfg(test)]
mod tests {
    use super::Spring;

    #[test]
    fn spring_overshoots_then_settles() {
        let mut spring = Spring::new(0.0);
        let mut peak = 0.0f32;
        for _ in 0..600 {
            spring.advance(1.0, 1.0 / 240.0);
            peak = peak.max(spring.value);
        }
        assert!(peak > 1.0, "弹簧应有过冲，实际峰值 {peak}");
        assert!((spring.value - 1.0).abs() < 0.01, "弹簧应稳定到目标");
    }
}
