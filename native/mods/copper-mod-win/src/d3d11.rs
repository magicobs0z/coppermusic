//! D3D11 覆盖层后端：在游戏 `Present` 内保存/恢复状态，提交 DrawList。
//!
//! 只做后端：圆角、边框、图片、模糊与进度条；文本依赖上层提供的字形图集。

use crate::diag;
use copper_mod_core::ModCore;
use copper_mod_render::shaders::{
    HLSL_BLUR_PS, HLSL_DOWNSAMPLE_PS, HLSL_GLASS_PS, HLSL_TEXTURE_PS, HLSL_TEXT_PS, HLSL_UI_PS,
    HLSL_UI_VS,
};
use copper_mod_render::{
    Batch, BatchKind, Color, DrawList, PaintRect, Rect, Vertex, MAX_INDICES, MAX_VERTICES,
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
    DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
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
    ps_blur: ID3D11PixelShader,
    ps_glass: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    vertex_buffer: ID3D11Buffer,
    index_buffer: ID3D11Buffer,
    fullscreen_buffer: ID3D11Buffer,
    constants: ID3D11Buffer,
    blur_constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    /// 开启裁剪矩形的光栅状态：只在绘制覆盖层批次时使用。
    raster_scissor: ID3D11RasterizerState,
    depth: ID3D11DepthStencilState,
    cover_srv: Option<ID3D11ShaderResourceView>,
    cover_hash: u64,
    /// 第二张贴图（索引 1）：登录二维码的图片形式。
    extra_srv: Option<ID3D11ShaderResourceView>,
    extra_hash: u64,
    /// 第三张贴图（索引 2）：封面图集。
    cover_atlas_srv: Option<ID3D11ShaderResourceView>,
    cover_atlas_hash: u64,
    /// 文本图集（0 号纹理的 R8 覆盖率）。
    atlas_srv: Option<ID3D11ShaderResourceView>,
    backdrop: Option<Backdrop>,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    failed: bool,
}

/// 一张可渲染目标 + 可采样纹理。
struct Surface {
    /// 仅为保持纹理存活，实际绘制只用到 rtv / srv。
    #[allow(dead_code)]
    texture: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    width: u32,
    height: u32,
}

/// 液态玻璃背景：原图 → 1/2 → 1/4 soft（两级高斯）→ 1/8 frost（三级高斯）。
struct Backdrop {
    capture: ID3D11Texture2D,
    capture_srv: ID3D11ShaderResourceView,
    half: Surface,
    soft_a: Surface,
    soft_b: Surface,
    frost_a: Surface,
    frost_b: Surface,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
}

static GPU: OnceLock<Mutex<Option<Gpu>>> = OnceLock::new();
/// 只记录一次首帧信息，用于确认游戏内管线已真正开始绘制。
static FIRST_DRAW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static FIRST_BACKDROP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static FIRST_SUBMIT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn gpu_slot() -> &'static Mutex<Option<Gpu>> {
    GPU.get_or_init(|| Mutex::new(None))
}

pub fn on_resize() {
    if let Some(gpu) = gpu_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
    {
        gpu.backdrop = None;
    }
}

/// 日志限流：同一路径每帧都会走到，只写前若干条，避免拖慢游戏。
pub(crate) fn log_limited(message: &str) {
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 6 {
        diag::log(message);
    }
}

/// 交换链 GetDevice 的裸 vtable 类型（绕开 windows-rs 封装）。
type RawGetDeviceFn = unsafe extern "system" fn(
    *mut std::ffi::c_void,
    *const windows::core::GUID,
    *mut *mut std::ffi::c_void,
) -> i32;

