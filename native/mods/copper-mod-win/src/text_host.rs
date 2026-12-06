//! 渲染线程的全局文本渲染器。
//!
//! 字形图集与栅格化器只在渲染线程使用；这里用一把互斥锁包住，既让场景构建
//! （画字）能拿到它，也让 GPU 层能在图集变脏时整张上传。

use copper_mod_render::text::TextRenderer;
use std::sync::{Mutex, OnceLock};

/// 图集边长：1024×1024 的 R8 纹理足够覆盖中英文混排的常用字。
const ATLAS_SIZE: u32 = 1024;

static RENDERER: OnceLock<Mutex<Option<TextRenderer>>> = OnceLock::new();

/// 取得渲染器并执行 `f`；字体不可用时返回 `None`（调用方跳过文本绘制）。
pub fn with_renderer<R>(f: impl FnOnce(&mut TextRenderer) -> R) -> Option<R> {
    let slot = RENDERER.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.is_none() {
        *guard = crate::text_dwrite::DWriteRasterizer::new()
            .map(|rasterizer| TextRenderer::new(Box::new(rasterizer), ATLAS_SIZE));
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
