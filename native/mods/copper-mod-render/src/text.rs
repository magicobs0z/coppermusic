//! 文本：字形图集 + 单行排版。
//!
//! 图集是平台无关的 R8 覆盖率纹理（1 字节/像素），由平台栅格化器
//! （Windows 下是 DirectWrite）填充；GPU 层只在 `dirty` 时整张上传。
//! 组件只通过 [`TextRenderer`] 画字，不直接接触图集。

use crate::icons::{self, Icon};
use crate::{Color, DrawList, Glyph, PaintText, Rect};
use std::collections::HashMap;

/// 文本图集固定占用 0 号纹理。
pub const ATLAS_TEXTURE: u32 = 0;

/// 缺字时的兜底步进（字号的一半），保证排版不会塌成一条线。
const MISSING_ADVANCE: f32 = 0.5;

/// 栅格化后的字形：覆盖率位图 + 度量。
#[derive(Debug, Clone, PartialEq)]
pub struct RasterizedGlyph {
    pub width: u32,
    pub height: u32,
    /// 位图左上角相对笔位置（基线原点）的偏移。
    pub offset_x: i32,
    pub offset_y: i32,
    /// 8 位覆盖率，行优先，stride = width。
    pub coverage: Vec<u8>,
    pub advance: f32,
}

/// 平台栅格化器：按字符与字号给出覆盖率位图。字体回退由实现负责。
///
/// 要求 `Send`：渲染器会放在渲染线程的全局槽里，由互斥锁保护。
pub trait GlyphRasterizer: Send {
    fn rasterize(&mut self, ch: char, size: f32) -> Option<RasterizedGlyph>;
    /// 逻辑行高（ascent + descent + lineGap）。
    fn line_height(&mut self, size: f32) -> f32;
    /// 基线到行顶的距离。
    fn ascent(&mut self, size: f32) -> f32;
}

/// 图集中的一个字形记录。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtlasEntry {
    pub uv: [f32; 4],
    pub width: f32,
    pub height: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub advance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    ch: char,
    /// 字号按 1/16 像素量化，避免浮点键。
    size: u32,
}

/// 字形图集：货架式装箱，满了整体清空重来。
#[derive(Debug)]
pub struct Atlas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    dirty: bool,
    generation: u64,
    entries: HashMap<GlyphKey, Option<AtlasEntry>>,
    shelf_x: u32,
    shelf_y: u32,
    shelf_height: u32,
}

