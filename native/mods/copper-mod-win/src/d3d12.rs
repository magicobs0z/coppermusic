//! D3D12 游戏覆盖层后端：用 D3D11on12 复用 D3D11 玻璃管线。
//!
//! 新版 Bedrock 的交换链由 D3D12 设备创建，直接向交换链要 D3D11 设备会得到
//! `E_NOINTERFACE`。这里在游戏的 D3D12 设备与创建交换链时的命令队列上建立
//! D3D11on12 设备，把每个后台缓冲包装成 `ID3D11Texture2D`，在 Present 内
//! Acquire → 绘制 → Release → Flush。着色器、输入布局、模糊链与状态保存全部
//! 与 D3D11 直连路径共用同一份实现（`d3d11::render_texture`）。

use crate::{d3d11, diag, hooks};
use copper_mod_core::ModCore;
use std::sync::{Mutex, OnceLock};
use windows::core::{IUnknown, Interface};
use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Direct3D11on12::{
    D3D11On12CreateDevice, D3D11_RESOURCE_FLAGS, ID3D11On12Device,
};
use windows::Win32::Graphics::Direct3D12::{
    ID3D12CommandQueue, ID3D12Device, ID3D12Resource, D3D12_RESOURCE_STATE_PRESENT,
};
use windows::Win32::Graphics::Dxgi::{IDXGISwapChain, IDXGISwapChain3};

/// 一个被包装的后台缓冲：同时持有 D3D12 资源与 D3D11 视图。
struct WrappedBuffer {
    /// 仅用于保持 D3D12 资源存活，绘制只用到 D3D11 视图。
    #[allow(dead_code)]
    resource12: ID3D12Resource,
    texture11: ID3D11Texture2D,
}

struct Backend {
    device: ID3D11Device,
    device_raw: usize,
    context: ID3D11DeviceContext,
    on12: ID3D11On12Device,
    d3d12_device_raw: usize,
    swapchain_raw: usize,
    /// 下标与 `IDXGISwapChain3::GetCurrentBackBufferIndex` 对应。
    wrapped: Vec<WrappedBuffer>,
    failed: bool,
}

static SLOT: OnceLock<Mutex<Option<Backend>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<Backend>> {
    SLOT.get_or_init(|| Mutex::new(None))
}

/// 交换链 `GetDevice` 能取到 `ID3D12Device` 即为 DX12 设备。
pub fn detect(swapchain: &IDXGISwapChain) -> bool {
    unsafe {
        let (hr, out) = d3d11::raw_get_device(
            Interface::as_raw(swapchain),
            &<ID3D12Device as Interface>::IID,
        );
        if hr < 0 || out.is_null() {
            return false;
        }
        drop(ID3D12Device::from_raw(out));
        true
    }
}

/// `ResizeBuffers` 之前必须丢弃包装资源：它们持有后台缓冲引用，
/// 留着会让交换链无法重建缓冲。
pub fn on_resize() {
    if let Some(backend) = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
    {
        backend.wrapped.clear();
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
        d3d11::log_limited("D3D12 覆盖层渲染 panic，本帧跳过");
    }
}

unsafe fn render_inner(swapchain: &IDXGISwapChain, core: &ModCore) {
    let swapchain_raw = Interface::as_raw(swapchain) as usize;
    let Some(queue) = hooks::queue_for(swapchain_raw) else {
        d3d11::log_limited("未找到该交换链的 D3D12 命令队列，跳过覆盖层");
        return;
    };
    let (hr, device12_raw) = d3d11::raw_get_device(
        Interface::as_raw(swapchain),
        &<ID3D12Device as Interface>::IID,
    );
    if hr < 0 || device12_raw.is_null() {
        d3d11::log_limited(&format!("GetDevice(D3D12) hr={hr:#x}，跳过覆盖层"));
        return;
    }
    // 接管 GetDevice 返回的引用，后端存活期间一直持有。
    let device12 = ID3D12Device::from_raw(device12_raw);

    let mut guard = slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let recreate = match guard.as_ref() {
        Some(backend) => {
            backend.d3d12_device_raw != device12_raw as usize
                || backend.swapchain_raw != swapchain_raw
        }
        None => true,
    };
    if recreate {
        match Backend::new(&device12, &queue, device12_raw as usize, swapchain_raw) {
            Ok(backend) => {
                *guard = Some(backend);
                diag::log("D3D11on12 设备创建完成");
            }
            Err(error) => {
                d3d11::log_limited(&format!("D3D11on12 设备创建失败: {error}"));
                return;
            }
        }
    }
    let Some(backend) = guard.as_mut() else {
        return;
    };
    if backend.failed {
        return;
    }
    if let Err(error) = backend.draw(swapchain, core) {
        backend.failed = true;
        d3d11::log_limited(&format!("D3D12 覆盖层绘制失败: {error}"));
    }
}

impl Backend {
    unsafe fn new(
        device12: &ID3D12Device,
        queue: &ID3D12CommandQueue,
        d3d12_device_raw: usize,
        swapchain_raw: usize,
    ) -> Result<Self, String> {
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        // 队列数组要求持有 IUnknown：克隆一份，调用结束后自动释放。
        let queues = [Some(queue.cast::<IUnknown>().map_err(|error| {
            format!("QI IUnknown(queue): {error}")
        })?)];
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11On12CreateDevice(
            device12,
            0,
            Some(&levels),
            Some(&queues),
            0,
            Some(&mut device),
            Some(&mut context),
            None,
        )
        .map_err(|error| format!("D3D11On12CreateDevice: {error}"))?;
        let device = device.ok_or("D3D11On12CreateDevice 未返回设备")?;
        let context = context.ok_or("D3D11On12CreateDevice 未返回上下文")?;
        let on12: ID3D11On12Device = device
            .cast()
            .map_err(|error| format!("QI ID3D11On12Device: {error}"))?;
        diag::log(&format!(
            "D3D11on12 设备就绪: d3d12={d3d12_device_raw:#x} queue={:p}",
            Interface::as_raw(queue)
        ));
        Ok(Self {
            device_raw: Interface::as_raw(&device) as usize,
            device,
            context,
            on12,
            d3d12_device_raw,
            swapchain_raw,
            wrapped: Vec::new(),
            failed: false,
        })
    }

