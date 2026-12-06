//! DXGI 钩子与热键。只在 DllMain 创建的引导线程里安装。
//!
//! 不再创建 Dummy D3D11 设备和交换链（在 GDK 游戏里会破坏其图形初始化）。
//! 现在只创建轻量的 DXGI 工厂，补工厂 vtable 的换链方法；游戏自己创建交换链时
//! 捕获实例并补 Present / Present1 / ResizeBuffers。

use crate::{d3d11, d3d12, diag, CORE, VISIBLE};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, DXGI_PRESENT_PARAMETERS, DXGI_SWAP_CHAIN_DESC,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FULLSCREEN_DESC,
};
use windows::Win32::System::Memory::{VirtualProtect, PAGE_PROTECTION_FLAGS, PAGE_READWRITE};

/// 手写 VEH 绑定：避免为一个小接口引入整块 Debug 特性。
#[repr(C)]
struct ExceptionRecord {
    exception_code: i32,
    exception_flags: u32,
    exception_record: *mut ExceptionRecord,
    exception_address: *mut std::ffi::c_void,
    number_parameters: u32,
    exception_information: [usize; 15],
}

#[repr(C)]
struct ExceptionPointers {
    exception_record: *mut ExceptionRecord,
    context_record: *mut std::ffi::c_void,
}

#[link(name = "kernel32")]
extern "system" {
    fn AddVectoredExceptionHandler(
        first: u32,
        handler: Option<unsafe extern "system" fn(*mut ExceptionPointers) -> i32>,
    ) -> *mut std::ffi::c_void;
}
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
static PRESENT_FRAMES: AtomicUsize = AtomicUsize::new(0);
static PRESENT1_FRAMES: AtomicUsize = AtomicUsize::new(0);
/// 交换链 vtable 是进程级共享的，同一条 vtable 只补一次。
static PATCHED_SWAPCHAIN_VTABLES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// 交换链指针 → 创建它时使用的 D3D12 命令队列。
/// D3D11on12 必须拿到与交换链配套的队列才能把绘制排进 Present。
static SWAPCHAIN_QUEUES: Mutex<Vec<(usize, ID3D12CommandQueue)>> = Mutex::new(Vec::new());

/// 记录交换链对应的命令队列（第一个参数在 D3D12 下就是队列）。
unsafe fn remember_queue(swapchain: *mut std::ffi::c_void, first: *mut std::ffi::c_void) {
    if swapchain.is_null() || first.is_null() {
        return;
    }
    let vtable = *(first as *const *const usize) as usize;
    if vtable == 0 {
        return;
    }
    let query: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *const windows::core::GUID,
        *mut *mut std::ffi::c_void,
    ) -> i32 = std::mem::transmute(*(vtable as *const usize));
    let mut queue: *mut std::ffi::c_void = std::ptr::null_mut();
    let hr = query(
        first,
        &<ID3D12CommandQueue as Interface>::IID,
        &mut queue,
    );
    if hr < 0 || queue.is_null() {
        return;
    }
    // QueryInterface 已经给出一个引用，直接交给登记表持有。
    let owned = ID3D12CommandQueue::from_raw(queue);
    let mut queues = SWAPCHAIN_QUEUES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if queues.iter().any(|(raw, _)| *raw == swapchain as usize) {
        return;
    }
    diag::log(&format!(
        "交换链 {swapchain:p} 关联 D3D12 命令队列 {queue:p}"
    ));
    queues.push((swapchain as usize, owned));
}

/// 取交换链对应的命令队列（克隆一份引用给调用方）。
pub(crate) fn queue_for(swapchain_raw: usize) -> Option<ID3D12CommandQueue> {
    let queues = SWAPCHAIN_QUEUES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    queues
        .iter()
        .find(|(raw, _)| *raw == swapchain_raw)
        .map(|(_, queue)| queue.clone())
}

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

/// 记录异常地址与模块，用于定位覆盖层崩溃点。只记录前若干条，避免刷爆日志。
static VEH_LOGGED: AtomicUsize = AtomicUsize::new(0);
/// 标记当前是否处于覆盖层渲染路径中。
pub static IN_RENDER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STACK_WARNED: AtomicUsize = AtomicUsize::new(0);