impl Atlas {
    pub fn new(size: u32) -> Self {
        let size = size.max(64);
        Self {
            width: size,
            height: size,
            pixels: vec![0; (size * size) as usize],
            dirty: true,
            generation: 0,
            entries: HashMap::new(),
            shelf_x: 0,
            shelf_y: 0,
            shelf_height: 0,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// 取出脏标记：GPU 层上传后调用，返回是否需要重新上传。
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn glyph_count(&self) -> usize {
        self.entries.len()
    }

    /// 取字形；首次遇到时向栅格化器要位图并装箱。
    pub fn entry(
        &mut self,
        ch: char,
        size: f32,
        rasterizer: &mut dyn GlyphRasterizer,
    ) -> Option<AtlasEntry> {
        let key = GlyphKey {
            ch,
            size: (size * 16.0).round() as u32,
        };
        if let Some(cached) = self.entries.get(&key) {
            return *cached;
        }
        let entry = rasterizer
            .rasterize(ch, size)
            .and_then(|glyph| self.insert(&glyph));
        self.entries.insert(key, entry);
        entry
    }

    fn insert(&mut self, glyph: &RasterizedGlyph) -> Option<AtlasEntry> {
        let advance = glyph.advance;
        if glyph.width == 0 || glyph.height == 0 || glyph.coverage.is_empty() {
            // 空格等无墨迹字形：只记步进，不占图集。
            return Some(AtlasEntry {
                uv: [0.0; 4],
                width: 0.0,
                height: 0.0,
                offset_x: 0.0,
                offset_y: 0.0,
                advance,
            });
        }
        let (x, y) = match self.allocate(glyph.width, glyph.height) {
            Some(slot) => slot,
            None => {
                self.clear();
                self.allocate(glyph.width, glyph.height)?
            }
        };
        let stride = glyph.width as usize;
        for row in 0..glyph.height as usize {
            let source = &glyph.coverage[row * stride..(row + 1) * stride];
            let start = (y as usize + row) * self.width as usize + x as usize;
            self.pixels[start..start + stride].copy_from_slice(source);
        }
        self.dirty = true;
        Some(AtlasEntry {
            uv: [
                x as f32 / self.width as f32,
                y as f32 / self.height as f32,
                (x + glyph.width) as f32 / self.width as f32,
                (y + glyph.height) as f32 / self.height as f32,
            ],
            width: glyph.width as f32,
            height: glyph.height as f32,
            offset_x: glyph.offset_x as f32,
            offset_y: glyph.offset_y as f32,
            advance,
        })
    }

    fn allocate(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        const PAD: u32 = 1;
        if self.shelf_x + width + PAD > self.width {
            self.shelf_x = 0;
            self.shelf_y += self.shelf_height + PAD;
            self.shelf_height = 0;
        }
        if self.shelf_y + height + PAD > self.height {
            return None;
        }
        let slot = (self.shelf_x, self.shelf_y);
        self.shelf_x += width + PAD;
        self.shelf_height = self.shelf_height.max(height);
        Some(slot)
    }

    /// 整体清空：缓存的 UV 全部失效，下一帧按需重新栅格化。
    fn clear(&mut self) {
        self.pixels.fill(0);
        self.entries.clear();
        self.shelf_x = 0;
        self.shelf_y = 0;
        self.shelf_height = 0;
        self.generation += 1;
        self.dirty = true;
    }
}

/// 文本样式：字号与颜色都来自主题令牌。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub color: Color,
}

/// 单行排版结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextMetrics {
    pub width: f32,
    pub height: f32,
    pub ascent: f32,
}

impl TextMetrics {
    pub fn baseline(&self, top: f32) -> f32 {
        top + self.ascent
    }
}

/// 文本渲染器：图集 + 栅格化器。
pub struct TextRenderer {
    atlas: Atlas,
    rasterizer: Box<dyn GlyphRasterizer>,
}

impl TextRenderer {
    pub fn new(rasterizer: Box<dyn GlyphRasterizer>, atlas_size: u32) -> Self {
        Self {
            atlas: Atlas::new(atlas_size),
            rasterizer: Box::new(IconAware {
                inner: rasterizer,
            }),
        }
    }

    pub fn atlas(&self) -> &Atlas {
        &self.atlas
    }

    pub fn atlas_mut(&mut self) -> &mut Atlas {
        &mut self.atlas
    }

    pub fn measure(&mut self, text: &str, size: f32) -> TextMetrics {
        let mut width = 0.0;
        for ch in text.chars() {
            width += self.advance(ch, size);
        }
        TextMetrics {
            width,
            height: self.rasterizer.line_height(size),
            ascent: self.rasterizer.ascent(size),
        }
    }

    /// 图标的行框度量：与同字号文字一致，图标盒在行框内垂直居中。
    pub fn icon_metrics(&mut self, size: f32) -> TextMetrics {
        TextMetrics {
            width: size,
            height: self.rasterizer.line_height(size),
            ascent: self.rasterizer.ascent(size),
        }
    }

    /// 画一个图标：`x` / `top` 是行框左上角，图标盒在行框内居中。
    pub fn draw_icon(
        &mut self,
        list: &mut DrawList,
        icon: Icon,
        x: f32,
        top: f32,
        size: f32,
        color: Color,
    ) -> TextMetrics {
        let mut buffer = [0u8; 4];
        let text = icon.glyph().encode_utf8(&mut buffer);
        self.draw(list, text, x, top, TextStyle { size, color }, None)
    }

