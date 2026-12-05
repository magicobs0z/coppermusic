//! GLES 3.0 后端：与 D3D11 共用 DrawList 与着色器语义。

use copper_mod_core::ModCore;
use copper_mod_render::shaders::{
    GLSL_ES300_BLUR_FS, GLSL_ES300_TEXTURE_FS, GLSL_ES300_TEXT_FS, GLSL_ES300_UI_FS, GLSL_ES300_VS,
};
use copper_mod_render::{
    BatchKind, Color, DrawList, PaintBlur, PaintImage, PaintRect, Rect, Vertex,
};
use glow::HasContext;
use std::sync::Mutex;

struct GlBackend {
    program_ui: glow::Program,
    program_text: glow::Program,
    program_texture: glow::Program,
    program_blur: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ibo: glow::Buffer,
    cover: Option<glow::Texture>,
    cover_hash: u64,
    blur_texture: Option<glow::Texture>,
    blur_size: (i32, i32),
}

static BACKEND: Mutex<Option<GlBackend>> = Mutex::new(None);

/// 由 EGL 钩子在 `eglSwapBuffers` 前调用。
pub fn render(gl: &glow::Context, width: i32, height: i32, core: &ModCore) {
    if width <= 0 || height <= 0 {
        return;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        render_inner(gl, width, height, core)
    }));
    if result.is_err() {
        eprintln!("[copper-mod] GLES 渲染 panic，本帧跳过");
    }
}

unsafe fn render_inner(gl: &glow::Context, width: i32, height: i32, core: &ModCore) {
    let mut slot = match BACKEND.lock() {
        Ok(slot) => slot,
        Err(poisoned) => poisoned.into_inner(),
    };
    if slot.is_none() {
        match GlBackend::new(gl) {
            Ok(backend) => *slot = Some(backend),
            Err(error) => {
                eprintln!("[copper-mod] GLES 初始化失败: {error}");
                return;
            }
        }
    }
    let Some(backend) = slot.as_mut() else {
        return;
    };
    backend.draw(gl, width, height, core);
}

impl GlBackend {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        let program_ui = link(gl, GLSL_ES300_VS, GLSL_ES300_UI_FS, "ui")?;
        let program_text = link(gl, GLSL_ES300_VS, GLSL_ES300_TEXT_FS, "text")?;
        let program_texture = link(gl, GLSL_ES300_VS, GLSL_ES300_TEXTURE_FS, "texture")?;
        let program_blur = link(gl, GLSL_ES300_VS, GLSL_ES300_BLUR_FS, "blur")?;

        let vao = gl
            .create_vertex_array()
            .map_err(|error| format!("create_vertex_array: {error}"))?;
        gl.bind_vertex_array(Some(vao));
        let vbo = gl
            .create_buffer()
            .map_err(|error| format!("create_buffer: {error}"))?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_size(glow::ARRAY_BUFFER, 0, glow::DYNAMIC_DRAW);
        let stride = std::mem::size_of::<Vertex>() as i32;
        for (index, (size, offset)) in [(2, 0), (2, 8), (4, 16), (4, 32), (2, 48), (4, 56)]
            .into_iter()
            .enumerate()
        {
            gl.enable_vertex_attrib_array(index as u32);
            gl.vertex_attrib_pointer_f32(index as u32, size, glow::FLOAT, false, stride, offset);
        }
        let ibo = gl
            .create_buffer()
            .map_err(|error| format!("create_buffer: {error}"))?;
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
        let mut indices = Vec::with_capacity(copper_mod_render::MAX_INDICES);
        for quad in 0..(copper_mod_render::MAX_VERTICES / 4) {
            let base = (quad * 4) as u32;
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        let bytes = std::slice::from_raw_parts(
            indices.as_ptr() as *const u8,
            indices.len() * std::mem::size_of::<u32>(),
        );
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
        gl.bind_vertex_array(None);

        Ok(Self {
            program_ui,
            program_text,
            program_texture,
            program_blur,
            vao,
            vbo,
            ibo,
            cover: None,
            cover_hash: 0,
            blur_texture: None,
            blur_size: (0, 0),
        })
    }

