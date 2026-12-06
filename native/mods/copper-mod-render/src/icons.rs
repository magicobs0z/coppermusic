//! 图标：Lucide 几何数据 + 覆盖率光栅化。
//!
//! 图标不占独立纹理：每个图标映射到一个私有区码位，与文字共用同一张字形图集，
//! 因此走的是文本批次，不需要新的着色器或纹理槽。
//! 坐标数据由 `scripts/gen-mod-icons.mjs` 从 `@lucide/vue` 生成在 `icons_data.rs`，
//! 这里只做「折线 → 覆盖率位图」这一步，栅格化结果按（图标, 字号）缓存进图集。

use crate::icons_data::ICONS;
use crate::text::RasterizedGlyph;

/// Lucide 网格边长。
const GRID: f32 = 24.0;
/// Lucide 默认线宽（网格单位）。
const STROKE: f32 = 2.0;
/// 私有区起始码位：图标与文字共用图集，用私有区避开任何字体的真实字符。
const ICON_BASE: u32 = 0xE000;

/// 图标集：与 `icons_data.rs` 里的名字一一对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Play,
    Pause,
    SkipBack,
    SkipForward,
    Shuffle,
    Repeat,
    Repeat1,
    Volume2,
    VolumeX,
    Music,
    ListMusic,
    Settings,
    Move,
    Heart,
    X,
    Trash2,
    Disc3,
    List,
    Check,
    Plus,
    ChevronDown,
    ChevronUp,
    Search,
    Compass,
    Library,
    User,
    QrCode,
    SlidersHorizontal,
    Speaker,
    ArrowLeft,
    ChevronRight,
    ChevronLeft,
    Pencil,
    LogOut,
    RefreshCw,
    Loader,
    CircleAlert,
    Clock,
    ListPlus,
    Inbox,
    MicVocal,
    HeartFilled,
}

impl Icon {
    /// 全部图标，按枚举顺序。
    pub const ALL: [Icon; 42] = [
        Icon::Play,
        Icon::Pause,
        Icon::SkipBack,
        Icon::SkipForward,
        Icon::Shuffle,
        Icon::Repeat,
        Icon::Repeat1,
        Icon::Volume2,
        Icon::VolumeX,
        Icon::Music,
        Icon::ListMusic,
        Icon::Settings,
        Icon::Move,
        Icon::Heart,
        Icon::X,
        Icon::Trash2,
        Icon::Disc3,
        Icon::List,
        Icon::Check,
        Icon::Plus,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::Search,
        Icon::Compass,
        Icon::Library,
        Icon::User,
        Icon::QrCode,
        Icon::SlidersHorizontal,
        Icon::Speaker,
        Icon::ArrowLeft,
        Icon::ChevronRight,
        Icon::ChevronLeft,
        Icon::Pencil,
        Icon::LogOut,
        Icon::RefreshCw,
        Icon::Loader,
        Icon::CircleAlert,
        Icon::Clock,
        Icon::ListPlus,
        Icon::Inbox,
        Icon::MicVocal,
        Icon::HeartFilled,
    ];

    const fn index(self) -> u32 {
        self as u32
    }

    /// `icons_data.rs` 里的键名。
    pub const fn name(self) -> &'static str {
        match self {
            Icon::Play => "play",
            Icon::Pause => "pause",
            Icon::SkipBack => "skip-back",
            Icon::SkipForward => "skip-forward",
            Icon::Shuffle => "shuffle",
            Icon::Repeat => "repeat",
            Icon::Repeat1 => "repeat-1",
            Icon::Volume2 => "volume-2",
            Icon::VolumeX => "volume-x",
            Icon::Music => "music",
            Icon::ListMusic => "list-music",
            Icon::Settings => "settings",
            Icon::Move => "move",
            Icon::Heart => "heart",
            Icon::X => "x",
            Icon::Trash2 => "trash-2",
            Icon::Disc3 => "disc-3",
            Icon::List => "list",
            Icon::Check => "check",
            Icon::Plus => "plus",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronUp => "chevron-up",
            Icon::Search => "search",
            Icon::Compass => "compass",
            Icon::Library => "library",
            Icon::User => "user",
            Icon::QrCode => "qr-code",
            Icon::SlidersHorizontal => "sliders-horizontal",
            Icon::Speaker => "speaker",
            Icon::ArrowLeft => "arrow-left",
            Icon::ChevronRight => "chevron-right",
            Icon::ChevronLeft => "chevron-left",
            Icon::Pencil => "pencil",
            Icon::LogOut => "log-out",
            Icon::RefreshCw => "refresh-cw",
            Icon::Loader => "loader",
            Icon::CircleAlert => "circle-alert",
            Icon::Clock => "clock",
            Icon::ListPlus => "list-plus",
            Icon::Inbox => "inbox",
            Icon::MicVocal => "mic-vocal",
            Icon::HeartFilled => "heart-filled",
        }
    }

    /// 图标在字形图集里占用的码位。
    pub fn glyph(self) -> char {
        char::from_u32(ICON_BASE + self.index()).unwrap_or('\u{FFFD}')
    }
}

