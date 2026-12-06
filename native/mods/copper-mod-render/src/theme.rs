//! 主题令牌：铜内核令牌表的模组侧镜像。
//!
//! 组件库只允许从这里取颜色、圆角、间距、字号与动效时长，禁止字面量。
//! 运行时来源是内核 `theme.get`（经后端共享内存 `theme` 段下发）；解析失败时
//! 回退到与内核同版本的内置默认表，仅作兜底。

use crate::Color;
use serde_json::Value;

/// 已解析的外观模式。`auto` / `time` 由内核解析后只下发 `dark` / `light`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// 投影：向下偏移、模糊半径与浓度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub offset_y: f32,
    pub blur: f32,
    pub alpha: f32,
}

impl Shadow {
    pub const fn new(offset_y: f32, blur: f32, alpha: f32) -> Self {
        Self {
            offset_y,
            blur,
            alpha,
        }
    }

    fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            offset_y: mix(self.offset_y, other.offset_y, t),
            blur: mix(self.blur, other.blur, t),
            alpha: mix(self.alpha, other.alpha, t),
        }
    }
}

/// 圆角只有四档。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Radius {
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub full: f32,
}

/// 间距步进。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    pub s1: f32,
    pub s2: f32,
    pub s3: f32,
    pub s4: f32,
    pub s5: f32,
    pub s6: f32,
}

/// 控件高度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Control {
    pub h: f32,
    pub h_sm: f32,
    pub h_lg: f32,
}

/// 字号档位。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontSize {
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub xl: f32,
}

/// 线性过渡时长（毫秒）。弹簧动效不使用这里。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Duration {
    pub fast: f32,
    pub base: f32,
}

/// 一整套语义令牌。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeTokens {
    pub mode: ThemeMode,
    pub accent: Color,
    pub accent_foreground: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub info: Color,
    pub bg: Color,
    pub surface: Color,
    pub surface_2: Color,
    pub surface_3: Color,
    pub border: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_disabled: Color,
    pub hover: Color,
    pub active: Color,
    pub press: Color,
    pub overlay: Color,
    pub shadow: Shadow,
    pub shadow_subtle: Shadow,
    pub shadow_raised: [Shadow; 2],
    pub segment_track: Color,
    pub segment_thumb: Color,
    pub segment_thumb_ring: Color,
    pub radius: Radius,
    pub space: Space,
    pub control: Control,
    pub font: FontSize,
    pub duration: Duration,
}

const RADIUS: Radius = Radius {
    sm: 6.0,
    md: 10.0,
    lg: 14.0,
    full: 999.0,
};

const SPACE: Space = Space {
    s1: 4.0,
    s2: 8.0,
    s3: 12.0,
    s4: 16.0,
    s5: 24.0,
    s6: 32.0,
};

const CONTROL: Control = Control {
    h: 34.0,
    h_sm: 28.0,
    h_lg: 44.0,
};

const FONT: FontSize = FontSize {
    xs: 11.0,
    sm: 12.0,
    md: 13.0,
    lg: 15.0,
    xl: 18.0,
};

const DURATION: Duration = Duration {
    fast: 120.0,
    base: 200.0,
};

