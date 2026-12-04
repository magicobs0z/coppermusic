//! 交换链 vtable 补丁与热键。只在 DllMain 创建的引导线程里安装。

use crate::{d3d11, d3d12, CORE, VISIBLE};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{w, Interface};
use windows::Win32::Foundation::{BOOL, HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDeviceAndSwapChain, ID3D11Device, ID3D11DeviceContext,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_MODE_DESC, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGISwapChain, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::Memory::{VirtualProtect, PAGE_PROTECTION_FLAGS, PAGE_READWRITE};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, HOT_KEY_MODIFIERS};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, TranslateMessage, MSG,
    WINDOW_EX_STYLE, WM_HOTKEY, WS_OVERLAPPEDWINDOW,
};

type PresentFn = unsafe extern "system" fn(*mut std::ffi::c_void, u32, u32) -> i32;
type ResizeBuffersFn =
    unsafe extern "system" fn(*mut std::ffi::c_void, u32, u32, u32, u32, u32) -> i32;

static ORIGINAL_PRESENT: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_RESIZE: AtomicUsize = AtomicUsize::new(0);
static D3D12_WARNED: AtomicUsize = AtomicUsize::new(0);

pub fn install_swapchain_hook() {
    let result = std::panic::catch_unwind(|| unsafe { install_inner() });
    match result {
        Ok(Ok(())) => eprintln!("[copper-mod] 交换链钩子已安装"),
        Ok(Err(error)) => eprintln!("[copper-mod] 交换链钩子安装失败: {error}"),
        Err(_) => eprintln!("[copper-mod] 交换链钩子安装 panic"),
    }
}

unsafe fn install_inner() -> Result<(), String> {
    let hwnd: HWND = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("STATIC"),
        w!(""),
        WS_OVERLAPPEDWINDOW,
        0,
        0,
        4,
        4,
        None,
        None,
        None,
        None,
    )
    .map_err(|error| format!("CreateWindowExW: {error}"))?;

    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC {
            Width: 4,
            Height: 4,
            RefreshRate: DXGI_RATIONAL {
                Numerator: 60,
                Denominator: 1,
            },
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ..Default::default()
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 1,
        OutputWindow: hwnd,
        Windowed: BOOL(1),
        SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
        Flags: 0,
    };

    let mut swapchain: Option<IDXGISwapChain> = None;
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    let create = D3D11CreateDeviceAndSwapChain(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&desc),
        Some(&mut swapchain),
        Some(&mut device),
        None,
        Some(&mut context),
    );
    let swapchain = match (create, swapchain) {
        (Ok(()), Some(swapchain)) => swapchain,
        (Err(error), _) => {
            let _ = DestroyWindow(hwnd);
            return Err(format!("D3D11CreateDeviceAndSwapChain: {error}"));
        }
        _ => {
            let _ = DestroyWindow(hwnd);
            return Err("D3D11CreateDeviceAndSwapChain 未返回交换链".into());
        }
    };

    let raw = Interface::as_raw(&swapchain) as *const usize;
    let vtable = *raw;
    let present_slot = (vtable + 8 * std::mem::size_of::<usize>()) as *mut usize;
    let resize_slot = (vtable + 13 * std::mem::size_of::<usize>()) as *mut usize;
    let original_present = *present_slot;
    let original_resize = *resize_slot;
    ORIGINAL_PRESENT.store(original_present, Ordering::Release);
    ORIGINAL_RESIZE.store(original_resize, Ordering::Release);

    let mut old_protect = PAGE_PROTECTION_FLAGS(0);
    VirtualProtect(
        present_slot as *const _,
        std::mem::size_of::<usize>(),
        PAGE_READWRITE,
        &mut old_protect,
    )
    .map_err(|error| format!("VirtualProtect(Present): {error}"))?;
    *present_slot = present_detour as *const () as usize;
    let mut restore = PAGE_PROTECTION_FLAGS(0);
    let _ = VirtualProtect(
        present_slot as *const _,
        std::mem::size_of::<usize>(),
        old_protect,
        &mut restore,
    );

    let mut old_protect = PAGE_PROTECTION_FLAGS(0);
    VirtualProtect(
        resize_slot as *const _,
        std::mem::size_of::<usize>(),
        PAGE_READWRITE,
        &mut old_protect,
    )
    .map_err(|error| format!("VirtualProtect(ResizeBuffers): {error}"))?;
    *resize_slot = resize_detour as *const () as usize;
    let mut restore = PAGE_PROTECTION_FLAGS(0);
    let _ = VirtualProtect(
        resize_slot as *const _,
        std::mem::size_of::<usize>(),
        old_protect,
        &mut restore,
    );

    let _ = DestroyWindow(hwnd);
    drop(context);
    drop(device);
    drop(swapchain);
    Ok(())
}

unsafe extern "system" fn present_detour(
    this: *mut std::ffi::c_void,
    sync_interval: u32,
    flags: u32,
) -> i32 {
    let _ = std::panic::catch_unwind(|| {
        if let Some(core) = CORE.get() {
            let swapchain = &*(this as *const IDXGISwapChain);
            if d3d12::detect(swapchain) {
                if D3D12_WARNED.swap(1, Ordering::Relaxed) == 0 {
                    eprintln!("[copper-mod] 检测到 D3D12 设备，v1 覆盖层保持禁用");
                }
            } else {
                d3d11::render_frame(swapchain, core, VISIBLE.load(Ordering::Relaxed));
            }
        }
    });
    let original: PresentFn = std::mem::transmute(ORIGINAL_PRESENT.load(Ordering::Acquire));
    original(this, sync_interval, flags)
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
        if let Ok(()) = result_hresult(result) {
            d3d11::on_resize();
        }
    });
    result
}

fn result_hresult(value: i32) -> Result<(), ()> {
    if value >= 0 {
        Ok(())
    } else {
        Err(())
    }
}

pub fn install_hotkey() {
    std::thread::Builder::new()
        .name("copper-mod-hotkey".into())
        .spawn(|| unsafe {
            if RegisterHotKey(None, 1, HOT_KEY_MODIFIERS(0), 'M' as u32).is_err() {
                eprintln!("[copper-mod] M 热键注册失败");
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