    unsafe fn draw(&mut self, gl: &glow::Context, width: i32, height: i32, core: &ModCore) {
        // 保存游戏 GL 状态。
        let old_program = gl.get_parameter_i32(glow::CURRENT_PROGRAM);
        let old_vao = gl.get_parameter_i32(glow::VERTEX_ARRAY_BINDING);
        let old_buffer = gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING);
        let old_fbo = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
        let old_texture = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
        let old_active = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
        let old_blend = gl.get_parameter_i32(glow::BLEND) != 0;
        let old_scissor = gl.get_parameter_i32(glow::SCISSOR_TEST) != 0;
        let mut viewport = [0i32; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);

        let list = build_list(core, width as f32, height as f32);
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let batches = list.build(&mut vertices, &mut indices);
        if batches.is_empty() {
            return;
        }
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.active_texture(glow::TEXTURE0);
        self.upload_cover(gl, core);
        self.upload_blur(gl, width, height);

        gl.viewport(0, 0, width, height);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.enable(glow::BLEND);
        gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_vertex_array(Some(self.vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
        let bytes = std::slice::from_raw_parts(
            vertices.as_ptr() as *const u8,
            vertices.len() * std::mem::size_of::<Vertex>(),
        );
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ibo));

        for batch in &batches {
            let (program, texture) = match batch.kind {
                BatchKind::Ui => (self.program_ui, None),
                BatchKind::Text => (self.program_text, self.cover),
                BatchKind::Image => (self.program_texture, self.cover),
                BatchKind::Blur => (self.program_blur, self.blur_texture),
            };
            // 图片/文本没有纹理时跳过，避免采样未绑定纹理。
            if matches!(batch.kind, BatchKind::Image | BatchKind::Text) && texture.is_none() {
                continue;
            }
            gl.use_program(Some(program));
            if let Some(location) = gl.get_uniform_location(program, "u_viewport") {
                gl.uniform_2_f32(Some(&location), width as f32, height as f32);
            }
            if let Some(location) = gl.get_uniform_location(program, "u_atlas") {
                gl.uniform_1_i32(Some(&location), 0);
            }
            if let Some(location) = gl.get_uniform_location(program, "u_image") {
                gl.uniform_1_i32(Some(&location), 0);
            }
            if batch.kind == BatchKind::Blur {
                if let Some(location) = gl.get_uniform_location(program, "u_direction") {
                    gl.uniform_2_f32(Some(&location), 1.0, 1.0);
                }
                if let Some(location) = gl.get_uniform_location(program, "u_texel") {
                    gl.uniform_2_f32(Some(&location), 1.0 / width as f32, 1.0 / height as f32);
                }
            }
            gl.bind_texture(glow::TEXTURE_2D, texture);
            let clip = batch.clip;
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(
                clip.x as i32,
                height - (clip.y + clip.h) as i32,
                clip.w as i32,
                clip.h as i32,
            );
            gl.draw_elements(
                glow::TRIANGLES,
                batch.index_count as i32,
                glow::UNSIGNED_INT,
                batch.index_start as i32 * 4,
            );
        }

        // 恢复游戏 GL 状态。
        let nz = std::num::NonZeroU32::new;
        gl.bind_vertex_array(nz(old_vao.max(0) as u32).map(glow::NativeVertexArray));
        gl.bind_buffer(
            glow::ARRAY_BUFFER,
            nz(old_buffer.max(0) as u32).map(glow::NativeBuffer),
        );
        gl.bind_framebuffer(
            glow::FRAMEBUFFER,
            nz(old_fbo.max(0) as u32).map(glow::NativeFramebuffer),
        );
        gl.active_texture(old_active as u32);
        gl.bind_texture(
            glow::TEXTURE_2D,
            nz(old_texture.max(0) as u32).map(glow::NativeTexture),
        );
        gl.use_program(nz(old_program.max(0) as u32).map(glow::NativeProgram));
        gl.viewport(viewport[0], viewport[1], viewport[2], viewport[3]);
        if old_blend {
            gl.enable(glow::BLEND);
        } else {
            gl.disable(glow::BLEND);
        }
        if old_scissor {
            gl.enable(glow::SCISSOR_TEST);
        } else {
            gl.disable(glow::SCISSOR_TEST);
        }
    }

    unsafe fn upload_cover(&mut self, gl: &glow::Context, core: &ModCore) {
        let Some(cover) = core.cover() else {
            return;
        };
        let (hash, image) = cover.as_ref();
        if *hash == self.cover_hash && self.cover.is_some() {
            return;
        }
        let rgba = bgra_to_rgba(&image.bgra);
        let texture = match self.cover {
            Some(texture) => texture,
            None => match gl.create_texture() {
                Ok(texture) => {
                    self.cover = Some(texture);
                    texture
                }
                Err(_) => return,
            },
        };
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            image.width as i32,
            image.height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            Some(&rgba),
        );
        self.cover_hash = *hash;
    }

    unsafe fn upload_blur(&mut self, gl: &glow::Context, width: i32, height: i32) {
        if self.blur_size == (width, height) && self.blur_texture.is_some() {
            if let Some(texture) = self.blur_texture {
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8, 0, 0, width, height, 0);
            }
            return;
        }
        let texture = match self.blur_texture {
            Some(texture) => texture,
            None => match gl.create_texture() {
                Ok(texture) => {
                    self.blur_texture = Some(texture);
                    texture
                }
                Err(_) => return,
            },
        };
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8, 0, 0, width, height, 0);
        self.blur_size = (width, height);
    }
}

fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(bgra.len());
    for pixel in bgra.chunks_exact(4) {
        rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
    }
    rgba
}

unsafe fn link(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
    label: &str,
) -> Result<glow::Program, String> {
    let program = gl
        .create_program()
        .map_err(|error| format!("create_program({label}): {error}"))?;
    let mut shaders = Vec::new();
    for (kind, source, stage) in [
        (glow::VERTEX_SHADER, vertex, "vertex"),
        (glow::FRAGMENT_SHADER, fragment, "fragment"),
    ] {
        let shader = gl
            .create_shader(kind)
            .map_err(|error| format!("create_shader({label}/{stage}): {error}"))?;
        gl.shader_source(shader, source);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            return Err(format!("编译 {label}/{stage} 失败: {log}"));
        }
        gl.attach_shader(program, shader);
        shaders.push(shader);
    }
    gl.link_program(program);
    if !gl.get_program_link_status(program) {
        let log = gl.get_program_info_log(program);
        return Err(format!("链接 {label} 失败: {log}"));
    }
    for shader in shaders {
        gl.detach_shader(program, shader);
        gl.delete_shader(shader);
    }
    Ok(program)
}

pub fn build_list(core: &ModCore, width: f32, height: f32) -> DrawList {
    core.refresh();
    let snapshot = core.snapshot();
    let accent = snapshot
        .as_ref()
        .map(|snapshot| {
            if snapshot.accent_rgb == 0 {
                Color::rgba(92, 138, 255, 255)
            } else {
                Color::from(snapshot.accent_rgb)
            }
        })
        .unwrap_or(Color::rgba(92, 138, 255, 255));
    let mut list = DrawList::new(Rect::new(0.0, 0.0, width, height));
    let pill_width = (width * 0.4).clamp(280.0, 640.0);
    let pill_height = 72.0;
    let x = (width - pill_width) * 0.5;
    let y = 36.0;
    list.push_blur(PaintBlur {
        rect: Rect::new(x - 12.0, y - 12.0, pill_width + 24.0, pill_height + 24.0),
        radius: 28.0,
        frost: 1.0,
        refraction: 0.0,
        darken: 0.0,
        tint: Color::TRANSPARENT,
        opacity: 1.0,
        highlight: 0.0,
    });
    list.push_rect(PaintRect::filled(
        Rect::new(x, y, pill_width, pill_height),
        28.0,
        Color::rgba(18, 18, 24, 216),
    ));
    if core.cover().is_some() {
        list.push_image(PaintImage {
            rect: Rect::new(x + 10.0, y + 10.0, 52.0, 52.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            radius: 14.0,
            tint: Color::WHITE,
            opacity: 1.0,
            texture: 1,
        });
    }
    list.push_rect(PaintRect::filled(
        Rect::new(x + pill_width - 42.0, y + 22.0, 20.0, 20.0),
        10.0,
        accent,
    ));
    if let Some(snapshot) = snapshot {
        if snapshot.duration_ms > 0 {
            let progress =
                (core.position_ms() as f32 / snapshot.duration_ms as f32).clamp(0.0, 1.0);
            let bar = Rect::new(x + 76.0, y + pill_height - 20.0, pill_width - 130.0, 4.0);
            list.push_rect(PaintRect::filled(bar, 2.0, Color::rgba(255, 255, 255, 34)));
            list.push_rect(PaintRect::filled(
                Rect::new(bar.x, bar.y, bar.w * progress, bar.h),
                2.0,
                accent,
            ));
        }
    }
    list
}
