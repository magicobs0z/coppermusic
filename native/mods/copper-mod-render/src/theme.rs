//! 主题令牌：模组内置的语义令牌表。
//!
//! 组件库只允许从这里取颜色、圆角、间距、字号与动效时长，禁止字面量。
//! 模组不跟随启动器主题：只有 [`ThemeTokens::dark`] 与 [`ThemeTokens::light`]
//! 两套内置表，同一帧里可以并存（壳与面板用深色，游戏内独立小组件用浅色）。

use crate::Color;

/// 外观模式。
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
}

/// 玻璃材质：完整的液态玻璃参数组（参考 DangoMusic 的 `GlassStyle`）。
///
/// 每一档玻璃自带圆角、染色、亮度上限、饱和度、磨砂、折射、斜面、色散、
/// 高光与投影；组件只取令牌，不自己拼参数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    /// 面板圆角。
    pub radius: f32,
    /// 染色（rgb）与染色强度（a）。
    pub tint: Color,
    /// 背景亮度上限：超过就整体压暗，保证白字在亮背景上可读。
    pub max_luma: f32,
    /// 背景饱和度增强。
    pub saturation: f32,
    /// 0 = 清透（轻度模糊），1 = 完全磨砂（重度模糊层）。
    pub frost: f32,
    /// 边缘折射位移，逻辑像素。
    pub refraction: f32,
    /// 透镜斜面宽度，逻辑像素。
    pub bevel: f32,
    /// 色散强度（边缘 RGB 分离）。
    pub dispersion: f32,
    /// 镜面高光强度。
    pub highlight: f32,
    /// 投影：扩散尺寸、向下偏移与浓度（只画在形状外侧）。
    pub shadow: Shadow,
    /// 1 像素描边色。
    pub border: Color,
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
    /// 页面主标题（正在播放的曲名、歌单名）。
    pub xxl: f32,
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
    /// 玻璃面板的大面积投影。
    pub shadow_glass: Shadow,
    /// 无卡片内容（歌词、频谱）用的大面积浅阴影。
    pub shadow_soft: Shadow,
    /// 窗口玻璃：页面壳外层（深色、大圆角）。
    pub glass_window: Glass,
    /// 壳内面板玻璃：内容区与播放栏（比壳亮一档，不投影）。
    pub glass_sidebar: Glass,
    /// 选中块 / 轻量浮层玻璃。
    pub glass_selection: Glass,
    /// 弹层玻璃：浮在面板之上，带投影。
    pub glass_popover: Glass,
    pub segment_track: Color,
    pub segment_thumb: Color,
    pub segment_thumb_ring: Color,
    /// 滚动条滑块。
    pub scrollbar_thumb: Color,
    pub radius: Radius,
    pub space: Space,
    pub control: Control,
    pub font: FontSize,
    pub duration: Duration,
}

/// 窗口玻璃：页面壳外层。深色染色 + 低亮度上限，白字在任意游戏画面上都清楚；
/// 大圆角、宽斜面，投影 48px。
const GLASS_WINDOW: Glass = Glass {
    radius: 28.0,
    tint: rgba(10, 13, 18, 0.34),
    // 壳本身压暗背景：游戏画面再亮，壳上的白字也不会糊掉。
    max_luma: 0.30,
    saturation: 1.40,
    frost: 0.85,
    refraction: 22.0,
    bevel: 26.0,
    dispersion: 0.30,
    highlight: 1.0,
    shadow: Shadow::new(14.0, 48.0, 0.50),
    border: rgba(255, 255, 255, 0.16),
};

/// 壳内面板：内容区与播放栏。比壳亮一档，靠微色阶区分，不投影。
const GLASS_SIDEBAR: Glass = Glass {
    radius: 20.0,
    tint: rgba(255, 255, 255, 0.07),
    max_luma: 0.40,
    saturation: 1.45,
    frost: 0.85,
    refraction: 22.0,
    bevel: 26.0,
    dispersion: 0.30,
    highlight: 1.0,
    shadow: Shadow::new(0.0, 0.0, 0.0),
    border: rgba(255, 255, 255, 0.10),
};

/// 选中块 / 轻量浮层玻璃：浅磨砂、短斜面、无投影。
const GLASS_SELECTION: Glass = Glass {
    radius: 12.0,
    tint: rgba(255, 255, 255, 0.13),
    max_luma: 0.48,
    saturation: 1.50,
    frost: 0.20,
    refraction: 10.0,
    bevel: 12.0,
    dispersion: 0.35,
    highlight: 1.1,
    shadow: Shadow::new(0.0, 0.0, 0.0),
    border: rgba(255, 255, 255, 0.20),
};

/// 弹层玻璃：浮在面板之上。深色、压暗背景、带投影，白字才读得清。
const GLASS_POPOVER: Glass = Glass {
    radius: 18.0,
    tint: rgba(12, 15, 21, 0.42),
    max_luma: 0.34,
    saturation: 1.45,
    frost: 0.90,
    refraction: 18.0,
    bevel: 22.0,
    dispersion: 0.30,
    highlight: 1.0,
    shadow: Shadow::new(10.0, 40.0, 0.50),
    border: rgba(255, 255, 255, 0.16),
};

const RADIUS: Radius = Radius {
    sm: 6.0,
    md: 12.0,
    lg: 16.0,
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
    h: 36.0,
    h_sm: 30.0,
    h_lg: 48.0,
};