/// 当前线程栈下限、上限与大致剩余空间（字节）。
fn thread_stack() -> (usize, usize, usize) {
    let mut low = 0usize;
    let mut high = 0usize;
    unsafe { windows::Win32::System::Threading::GetCurrentThreadStackLimits(&mut low, &mut high) };
    let probe = 0u8;
    let here = &probe as *const u8 as usize;
    (low, high, here.saturating_sub(low))
}

unsafe extern "system" fn veh_handler(info: *mut ExceptionPointers) -> i32 {
    let count = VEH_LOGGED.fetch_add(1, Ordering::Relaxed);
    if count < 20 && !info.is_null() {
        let record = (*info).exception_record;
        if !record.is_null() {
            let code = (*record).exception_code;
            let address = (*record).exception_address as usize;
            let params = (*record).number_parameters as usize;
            let access = if params >= 1 {
                (*record).exception_information[0]
            } else {
                0
            };
            let target = if params >= 2 {
                (*record).exception_information[1]
            } else {
                0
            };
            diag::log(&format!(
                "异常捕获: code={code:#x} rip={address:#x} module={} {} target={target:#x} tid={} in_render={}",
                describe_addr(address),
                if access == 0 { "read" } else { "write" },
                windows::Win32::System::Threading::GetCurrentThreadId(),
                IN_RENDER.load(Ordering::Relaxed)
            ));
        }
    }
    0 // EXCEPTION_CONTINUE_SEARCH
}

pub fn install_veh() {
    unsafe {
        let handle = AddVectoredExceptionHandler(1, Some(veh_handler));
        diag::log(if handle.is_null() {
            "VEH 安装失败"
        } else {
            "VEH 已安装"
        });
    }
}

/// 把函数地址解析成“模块名+偏移”，用于确认 vtable 槽位是否真的属于 dxgi.dll。
pub(crate) fn describe_addr(addr: usize) -> String {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW,
    };
    const UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
    const FROM_ADDRESS: u32 = 0x0000_0004;
    if addr == 0 {
        return "null".into();
    }
    let mut module = HMODULE::default();
    let ok = unsafe {
        GetModuleHandleExW(
            UNCHANGED_REFCOUNT | FROM_ADDRESS,
            PCWSTR(addr as *const u16),
            &mut module,
        )
    }
    .is_ok();
    if !ok {
        return format!("{addr:#x}(unknown)");
    }
    let mut buffer = vec![0u16; 512];
    let len = unsafe { GetModuleFileNameW(module, &mut buffer) } as usize;
    let path = String::from_utf16_lossy(&buffer[..len]);
    let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
    format!("{name}+{:#x}", addr - module.0 as usize)
}

