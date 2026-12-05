//! DXGI 钩子与热键。只在 DllMain 创建的引导线程里安装。
//!
//! 不再创建 Dummy D3D11 设备和交换链（在 GDK 游戏里会破坏其图形初始化）。
//! 现在只创建轻量的 DXGI 工厂，补工厂 vtable 的换链方法；游戏自己创建交换链时
//! 捕获实例并补 Present / Present1 / ResizeBuffers。

use crate::{d3d11, d3d12, diag, CORE, VISIBLE};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use windows::core::Interface;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, DXGI_PRESENT_PARAMETERS, DXGI_SWAP_CHAIN_DESC,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FULLSCREEN_DESC,
};
use windows::Win32::System::Memory::{VirtualProtect, PAGE_PROTECTION_FLAGS, PAGE_READWRITE};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG, WM_HOTKEY,
};

type PresentFn = unsafe extern "system" fn(*mut std::ffi::c_void, u32, u32) -> i32;
type Present1Fn = unsafe extern "system" fn(
    *mut std::ffi::c_void,
    u32,
    u32,
    *const DXGI_PRESENT_PARAMETERS,
) -> i32;
type ResizeBuffersFn =
    unsafe extern "system" fn(*mut std::ffi::c_void, u32, u32, u32, u32, u32) -> i32;
type CreateSwapChainFn = unsafe extern "system" fn(
    *mut std::ffi::c_void,
    *mut std::ffi::c_void,
    *const DXGI_SWAP_CHAIN_DESC,
    *mut *mut std::ffi::c_void,
) -> i32;
type CreateSwapChainForHwndFn = unsafe extern "system" fn(
    *mut std::ffi::c_void,
    *mut std::ffi::c_void,
    isize,
    *const DXGI_SWAP_CHAIN_DESC1,
    *const DXGI_SWAP_CHAIN_FULLSCREEN_DESC,
    *mut std::ffi::c_void,
    *mut *mut std::ffi::c_void,
) -> i32;
type CreateSwapChainForCoreWindowFn = unsafe extern "system" fn(
    *mut std::ffi::c_void,
    *mut std::ffi::c_void,
    *mut std::ffi::c_void,
    *const DXGI_SWAP_CHAIN_DESC1,
    *mut std::ffi::c_void,
    *mut *mut std::ffi::c_void,
) -> i32;
type CreateSwapChainForCompositionFn = unsafe extern "system" fn(
    *mut std::ffi::c_void,
    *mut std::ffi::c_void,
    *const DXGI_SWAP_CHAIN_DESC1,
    *mut std::ffi::c_void,
    *mut *mut std::ffi::c_void,
) -> i32;

static ORIGINAL_PRESENT: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_PRESENT1: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_RESIZE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_CREATE_SWAPCHAIN: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_CREATE_SWAPCHAIN_FOR_HWND: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_CREATE_SWAPCHAIN_FOR_CORE_WINDOW: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_CREATE_SWAPCHAIN_FOR_COMPOSITION: AtomicUsize = AtomicUsize::new(0);
static D3D12_WARNED: AtomicUsize = AtomicUsize::new(0);
static PRESENT_FRAMES: AtomicUsize = AtomicUsize::new(0);
static PRESENT1_FRAMES: AtomicUsize = AtomicUsize::new(0);
/// 交换链 vtable 是进程级共享的，同一条 vtable 只补一次。
static PATCHED_SWAPCHAIN_VTABLES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

pub fn install_swapchain_hook() {
    let result = std::panic::catch_unwind(|| unsafe { install_inner() });
    match result {
        Ok(Ok(())) => diag::log("DXGI 工厂钩子已安装"),
        Ok(Err(error)) => diag::log(&format!("DXGI 工厂钩子安装失败: {error}")),
        Err(_) => diag::log("DXGI 工厂钩子安装 panic"),
    }
}

unsafe fn install_inner() -> Result<(), String> {
    // 只创建工厂，不创建设备/交换链：GDK 游戏对额外的 D3D11 设备很敏感。
    let factory: IDXGIFactory1 =
        CreateDXGIFactory1().map_err(|error| format!("CreateDXGIFactory1: {error}"))?;
    let raw = Interface::as_raw(&factory) as *const usize;
    let vtable = *raw;

    patch_slot(vtable, 10, create_swapchain_detour as usize, &ORIGINAL_CREATE_SWAPCHAIN)?;
    patch_slot(
        vtable,
        15,
        create_swapchain_for_hwnd_detour as usize,
        &ORIGINAL_CREATE_SWAPCHAIN_FOR_HWND,
    )?;
    patch_slot(
        vtable,
        16,
        create_swapchain_for_core_window_detour as usize,
        &ORIGINAL_CREATE_SWAPCHAIN_FOR_CORE_WINDOW,
    )?;
    patch_slot(
        vtable,
        17,
        create_swapchain_for_composition_detour as usize,
        &ORIGINAL_CREATE_SWAPCHAIN_FOR_COMPOSITION,
    )?;
    Ok(())
}