    unsafe fn draw(
        &mut self,
        swapchain: &IDXGISwapChain,
        core: &ModCore,
    ) -> Result<(), String> {
        let swapchain3: IDXGISwapChain3 = swapchain
            .cast()
            .map_err(|error| format!("QI IDXGISwapChain3: {error}"))?;
        let index = swapchain3.GetCurrentBackBufferIndex() as usize;
        if self.wrapped.len() <= index {
            self.wrap_buffers(swapchain, index + 1)?;
        }
        d3d11::log_limited(&format!(
            "D3D12 绘制：后台缓冲下标 {index}，已包装 {} 个",
            self.wrapped.len()
        ));
        let Some(buffer) = self.wrapped.get(index) else {
            return Err(format!("后台缓冲下标 {index} 超出包装数量"));
        };
        let texture = buffer.texture11.clone();
        let resource: ID3D11Resource = texture
            .cast()
            .map_err(|error| format!("QI ID3D11Resource: {error}"))?;
        self.on12.AcquireWrappedResources(&[Some(resource.clone())]);
        let result = d3d11::render_texture(
            &self.device,
            &self.context,
            self.device_raw,
            &texture,
            Some(core),
            None,
            true,
        );
        // 诊断开关：debug-readback 标记存在时把后台缓冲拷回内存，
        // 用来确认“绘制是否真的落在被呈现的那张缓冲上”。
        static DEBUG_READBACK: OnceLock<bool> = OnceLock::new();
        let staging = if *DEBUG_READBACK.get_or_init(|| crate::has_marker("debug-readback")) {
            self.capture_for_readback(&texture)
        } else {
            None
        };
        // 必须先 Release 再 Flush：Flush 才会把绘制提交到游戏命令队列。
        self.on12.ReleaseWrappedResources(&[Some(resource)]);
        self.context.Flush();
        if let Some(staging) = staging {
            self.report_readback(&staging);
        }
        result
    }

    /// 把后台缓冲拷到一张可读纹理（此时资源仍处于已 Acquire 状态）。
    unsafe fn capture_for_readback(&self, backbuffer: &ID3D11Texture2D) -> Option<ID3D11Texture2D> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        backbuffer.GetDesc(&mut desc);
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: desc.Width,
            Height: desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: desc.Format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        if let Err(error) = self
            .device
            .CreateTexture2D(&staging_desc, None, Some(&mut staging))
        {
            diag::log(&format!("回读纹理创建失败: {error}"));
            return None;
        }
        let staging = staging?;
        self.context.CopyResource(&staging, backbuffer);
        Some(staging)
    }

    /// 读取调试色块位置的像素，确认绘制结果是否真的写进了后台缓冲。
    unsafe fn report_readback(&self, staging: &ID3D11Texture2D) {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if let Err(error) = self.context.Map(
            staging,
            0,
            D3D11_MAP_READ,
            0,
            Some(&mut mapped),
        ) {
            diag::log(&format!("回读映射失败: {error}"));
            return;
        }
        let sample = |x: u32, y: u32| -> [u8; 4] {
            let row = mapped.pData as *const u8;
            let pixel = row.add((y as usize) * mapped.RowPitch as usize + (x as usize) * 4);
            [*pixel, *pixel.add(1), *pixel.add(2), *pixel.add(3)]
        };
        let inside = sample(60, 60);
        let outside = sample(900, 500);
        diag::log(&format!(
            "回读像素 BGRA(60,60)={inside:?}（调试色块内） BGRA(900,500)={outside:?}"
        ));
        self.context.Unmap(staging, 0);
    }

    unsafe fn wrap_buffers(
        &mut self,
        swapchain: &IDXGISwapChain,
        needed: usize,
    ) -> Result<(), String> {
        self.wrapped.clear();
        for index in 0..needed as u32 {
            let resource12: ID3D12Resource = swapchain
                .GetBuffer(index)
                .map_err(|error| format!("GetBuffer({index}): {error}"))?;
            let flags = D3D11_RESOURCE_FLAGS {
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                MiscFlags: 0,
                CPUAccessFlags: 0,
                StructureByteStride: 0,
            };
            let mut texture: Option<ID3D11Texture2D> = None;
            self.on12
                .CreateWrappedResource(
                    &resource12,
                    &flags,
                    D3D12_RESOURCE_STATE_PRESENT,
                    D3D12_RESOURCE_STATE_PRESENT,
                    &mut texture,
                )
                .map_err(|error| format!("CreateWrappedResource({index}): {error}"))?;
            let texture = texture.ok_or("CreateWrappedResource 未返回纹理")?;
            self.wrapped.push(WrappedBuffer {
                resource12,
                texture11: texture,
            });
        }
        diag::log(&format!(
            "D3D12 后台缓冲包装完成，共 {} 个",
            self.wrapped.len()
        ));
        Ok(())
    }
}