const FONT: FontSize = FontSize {
    xs: 12.0,
    sm: 13.0,
    md: 15.0,
    lg: 17.0,
    xl: 22.0,
    xxl: 28.0,
};

const DURATION: Duration = Duration {
    fast: 120.0,
    base: 200.0,
};

impl ThemeTokens {
    /// 内置深色表：主页面与游戏内浮层。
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
            shadow_glass: Shadow::new(12.0, 56.0, 0.55),
            shadow_soft: Shadow::new(0.0, 84.0, 0.24),
            glass_window: GLASS_WINDOW,
            glass_sidebar: GLASS_SIDEBAR,
            glass_selection: GLASS_SELECTION,
            glass_popover: GLASS_POPOVER,
            segment_track: rgba(255, 255, 255, 0.06),
            segment_thumb: hex(0x2a313b),
            segment_thumb_ring: rgba(255, 255, 255, 0.08),
            scrollbar_thumb: rgba(255, 255, 255, 0.18),
            radius: RADIUS,
            space: SPACE,
            control: CONTROL,
            font: FONT,
            duration: DURATION,
        }
    }

    /// 内置浅色表：页面壳与标题栏、标签页。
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
            shadow_glass: Shadow::new(12.0, 56.0, 0.42),
            shadow_soft: Shadow::new(0.0, 84.0, 0.18),
            glass_window: GLASS_WINDOW,
            glass_sidebar: GLASS_SIDEBAR,
            glass_selection: GLASS_SELECTION,
            glass_popover: GLASS_POPOVER,
            segment_track: rgba(31, 35, 40, 0.06),
            segment_thumb: hex(0xffffff),
            segment_thumb_ring: rgba(31, 35, 40, 0.04),
            scrollbar_thumb: rgba(31, 35, 40, 0.22),
            radius: RADIUS,
            space: SPACE,
            control: CONTROL,
            font: FONT,
            duration: DURATION,
        }
    }

    pub fn is_dark(&self) -> bool {
        self.mode == ThemeMode::Dark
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_tables_define_both_modes() {
        let dark = ThemeTokens::dark();
        assert!(dark.is_dark());
        assert_eq!(dark.accent, hex(0xc97b3d));
        assert_eq!(dark.surface, hex(0x161b22));
        assert_eq!(dark.radius.lg, 16.0);
        assert_eq!(dark.font.md, 15.0);
        let light = ThemeTokens::light();
        assert!(!light.is_dark());
        assert_eq!(light.surface, hex(0xffffff));
        assert_eq!(light.text, hex(0x1f2328));
        assert_eq!(light.radius.full, 999.0);
        assert_ne!(dark.surface, light.surface);
    }

    #[test]
    fn both_tables_share_metrics() {
        // 尺寸与动效时长不随模式变化，否则两套表混用时布局会跳。
        let dark = ThemeTokens::dark();
        let light = ThemeTokens::light();
        assert_eq!(dark.radius, light.radius);
        assert_eq!(dark.space, light.space);
        assert_eq!(dark.control, light.control);
        assert_eq!(dark.font, light.font);
        assert_eq!(dark.duration, light.duration);
        // 玻璃材质与投影尺寸同样不随模式变化（投影浓度可以按模式不同）。
        assert_eq!(dark.glass_window, light.glass_window);
        assert_eq!(dark.glass_sidebar, light.glass_sidebar);
        assert_eq!(dark.glass_selection, light.glass_selection);
        assert_eq!(dark.glass_popover, light.glass_popover);
        for (a, b) in [
            (dark.shadow_glass, light.shadow_glass),
            (dark.shadow_soft, light.shadow_soft),
        ] {
            assert_eq!(a.offset_y, b.offset_y);
            assert_eq!(a.blur, b.blur);
        }
    }

    #[test]
    fn glass_presets_follow_the_reference() {
        let tokens = ThemeTokens::dark();
        // 三档玻璃各自参数不同，层次才有区分。
        assert!(tokens.glass_window.radius > tokens.glass_sidebar.radius);
        assert!(tokens.glass_sidebar.radius > tokens.glass_selection.radius);
        // 壳是深色的（低亮度上限），壳内面板比壳亮一档。
        assert!(tokens.glass_window.max_luma < tokens.glass_sidebar.max_luma);
        assert!(tokens.glass_sidebar.max_luma < tokens.glass_selection.max_luma);
        // 壳内面板不投影：投影属于外层壳。
        assert_eq!(tokens.glass_sidebar.shadow.blur, 0.0);
        assert!(tokens.glass_window.shadow.blur > 0.0);
        // 选中块不投影。
        assert_eq!(tokens.glass_selection.shadow.blur, 0.0);
        // 斜面必须明显宽于折射位移，否则没有透镜厚度感。
        for style in [
            tokens.glass_window,
            tokens.glass_sidebar,
            tokens.glass_selection,
        ] {
            assert!(style.bevel > style.refraction * 0.5, "斜面宽度应覆盖折射范围");
            assert!(style.saturation >= 1.2, "饱和度需要提升，否则背景发灰");
            assert!(style.dispersion >= 0.2, "色散需要可见");
        }
        // 大面积投影必须明显大于常规阴影，否则看不见。
        assert!(tokens.shadow_glass.blur > tokens.shadow.blur * 2.0);
        assert!(tokens.shadow_soft.blur > tokens.shadow_glass.blur);
    }
}
