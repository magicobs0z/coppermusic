//! 平台无关渲染数据：DrawList、72 字节顶点、批次与内嵌着色器。
//!
//! D3D11 / GLES 后端只负责创建资源、上传纹理、按 [`Batch`] 提交 draw call。

pub mod anim;
pub mod anchor;
pub mod components;
pub mod i18n;
pub mod i18n_data;
pub mod icons;
pub mod icons_data;
pub mod shaders;
pub mod text;
pub mod theme;

pub const MAX_VERTICES: usize = 32 * 1024;
pub const MAX_INDICES: usize = 48 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color(pub [f32; 4]);

impl Color {
    pub const TRANSPARENT: Color = Color([0.0, 0.0, 0.0, 0.0]);
    pub const WHITE: Color = Color([1.0, 1.0, 1.0, 1.0]);

    pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        ])
    }

    pub fn with_alpha(mut self, alpha: f32) -> Self {
        self.0[3] = alpha.clamp(0.0, 1.0);
        self
    }
}

impl From<u32> for Color {
    /// `0xRRGGBB` 或 `0xAARRGGBB` 不透明色。
    fn from(value: u32) -> Self {
        let r = ((value >> 16) & 0xff) as u8;
        let g = ((value >> 8) & 0xff) as u8;
        let b = (value & 0xff) as u8;
        Color::rgba(r, g, b, 255)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn width(&self) -> f32 {
        self.w
    }

    pub const fn height(&self) -> f32 {
        self.h
    }

    pub const fn right(&self) -> f32 {
        self.x + self.w
    }

    pub const fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub const fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    /// 四边各内缩 `px`，尺寸不会变负。
    pub fn inset(&self, px: f32) -> Self {
        Self::new(
            self.x + px,
            self.y + px,
            (self.w - px * 2.0).max(0.0),
            (self.h - px * 2.0).max(0.0),
        )
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintRect {
    pub rect: Rect,
    /// 左上、右上、右下、左下。
    pub radius: [f32; 4],
    pub color: Color,
    pub border_width: f32,
    pub border_color: Color,
    /// 投影扩散尺寸；0 表示不投影。
    pub shadow: f32,
    /// 投影浓度。
    pub shadow_alpha: f32,
    /// 投影偏移（x 向右、y 向下）。
    pub shadow_offset: [f32; 2],
    /// 是否只把投影画在形状外侧（true = 像 CSS box-shadow，内部不被压暗）。
    pub shadow_outside: bool,
}

impl PaintRect {
    pub fn filled(rect: Rect, radius: f32, color: Color) -> Self {
        Self {
            rect,
            radius: [radius; 4],
            color,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
            shadow: 0.0,
            shadow_alpha: 0.0,
            shadow_offset: [0.0, 0.0],
            shadow_outside: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintImage {
    pub rect: Rect,
    pub uv: [f32; 4],
    pub radius: f32,
    pub tint: Color,
    pub opacity: f32,
    pub texture: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// 目标位置与尺寸（像素）。
    pub rect: Rect,
    /// 图集中的 UV。
    pub uv: [f32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaintText {
    pub color: Color,
    pub atlas: u32,
    pub glyphs: Vec<Glyph>,
}

/// 液态玻璃背景。后端采样两级模糊背景，按圆角 SDF 裁切并做染色、亮度上限、
/// 饱和度、斜面折射、色散与镜面高光。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintBlur {
    pub rect: Rect,
    pub radius: f32,
    /// 0 = 清透（轻度模糊），1 = 磨砂（高斯模糊层）。
    pub frost: f32,
    /// 边缘折射位移，逻辑像素。
    pub refraction: f32,
    /// 透镜斜面宽度，逻辑像素。
    pub bevel: f32,
    /// 色散强度（边缘 RGB 分离）。
    pub dispersion: f32,
    /// 背景亮度上限。
    pub max_luma: f32,
    /// 背景饱和度增强。
    pub saturation: f32,
    /// rgb 染色，a 为染色强度。
    pub tint: Color,
    pub opacity: f32,
    /// 高光强度。
    pub highlight: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Primitive {
    Rect(PaintRect),
    Image(PaintImage),
    Text(PaintText),
    Blur(PaintBlur),
    /// 压入一层裁剪矩形（与当前层求交）。
    Clip(Rect),
    /// 弹出最近一层裁剪矩形。
    PopClip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchKind {
    Ui,
    Image,
    Text,
    Blur,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Batch {
    pub kind: BatchKind,
    pub texture: u32,
    pub clip: Rect,
    pub index_start: u32,
    pub index_count: u32,
    pub base_vertex: i32,
}

/// 72 字节顶点：pos、uv、color、params、extra（半宽半高）、misc（玻璃参数）。
///
/// UI：`params = (中心 x, 中心 y, 圆角, 边框)`，`extra = (半宽, 半高)`。
/// 图片：`params = (圆角, 透明度, 中心 x, 中心 y)`，`uv = 图集 UV`。
/// 玻璃：`params = (中心 x, 中心 y, 圆角, 磨砂)`，`extra = (半宽, 半高)`，
/// `color = 染色`，`misc = (折射, 纱层, 不透明度, 扫光相位)`。
///
/// `misc` 单独占一个顶点属性，避免玻璃的四个标量挤占图集 UV。
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    pub params: [f32; 4],
    pub extra: [f32; 2],
    pub misc: [f32; 4],
}

pub struct DrawList {
    primitives: Vec<Primitive>,
    viewport: Rect,
}

impl Default for DrawList {
    fn default() -> Self {
        Self {
            primitives: Vec::with_capacity(512),
            viewport: Rect::new(0.0, 0.0, 1920.0, 1080.0),
        }
    }
}

impl DrawList {
    pub fn new(viewport: Rect) -> Self {
        Self {
            primitives: Vec::with_capacity(512),
            viewport,
        }
    }

    pub fn set_viewport(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }

    pub fn viewport(&self) -> Rect {
        self.viewport
    }

    /// 每帧复用：保留容量，不释放堆内存。
    pub fn reset(&mut self) {
        self.primitives.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.primitives.is_empty()
    }

    pub fn push_rect(&mut self, rect: PaintRect) {
        if rect.rect.w <= 0.0 || rect.rect.h <= 0.0 {
            return;
        }
        // 圆角按 SDF 计算：超过短边一半后整块会被判成在形状外，胶囊必须夹到短边一半。
        let limit = (rect.rect.w.min(rect.rect.h) * 0.5).max(0.0);
        let mut rect = rect;
        for radius in rect.radius.iter_mut() {
            *radius = radius.clamp(0.0, limit);
        }
        self.primitives.push(Primitive::Rect(rect));
    }

    pub fn push_image(&mut self, image: PaintImage) {
        if image.rect.w <= 0.0 || image.rect.h <= 0.0 {
            return;
        }
        self.primitives.push(Primitive::Image(image));
    }

    pub fn push_text(&mut self, text: PaintText) {
        if text.glyphs.is_empty() {
            return;
        }
        self.primitives.push(Primitive::Text(text));
    }

    pub fn push_blur(&mut self, blur: PaintBlur) {
        if blur.rect.w <= 0.0 || blur.rect.h <= 0.0 {
            return;
        }
        self.primitives.push(Primitive::Blur(blur));
    }

    pub fn push_clip(&mut self, rect: Rect) {
        self.primitives.push(Primitive::Clip(rect));
    }

    /// 弹出最近一层裁剪；没有可弹的层时由 [`DrawList::build`] 忽略。
    pub fn pop_clip(&mut self) {
        self.primitives.push(Primitive::PopClip);
    }

    pub fn primitives(&self) -> &[Primitive] {
        &self.primitives
    }

    pub fn capacity(&self) -> usize {
        self.primitives.capacity()
    }

    /// 生成顶点/索引并返回批次。`vertices`/`indices` 由后端复用。
    pub fn build(&self, vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>) -> Vec<Batch> {
        vertices.clear();
        indices.clear();
        let mut batches: Vec<Batch> = Vec::with_capacity(32);
        let mut clip = self.viewport;
        let mut stack: Vec<Rect> = Vec::new();
        let mut current: Option<Batch> = None;

        for primitive in &self.primitives {
            match primitive {
                Primitive::Clip(rect) => {
                    flush(&mut current, &mut batches);
                    stack.push(clip);
                    clip = intersect(clip, *rect);
                    continue;
                }
                Primitive::PopClip => {
                    flush(&mut current, &mut batches);
                    if let Some(previous) = stack.pop() {
                        clip = previous;
                    }
                    continue;
                }
                Primitive::Rect(rect) => {
                    // 描边矩形：顶点色用描边色，着色器按边框宽度只画内描边环。
                    let color = if rect.border_width > 0.0 {
                        rect.border_color
                    } else {
                        rect.color
                    };
                    // 阴影画在形状外侧，quad 必须外扩，否则会被裁掉。
                    let shadow_pad = if rect.shadow > 0.0 {
                        rect.shadow
                            + rect.shadow_offset[0].abs().max(rect.shadow_offset[1].abs())
                    } else {
                        0.0
                    };
                    let pad = shadow_pad + rect.border_width;
                    let quad = Rect::new(
                        rect.rect.x - pad,
                        rect.rect.y - pad,
                        rect.rect.w + pad * 2.0,
                        rect.rect.h + pad * 2.0,
                    );
                    emit_quad(
                        vertices,
                        indices,
                        quad,
                        [rect.shadow_offset[0], 0.0, 0.0, 0.0],
                        color,
                        [
                            rect.rect.x + rect.rect.w * 0.5,
                            rect.rect.y + rect.rect.h * 0.5,
                            rect.radius[0],
                            rect.border_width,
                        ],
                        [rect.rect.w * 0.5, rect.rect.h * 0.5],
                        [
                            rect.shadow,
                            rect.shadow_offset[1],
                            rect.shadow_alpha,
                            if rect.shadow_outside { 1.0 } else { 0.0 },
                        ],
                        &mut current,
                        &mut batches,
                        BatchKind::Ui,
                        0,
                        clip,
                    );
                }
                Primitive::Blur(blur) => {
                    emit_quad(
                        vertices,
                        indices,
                        blur.rect,
                        [blur.max_luma, blur.saturation, 0.0, 0.0],
                        blur.tint,
                        [
                            blur.rect.x + blur.rect.w * 0.5,
                            blur.rect.y + blur.rect.h * 0.5,
                            blur.radius,
                            blur.frost,
                        ],
                        [blur.rect.w * 0.5, blur.rect.h * 0.5],
                        [blur.refraction, blur.bevel, blur.dispersion, blur.opacity],
                        &mut current,
                        &mut batches,
                        BatchKind::Blur,
                        0,
                        clip,
                    );
                }
                Primitive::Image(image) => {
                    emit_quad(
                        vertices,
                        indices,
                        image.rect,
                        image.uv,
                        image.tint.with_alpha(image.opacity),
                        [
                            image.radius,
                            image.opacity,
                            image.rect.x + image.rect.w * 0.5,
                            image.rect.y + image.rect.h * 0.5,
                        ],
                        [image.rect.w * 0.5, image.rect.h * 0.5],
                        [0.0; 4],
                        &mut current,
                        &mut batches,
                        BatchKind::Image,
                        image.texture,
                        clip,
                    );
                }
                Primitive::Text(text) => {
                    for glyph in &text.glyphs {
                        emit_quad(
                            vertices,
                            indices,
                            glyph.rect,
                            glyph.uv,
                            text.color,
                            [0.0; 4],
                            [glyph.rect.w * 0.5, glyph.rect.h * 0.5],
                            [0.0; 4],
                            &mut current,
                            &mut batches,
                            BatchKind::Text,
                            text.atlas,
                            clip,
                        );
                    }
                }
            }
        }
        flush(&mut current, &mut batches);
        batches
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_quad(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    rect: Rect,
    uv: [f32; 4],
    color: Color,
    params: [f32; 4],
    extra: [f32; 2],
    misc: [f32; 4],
    current: &mut Option<Batch>,
    batches: &mut Vec<Batch>,
    kind: BatchKind,
    texture: u32,
    clip: Rect,
) {
    if vertices.len() + 4 > MAX_VERTICES || indices.len() + 6 > MAX_INDICES {
        return;
    }
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.x + rect.w;
    let y1 = rect.y + rect.h;
    let (u0, v0, u1, v1) = (uv[0], uv[1], uv[2], uv[3]);
    vertices.extend_from_slice(&[
        Vertex {
            pos: [x0, y0],
            uv: [u0, v0],
            color: color.0,
            params,
            extra,
            misc,
        },
        Vertex {
            pos: [x1, y0],
            uv: [u1, v0],
            color: color.0,
            params,
            extra,
            misc,
        },
        Vertex {
            pos: [x1, y1],
            uv: [u1, v1],
            color: color.0,
            params,
            extra,
            misc,
        },
        Vertex {
            pos: [x0, y1],
            uv: [u0, v1],
            color: color.0,
            params,
            extra,
            misc,
        },
    ]);
    let index_base = indices.len() as u32;
    indices.extend_from_slice(&[
        index_base,
        index_base + 1,
        index_base + 2,
        index_base,
        index_base + 2,
        index_base + 3,
    ]);

    match current {
        Some(batch) if batch.kind == kind && batch.texture == texture && batch.clip == clip => {
            batch.index_count += 6;
        }
        _ => {
            flush(current, batches);
            *current = Some(Batch {
                kind,
                texture,
                clip,
                index_start: index_base,
                index_count: 6,
                base_vertex: 0,
            });
        }
    }
}

fn flush(current: &mut Option<Batch>, batches: &mut Vec<Batch>) {
    if let Some(batch) = current.take() {
        batches.push(batch);
    }
}

/// 两矩形求交；不相交时返回零尺寸矩形（裁剪后什么都不画）。
fn intersect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceInfo {
    pub width: u32,
    pub height: u32,
    pub dpi_scale: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextureImage {
    pub width: u32,
    pub height: u32,
    /// RGBA8。
    pub rgba: Vec<u8>,
}

/// 各平台后端共用的提交接口。
pub trait GfxBackend {
    fn begin(&mut self, surface: SurfaceInfo) -> bool;
    fn submit(&mut self, list: &DrawList);
    fn upload_texture(&mut self, id: u32, image: &TextureImage);
    fn end(&mut self);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn vertex_layout_is_stable() {
        assert_eq!(size_of::<Vertex>(), 72);
        assert_eq!(size_of::<[f32; 18]>(), 72);
    }

    #[test]
    fn batches_merge_same_kind_and_split_on_clip() {
        let mut list = DrawList::default();
        list.push_rect(PaintRect::filled(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            4.0,
            Color::WHITE,
        ));
        list.push_rect(PaintRect::filled(
            Rect::new(10.0, 0.0, 10.0, 10.0),
            4.0,
            Color::WHITE,
        ));
        list.push_clip(Rect::new(0.0, 0.0, 100.0, 100.0));
        list.push_image(PaintImage {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            radius: 0.0,
            tint: Color::WHITE,
            opacity: 1.0,
            texture: 3,
        });
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let batches = list.build(&mut vertices, &mut indices);
        assert_eq!(vertices.len(), 12);
        assert_eq!(indices.len(), 18);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].kind, BatchKind::Ui);
        assert_eq!(batches[0].index_count, 12);
        assert_eq!(batches[1].kind, BatchKind::Image);
        assert_eq!(batches[1].texture, 3);
    }

    #[test]
    fn clip_stack_intersects_and_pops() {
        let mut list = DrawList::default();
        list.push_clip(Rect::new(0.0, 0.0, 100.0, 100.0));
        list.push_clip(Rect::new(50.0, 50.0, 100.0, 100.0));
        list.push_rect(PaintRect::filled(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            0.0,
            Color::WHITE,
        ));
        list.pop_clip();
        list.push_rect(PaintRect::filled(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            0.0,
            Color::WHITE,
        ));
        list.pop_clip();
        list.push_rect(PaintRect::filled(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            0.0,
            Color::WHITE,
        ));
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let batches = list.build(&mut vertices, &mut indices);
        assert_eq!(batches.len(), 3, "每层裁剪各自成批");
        assert_eq!(batches[0].clip, Rect::new(50.0, 50.0, 50.0, 50.0));
        assert_eq!(batches[1].clip, Rect::new(0.0, 0.0, 100.0, 100.0));
        assert_eq!(batches[2].clip, list.viewport());
    }

    #[test]
    fn clip_to_nothing_keeps_batches_but_draws_nothing_visible() {
        let mut list = DrawList::default();
        list.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        list.push_clip(Rect::new(100.0, 100.0, 10.0, 10.0));
        list.push_rect(PaintRect::filled(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            0.0,
            Color::WHITE,
        ));
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let batches = list.build(&mut vertices, &mut indices);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].clip.w, 0.0);
        assert_eq!(batches[0].clip.h, 0.0);
    }

    #[test]
    fn capsule_radius_is_clamped_to_half_the_short_side() {
        let mut list = DrawList::default();
        list.push_rect(PaintRect::filled(
            Rect::new(0.0, 0.0, 168.0, 34.0),
            999.0,
            Color::WHITE,
        ));
        let crate::Primitive::Rect(rect) = &list.primitives()[0] else {
            panic!("应是矩形图元");
        };
        assert_eq!(rect.radius, [17.0; 4]);
    }

    #[test]
    fn reset_keeps_capacity() {
        let mut list = DrawList::default();
        for _ in 0..64 {
            list.push_rect(PaintRect::filled(
                Rect::new(0.0, 0.0, 1.0, 1.0),
                0.0,
                Color::WHITE,
            ));
        }
        let capacity = list.capacity();
        list.reset();
        assert!(list.is_empty());
        assert!(list.capacity() >= capacity);
    }

    #[test]
    fn rejects_overflow_without_panic() {
        let mut list = DrawList::default();
        let mut text = PaintText {
            color: Color::WHITE,
            atlas: 1,
            glyphs: Vec::new(),
        };
        let glyphs = MAX_VERTICES / 4 + 16;
        text.glyphs = (0..glyphs)
            .map(|_| Glyph {
                rect: Rect::new(0.0, 0.0, 1.0, 1.0),
                uv: [0.0, 0.0, 1.0, 1.0],
            })
            .collect();
        list.push_text(text);
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let _ = list.build(&mut vertices, &mut indices);
        assert!(vertices.len() <= MAX_VERTICES);
        assert!(indices.len() <= MAX_INDICES);
    }
}
