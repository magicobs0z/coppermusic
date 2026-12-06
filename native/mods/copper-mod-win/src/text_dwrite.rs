//! DirectWrite 字形栅格化器：模组自带 Inter + 游戏 CJK 回退。
//!
//! 字体候选路径按顺序尝试：
//! - `<模块>/mods/fonts/Inter-Regular-cut.ttf`（随包分发，OFL 许可）；
//! - `<游戏目录>/data/fonts/Mojangles.ttf`（Inter 缺失时退回）；
//! - CJK 回退 `data/gui/dist/hbui/fonts/NotoSansSC-Regular-*.otf`
//!   （找不到时退到 `NotoSansMerged-Regular-*.ttf`）。
//!
//! 字形位图用 `IDWriteGlyphRunAnalysis` 的 1x1 灰度纹理，直接进图集，
//! 不需要 D2D 设备，也不会与游戏的 D3D 上下文互相干扰。

use copper_mod_render::text::{GlyphRasterizer, RasterizedGlyph};
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::FALSE;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory2, IDWriteFactory3, IDWriteFontFace, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_METRICS1, DWRITE_FONT_SIMULATIONS_NONE, DWRITE_GLYPH_METRICS, DWRITE_GLYPH_OFFSET,
    DWRITE_GLYPH_RUN, DWRITE_GRID_FIT_MODE_DISABLED, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_RENDERING_MODE_NATURAL, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, DWRITE_TEXTURE_ALIASED_1x1,
};

/// 一个已加载的字体面及其换算系数。
struct Face {
    face: IDWriteFontFace,
    em: f32,
    ascent: f32,
    descent: f32,
    line_gap: f32,
}

impl Face {
    fn line_height(&self, size: f32) -> f32 {
        (self.ascent + self.descent + self.line_gap) * size / self.em
    }

    fn ascent(&self, size: f32) -> f32 {
        self.ascent * size / self.em
    }
}

pub struct DWriteRasterizer {
    factory: IDWriteFactory2,
    primary: Option<Face>,
    fallback: Option<Face>,
}

// 栅格化器只在渲染线程的全局槽里使用，且始终被互斥锁包住。
unsafe impl Send for DWriteRasterizer {}

impl DWriteRasterizer {
    /// 创建栅格化器；字体全部缺失时返回 `None`（覆盖层降级为不画字）。
    pub fn new() -> Option<Self> {
        let factory: IDWriteFactory3 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
        let game_dir = game_dir()?;
        // <module>/mods/windows-x86_64/<dll> → <module>
        let module_dir = crate::module_dll_path().and_then(|dll| {
            dll.parent()?.parent()?.parent().map(|path| path.to_path_buf())
        });
        // 拉丁主字体优先用模组自带的 Inter（OFL），缺失时退回游戏内置 Mojangles。
        let primary = ["Inter-Regular-cut.ttf", "Mojangles.ttf"]
            .iter()
            .find_map(|name| {
                face_candidates(module_dir.as_deref(), &game_dir, name)
                    .into_iter()
                    .find_map(|path| load_face(&factory, &path))
            });
        let fallback = fallback_font_path(&game_dir).and_then(|path| load_face(&factory, &path));
        if primary.is_none() && fallback.is_none() {
            crate::diag::log(&format!(
                "文本：未找到可用字体（game_dir={}）",
                game_dir.display()
            ));
            return None;
        }
        crate::diag::log(&format!(
            "文本：主字体 {}，CJK 回退 {}",
            primary.is_some(),
            fallback.is_some()
        ));
        Some(Self {
            factory: factory.cast().ok()?,
            primary,
            fallback,
        })
    }

    /// 选字体并取字形索引：主字体没有该字符（索引 0）时退到 CJK 回退字体。
    fn pick(&self, ch: char) -> Option<(&Face, u16)> {
        for face in [self.primary.as_ref(), self.fallback.as_ref()].into_iter().flatten() {
            if let Some(index) = glyph_index(&face.face, ch) {
                return Some((face, index));
            }
        }
        None
    }

    fn metrics_face(&self) -> Option<&Face> {
        self.primary.as_ref().or(self.fallback.as_ref())
    }
}

fn glyph_index(face: &IDWriteFontFace, ch: char) -> Option<u16> {
    let codepoint = ch as u32;
    let mut index = 0u16;
    unsafe { face.GetGlyphIndices(&codepoint, 1, &mut index) }.ok()?;
    (index != 0).then_some(index)
}