impl ThemeTokens {
    /// 内置深色表，与 `tokens.css` 的 `:root` 同值。
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            accent: hex(0xc97b3d),
            accent_foreground: hex(0xffffff),
            success: hex(0x3fb950),
            warning: hex(0xd29922),
            danger: hex(0xf85149),
            info: hex(0x58a6ff),
            bg: hex(0x0d1117),
            surface: hex(0x161b22),
            surface_2: hex(0x1c2129),
            surface_3: hex(0x222830),
            border: hex(0x30363d),
            text: hex(0xe6edf3),
            text_secondary: hex(0x8b949e),
            text_disabled: hex(0x484f58),
            hover: rgba(255, 255, 255, 0.06),
            active: rgba(255, 255, 255, 0.10),
            press: rgba(255, 255, 255, 0.09),
            overlay: rgba(0, 0, 0, 0.6),
            shadow: Shadow::new(4.0, 18.0, 0.45),
            shadow_subtle: Shadow::new(1.0, 3.0, 0.28),
            shadow_raised: [Shadow::new(1.0, 2.0, 0.35), Shadow::new(2.0, 8.0, 0.22)],
            segment_track: rgba(255, 255, 255, 0.06),
            segment_thumb: hex(0x2a313b),
            segment_thumb_ring: rgba(255, 255, 255, 0.08),
            radius: RADIUS,
            space: SPACE,
            control: CONTROL,
            font: FONT,
            duration: DURATION,
        }
    }

    /// 内置浅色表，与 `tokens.css` 的 `html[data-theme="light"]` 同值。
    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            accent: hex(0xc97b3d),
            accent_foreground: hex(0xffffff),
            success: hex(0x1a7f37),
            warning: hex(0x9a6700),
            danger: hex(0xd1242f),
            info: hex(0x0969da),
            bg: hex(0xf6f7f9),
            surface: hex(0xffffff),
            surface_2: hex(0xeceff2),
            surface_3: hex(0xe1e5ea),
            border: hex(0xd4dae1),
            text: hex(0x1f2328),
            text_secondary: hex(0x59636e),
            text_disabled: hex(0x8c959f),
            hover: rgba(0, 0, 0, 0.05),
            active: rgba(0, 0, 0, 0.09),
            press: rgba(0, 0, 0, 0.06),
            overlay: rgba(31, 35, 40, 0.45),
            shadow: Shadow::new(4.0, 16.0, 0.12),
            shadow_subtle: Shadow::new(1.0, 2.0, 0.06),
            shadow_raised: [Shadow::new(1.0, 2.0, 0.08), Shadow::new(2.0, 8.0, 0.06)],
            segment_track: rgba(31, 35, 40, 0.06),
            segment_thumb: hex(0xffffff),
            segment_thumb_ring: rgba(31, 35, 40, 0.04),
            radius: RADIUS,
            space: SPACE,
            control: CONTROL,
            font: FONT,
            duration: DURATION,
        }
    }

    /// 解析内核 `theme.get` 的令牌 JSON；任一字段缺失或非法即返回 `None`。
    pub fn from_kernel(json: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(json).ok()?;
        let object = value.as_object()?;
        let mode = match object.get("mode")?.as_str()? {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            _ => return None,
        };
        let color = |key: &str| -> Option<Color> {
            parse_css_color(object.get(key)?.as_str()?)
        };
        let shadow = |key: &str| -> Option<Shadow> {
            let entry = object.get(key)?.as_object()?;
            Some(Shadow {
                offset_y: number(entry, "offsetY")?,
                blur: number(entry, "blur")?,
                alpha: number(entry, "alpha")?,
            })
        };
        let raised = object.get("shadowRaised")?.as_array()?;
        if raised.len() != 2 {
            return None;
        }
        let raised_shadow = |entry: &Value| -> Option<Shadow> {
            let entry = entry.as_object()?;
            Some(Shadow {
                offset_y: number(entry, "offsetY")?,
                blur: number(entry, "blur")?,
                alpha: number(entry, "alpha")?,
            })
        };
        let radius = object.get("radius")?.as_object()?;
        let space = object.get("space")?.as_object()?;
        let control = object.get("control")?.as_object()?;
        let font = object.get("font")?.as_object()?;
        let duration = object.get("duration")?.as_object()?;
        Some(Self {
            mode,
            accent: color("accent")?,
            accent_foreground: color("accentForeground")?,
            success: color("success")?,
            warning: color("warning")?,
            danger: color("danger")?,
            info: color("info")?,
            bg: color("bg")?,
            surface: color("surface")?,
            surface_2: color("surface2")?,
            surface_3: color("surface3")?,
            border: color("border")?,
            text: color("text")?,
            text_secondary: color("textSecondary")?,
            text_disabled: color("textDisabled")?,
            hover: color("hover")?,
            active: color("active")?,
            press: color("press")?,
            overlay: color("overlay")?,
            shadow: shadow("shadow")?,
            shadow_subtle: shadow("shadowSubtle")?,
            shadow_raised: [raised_shadow(&raised[0])?, raised_shadow(&raised[1])?],
            segment_track: color("segmentTrack")?,
            segment_thumb: color("segmentThumb")?,
            segment_thumb_ring: color("segmentThumbRing")?,
            radius: Radius {
                sm: number(radius, "sm")?,
                md: number(radius, "md")?,
                lg: number(radius, "lg")?,
                full: number(radius, "full")?,
            },
            space: Space {
                s1: number(space, "s1")?,
                s2: number(space, "s2")?,
                s3: number(space, "s3")?,
                s4: number(space, "s4")?,
                s5: number(space, "s5")?,
                s6: number(space, "s6")?,
            },
            control: Control {
                h: number(control, "h")?,
                h_sm: number(control, "hSm")?,
                h_lg: number(control, "hLg")?,
            },
            font: FontSize {
                xs: number(font, "xs")?,
                sm: number(font, "sm")?,
                md: number(font, "md")?,
                lg: number(font, "lg")?,
                xl: number(font, "xl")?,
            },
            duration: Duration {
                fast: number(duration, "fast")?,
                base: number(duration, "base")?,
            },
        })
    }

    pub fn is_dark(&self) -> bool {
        self.mode == ThemeMode::Dark
    }

    /// 令牌切换过渡：颜色与数值按 `t` 线性插值，模式在过半时取目标。
    pub fn lerp(&self, target: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let color = |from: Color, to: Color| Color(mix4(from.0, to.0, t));
        Self {
            mode: if t < 0.5 { self.mode } else { target.mode },
            accent: color(self.accent, target.accent),
            accent_foreground: color(self.accent_foreground, target.accent_foreground),
            success: color(self.success, target.success),
            warning: color(self.warning, target.warning),
            danger: color(self.danger, target.danger),
            info: color(self.info, target.info),
            bg: color(self.bg, target.bg),
            surface: color(self.surface, target.surface),
            surface_2: color(self.surface_2, target.surface_2),
            surface_3: color(self.surface_3, target.surface_3),
            border: color(self.border, target.border),
            text: color(self.text, target.text),
            text_secondary: color(self.text_secondary, target.text_secondary),
            text_disabled: color(self.text_disabled, target.text_disabled),
            hover: color(self.hover, target.hover),
            active: color(self.active, target.active),
            press: color(self.press, target.press),
            overlay: color(self.overlay, target.overlay),
            shadow: self.shadow.lerp(target.shadow, t),
            shadow_subtle: self.shadow_subtle.lerp(target.shadow_subtle, t),
            shadow_raised: [
                self.shadow_raised[0].lerp(target.shadow_raised[0], t),
                self.shadow_raised[1].lerp(target.shadow_raised[1], t),
            ],
            segment_track: color(self.segment_track, target.segment_track),
            segment_thumb: color(self.segment_thumb, target.segment_thumb),
            segment_thumb_ring: color(self.segment_thumb_ring, target.segment_thumb_ring),
            radius: Radius {
                sm: mix(self.radius.sm, target.radius.sm, t),
                md: mix(self.radius.md, target.radius.md, t),
                lg: mix(self.radius.lg, target.radius.lg, t),
                full: mix(self.radius.full, target.radius.full, t),
            },
            space: Space {
                s1: mix(self.space.s1, target.space.s1, t),
                s2: mix(self.space.s2, target.space.s2, t),
                s3: mix(self.space.s3, target.space.s3, t),
                s4: mix(self.space.s4, target.space.s4, t),
                s5: mix(self.space.s5, target.space.s5, t),
                s6: mix(self.space.s6, target.space.s6, t),
            },
            control: Control {
                h: mix(self.control.h, target.control.h, t),
                h_sm: mix(self.control.h_sm, target.control.h_sm, t),
                h_lg: mix(self.control.h_lg, target.control.h_lg, t),
            },
            font: FontSize {
                xs: mix(self.font.xs, target.font.xs, t),
                sm: mix(self.font.sm, target.font.sm, t),
                md: mix(self.font.md, target.font.md, t),
                lg: mix(self.font.lg, target.font.lg, t),
                xl: mix(self.font.xl, target.font.xl, t),
            },
            duration: Duration {
                fast: mix(self.duration.fast, target.duration.fast, t),
                base: mix(self.duration.base, target.duration.base, t),
            },
        }
    }
}

