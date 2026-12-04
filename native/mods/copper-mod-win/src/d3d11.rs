//! D3D11 覆盖层后端：在游戏 `Present` 内保存/恢复状态，提交 DrawList。
//!
//! 只做后端：圆角、边框、图片、模糊与进度条；文本依赖上层提供的字形图集。

use copper_mod_core::ModCore;
use copper_mod_render::shaders::{
    HLSL_DOWNSAMPLE_PS, HLSL_TEXTURE_PS, HLSL_TEXT_PS, HLSL_UI_PS, HLSL_UI_VS,
};
use copper_mod_render::{
    Batch, BatchKind, Color, DrawList, PaintBlur, PaintImage, PaintRect, Rect, Vertex, MAX_INDICES,
    MAX_VERTICES,
};
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use windows::core::{Interface, PCSTR};
use windows::Win32::Foundation::BOOL;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_ENABLE_STRICTNESS};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R32G32B32A32_FLOAT,
    DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain;

struct Gpu {
    device: ID3D11Device,
    device_raw: usize,
    context: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps_ui: ID3D11PixelShader,
    ps_text: ID3D11PixelShader,
    ps_texture: ID3D11PixelShader,
    ps_downsample: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    vertex_buffer: ID3D11Buffer,
    index_buffer: ID3D11Buffer,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    depth: ID3D11DepthStencilState,
    cover_srv: Option<ID3D11ShaderResourceView>,
    cover_hash: u64,
    backbuffer_copy: Option<ID3D11Texture2D>,
    backbuffer_srv: Option<ID3D11ShaderResourceView>,
    backbuffer_size: (u32, u32),
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    failed: bool,
}

static GPU: OnceLock<Mutex<Option<Gpu>>> = OnceLock::new();

fn gpu_slot() -> &'static Mutex<Option<Gpu>> {
    GPU.get_or_init(|| Mutex::new(None))
}

pub fn on_resize() {
    if let Some(gpu) = gpu_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
    {
        gpu.backbuffer_copy = None;
        gpu.backbuffer_srv = None;
        gpu.backbuffer_size = (0, 0);
    }
}

pub fn render_frame(swapchain: &IDXGISwapChain, core: &ModCore, visible: bool) {
    if !visible {
        return;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        render_inner(swapchain, core)
    }));
    if result.is_err() {
        eprintln!("[copper-mod] Present 渲染 panic，本帧跳过");
    }
}

unsafe fn render_inner(swapchain: &IDXGISwapChain, core: &ModCore) {
    let device: ID3D11Device = match swapchain.GetDevice() {
        Ok(device) => device,
        Err(_) => return,
    };
    let context: ID3D11DeviceContext = match device.GetImmediateContext() {
        Ok(context) => context,
        Err(_) => return,
    };
    let device_raw = Interface::as_raw(&device) as usize;

    let mut slot = gpu_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let recreate = match slot.as_ref() {
        Some(gpu) => gpu.device_raw != device_raw,
        None => true,
    };
    if recreate {
        match Gpu::new(&device, &context, device_raw) {
            Ok(gpu) => *slot = Some(gpu),
            Err(error) => {
                eprintln!("[copper-mod] D3D11 资源创建失败: {error}");
                return;
            }
        }
    }
    let Some(gpu) = slot.as_mut() else {
        return;
    };
    if gpu.failed {
        return;
    }
    if let Err(error) = gpu.draw(swapchain, core) {
        eprintln!("[copper-mod] D3D11 绘制失败，禁用覆盖层: {error}");
        gpu.failed = true;
    }
}