impl GlyphRasterizer for DWriteRasterizer {
    fn rasterize(&mut self, ch: char, size: f32) -> Option<RasterizedGlyph> {
        let (face, index) = self.pick(ch)?;
        unsafe {
            let mut metrics = DWRITE_GLYPH_METRICS::default();
            face.face
                .GetDesignGlyphMetrics(&index, 1, &mut metrics, false)
                .ok()?;
            let advance = metrics.advanceWidth as f32 * size / face.em;
            let advances = [advance];
            let offsets = [DWRITE_GLYPH_OFFSET::default()];
            let run = DWRITE_GLYPH_RUN {
                fontFace: ManuallyDrop::new(Some(face.face.clone())),
                fontEmSize: size,
                glyphCount: 1,
                glyphIndices: &index,
                glyphAdvances: advances.as_ptr(),
                glyphOffsets: offsets.as_ptr(),
                isSideways: FALSE,
                bidiLevel: 0,
            };
            let analysis = self
                .factory
                .CreateGlyphRunAnalysis(
                    &run,
                    None,
                    DWRITE_RENDERING_MODE_NATURAL,
                    DWRITE_MEASURING_MODE_NATURAL,
                    DWRITE_GRID_FIT_MODE_DISABLED,
                    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                    0.0,
                    0.0,
                )
                .ok()?;
            let bounds = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1).ok()?;
            let width = (bounds.right - bounds.left).max(0) as u32;
            let height = (bounds.bottom - bounds.top).max(0) as u32;
            if width == 0 || height == 0 {
                return Some(RasterizedGlyph {
                    width: 0,
                    height: 0,
                    offset_x: 0,
                    offset_y: 0,
                    coverage: Vec::new(),
                    advance,
                });
            }
            let mut coverage = vec![0u8; (width * height) as usize];
            analysis
                .CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &bounds, &mut coverage)
                .ok()?;
            Some(RasterizedGlyph {
                width,
                height,
                offset_x: bounds.left,
                offset_y: bounds.top,
                coverage,
                advance,
            })
        }
    }

    fn line_height(&mut self, size: f32) -> f32 {
        self.metrics_face().map_or(size * 1.25, |face| face.line_height(size))
    }

    fn ascent(&mut self, size: f32) -> f32 {
        self.metrics_face().map_or(size, |face| face.ascent(size))
    }
}

fn load_face(factory: &IDWriteFactory3, path: &Path) -> Option<Face> {
    if !path.is_file() {
        return None;
    }
    unsafe {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let file = factory
            .CreateFontFileReference(PCWSTR(wide.as_ptr()), None)
            .ok()?;
        let reference = factory
            .CreateFontFaceReference(&file, 0, DWRITE_FONT_SIMULATIONS_NONE)
            .ok()?;
        let face = reference.CreateFontFace().ok()?;
        let mut metrics = DWRITE_FONT_METRICS1::default();
        face.GetMetrics(&mut metrics);
        let base = metrics.Base;
        if base.designUnitsPerEm == 0 {
            return None;
        }
        Some(Face {
            face: face.into(),
            em: base.designUnitsPerEm as f32,
            ascent: base.ascent as f32,
            descent: base.descent as f32,
            line_gap: base.lineGap as f32,
        })
    }
}

/// 字体候选路径：模组目录（打包分发）→ 游戏目录（内置字体）→ 可执行文件同目录（独立验证程序）。
fn face_candidates(module_dir: Option<&Path>, game_dir: &Path, name: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(module) = module_dir {
        // 模块解压布局：<module>/mods/windows-x86_64/<dll>，字体在 <module>/mods/fonts。
        paths.push(module.join("mods/fonts").join(name));
        paths.push(module.join("fonts").join(name));
        paths.push(module.join("assets/fonts").join(name));
    }
    paths.push(game_dir.join("data/fonts").join(name));
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|dir| dir.to_path_buf()))
    {
        paths.push(exe_dir.join("fonts").join(name));
        paths.push(exe_dir.join("data/fonts").join(name));
    }
    paths
}

/// CJK 回退字体：先 `NotoSansSC-Regular-*`，再 `NotoSansMerged-Regular-*`。
fn fallback_font_path(game_dir: &Path) -> Option<PathBuf> {
    let dir = game_dir.join("data/gui/dist/hbui/fonts");
    let entries = std::fs::read_dir(&dir).ok()?;
    let mut merged: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if name.starts_with("NotoSansSC-Regular-") && name.ends_with(".otf") {
            return Some(path);
        }
        if name.starts_with("NotoSansMerged-Regular-") && name.ends_with(".ttf") {
            merged = Some(path);
        }
    }
    merged
}

/// 当前进程（游戏本体）所在目录。
fn game_dir() -> Option<PathBuf> {
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    let mut buffer = vec![0u16; 512];
    let length = unsafe { GetModuleFileNameW(None, &mut buffer) } as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    let path = PathBuf::from(String::from_utf16_lossy(&buffer[..length]));
    path.parent().map(Path::to_path_buf)
}