    /// 在 `x` / `top` 处画一行字；`max_width` 超出时截断并加省略号。
    pub fn draw(
        &mut self,
        list: &mut DrawList,
        text: &str,
        x: f32,
        top: f32,
        style: TextStyle,
        max_width: Option<f32>,
    ) -> TextMetrics {
        let metrics = self.measure(text, style.size);
        let baseline = metrics.baseline(top);
        let mut pen = x;
        let mut glyphs = Vec::with_capacity(text.len());
        let limit = max_width.map(|limit| x + limit);
        let mut truncated = false;
        for ch in text.chars() {
            let Some(entry) = self.atlas.entry(ch, style.size, self.rasterizer.as_mut()) else {
                pen += style.size * MISSING_ADVANCE;
                continue;
            };
            if let Some(limit) = limit {
                if pen + entry.advance > limit && ch != ' ' {
                    truncated = true;
                    break;
                }
            }
            if entry.width > 0.0 && entry.height > 0.0 {
                glyphs.push(Glyph {
                    rect: Rect::new(
                        pen + entry.offset_x,
                        baseline + entry.offset_y,
                        entry.width,
                        entry.height,
                    ),
                    uv: entry.uv,
                });
            }
            pen += entry.advance;
        }
        if truncated {
            if let Some(entry) = self.atlas.entry('…', style.size, self.rasterizer.as_mut()) {
                if entry.width > 0.0 && entry.height > 0.0 {
                    glyphs.push(Glyph {
                        rect: Rect::new(
                            pen + entry.offset_x,
                            baseline + entry.offset_y,
                            entry.width,
                            entry.height,
                        ),
                        uv: entry.uv,
                    });
                }
                pen += entry.advance;
            }
        }
        if !glyphs.is_empty() {
            list.push_text(PaintText {
                color: style.color,
                atlas: ATLAS_TEXTURE,
                glyphs,
            });
        }
        TextMetrics {
            width: pen - x,
            height: metrics.height,
            ascent: metrics.ascent,
        }
    }

    fn advance(&mut self, ch: char, size: f32) -> f32 {
        self.atlas
            .entry(ch, size, self.rasterizer.as_mut())
            .map_or(size * MISSING_ADVANCE, |entry| entry.advance)
    }
}

/// 图标与文字共用同一张图集：私有区码位先交给图标光栅化器，其余交给平台字体。
struct IconAware {
    inner: Box<dyn GlyphRasterizer>,
}

impl GlyphRasterizer for IconAware {
    fn rasterize(&mut self, ch: char, size: f32) -> Option<RasterizedGlyph> {
        let Some(icon) = icons::icon_for_char(ch) else {
            return self.inner.rasterize(ch, size);
        };
        let mut glyph = icons::rasterize(icon, size)?;
        // 图标盒在行框里垂直居中：位图上边 = 行框顶 + (行高 - 字号) / 2，
        // 换成相对基线的偏移要再减去 ascent。
        let line_height = self.inner.line_height(size);
        let ascent = self.inner.ascent(size);
        glyph.offset_y += ((line_height - size) * 0.5 - ascent).round() as i32;
        Some(glyph)
    }

    fn line_height(&mut self, size: f32) -> f32 {
        self.inner.line_height(size)
    }