/// 直接按交换链 vtable 槽 7 调用 GetDevice，返回 HRESULT 与输出指针。
pub(crate) unsafe fn raw_get_device(
    this: *mut std::ffi::c_void,
    iid: &windows::core::GUID,
) -> (i32, *mut std::ffi::c_void) {
    if this.is_null() {
        return (i32::MIN, std::ptr::null_mut());
    }
    let vtable = *(this as *const *const usize) as usize;
    if vtable == 0 {
        return (i32::MIN, std::ptr::null_mut());
    }
    let get_device = std::mem::transmute::<usize, RawGetDeviceFn>(
        *((vtable + 7 * std::mem::size_of::<usize>()) as *const usize),
    );
    let mut out: *mut std::ffi::c_void = std::ptr::null_mut();
    let hr = get_device(this, iid, &mut out);
    (hr, out)
}

/// 交换链背后是不是 D3D11 设备。新版 Bedrock 走 D3D12，此时要改用 D3D11on12。
pub(crate) fn swapchain_has_d3d11(swapchain: &IDXGISwapChain) -> bool {
    unsafe {
        let (hr, out) = raw_get_device(
            Interface::as_raw(swapchain),
            &<ID3D11Device as Interface>::IID,
        );
        if hr < 0 || out.is_null() {
            return false;
        }
        // 探测得到的引用立刻释放，避免泄漏。
        drop(ID3D11Device::from_raw(out));
        true
    }
}

unsafe fn probe_device(
    swapchain: &IDXGISwapChain,
    stage: &str,
) -> Option<(ID3D11Device, ID3D11DeviceContext, usize)> {
    let (hr, out) = raw_get_device(
        Interface::as_raw(swapchain),
        &<ID3D11Device as Interface>::IID,
    );
    if hr < 0 || out.is_null() {
        log_limited(&format!("{stage}: GetDevice(D3D11) hr={hr:#x}，放弃 D3D11 渲染"));
        return None;
    }
    let device = ID3D11Device::from_raw(out);
    let context: ID3D11DeviceContext = match device.GetImmediateContext() {
        Ok(context) => context,
        Err(error) => {
            log_limited(&format!("{stage}: GetImmediateContext 失败 {error}"));
            return None;
        }
    };
    Some((device, context, out as usize))
}

pub fn render_frame(swapchain: &IDXGISwapChain, core: &ModCore, visible: bool) {
    if !visible {
        return;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        render_inner(swapchain, None, Some(core), true)
    }));
    if result.is_err() {
        log_limited("Present 渲染 panic，本帧跳过");
    }
}

/// 独立验证程序使用的入口：直接绘制给定的 DrawList。
pub fn render_list(swapchain: &IDXGISwapChain, list: &DrawList, backdrop: bool) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        render_inner(swapchain, Some(list), None, backdrop)
    }));
    if result.is_err() {
        log_limited("Present 渲染 panic，本帧跳过");
    }
}

unsafe fn render_inner(
    swapchain: &IDXGISwapChain,
    provided: Option<&DrawList>,
    core: Option<&ModCore>,
    backdrop: bool,
) {
    let Some((device, context, device_raw)) = probe_device(swapchain, "渲染") else {
        return;
    };
    let backbuffer: ID3D11Texture2D = match swapchain.GetBuffer(0) {
        Ok(buffer) => buffer,
        Err(error) => {
            log_limited(&format!("GetBuffer 失败: {error}"));
            return;
        }
    };
    if let Err(error) = render_texture(
        &device,
        &context,
        device_raw,
        &backbuffer,
        core,
        provided,
        backdrop,
    ) {
        log_limited(&format!("D3D11 绘制失败: {error}"));
    }
}