/// 码位反查图标；非图标码位返回 `None`。
pub fn icon_for_char(ch: char) -> Option<Icon> {
    let index = (ch as u32).checked_sub(ICON_BASE)?;
    Icon::ALL.get(index as usize).copied()
}

/// 把图标栅格化成覆盖率位图。位图左上角相对笔位置（基线原点）的偏移由调用方
/// 按行框再调整；这里返回的是「图标盒左上角在笔位置」的偏移。
pub fn rasterize(icon: Icon, size: f32) -> Option<RasterizedGlyph> {
    if size <= 0.0 {
        return None;
    }
    let data = ICONS.iter().find(|item| item.name == icon.name())?;
    let scale = size / GRID;
    let pad = STROKE * scale * 0.5 + 1.0;
    let side = (size + pad * 2.0).ceil().max(1.0) as u32;
    let mut coverage = vec![0u8; (side * side) as usize];
    for py in 0..side {
        for px in 0..side {
            let gx = (px as f32 + 0.5 - pad) / scale;
            let gy = (py as f32 + 0.5 - pad) / scale;
            let point = (gx, gy);

            let mut nearest = f32::MAX;
            for polyline in data.strokes {
                for segment in polyline.windows(2) {
                    nearest = nearest.min(distance(point, segment[0], segment[1]));
                }
            }
            let mut value = 0.5 + (STROKE * 0.5 - nearest) * scale;

            if !data.fills.is_empty() {
                let mut inside = false;
                let mut edge = f32::MAX;
                for polygon in data.fills {
                    let count = polygon.len();
                    for index in 0..count {
                        let a = polygon[index];
                        let b = polygon[(index + 1) % count];
                        edge = edge.min(distance(point, a, b));
                        if (a.1 > gy) != (b.1 > gy) {
                            let t = (gy - a.1) / (b.1 - a.1);
                            if gx < a.0 + t * (b.0 - a.0) {
                                inside = !inside;
                            }
                        }
                    }
                }
                let signed = if inside { -edge } else { edge };
                value = value.max(0.5 - signed * scale);
            }

            coverage[(py * side + px) as usize] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    Some(RasterizedGlyph {
        width: side,
        height: side,
        offset_x: -(pad.round() as i32),
        offset_y: -(pad.round() as i32),
        coverage,
        advance: size,
    })
}

/// 点到线段的距离。
fn distance(point: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length <= f32::EPSILON {
        0.0
    } else {
        (((point.0 - a.0) * dx + (point.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    };
    let (cx, cy) = (a.0 + dx * t, a.1 + dy * t);
    ((point.0 - cx).powi(2) + (point.1 - cy).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_data() {
        for icon in Icon::ALL {
            assert!(
                ICONS.iter().any(|item| item.name == icon.name()),
                "{} 缺少图标数据",
                icon.name()
            );
        }
    }

    #[test]
    fn glyph_codes_round_trip() {
        for icon in Icon::ALL {
            assert_eq!(icon_for_char(icon.glyph()), Some(icon));
        }
        assert_eq!(icon_for_char('A'), None);
        assert_eq!(icon_for_char('\u{E000}'), Some(Icon::Play));
    }

    #[test]
    fn heart_has_outline_and_filled_variants() {
        let outline = ICONS.iter().find(|item| item.name == "heart").unwrap();
        let filled = ICONS
            .iter()
            .find(|item| item.name == "heart-filled")
            .unwrap();
        assert!(outline.fills.is_empty(), "描边心形不应带填充");
        assert!(!filled.fills.is_empty(), "实心心形应带填充多边形");
        let glyph = rasterize(Icon::HeartFilled, 32.0).expect("heart-filled 应有数据");
        let inked = glyph.coverage.iter().filter(|byte| **byte > 200).count();
        let outline_glyph = rasterize(Icon::Heart, 32.0).expect("heart 应有数据");
        let outline_inked = outline_glyph.coverage.iter().filter(|byte| **byte > 200).count();
        assert!(
            inked > outline_inked * 2,
            "实心变体的墨迹应明显多于描边（{inked} vs {outline_inked}）"
        );
    }

    #[test]
    fn rasterize_produces_ink_inside_the_box() {
        let glyph = rasterize(Icon::Play, 24.0).expect("play 应有数据");
        assert_eq!(glyph.width, glyph.height);
        assert_eq!(glyph.advance, 24.0);
        assert!(glyph.coverage.iter().any(|byte| *byte > 200), "应有实心像素");
        assert!(glyph.coverage.iter().any(|byte| *byte == 0), "应有空白像素");
        assert!(glyph.offset_x <= 0 && glyph.offset_y <= 0);
    }

    #[test]
    fn rasterize_rejects_zero_size() {
        assert!(rasterize(Icon::Play, 0.0).is_none());
    }

    #[test]
    fn coverage_is_antialiased_on_the_outline() {
        let glyph = rasterize(Icon::Music, 32.0).expect("music 应有数据");
        let partial = glyph
            .coverage
            .iter()
            .filter(|byte| **byte > 8 && **byte < 247)
            .count();
        assert!(partial > 0, "描边边缘应有半透明像素");
    }
}