    fn ascent(&mut self, size: f32) -> f32 {
        self.inner.ascent(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 固定 8×8 方块字形：每个字符占 6 像素步进，位图 4×4。
    struct BlockRasterizer {
        rasterized: usize,
    }

    impl GlyphRasterizer for BlockRasterizer {
        fn rasterize(&mut self, ch: char, size: f32) -> Option<RasterizedGlyph> {
            self.rasterized += 1;
            if ch == ' ' {
                return Some(RasterizedGlyph {
                    width: 0,
                    height: 0,
                    offset_x: 0,
                    offset_y: 0,
                    coverage: Vec::new(),
                    advance: size * 0.25,
                });
            }
            Some(RasterizedGlyph {
                width: 4,
                height: 4,
                offset_x: 0,
                offset_y: -(size as i32) / 2,
                coverage: vec![255; 16],
                advance: size * 0.5,
            })
        }

        fn line_height(&mut self, size: f32) -> f32 {
            size * 1.25
        }

        fn ascent(&mut self, size: f32) -> f32 {
            size
        }
    }

    fn renderer() -> TextRenderer {
        TextRenderer::new(Box::new(BlockRasterizer { rasterized: 0 }), 64)
    }

    #[test]
    fn atlas_caches_and_marks_dirty_once() {
        let mut atlas = Atlas::new(64);
        let mut rasterizer = BlockRasterizer { rasterized: 0 };
        assert!(atlas.take_dirty());
        let first = atlas.entry('A', 16.0, &mut rasterizer).unwrap();
        assert!(atlas.take_dirty(), "新字形应标记图集为脏");
        assert_eq!(rasterizer.rasterized, 1);
        let second = atlas.entry('A', 16.0, &mut rasterizer).unwrap();
        assert_eq!(first, second);
        assert_eq!(rasterizer.rasterized, 1, "同一字形不应重复栅格化");
        assert!(!atlas.take_dirty());
        assert_eq!(atlas.glyph_count(), 1);
    }

    #[test]
    fn atlas_clears_when_full_and_keeps_rendering() {
        let mut atlas = Atlas::new(64);
        let mut rasterizer = BlockRasterizer { rasterized: 0 };
        // 64×64 图集装不下 400 个 4×4 字形，必然触发清空。
        for index in 0..400u32 {
            let ch = char::from_u32(0x4e00 + index).unwrap();
            assert!(atlas.entry(ch, 16.0, &mut rasterizer).is_some());
        }
        assert!(atlas.generation() > 0, "图集应至少清空一次");
        assert!(atlas.pixels().iter().any(|byte| *byte == 255));
    }

    #[test]
    fn whitespace_takes_no_atlas_space() {
        let mut atlas = Atlas::new(64);
        assert!(atlas.take_dirty(), "新建图集应待上传");
        let mut rasterizer = BlockRasterizer { rasterized: 0 };
        let space = atlas.entry(' ', 16.0, &mut rasterizer).unwrap();
        assert_eq!(space.width, 0.0);
        assert_eq!(space.advance, 4.0);
        assert!(!atlas.take_dirty(), "空格不应弄脏图集");
    }

    #[test]
    fn measure_and_draw_advance_the_pen() {
        let mut renderer = renderer();
        let mut list = DrawList::new(Rect::new(0.0, 0.0, 800.0, 600.0));
        let metrics = renderer.measure("AB", 16.0);
        assert_eq!(metrics.width, 16.0);
        assert_eq!(metrics.height, 20.0);
        assert_eq!(metrics.ascent, 16.0);

        let style = TextStyle {
            size: 16.0,
            color: Color::WHITE,
        };
        let drawn = renderer.draw(&mut list, "AB", 10.0, 20.0, style, None);
        assert_eq!(drawn.width, 16.0);
        assert!(!list.is_empty());
    }

    #[test]
    fn truncation_appends_ellipsis() {
        let mut renderer = renderer();
        let mut list = DrawList::new(Rect::new(0.0, 0.0, 800.0, 600.0));
        let style = TextStyle {
            size: 16.0,
            color: Color::WHITE,
        };
        // 每个字符 8 像素步进：宽度上限 12 只放得下一个字符。
        let drawn = renderer.draw(&mut list, "ABCD", 0.0, 0.0, style, Some(12.0));
        assert!(drawn.width <= 12.0 + 8.0);
        assert!(renderer.atlas().glyph_count() >= 2);
    }

    #[test]
    fn missing_glyph_falls_back_to_half_em() {
        struct NoneRasterizer;
        impl GlyphRasterizer for NoneRasterizer {
            fn rasterize(&mut self, _ch: char, _size: f32) -> Option<RasterizedGlyph> {
                None
            }
            fn line_height(&mut self, size: f32) -> f32 {
                size
            }
            fn ascent(&mut self, size: f32) -> f32 {
                size
            }
        }
        let mut renderer = TextRenderer::new(Box::new(NoneRasterizer), 64);
        let mut list = DrawList::new(Rect::new(0.0, 0.0, 100.0, 100.0));
        let style = TextStyle {
            size: 20.0,
            color: Color::WHITE,
        };
        let metrics = renderer.draw(&mut list, "AB", 0.0, 0.0, style, None);
        assert_eq!(metrics.width, 20.0);
        assert!(list.is_empty(), "没有字形就不应产生绘制批次");
    }
}