/// 强调色上的可读前景色，与前端 `readableForeground` 同一算法。
pub fn readable_foreground(accent: Color) -> Color {
    let luminance = 0.2126 * accent.0[0] * 255.0
        + 0.7152 * accent.0[1] * 255.0
        + 0.0722 * accent.0[2] * 255.0;
    if luminance > 140.0 {
        hex(0x0f1419)
    } else {
        hex(0xffffff)
    }
}

/// 解析 CSS 颜色写法：`#rrggbb`、`#rrggbbaa`、`rgb(r,g,b)`、`rgba(r,g,b,a)`。
pub fn parse_css_color(input: &str) -> Option<Color> {
    let text = input.trim();
    if let Some(hex) = text.strip_prefix('#') {
        if hex.len() == 6 || hex.len() == 8 {
            let value = u32::from_str_radix(hex, 16).ok()?;
            let (rgb, alpha) = if hex.len() == 8 {
                (value >> 8, (value & 0xff) as f32 / 255.0)
            } else {
                (value, 1.0)
            };
            return Some(Color([
                ((rgb >> 16) & 0xff) as f32 / 255.0,
                ((rgb >> 8) & 0xff) as f32 / 255.0,
                (rgb & 0xff) as f32 / 255.0,
                alpha,
            ]));
        }
        return None;
    }
    let (name, body) = text.split_once('(')?;
    let body = body.strip_suffix(')')?;
    let parts: Vec<&str> = body.split(',').map(str::trim).collect();
    let channel = |value: &str| -> Option<f32> {
        let parsed: f32 = value.parse().ok()?;
        Some(parsed.clamp(0.0, 255.0).round() / 255.0)
    };
    // alpha 保留原始浮点值：内核的 `rgba(255,255,255,0.06)` 不应被量化成 15/255。
    match (name, parts.len()) {
        ("rgb", 3) => Some(Color([
            channel(parts[0])?,
            channel(parts[1])?,
            channel(parts[2])?,
            1.0,
        ])),
        ("rgba", 4) => {
            let alpha: f32 = parts[3].parse().ok()?;
            Some(Color([
                channel(parts[0])?,
                channel(parts[1])?,
                channel(parts[2])?,
                alpha.clamp(0.0, 1.0),
            ]))
        }
        _ => None,
    }
}