impl Gpu {
    unsafe fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        device_raw: usize,
    ) -> Result<Self, String> {
        let vertex_blob = compile(HLSL_UI_VS, "VSMain", "vs_5_0")?;
        let vs_bytes = blob_bytes(&vertex_blob);
        let mut vs = None;
        device
            .CreateVertexShader(vs_bytes, None, Some(&mut vs))
            .map_err(|error| format!("CreateVertexShader: {error}"))?;

        let ps_ui = create_pixel_shader(device, HLSL_UI_PS, "ui")?;
        let ps_text = create_pixel_shader(device, HLSL_TEXT_PS, "text")?;
        let ps_texture = create_pixel_shader(device, HLSL_TEXTURE_PS, "texture")?;
        let ps_downsample = create_pixel_shader(device, HLSL_DOWNSAMPLE_PS, "downsample")?;

        let elements = [
            input_element(c"POSITION", 0, DXGI_FORMAT_R32G32_FLOAT, 0),
            input_element(c"TEXCOORD", 0, DXGI_FORMAT_R32G32_FLOAT, 8),
            input_element(c"COLOR", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 16),
            input_element(c"TEXCOORD", 1, DXGI_FORMAT_R32G32B32A32_FLOAT, 32),
            input_element(c"TEXCOORD", 2, DXGI_FORMAT_R32G32_FLOAT, 48),
        ];
        let mut layout = None;
        device
            .CreateInputLayout(&elements, vs_bytes, Some(&mut layout))
            .map_err(|error| format!("CreateInputLayout: {error}"))?;

        let vertex_buffer = create_buffer(
            device,
            (MAX_VERTICES * std::mem::size_of::<Vertex>()) as u32,
            D3D11_USAGE_DYNAMIC,
            D3D11_BIND_VERTEX_BUFFER,
            D3D11_CPU_ACCESS_WRITE.0 as u32,
            None,
        )?;

        let mut indices = Vec::with_capacity(MAX_INDICES);
        for quad in 0..(MAX_VERTICES / 4) {
            let base = (quad * 4) as u32;
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        let index_data = D3D11_SUBRESOURCE_DATA {
            pSysMem: indices.as_ptr() as *const c_void,
            SysMemPitch: 0,
            SysMemSlicePitch: 0,
        };
        let index_buffer = create_buffer(
            device,
            (indices.len() * 4) as u32,
            D3D11_USAGE_IMMUTABLE,
            D3D11_BIND_INDEX_BUFFER,
            0,
            Some(&index_data),
        )?;

        let constants = create_buffer(
            device,
            16,
            D3D11_USAGE_DYNAMIC,
            D3D11_BIND_CONSTANT_BUFFER,
            D3D11_CPU_ACCESS_WRITE.0 as u32,
            None,
        )?;

        let sampler = {
            let desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MinLOD: 0.0,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device
                .CreateSamplerState(&desc, Some(&mut sampler))
                .map_err(|error| format!("CreateSamplerState: {error}"))?;
            sampler
        };

        let blend = {
            let mut desc = D3D11_BLEND_DESC::default();
            let target = &mut desc.RenderTarget[0];
            target.BlendEnable = BOOL(1);
            target.SrcBlend = D3D11_BLEND_SRC_ALPHA;
            target.DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
            target.BlendOp = D3D11_BLEND_OP_ADD;
            target.SrcBlendAlpha = D3D11_BLEND_ONE;
            target.DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
            target.BlendOpAlpha = D3D11_BLEND_OP_ADD;
            target.RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let mut blend = None;
            device
                .CreateBlendState(&desc, Some(&mut blend))
                .map_err(|error| format!("CreateBlendState: {error}"))?;
            blend
        };

        let raster = {
            let desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                FrontCounterClockwise: BOOL(0),
                DepthBias: 0,
                DepthBiasClamp: 0.0,
                SlopeScaledDepthBias: 0.0,
                DepthClipEnable: BOOL(0),
                ScissorEnable: BOOL(0),
                MultisampleEnable: BOOL(0),
                AntialiasedLineEnable: BOOL(0),
            };
            let mut raster = None;
            device
                .CreateRasterizerState(&desc, Some(&mut raster))
                .map_err(|error| format!("CreateRasterizerState: {error}"))?;
            raster
        };

        let depth = {
            let desc = D3D11_DEPTH_STENCIL_DESC {
                DepthEnable: BOOL(0),
                DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
                DepthFunc: D3D11_COMPARISON_ALWAYS,
                StencilEnable: BOOL(0),
                ..Default::default()
            };
            let mut depth = None;
            device
                .CreateDepthStencilState(&desc, Some(&mut depth))
                .map_err(|error| format!("CreateDepthStencilState: {error}"))?;
            depth
        };

        // 立即让上下文持有资源，避免首帧未绑定。
        let _ = context;

        let vs = vs.ok_or_else(|| "CreateVertexShader 未返回着色器".to_string())?;
        let layout = layout.ok_or_else(|| "CreateInputLayout 未返回布局".to_string())?;
        let sampler = sampler.ok_or_else(|| "CreateSamplerState 未返回采样器".to_string())?;
        let blend = blend.ok_or_else(|| "CreateBlendState 未返回混合状态".to_string())?;
        let raster = raster.ok_or_else(|| "CreateRasterizerState 未返回光栅状态".to_string())?;
        let depth = depth.ok_or_else(|| "CreateDepthStencilState 未返回深度状态".to_string())?;

        Ok(Self {
            device: device.clone(),
            device_raw,
            context: context.clone(),
            vs,
            ps_ui,
            ps_text,
            ps_texture,
            ps_downsample,
            layout,
            vertex_buffer,
            index_buffer,
            constants,
            sampler,
            blend,
            raster,
            depth,
            cover_srv: None,
            cover_hash: 0,
            backbuffer_copy: None,
            backbuffer_srv: None,
            backbuffer_size: (0, 0),
            vertices: Vec::with_capacity(MAX_VERTICES),
            indices: Vec::with_capacity(MAX_INDICES),
            failed: false,
        })
    }

    unsafe fn draw(&mut self, swapchain: &IDXGISwapChain, core: &ModCore) -> Result<(), String> {
        let backbuffer: ID3D11Texture2D = swapchain
            .GetBuffer(0)
            .map_err(|error| format!("GetBuffer: {error}"))?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        backbuffer.GetDesc(&mut desc);
        if desc.Width == 0 || desc.Height == 0 {
            return Ok(());
        }
        let mut rtv = None;
        self.device
            .CreateRenderTargetView(&backbuffer, None, Some(&mut rtv))
            .map_err(|error| format!("CreateRenderTargetView: {error}"))?;

        let list = build_list(core, desc.Width as f32, desc.Height as f32);
        if list.is_empty() {
            return Ok(());
        }
        self.update_cover(core)?;
        self.vertices.clear();
        self.indices.clear();
        let batches = list.build(&mut self.vertices, &mut self.indices);
        if batches.is_empty() {
            return Ok(());
        }

        let needs_blur = batches.iter().any(|batch| batch.kind == BatchKind::Blur);
        if needs_blur {
            self.update_backbuffer_copy(&backbuffer, desc.Width, desc.Height)?;
        }

        // 保存游戏状态。
        let old_layout = self.context.IAGetInputLayout().ok();
        let old_topology = self.context.IAGetPrimitiveTopology();
        let mut old_vb: Option<ID3D11Buffer> = None;
        let mut old_stride = 0u32;
        let mut old_offset = 0u32;
        self.context.IAGetVertexBuffers(
            0,
            1,
            Some(&mut old_vb),
            Some(&mut old_stride),
            Some(&mut old_offset),
        );
        let mut old_ib: Option<ID3D11Buffer> = None;
        let mut old_format = DXGI_FORMAT_UNKNOWN;
        let mut old_ib_offset = 0u32;
        self.context.IAGetIndexBuffer(
            Some(&mut old_ib),
            Some(&mut old_format),
            Some(&mut old_ib_offset),
        );
        let mut old_vs: Option<ID3D11VertexShader> = None;
        self.context.VSGetShader(&mut old_vs, None, None);
        let mut old_ps: Option<ID3D11PixelShader> = None;
        self.context.PSGetShader(&mut old_ps, None, None);
        let mut old_vs_cb = [None];
        self.context.VSGetConstantBuffers(0, Some(&mut old_vs_cb));
        let mut old_ps_cb = [None];
        self.context.PSGetConstantBuffers(0, Some(&mut old_ps_cb));
        let mut old_srv = [None];
        self.context.PSGetShaderResources(0, Some(&mut old_srv));
        let mut old_samplers = [None];
        self.context.PSGetSamplers(0, Some(&mut old_samplers));
        let mut old_rtv = [None];
        let mut old_dsv: Option<ID3D11DepthStencilView> = None;
        self.context
            .OMGetRenderTargets(Some(&mut old_rtv), Some(&mut old_dsv));
        let mut old_blend: Option<ID3D11BlendState> = None;
        let mut old_factor = [0f32; 4];
        let mut old_mask = 0u32;
        self.context.OMGetBlendState(
            Some(&mut old_blend),
            Some(&mut old_factor),
            Some(&mut old_mask),
        );
        let mut old_depth: Option<ID3D11DepthStencilState> = None;
        let mut old_stencil = 0u32;
        self.context
            .OMGetDepthStencilState(Some(&mut old_depth), Some(&mut old_stencil));
        let old_raster = self.context.RSGetState().ok();
        let mut viewport_count = 1u32;
        let mut old_viewport = D3D11_VIEWPORT::default();
        self.context
            .RSGetViewports(&mut viewport_count, Some(&mut old_viewport));

        // 设置覆盖层管线。
        let render_targets = [rtv.clone()];
        self.context
            .OMSetRenderTargets(Some(&render_targets), None::<&ID3D11DepthStencilView>);
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: desc.Width as f32,
            Height: desc.Height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        self.context.RSSetViewports(Some(&[viewport]));
        self.context.RSSetState(&self.raster);
        self.context.OMSetBlendState(&self.blend, None, 0xffff_ffff);
        self.context.OMSetDepthStencilState(&self.depth, 0);
        self.context
            .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        self.context.IASetInputLayout(&self.layout);
        let stride = std::mem::size_of::<Vertex>() as u32;
        self.context.IASetVertexBuffers(
            0,
            1,
            Some(&Some(self.vertex_buffer.clone())),
            Some(&stride),
            Some(&0),
        );
        self.context
            .IASetIndexBuffer(&self.index_buffer, DXGI_FORMAT_UNKNOWN, 0);
        self.context.VSSetShader(&self.vs, None);
        self.context
            .VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
        self.context
            .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));

        // 上传顶点与常量。
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        self.context
            .Map(
                &self.vertex_buffer,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )
            .map_err(|error| format!("Map vertex buffer: {error}"))?;
        std::ptr::copy_nonoverlapping(
            self.vertices.as_ptr() as *const u8,
            mapped.pData as *mut u8,
            self.vertices.len() * std::mem::size_of::<Vertex>(),
        );
        self.context.Unmap(&self.vertex_buffer, 0);

        let globals = [desc.Width as f32, desc.Height as f32, 0.0, 0.0];
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        self.context
            .Map(
                &self.constants,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )
            .map_err(|error| format!("Map constant buffer: {error}"))?;
        std::ptr::copy_nonoverlapping(globals.as_ptr() as *const u8, mapped.pData as *mut u8, 16);
        self.context.Unmap(&self.constants, 0);
        self.context
            .VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));

        for batch in &batches {
            self.draw_batch(batch, core);
        }

        // 恢复游戏状态。
        self.context
            .OMSetRenderTargets(Some(&old_rtv), old_dsv.as_ref());
        self.context
            .OMSetBlendState(old_blend.as_ref(), Some(&old_factor), old_mask);
        self.context
            .OMSetDepthStencilState(old_depth.as_ref(), old_stencil);
        self.context.RSSetState(old_raster.as_ref());
        if viewport_count > 0 {
            self.context.RSSetViewports(Some(&[old_viewport]));
        }
        self.context.IASetInputLayout(old_layout.as_ref());
        self.context.IASetPrimitiveTopology(old_topology);
        self.context
            .IASetVertexBuffers(0, 1, Some(&old_vb), Some(&old_stride), Some(&old_offset));
        self.context
            .IASetIndexBuffer(old_ib.as_ref(), old_format, old_ib_offset);
        self.context.VSSetShader(old_vs.as_ref(), None);
        self.context.PSSetShader(old_ps.as_ref(), None);
        self.context.VSSetConstantBuffers(0, Some(&old_vs_cb));
        self.context.PSSetConstantBuffers(0, Some(&old_ps_cb));
        self.context.PSSetShaderResources(0, Some(&old_srv));
        self.context.PSSetSamplers(0, Some(&old_samplers));
        Ok(())
    }

    unsafe fn draw_batch(&self, batch: &Batch, _core: &ModCore) {
        let shader = match batch.kind {
            BatchKind::Ui => &self.ps_ui,
            BatchKind::Text => &self.ps_text,
            BatchKind::Image => &self.ps_texture,
            BatchKind::Blur => &self.ps_downsample,
        };
        self.context.PSSetShader(shader, None);
        let srv = match batch.kind {
            BatchKind::Image | BatchKind::Text => self.cover_srv.clone(),
            BatchKind::Blur => self.backbuffer_srv.clone(),
            BatchKind::Ui => None,
        };
        self.context.PSSetShaderResources(0, Some(&[srv]));
        self.context
            .DrawIndexed(batch.index_count, batch.index_start, 0);
    }

    unsafe fn update_cover(&mut self, core: &ModCore) -> Result<(), String> {
        let Some(cover) = core.cover() else {
            return Ok(());
        };
        let (hash, image) = cover.as_ref();
        if *hash == self.cover_hash && self.cover_srv.is_some() {
            return Ok(());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: image.width,
            Height: image.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: image.bgra.as_ptr() as *const c_void,
            SysMemPitch: image.stride,
            SysMemSlicePitch: image.stride * image.height,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        self.device
            .CreateTexture2D(&desc, Some(&data), Some(&mut texture))
            .map_err(|error| format!("CreateTexture2D(cover): {error}"))?;
        let texture = texture.ok_or("CreateTexture2D 未返回纹理")?;
        let mut srv = None;
        self.device
            .CreateShaderResourceView(&texture, None, Some(&mut srv))
            .map_err(|error| format!("CreateShaderResourceView(cover): {error}"))?;
        self.cover_srv = srv;
        self.cover_hash = *hash;
        Ok(())
    }

    unsafe fn update_backbuffer_copy(
        &mut self,
        backbuffer: &ID3D11Texture2D,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        if self.backbuffer_size == (width, height) && self.backbuffer_srv.is_some() {
            self.context
                .CopyResource(self.backbuffer_copy.as_ref().unwrap(), backbuffer);
            return Ok(());
        }
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        backbuffer.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_DEFAULT;
        desc.BindFlags = D3D11_BIND_SHADER_RESOURCE.0 as u32;
        desc.CPUAccessFlags = 0;
        desc.MiscFlags = 0;
        let mut texture: Option<ID3D11Texture2D> = None;
        self.device
            .CreateTexture2D(&desc, None, Some(&mut texture))
            .map_err(|error| format!("CreateTexture2D(blur): {error}"))?;
        let texture = texture.ok_or("CreateTexture2D(blur) 未返回纹理")?;
        self.context.CopyResource(&texture, backbuffer);
        let mut srv = None;
        self.device
            .CreateShaderResourceView(&texture, None, Some(&mut srv))
            .map_err(|error| format!("CreateShaderResourceView(blur): {error}"))?;
        self.backbuffer_copy = Some(texture);
        self.backbuffer_srv = srv;
        self.backbuffer_size = (width, height);
        Ok(())
    }
}

