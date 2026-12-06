//! 渲染线程的全局文本渲染器。
//!
//! 字形图集与栅格化器只在渲染线程使用；这里用一把互斥锁包住，既让场景构建
//! （画字）能拿到它，也让 GPU 层能在图集变脏时整张上传。

use copper_mod_render::text::{GlyphRasterizer, RasterizedGlyph, TextRenderer};
use std::sync::{Mutex, OnceLock};

/// 图集边长：1024×1024 的 R8 纹理足够覆盖中英文混排的常用字。
const ATLAS_SIZE: u32 = 1024;

static RENDERER: OnceLock<Mutex<Option<TextRenderer>>> = OnceLock::new();

/// 字体不可用时的降级栅格化器：不产出任何字形，面板照常绘制，只是不显示文字。
struct NullRasterizer;

impl GlyphRasterizer for NullRasterizer {
    fn rasterize(&mut self, _ch: char, _size: f32) -> Option<RasterizedGlyph> {
        None
    }

    fn line_height(&mut self, size: f32) -> f32 {
        size * 1.25
    }

    fn ascent(&mut self, size: f32) -> f32 {
        size
    }
}

/// 取得渲染器并执行 `f`。
pub fn with_renderer<R>(f: impl FnOnce(&mut TextRenderer) -> R) -> Option<R> {
    let slot = RENDERER.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.is_none() {
        let rasterizer: Box<dyn GlyphRasterizer> = match crate::text_dwrite::DWriteRasterizer::new()
        {
            Some(rasterizer) => Box::new(rasterizer),
            None => Box::new(NullRasterizer),
        };
        *guard = Some(TextRenderer::new(rasterizer, ATLAS_SIZE));
    }
    guard.as_mut().map(f)
}

/// 图集变脏时返回一份像素快照供 GPU 层上传，否则返回 `None`。
pub fn take_atlas_upload() -> Option<(u32, u32, Vec<u8>)> {
    with_renderer(|renderer| {
        let atlas = renderer.atlas_mut();
        if !atlas.take_dirty() {
            return None;
        }
        Some((atlas.width(), atlas.height(), atlas.pixels().to_vec()))
    })
    .flatten()
}