const fn hex(value: u32) -> Color {
    Color([
        ((value >> 16) & 0xff) as f32 / 255.0,
        ((value >> 8) & 0xff) as f32 / 255.0,
        (value & 0xff) as f32 / 255.0,
        1.0,
    ])
}

const fn rgba(r: u8, g: u8, b: u8, alpha: f32) -> Color {
    Color([
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        alpha,
    ])
}

fn number(object: &serde_json::Map<String, Value>, key: &str) -> Option<f32> {
    object.get(key)?.as_f64().map(|value| value as f32)
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    // 端点直接取值，避免 `from + (to - from)` 的浮点残差让过渡两端对不上原表。
    if t <= 0.0 {
        from
    } else if t >= 1.0 {
        to
    } else {
        from + (to - from) * t
    }
}

fn mix4(from: [f32; 4], to: [f32; 4], t: f32) -> [f32; 4] {
    [
        mix(from[0], to[0], t),
        mix(from[1], to[1], t),
        mix(from[2], to[2], t),
        mix(from[3], to[3], t),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_and_rgba_forms() {
        assert_eq!(parse_css_color("#c97b3d"), Some(hex(0xc97b3d)));
        assert_eq!(
            parse_css_color("rgba(255, 255, 255, 0.06)"),
            Some(rgba(255, 255, 255, 0.06))
        );
        assert_eq!(
            parse_css_color("#0d1117ff"),
            Some(Color::rgba(13, 17, 23, 255))
        );
        assert_eq!(parse_css_color("rgb(1,2,3)"), Some(Color::rgba(1, 2, 3, 255)));
        assert_eq!(parse_css_color("hsl(1,2,3)"), None);
        assert_eq!(parse_css_color("#c97b3"), None);
    }

    #[test]
    fn builtin_tables_match_kernel_defaults() {
        let dark = ThemeTokens::dark();
        assert_eq!(dark.accent, hex(0xc97b3d));
        assert_eq!(dark.surface, hex(0x161b22));
        assert_eq!(dark.radius.lg, 14.0);
        assert_eq!(dark.font.md, 13.0);
        let light = ThemeTokens::light();
        assert_eq!(light.surface, hex(0xffffff));
        assert_eq!(light.text, hex(0x1f2328));
        assert_eq!(light.radius.full, 999.0);
        assert_ne!(dark.surface, light.surface);
    }

    #[test]
    fn kernel_json_roundtrips_into_tokens() {
        let mut tokens = ThemeTokens::dark();
        tokens.accent = hex(0x3366ff);
        let json = serde_json::json!({
            "mode": "dark",
            "accent": "#3366ff",
            "accentForeground": "#ffffff",
            "success": "#3fb950",
            "warning": "#d29922",
            "danger": "#f85149",
            "info": "#58a6ff",
            "bg": "#0d1117",
            "surface": "#161b22",
            "surface2": "#1c2129",
            "surface3": "#222830",
            "border": "#30363d",
            "text": "#e6edf3",
            "textSecondary": "#8b949e",
            "textDisabled": "#484f58",
            "hover": "rgba(255,255,255,0.06)",
            "active": "rgba(255,255,255,0.1)",
            "press": "rgba(255,255,255,0.09)",
            "overlay": "rgba(0,0,0,0.6)",
            "shadow": { "offsetY": 4.0, "blur": 18.0, "alpha": 0.45 },
            "shadowSubtle": { "offsetY": 1.0, "blur": 3.0, "alpha": 0.28 },
            "shadowRaised": [
                { "offsetY": 1.0, "blur": 2.0, "alpha": 0.35 },
                { "offsetY": 2.0, "blur": 8.0, "alpha": 0.22 }
            ],
            "segmentTrack": "rgba(255,255,255,0.06)",
            "segmentThumb": "#2a313b",
            "segmentThumbRing": "rgba(255,255,255,0.08)",
            "radius": { "sm": 6.0, "md": 10.0, "lg": 14.0, "full": 999.0 },
            "space": { "s1": 4.0, "s2": 8.0, "s3": 12.0, "s4": 16.0, "s5": 24.0, "s6": 32.0 },
            "control": { "h": 34.0, "hSm": 28.0, "hLg": 44.0 },
            "font": { "xs": 11.0, "sm": 12.0, "md": 13.0, "lg": 15.0, "xl": 18.0 },
            "duration": { "fast": 120.0, "base": 200.0 }
        });
        let parsed = ThemeTokens::from_kernel(&json.to_string()).unwrap();
        assert_eq!(parsed, tokens);
    }

    #[test]
    fn kernel_json_missing_fields_fall_back() {
        assert!(ThemeTokens::from_kernel("{}").is_none());
        assert!(ThemeTokens::from_kernel("not json").is_none());
        let mut value = serde_json::json!({ "mode": "light" });
        assert!(ThemeTokens::from_kernel(&value.to_string()).is_none());
        value["mode"] = serde_json::json!("sepia");
        assert!(ThemeTokens::from_kernel(&value.to_string()).is_none());
    }

    #[test]
    fn lerp_reaches_both_ends() {
        let dark = ThemeTokens::dark();
        let light = ThemeTokens::light();
        assert_eq!(dark.lerp(&light, 0.0), dark);
        assert_eq!(dark.lerp(&light, 1.0), light);
        let middle = dark.lerp(&light, 0.5);
        assert_eq!(middle.mode, ThemeMode::Light);
        assert!((middle.surface.0[0] - 0.5 * (dark.surface.0[0] + light.surface.0[0])).abs() < 1e-6);
    }

    #[test]
    fn readable_foreground_matches_frontend_rule() {
        assert_eq!(readable_foreground(hex(0xffffff)), hex(0x0f1419));
        assert_eq!(readable_foreground(hex(0x000000)), hex(0xffffff));
    }
}