fn build_list(core: &ModCore, width: f32, height: f32) -> DrawList {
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
    let pill_width = (width * 0.36).clamp(300.0, 560.0);
    let pill_height = 68.0;
    let x = (width - pill_width) * 0.5;
    let y = 24.0;
    list.push_blur(PaintBlur {
        rect: Rect::new(x - 10.0, y - 10.0, pill_width + 20.0, pill_height + 20.0),
        radius: 26.0,
        strength: 1.0,
    });
    list.push_rect(PaintRect::filled(
        Rect::new(x, y, pill_width, pill_height),
        26.0,
        Color::rgba(18, 18, 24, 216),
    ));
    if core.cover().is_some() {
        list.push_image(PaintImage {
            rect: Rect::new(x + 10.0, y + 10.0, 48.0, 48.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            radius: 12.0,
            tint: Color::WHITE,
            opacity: 1.0,
            texture: 1,
        });
    }
    list.push_rect(PaintRect::filled(
        Rect::new(x + pill_width - 38.0, y + 20.0, 18.0, 18.0),
        9.0,
        accent,
    ));
    if let Some(snapshot) = snapshot {
        if snapshot.duration_ms > 0 {
            let progress =
                (core.position_ms() as f32 / snapshot.duration_ms as f32).clamp(0.0, 1.0);
            let bar = Rect::new(x + 70.0, y + pill_height - 18.0, pill_width - 118.0, 4.0);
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

fn input_element(
    semantic: &std::ffi::CStr,
    index: u32,
    format: DXGI_FORMAT,
    offset: u32,
) -> D3D11_INPUT_ELEMENT_DESC {
    D3D11_INPUT_ELEMENT_DESC {
        SemanticName: PCSTR(semantic.as_ptr() as *const u8),
        SemanticIndex: index,
        Format: format,
        InputSlot: 0,
        AlignedByteOffset: offset,
        InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
        InstanceDataStepRate: 0,
    }
}

unsafe fn compile(source: &str, entry: &str, target: &str) -> Result<ID3DBlob, String> {
    let entry = std::ffi::CString::new(entry).map_err(|error| error.to_string())?;
    let target = std::ffi::CString::new(target).map_err(|error| error.to_string())?;
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    D3DCompile(
        source.as_ptr() as *const c_void,
        source.len(),
        PCSTR(c"copper-mod".as_ptr() as *const u8),
        None,
        None::<&windows::Win32::Graphics::Direct3D::ID3DInclude>,
        PCSTR(entry.as_ptr() as *const u8),
        PCSTR(target.as_ptr() as *const u8),
        D3DCOMPILE_ENABLE_STRICTNESS,
        0,
        &mut code,
        Some(&mut errors),
    )
    .map_err(|error| {
        let message = errors
            .as_ref()
            .map(|blob| String::from_utf8_lossy(blob_bytes(blob)).into_owned())
            .unwrap_or_default();
        format!("D3DCompile({entry:?}): {error} {message}")
    })?;
    code.ok_or_else(|| "D3DCompile 未返回字节码".into())
}

unsafe fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    let ptr = blob.GetBufferPointer() as *const u8;
    let size = blob.GetBufferSize();
    std::slice::from_raw_parts(ptr, size)
}

unsafe fn create_pixel_shader(
    device: &ID3D11Device,
    source: &str,
    label: &str,
) -> Result<ID3D11PixelShader, String> {
    let blob = compile(source, "PSMain", "ps_5_0")?;
    let mut shader = None;
    device
        .CreatePixelShader(blob_bytes(&blob), None, Some(&mut shader))
        .map_err(|error| format!("CreatePixelShader({label}): {error}"))?;
    shader.ok_or_else(|| format!("CreatePixelShader({label}) 未返回着色器"))
}

unsafe fn create_buffer(
    device: &ID3D11Device,
    bytes: u32,
    usage: D3D11_USAGE,
    bind: D3D11_BIND_FLAG,
    cpu_access: u32,
    initial: Option<&D3D11_SUBRESOURCE_DATA>,
) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes,
        Usage: usage,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: cpu_access,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    device
        .CreateBuffer(
            &desc,
            initial.map(|data| data as *const D3D11_SUBRESOURCE_DATA),
            Some(&mut buffer),
        )
        .map_err(|error| format!("CreateBuffer: {error}"))?;
    buffer.ok_or_else(|| "CreateBuffer 未返回缓冲".into())
}