/// 修补 vtable 指定槽位，并记录原函数地址。
unsafe fn patch_slot(
    vtable: usize,
    index: usize,
    detour: usize,
    original: &AtomicUsize,
) -> Result<(), String> {
    if vtable == 0 {
        return Err("vtable 为空".into());
    }
    let slot = (vtable + index * std::mem::size_of::<usize>()) as *mut usize;
    original.store(*slot, Ordering::Release);
    let mut old_protect = PAGE_PROTECTION_FLAGS(0);
    VirtualProtect(
        slot as *const _,
        std::mem::size_of::<usize>(),
        PAGE_READWRITE,
        &mut old_protect,
    )
    .map_err(|error| format!("VirtualProtect({index}): {error}"))?;
    *slot = detour;
    let mut restore = PAGE_PROTECTION_FLAGS(0);
    let _ = VirtualProtect(
        slot as *const _,
        std::mem::size_of::<usize>(),
        old_protect,
        &mut restore,
    );
    Ok(())
}

/// 捕获游戏创建的交换链，补 Present / Present1 / ResizeBuffers。
unsafe fn attach_swapchain(method: &str, raw: *mut std::ffi::c_void) {
    if raw.is_null() {
        return;
    }
    let vtable = *(raw as *const *const usize) as usize;
    if vtable == 0 {
        return;
    }
    {
        let mut patched = PATCHED_SWAPCHAIN_VTABLES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if patched.contains(&vtable) {
            return;
        }
        patched.push(vtable);
    }
    let _ = patch_slot(vtable, 8, present_detour as usize, &ORIGINAL_PRESENT);
    let _ = patch_slot(vtable, 13, resize_detour as usize, &ORIGINAL_RESIZE);
    let _ = patch_slot(vtable, 22, present1_detour as usize, &ORIGINAL_PRESENT1);
    diag::log(&format!(
        "已捕获游戏交换链（{method}），Present/Present1 钩子已安装"
    ));
}

unsafe extern "system" fn create_swapchain_detour(
    this: *mut std::ffi::c_void,
    device: *mut std::ffi::c_void,
    desc: *const DXGI_SWAP_CHAIN_DESC,
    out: *mut *mut std::ffi::c_void,
) -> i32 {
    let original: CreateSwapChainFn =
        std::mem::transmute(ORIGINAL_CREATE_SWAPCHAIN.load(Ordering::Acquire));
    let result = original(this, device, desc, out);
    if result >= 0 && !out.is_null() {
        if !desc.is_null() {
            let d = &*desc;
            diag::log(&format!(
                "交换链参数 CreateSwapChain: format={:?} effect={:?} buffers={} {}x{}",
                d.BufferDesc.Format, d.SwapEffect, d.BufferCount, d.BufferDesc.Width, d.BufferDesc.Height
            ));
        }
        attach_swapchain("CreateSwapChain", *out);
    }
    result
}

unsafe extern "system" fn create_swapchain_for_hwnd_detour(
    this: *mut std::ffi::c_void,
    device: *mut std::ffi::c_void,
    hwnd: isize,
    desc: *const DXGI_SWAP_CHAIN_DESC1,
    fullscreen: *const DXGI_SWAP_CHAIN_FULLSCREEN_DESC,
    output: *mut std::ffi::c_void,
    out: *mut *mut std::ffi::c_void,
) -> i32 {
    let original: CreateSwapChainForHwndFn =
        std::mem::transmute(ORIGINAL_CREATE_SWAPCHAIN_FOR_HWND.load(Ordering::Acquire));
    let result = original(this, device, hwnd, desc, fullscreen, output, out);
    if result >= 0 && !out.is_null() {
        if !desc.is_null() {
            let d = &*desc;
            diag::log(&format!(
                "交换链参数 CreateSwapChainForHwnd: format={:?} effect={:?} buffers={} {}x{}",
                d.Format, d.SwapEffect, d.BufferCount, d.Width, d.Height
            ));
        }
        attach_swapchain("CreateSwapChainForHwnd", *out);
    }
    result
}

unsafe extern "system" fn create_swapchain_for_core_window_detour(
    this: *mut std::ffi::c_void,
    device: *mut std::ffi::c_void,
    core_window: *mut std::ffi::c_void,
    desc: *const DXGI_SWAP_CHAIN_DESC1,
    output: *mut std::ffi::c_void,
    out: *mut *mut std::ffi::c_void,
) -> i32 {
    let original: CreateSwapChainForCoreWindowFn = std::mem::transmute(
        ORIGINAL_CREATE_SWAPCHAIN_FOR_CORE_WINDOW.load(Ordering::Acquire),
    );
    let result = original(this, device, core_window, desc, output, out);
    if result >= 0 && !out.is_null() {
        if !desc.is_null() {
            let d = &*desc;
            diag::log(&format!(
                "交换链参数 CreateSwapChainForCoreWindow: format={:?} effect={:?} buffers={} {}x{}",
                d.Format, d.SwapEffect, d.BufferCount, d.Width, d.Height
            ));
        }
        attach_swapchain("CreateSwapChainForCoreWindow", *out);
    }
    result
}