fn is_dxgi(addr: usize) -> bool {
    describe_addr(addr).to_ascii_lowercase().contains("dxgi.dll")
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
    let slot = |index: usize| *((vtable + index * std::mem::size_of::<usize>()) as *const usize);
    diag::log(&format!(
        "交换链 {method}: this={raw:p} vtable={vtable:#x} GetDevice={} Present={} ResizeBuffers={} Present1={}",
        describe_addr(slot(7)),
        describe_addr(slot(8)),
        describe_addr(slot(13)),
        describe_addr(slot(22)),
    ));
    // 只补真正的 DXGI 交换链：若 Present 不在 dxgi.dll，说明是别的代理对象，
    // 盲目改 vtable 会让游戏在调用该槽位时跳进错误的函数。
    if !is_dxgi(slot(8)) {
        diag::log("Present 槽位不属于 dxgi.dll，跳过挂钩（疑似代理交换链）");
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
        // D3D12 下第一个参数是命令队列：记下来，D3D11on12 渲染要用。
        remember_queue(*out, device);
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
        remember_queue(*out, device);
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
        remember_queue(*out, device);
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

/// 图形后端：决定走 D3D11 直连还是 D3D11on12。
#[derive(Clone, Copy)]
enum Backend {
    D3D11,
    D3D12,
}

static BACKEND: OnceLock<Backend> = OnceLock::new();

/// 在 Present/Present1 内绘制覆盖层；只有连上后端（CORE 存在）时才动 GPU。
unsafe fn render_overlay(this: *mut std::ffi::c_void) {
    // 诊断开关：disable-render 标记存在时只透传，不碰 GPU。
    static RENDER_DISABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *RENDER_DISABLED.get_or_init(|| crate::has_marker("disable-render")) {
        return;
    }
    // 游戏 Present 线程栈可能很小：剩余空间不足时直接跳过，避免把游戏带崩。
    let (low, high, remaining) = thread_stack();
    const MIN_STACK: usize = 256 * 1024;
    if remaining < MIN_STACK {
        if STACK_WARNED.swap(1, Ordering::Relaxed) == 0 {
            diag::log(&format!(
                "Present 线程栈不足，跳过覆盖层渲染: low={low:#x} high={high:#x} 剩余≈{} KB",
                remaining / 1024
            ));
        }
        return;
    }
    if let Some(core) = CORE.get() {
        // 关键：windows-rs 的接口是“存放对象指针”的透明结构。
        // 不能把 this 的内存直接当成接口（那样 as_raw() 会取到对象的 vtable 指针），
        // 必须用 from_raw 让结构体持有对象指针；ManuallyDrop 避免结束时 Release 游戏的交换链。
        let swapchain = std::mem::ManuallyDrop::new(
            <windows::Win32::Graphics::Dxgi::IDXGISwapChain as Interface>::from_raw(this),
        );
        let backend = *BACKEND.get_or_init(|| {
            if d3d11::swapchain_has_d3d11(&swapchain) {
                diag::log("图形后端判定：D3D11 直连");
                Backend::D3D11
            } else {
                diag::log("图形后端判定：D3D12（走 D3D11on12）");
                Backend::D3D12
            }
        });
        let visible = VISIBLE.load(Ordering::Relaxed);
        if !visible {
            // 覆盖层隐藏时不能继续吞输入：立即清掉指针覆盖与键盘焦点，并丢掉排队的事件。
            crate::input::reset();
        }
        IN_RENDER.store(true, Ordering::Relaxed);
        match backend {
            Backend::D3D11 => d3d11::render_frame(&swapchain, core, visible),
            Backend::D3D12 => d3d12::render_frame(&swapchain, core, visible),
        }
        IN_RENDER.store(false, Ordering::Relaxed);
    }
}

unsafe extern "system" fn present_detour(
    this: *mut std::ffi::c_void,
    sync_interval: u32,
    flags: u32,
) -> i32 {
    let frame = PRESENT_FRAMES.fetch_add(1, Ordering::Relaxed);
    if frame == 0 {
        let vtable = *(this as *const *const usize) as usize;
        let get_device = if vtable != 0 {
            *((vtable + 7 * std::mem::size_of::<usize>()) as *const usize)
        } else {
            0
        };
        diag::log(&format!(
            "Present 首帧：开始渲染 this={this:p} vtable={vtable:#x} GetDevice={} tid={}",
            describe_addr(get_device),
            windows::Win32::System::Threading::GetCurrentThreadId()
        ));
        let (low, high, remaining) = thread_stack();
        diag::log(&format!(
            "Present 线程栈: low={low:#x} high={high:#x} 剩余≈{} KB",
            remaining / 1024
        ));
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
    let hr = original(this, sync_interval, flags);
    if frame < 8 {
        diag::log(&format!(
            "Present 帧{frame}: this={this:p} sync={sync_interval} flags={flags:#x} 原始返回={hr:#x}"
        ));
    }
    hr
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
    // 包装资源持有后台缓冲引用，必须在重建前丢弃，否则 ResizeBuffers 会失败。
    let _ = std::panic::catch_unwind(d3d12::on_resize);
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
                    // 隐藏时立刻放行输入，不等下一帧 Present（游戏暂停时 Present 可能不再调用）。
                    if visible {
                        crate::input::reset();
                    }
                }
                let _ = TranslateMessage(&message);
                let _ = DispatchMessageW(&message);
            }
        })
        .ok();
}