/// 真正的绘制入口：给定 D3D11 设备、上下文与后台缓冲。
/// D3D11 直连与 D3D11on12 两条路径都走这里，保证管线只有一份。
pub(crate) unsafe fn render_texture(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    device_raw: usize,
    backbuffer: &ID3D11Texture2D,
    core: Option<&ModCore>,
    provided: Option<&DrawList>,
    backdrop: bool,
) -> Result<(), String> {
    let mut slot = gpu_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let recreate = match slot.as_ref() {
        Some(gpu) => gpu.device_raw != device_raw,
        None => true,
    };
    if recreate {
        match Gpu::new(device, context, device_raw) {
            Ok(gpu) => {
                *slot = Some(gpu);
                diag::log("D3D11 资源创建完成");
            }
            Err(error) => {
                return Err(format!("D3D11 资源创建失败: {error}"));
            }
        }
    }
    let Some(gpu) = slot.as_mut() else {
        return Ok(());
    };
    if gpu.failed {
        return Ok(());
    }
    if let Err(error) = gpu.draw(backbuffer, core, provided, backdrop) {
        gpu.failed = true;
        return Err(format!("D3D11 绘制失败，禁用覆盖层: {error}"));
    }
    Ok(())
}

impl Gpu {
    unsafe fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        device_raw: usize,
    ) -> Result<Self, String> {
        let vertex_blob = compile(HLSL_UI_VS, "VSMain", "vs_5_0")?;
        let vs_bytes = blob_bytes(&vertex_blob);
        diag::log("Gpu: VS 编译完成");
        let mut vs = None;
        device
            .CreateVertexShader(vs_bytes, None, Some(&mut vs))
            .map_err(|error| format!("CreateVertexShader: {error}"))?;
        diag::log("Gpu: VS 创建完成");

        let ps_ui = create_pixel_shader(device, HLSL_UI_PS, "ui")?;
        let ps_text = create_pixel_shader(device, HLSL_TEXT_PS, "text")?;
        let ps_texture = create_pixel_shader(device, HLSL_TEXTURE_PS, "texture")?;
        let ps_downsample = create_pixel_shader(device, HLSL_DOWNSAMPLE_PS, "downsample")?;
        let ps_blur = create_pixel_shader(device, HLSL_BLUR_PS, "blur")?;
        let ps_glass = create_pixel_shader(device, HLSL_GLASS_PS, "glass")?;
        diag::log("Gpu: 全部像素着色器完成");

        let elements = [
            input_element(c"POSITION", 0, DXGI_FORMAT_R32G32_FLOAT, 0),
            input_element(c"TEXCOORD", 0, DXGI_FORMAT_R32G32_FLOAT, 8),
            input_element(c"COLOR", 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 16),
            input_element(c"TEXCOORD", 1, DXGI_FORMAT_R32G32B32A32_FLOAT, 32),
            input_element(c"TEXCOORD", 2, DXGI_FORMAT_R32G32_FLOAT, 48),
            input_element(c"TEXCOORD", 3, DXGI_FORMAT_R32G32B32A32_FLOAT, 56),
        ];
        let mut layout = None;
        device
            .CreateInputLayout(&elements, vs_bytes, Some(&mut layout))
            .map_err(|error| format!("CreateInputLayout: {error}"))?;
        diag::log("Gpu: 输入布局完成");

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
        let blur_constants = create_buffer(
            device,
            16,
            D3D11_USAGE_DYNAMIC,
            D3D11_BIND_CONSTANT_BUFFER,
            D3D11_CPU_ACCESS_WRITE.0 as u32,
            None,
        )?;
        let fullscreen_buffer = {
            let quad = [
                Vertex {
                    pos: [0.0, 0.0],
                    uv: [0.0, 0.0],
                    color: Color::WHITE.0,
                    params: [0.0; 4],
                    extra: [0.0; 2],
                    misc: [0.0; 4],
                },
                Vertex {
                    pos: [1.0, 0.0],
                    uv: [1.0, 0.0],
                    color: Color::WHITE.0,
                    params: [0.0; 4],
                    extra: [0.0; 2],
                    misc: [0.0; 4],
                },
                Vertex {
                    pos: [1.0, 1.0],
                    uv: [1.0, 1.0],
                    color: Color::WHITE.0,
                    params: [0.0; 4],
                    extra: [0.0; 2],
                    misc: [0.0; 4],
                },
                Vertex {
                    pos: [0.0, 1.0],
                    uv: [0.0, 1.0],
                    color: Color::WHITE.0,
                    params: [0.0; 4],
                    extra: [0.0; 2],
                    misc: [0.0; 4],
                },
            ];
            let data = D3D11_SUBRESOURCE_DATA {
                pSysMem: quad.as_ptr() as *const c_void,
                SysMemPitch: 0,
                SysMemSlicePitch: 0,
            };
            create_buffer(
                device,
                std::mem::size_of_val(&quad) as u32,
                D3D11_USAGE_IMMUTABLE,
                D3D11_BIND_VERTEX_BUFFER,
                0,
                Some(&data),
            )?
        };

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

        let raster_scissor = {
            let desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                FrontCounterClockwise: BOOL(0),
                DepthBias: 0,
                DepthBiasClamp: 0.0,
                SlopeScaledDepthBias: 0.0,
                DepthClipEnable: BOOL(0),
                ScissorEnable: BOOL(1),
                MultisampleEnable: BOOL(0),
                AntialiasedLineEnable: BOOL(0),
            };
            let mut raster = None;
            device
                .CreateRasterizerState(&desc, Some(&mut raster))
                .map_err(|error| format!("CreateRasterizerState(scissor): {error}"))?;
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
        let raster_scissor = raster_scissor
            .ok_or_else(|| "CreateRasterizerState(scissor) 未返回光栅状态".to_string())?;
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
            ps_blur,
            ps_glass,
            layout,
            vertex_buffer,
            index_buffer,
            fullscreen_buffer,
            constants,
            blur_constants,
            sampler,
            blend,
            raster,
            raster_scissor,
            depth,
            cover_srv: None,
            cover_hash: 0,
            extra_srv: None,
            extra_hash: 0,
            cover_atlas_srv: None,
            cover_atlas_hash: 0,
            atlas_srv: None,
            backdrop: None,
            vertices: Vec::with_capacity(MAX_VERTICES),
            indices: Vec::with_capacity(MAX_INDICES),
            failed: false,
        })
    }

    unsafe fn draw(
        &mut self,
        backbuffer: &ID3D11Texture2D,
        core: Option<&ModCore>,
        provided: Option<&DrawList>,
        backdrop: bool,
    ) -> Result<(), String> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        backbuffer.GetDesc(&mut desc);
        if desc.Width == 0 || desc.Height == 0 {
            return Ok(());
        }
        if FIRST_DRAW.swap(1, std::sync::atomic::Ordering::Relaxed) == 0 {
            diag::log(&format!(
                "D3D11 首帧绘制 {}x{} format={:?} backdrop={backdrop}",
                desc.Width, desc.Height, desc.Format
            ));
        }
        let mut rtv = None;
        self.device
            .CreateRenderTargetView(backbuffer, None, Some(&mut rtv))
            .map_err(|error| format!("CreateRenderTargetView: {error}"))?;
        let rtv = rtv.ok_or("CreateRenderTargetView 未返回视图")?;

        let built;
        let list = match provided {
            Some(list) => list,
            None => {
                let core = core.ok_or("缺少 ModCore，无法生成绘制列表")?;
                built = build_list(core, desc.Width as f32, desc.Height as f32);
                &built
            }
        };
        if list.is_empty() {
            return Ok(());
        }
        if let (None, Some(core)) = (provided, core) {
            self.update_cover(core)?;
        }
        self.update_extra()?;
        self.update_covers()?;
        self.sync_atlas()?;
        self.vertices.clear();
        self.indices.clear();
        let batches = list.build(&mut self.vertices, &mut self.indices);
        if batches.is_empty() {
            return Ok(());
        }
        log_limited(&format!(
            "绘制批次 {} 个，顶点 {} 个，首顶点 {:?}",
            batches.len(),
            self.vertices.len(),
            self.vertices.first().map(|vertex| vertex.pos)
        ));
        let backdrop = backdrop && batches.iter().any(|batch| batch.kind == BatchKind::Blur);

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
        let mut old_srv = [None, None];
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
        let mut old_scissor_count = 16u32;
        let mut old_scissors = [windows::Win32::Foundation::RECT::default(); 16];
        self.context
            .RSGetScissorRects(&mut old_scissor_count, Some(old_scissors.as_mut_ptr()));
        let mut viewport_count = 1u32;
        let mut old_viewport = D3D11_VIEWPORT::default();
        self.context
            .RSGetViewports(&mut viewport_count, Some(&mut old_viewport));

        let time = demo_clock();
        if backdrop {
            self.prepare_backdrop(backbuffer, desc.Width, desc.Height, time)?;
            if FIRST_BACKDROP.swap(1, std::sync::atomic::Ordering::Relaxed) == 0 {
                diag::log("背景捕获/模糊链完成");
            }
        }

        // 设置覆盖层管线。
        let render_targets = [Some(rtv.clone())];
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
            .IASetIndexBuffer(&self.index_buffer, DXGI_FORMAT_R32_UINT, 0);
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

        let globals = [desc.Width as f32, desc.Height as f32, time as f32, 0.0];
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
        // 玻璃着色器用同一份 b0 读取 viewport 与 time。
        self.context
            .PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));

        for batch in &batches {
            self.draw_batch(batch);
        }
        if FIRST_SUBMIT.swap(1, std::sync::atomic::Ordering::Relaxed) == 0 {
            diag::log("首帧绘制提交完成");
        }

        // 恢复游戏状态。
        self.context
            .OMSetRenderTargets(Some(&old_rtv), old_dsv.as_ref());
        self.context
            .OMSetBlendState(old_blend.as_ref(), Some(&old_factor), old_mask);
        self.context
            .OMSetDepthStencilState(old_depth.as_ref(), old_stencil);
        self.context.RSSetState(old_raster.as_ref());
        if old_scissor_count > 0 {
            self.context
                .RSSetScissorRects(Some(&old_scissors[..old_scissor_count as usize]));
        }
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

    unsafe fn draw_batch(&self, batch: &Batch) {
        // 每个批次带自己的裁剪矩形：列表滚动、输入框都靠它把内容限制在可视区内。
        let clip = batch.clip;
        let rect = windows::Win32::Foundation::RECT {
            left: clip.x.floor() as i32,
            top: clip.y.floor() as i32,
            right: (clip.x + clip.w).ceil() as i32,
            bottom: (clip.y + clip.h).ceil() as i32,
        };
        self.context.RSSetState(&self.raster_scissor);
        self.context.RSSetScissorRects(Some(&[rect]));
        let shader = match batch.kind {
            BatchKind::Ui => &self.ps_ui,
            BatchKind::Text => &self.ps_text,
            BatchKind::Image => &self.ps_texture,
            BatchKind::Blur => &self.ps_glass,
        };
        self.context.PSSetShader(shader, None);
        let srv = match batch.kind {
            // 索引 1 是登录二维码的图片形式，索引 2 是封面图集，其余走封面贴图。
            BatchKind::Image => match batch.texture {
                1 => self.extra_srv.clone(),
                2 => self.cover_atlas_srv.clone(),
                _ => self.cover_srv.clone(),
            },
            BatchKind::Text => self.atlas_srv.clone(),
            BatchKind::Blur => None,
            BatchKind::Ui => None,
        };
        // 贴图还没上传（字体不可用、封面未解码）时整批跳过，不采样未绑定纹理。
        if srv.is_none() && matches!(batch.kind, BatchKind::Text | BatchKind::Image) {
            return;
        }
        if batch.kind == BatchKind::Blur {
            if let Some(backdrop) = &self.backdrop {
                let srvs = [Some(backdrop.soft_a.srv.clone()), Some(backdrop.frost_a.srv.clone())];
                self.context.PSSetShaderResources(0, Some(&srvs));
            }
        } else {
            self.context.PSSetShaderResources(0, Some(&[srv]));
        }
        self.context
            .DrawIndexed(batch.index_count, batch.index_start, 0);
    }

    /// 文本图集变脏时整张重建（不可变纹理 + 初始数据）。
    /// 图集只在出现新字形时变脏，热起来之后不再产生纹理开销。
    unsafe fn sync_atlas(&mut self) -> Result<(), String> {
        let Some((width, height, pixels)) = crate::text_host::take_atlas_upload() else {
            return Ok(());
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8_UNORM,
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
            pSysMem: pixels.as_ptr() as *const c_void,
            SysMemPitch: width,
            SysMemSlicePitch: width * height,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        self.device
            .CreateTexture2D(&desc, Some(&data), Some(&mut texture))
            .map_err(|error| format!("CreateTexture2D(atlas): {error}"))?;
        let texture = texture.ok_or("CreateTexture2D(atlas) 未返回纹理")?;
        let mut srv = None;
        self.device
            .CreateShaderResourceView(&texture, None, Some(&mut srv))
            .map_err(|error| format!("CreateShaderResourceView(atlas): {error}"))?;
        self.atlas_srv = srv;
        Ok(())
    }

    unsafe fn update_cover(&mut self, core: &ModCore) -> Result<(), String> {        let Some(cover) = core.cover() else {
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

    /// 第二张贴图（索引 1）：登录二维码的图片形式。内容由 `qr` 模块提供。
    unsafe fn update_extra(&mut self) -> Result<(), String> {
        let Some((id, image)) = crate::qr::current_image() else {
            self.extra_srv = None;
            self.extra_hash = 0;
            return Ok(());
        };
        if id == self.extra_hash && self.extra_srv.is_some() {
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
            .map_err(|error| format!("CreateTexture2D(extra): {error}"))?;
        let texture = texture.ok_or("CreateTexture2D 未返回纹理")?;
        let mut srv = None;
        self.device
            .CreateShaderResourceView(&texture, None, Some(&mut srv))
            .map_err(|error| format!("CreateShaderResourceView(extra): {error}"))?;
        self.extra_srv = srv;
        self.extra_hash = id;
        Ok(())
    }

    /// 第三张贴图（索引 2）：封面图集。内容由 `images` 模块提供，版本号变了才重新上传。
    unsafe fn update_covers(&mut self) -> Result<(), String> {
        let Some((version, pixels)) = crate::images::current_atlas() else {
            return Ok(());
        };
        let size = crate::images::ATLAS_SIZE;
        let expected = (size * size * 4) as usize;
        if pixels.len() != expected {
            return Err(format!(
                "封面图集尺寸不符：期望 {expected} 字节，实际 {}",
                pixels.len()
            ));
        }
        if version == self.cover_atlas_hash && self.cover_atlas_srv.is_some() {
            return Ok(());
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size,
            Height: size,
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
            pSysMem: pixels.as_ptr() as *const c_void,
            SysMemPitch: size * 4,
            SysMemSlicePitch: size * size * 4,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        self.device
            .CreateTexture2D(&desc, Some(&data), Some(&mut texture))
            .map_err(|error| format!("CreateTexture2D(cover atlas): {error}"))?;
        let texture = texture.ok_or("CreateTexture2D(cover atlas) 未返回纹理")?;
        let mut srv = None;
        self.device
            .CreateShaderResourceView(&texture, None, Some(&mut srv))
            .map_err(|error| format!("CreateShaderResourceView(cover atlas): {error}"))?;
        self.cover_atlas_srv = srv;
        self.cover_atlas_hash = version;
        Ok(())
    }

    unsafe fn create_backdrop(&self, desc: &D3D11_TEXTURE2D_DESC) -> Result<Backdrop, String> {
        let format = desc.Format;
        let capture_desc = D3D11_TEXTURE2D_DESC {
            Width: desc.Width,
            Height: desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut capture: Option<ID3D11Texture2D> = None;
        self.device
            .CreateTexture2D(&capture_desc, None, Some(&mut capture))
            .map_err(|error| format!("CreateTexture2D(capture): {error}"))?;
        let capture = capture.ok_or("CreateTexture2D(capture) 未返回纹理")?;
        let mut capture_srv = None;
        self.device
            .CreateShaderResourceView(&capture, None, Some(&mut capture_srv))
            .map_err(|error| format!("CreateShaderResourceView(capture): {error}"))?;
        let capture_srv = capture_srv.ok_or("CreateShaderResourceView(capture) 未返回视图")?;

        let surface = |width: u32, height: u32| -> Result<Surface, String> {
            let surface_desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut texture: Option<ID3D11Texture2D> = None;
            self.device
                .CreateTexture2D(&surface_desc, None, Some(&mut texture))
                .map_err(|error| format!("CreateTexture2D(blur {width}x{height}): {error}"))?;
            let texture = texture.ok_or("CreateTexture2D(blur) 未返回纹理")?;
            let mut rtv = None;
            self.device
                .CreateRenderTargetView(&texture, None, Some(&mut rtv))
                .map_err(|error| format!("CreateRenderTargetView(blur): {error}"))?;
            let rtv = rtv.ok_or("CreateRenderTargetView(blur) 未返回视图")?;
            let mut srv = None;
            self.device
                .CreateShaderResourceView(&texture, None, Some(&mut srv))
                .map_err(|error| format!("CreateShaderResourceView(blur): {error}"))?;
            let srv = srv.ok_or("CreateShaderResourceView(blur) 未返回视图")?;
            Ok(Surface {
                texture,
                rtv,
                srv,
                width,
                height,
            })
        };

        let half_width = (desc.Width / 2).max(1);
        let half_height = (desc.Height / 2).max(1);
        let soft_width = (desc.Width / 4).max(1);
        let soft_height = (desc.Height / 4).max(1);
        let frost_width = (desc.Width / 8).max(1);
        let frost_height = (desc.Height / 8).max(1);
        Ok(Backdrop {
            capture,
            capture_srv,
            half: surface(half_width, half_height)?,
            soft_a: surface(soft_width, soft_height)?,
            soft_b: surface(soft_width, soft_height)?,
            frost_a: surface(frost_width, frost_height)?,
            frost_b: surface(frost_width, frost_height)?,
            width: desc.Width,
            height: desc.Height,
            format,
        })
    }

    unsafe fn prepare_backdrop(
        &mut self,
        backbuffer: &ID3D11Texture2D,
        width: u32,
        height: u32,
        time: f64,
    ) -> Result<(), String> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        backbuffer.GetDesc(&mut desc);
        let recreate = self
            .backdrop
            .as_ref()
            .is_none_or(|backdrop| {
                backdrop.width != width || backdrop.height != height || backdrop.format != desc.Format
            });
        if recreate {
            self.backdrop = Some(self.create_backdrop(&desc)?);
        }
        let Some(backdrop) = self.backdrop.take() else {
            return Ok(());
        };
        // 先解绑 RTV，避免从“仍作为渲染目标”的纹理复制。
        self.context
            .OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
        self.context.CopyResource(&backdrop.capture, backbuffer);

        self.context.IASetInputLayout(&self.layout);
        self.context
            .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        let stride = std::mem::size_of::<Vertex>() as u32;
        self.context.IASetVertexBuffers(
            0,
            1,
            Some(&Some(self.fullscreen_buffer.clone())),
            Some(&stride),
            Some(&0),
        );
        self.context
            .IASetIndexBuffer(&self.index_buffer, DXGI_FORMAT_R32_UINT, 0);
        self.context.VSSetShader(&self.vs, None);
        self.context
            .VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
        self.context
            .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        self.context.OMSetBlendState(None, None, 0xffff_ffff);
        self.context.OMSetDepthStencilState(&self.depth, 0);
        self.context.RSSetState(&self.raster);
        self.upload_constants([1.0, 1.0, time as f32, 0.0])?;

        // 原图 → 1/2 → 1/4 soft → 1/8 frost。
        self.draw_quad(
            &backdrop.half,
            &self.ps_downsample,
            &backdrop.capture_srv,
            None,
        )?;
        self.draw_quad(
            &backdrop.soft_a,
            &self.ps_downsample,
            &backdrop.half.srv,
            None,
        )?;
        self.blur_surface(&backdrop.soft_a, &backdrop.soft_b, 1.0, 2)?;
        self.draw_quad(
            &backdrop.frost_a,
            &self.ps_downsample,
            &backdrop.soft_a.srv,
            None,
        )?;
        self.blur_surface(&backdrop.frost_a, &backdrop.frost_b, 1.6, 3)?;
        self.backdrop = Some(backdrop);
        Ok(())
    }

    unsafe fn blur_surface(
        &self,
        a: &Surface,
        b: &Surface,
        spread: f32,
        iterations: u32,
    ) -> Result<(), String> {
        for _ in 0..iterations {
            self.draw_quad(
                b,
                &self.ps_blur,
                &a.srv,
                Some(([1.0, 0.0], [spread / a.width as f32, spread / a.height as f32])),
            )?;
            self.draw_quad(
                a,
                &self.ps_blur,
                &b.srv,
                Some(([0.0, 1.0], [spread / b.width as f32, spread / b.height as f32])),
            )?;
        }
        Ok(())
    }

    unsafe fn draw_quad(
        &self,
        target: &Surface,
        shader: &ID3D11PixelShader,
        source: &ID3D11ShaderResourceView,
        blur: Option<([f32; 2], [f32; 2])>,
    ) -> Result<(), String> {
        let render_targets = [Some(target.rtv.clone())];
        self.context
            .OMSetRenderTargets(Some(&render_targets), None::<&ID3D11DepthStencilView>);
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: target.width as f32,
            Height: target.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        self.context.RSSetViewports(Some(&[viewport]));
        self.context.PSSetShader(shader, None);
        self.context.PSSetShaderResources(0, Some(&[Some(source.clone())]));
        if let Some((direction, texel)) = blur {
            self.upload_blur([direction[0], direction[1], texel[0], texel[1]])?;
            self.context
                .PSSetConstantBuffers(1, Some(&[Some(self.blur_constants.clone())]));
        }
        self.context.DrawIndexed(6, 0, 0);
        Ok(())
    }

    unsafe fn upload_constants(&self, data: [f32; 4]) -> Result<(), String> {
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
        std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, mapped.pData as *mut u8, 16);
        self.context.Unmap(&self.constants, 0);
        Ok(())
    }

    unsafe fn upload_blur(&self, data: [f32; 4]) -> Result<(), String> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        self.context
            .Map(
                &self.blur_constants,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )
            .map_err(|error| format!("Map blur constant buffer: {error}"))?;
        std::ptr::copy_nonoverlapping(data.as_ptr() as *const u8, mapped.pData as *mut u8, 16);
        self.context.Unmap(&self.blur_constants, 0);
        Ok(())
    }
}

fn demo_clock() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn build_list(core: &ModCore, width: f32, height: f32) -> DrawList {
    let mut list = crate::overlay::build(Some(core), width, height);
    // 诊断开关：debug-fill 标记存在时叠加一块不透明色块，
    // 用来确认“绘制是否真的进入了被呈现的后台缓冲”。
    static DEBUG_FILL: OnceLock<bool> = OnceLock::new();
    if *DEBUG_FILL.get_or_init(|| crate::has_marker("debug-fill")) {
        list.push_rect(PaintRect::filled(
            Rect::new(48.0, 48.0, 360.0, 180.0),
            0.0,
            Color::rgba(255, 0, 255, 255),
        ));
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