unsafe extern "system" fn create_swapchain_for_composition_detour(
    this: *mut std::ffi::c_void,
    device: *mut std::ffi::c_void,
    desc: *const DXGI_SWAP_CHAIN_DESC1,
    output: *mut std::ffi::c_void,
    out: *mut *mut std::ffi::c_void,
) -> i32 {
    let original: CreateSwapChainForCompositionFn = std::mem::transmute(
        ORIGINAL_CREATE_SWAPCHAIN_FOR_COMPOSITION.load(Ordering::Acquire),
    );
    let result = original(this, device, desc, output, out);
    if result >= 0 && !out.is_null() {
        if !desc.is_null() {
            let d = &*desc;
            diag::log(&format!(
                "交换链参数 CreateSwapChainForComposition: format={:?} effect={:?} buffers={} {}x{}",
                d.Format, d.SwapEffect, d.BufferCount, d.Width, d.Height
            ));
        }
        attach_swapchain("CreateSwapChainForComposition", *out);
    }
    result
}

/// 在 Present/Present1 内绘制覆盖层；只有连上后端（CORE 存在）时才动 GPU。
unsafe fn render_overlay(this: *mut std::ffi::c_void) {
    // 诊断开关：disable-render 标记存在时只透传，不碰 GPU。
    static RENDER_DISABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *RENDER_DISABLED.get_or_init(|| crate::has_marker("disable-render")) {
        return;
    }
    if let Some(core) = CORE.get() {
        let swapchain = &*(this as *const windows::Win32::Graphics::Dxgi::IDXGISwapChain);
        if d3d12::detect(swapchain) {
            if D3D12_WARNED.swap(1, Ordering::Relaxed) == 0 {
                diag::log("检测到 D3D12 设备，v1 覆盖层保持禁用");
            }
        } else {
            d3d11::render_frame(swapchain, core, VISIBLE.load(Ordering::Relaxed));
        }
    }
}

unsafe extern "system" fn present_detour(
    this: *mut std::ffi::c_void,
    sync_interval: u32,
    flags: u32,
) -> i32 {
    let frame = PRESENT_FRAMES.fetch_add(1, Ordering::Relaxed);
    if frame == 0 {
        diag::log(if CORE.get().is_some() {
            "Present 首帧：开始渲染"
        } else {
            "Present 已到达，但未连接后端，跳过绘制"
        });
    }
    let result = std::panic::catch_unwind(|| render_overlay(this));
    if result.is_err() {
        diag::log("Present 渲染 panic，本帧跳过");
    }
    if frame == 0 {
        diag::log("Present 首帧：渲染返回");
    } else if (frame + 1) % 300 == 0 {
        diag::log(&format!("Present 第 {} 帧", frame + 1));
    }
    let original: PresentFn = std::mem::transmute(ORIGINAL_PRESENT.load(Ordering::Acquire));
    original(this, sync_interval, flags)
}

unsafe extern "system" fn present1_detour(
    this: *mut std::ffi::c_void,
    sync_interval: u32,
    flags: u32,
    present_parameters: *const DXGI_PRESENT_PARAMETERS,
) -> i32 {
    let frame = PRESENT1_FRAMES.fetch_add(1, Ordering::Relaxed);
    if frame == 0 {
        diag::log(if CORE.get().is_some() {
            "Present1 首帧：开始渲染（游戏走 Present1）"
        } else {
            "Present1 已到达，但未连接后端，跳过绘制"
        });
    }
    let result = std::panic::catch_unwind(|| render_overlay(this));
    if result.is_err() {
        diag::log("Present1 渲染 panic，本帧跳过");
    }
    if frame == 0 {
        diag::log("Present1 首帧：渲染返回");
    } else if (frame + 1) % 300 == 0 {
        diag::log(&format!("Present1 第 {} 帧", frame + 1));
    }
    let original: Present1Fn =
        std::mem::transmute(ORIGINAL_PRESENT1.load(Ordering::Acquire));
    original(this, sync_interval, flags, present_parameters)
}

unsafe extern "system" fn resize_detour(
    this: *mut std::ffi::c_void,
    buffer_count: u32,
    width: u32,
    height: u32,
    new_format: u32,
    swapchain_flags: u32,
) -> i32 {
    let original: ResizeBuffersFn = std::mem::transmute(ORIGINAL_RESIZE.load(Ordering::Acquire));
    let result = original(
        this,
        buffer_count,
        width,
        height,
        new_format,
        swapchain_flags,
    );
    let _ = std::panic::catch_unwind(|| {
        if result >= 0 {
            d3d11::on_resize();
        }
    });
    result
}

pub fn install_hotkey() {
    std::thread::Builder::new()
        .name("copper-mod-hotkey".into())
        .spawn(|| unsafe {
            if RegisterHotKey(None, 1, HOT_KEY_MODIFIERS(0), 'M' as u32).is_err() {
                diag::log("M 热键注册失败");
                return;
            }
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                if message.message == WM_HOTKEY {
                    let visible = VISIBLE.load(Ordering::Relaxed);
                    VISIBLE.store(!visible, Ordering::Relaxed);
                }
                let _ = TranslateMessage(&message);
                let _ = DispatchMessageW(&message);
            }
        })
        .ok();
}
