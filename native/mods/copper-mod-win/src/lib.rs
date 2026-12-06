#![allow(non_snake_case)]
//! Windows 模组 cdylib 入口。
//!
//! `DllMain` 只保存模块句柄、禁用线程通知并创建引导线程；其余工作全部在
//! 引导线程完成，避免 loader lock 死锁。

#[cfg(windows)]
mod bootstrap;
#[cfg(windows)]
mod catalog;
#[cfg(windows)]
mod d3d11;
#[cfg(windows)]
mod d3d12;
#[cfg(windows)]
mod diag;
#[cfg(windows)]
mod hooks;
#[cfg(windows)]
mod hotkey;
#[cfg(windows)]
mod images;
#[cfg(windows)]
mod infra_demo;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod now_playing;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod overlay_data;
#[cfg(windows)]
mod page_detail;
#[cfg(windows)]
mod page_discover;
#[cfg(windows)]
mod page_library;
#[cfg(windows)]
mod page_login;
#[cfg(windows)]
mod page_search;
#[cfg(windows)]
mod page_settings;
#[cfg(windows)]
mod pages;
#[cfg(windows)]
mod player_bar;
#[cfg(windows)]
mod popovers;
#[cfg(windows)]
mod qr;
#[cfg(windows)]
mod sidebar;
#[cfg(windows)]
mod text_dwrite;
#[cfg(windows)]
mod text_host;

#[cfg(windows)]
use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use std::sync::{Arc, OnceLock};

#[cfg(windows)]
use copper_mod_core::ModCore;

pub const ABI_VERSION: u32 = 1;

#[cfg(windows)]
pub static CORE: OnceLock<Arc<ModCore>> = OnceLock::new();
#[cfg(windows)]
pub static VISIBLE: AtomicBool = AtomicBool::new(true);
/// 本 DLL 的模块句柄。游戏内 `current_exe()` 指向游戏本体，不能用来推导模块路径。
#[cfg(windows)]
pub(crate) static MODULE_HANDLE: std::sync::atomic::AtomicIsize =
    std::sync::atomic::AtomicIsize::new(0);

/// 本模组 DLL 的完整路径（用于解析模块数据目录与后端端点）。
#[cfg(windows)]
pub(crate) fn module_dll_path() -> Option<std::path::PathBuf> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    let handle = MODULE_HANDLE.load(std::sync::atomic::Ordering::Acquire);
    if handle == 0 {
        return None;
    }
    let mut buffer = vec![0u16; 32768];
    let len = unsafe { GetModuleFileNameW(HMODULE(handle as *mut _), &mut buffer) } as usize;
    if len == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(String::from_utf16_lossy(
        &buffer[..len],
    )))
}

/// 模块数据目录：`<data>/module_data/<id>`；同时可作为诊断开关的落点。
#[cfg(windows)]
pub(crate) fn module_data_dir() -> Option<std::path::PathBuf> {
    let dll = module_dll_path()?;
    let mods = dll.parent()?.parent()?;
    let module = mods.parent()?;
    let modules_root = module.parent()?;
    let data_root = modules_root.parent()?;
    if mods.file_name()? != "mods" || modules_root.file_name()? != "modules" {
        return None;
    }
    Some(data_root.join("module_data").join(module.file_name()?))
}

/// 诊断开关：模块数据目录下存在同名文件时启用。
#[cfg(windows)]
pub(crate) fn has_marker(name: &str) -> bool {
    module_data_dir()
        .map(|dir| dir.join(name).exists())
        .unwrap_or(false)
}

/// 把函数地址解析成“模块名+偏移”，用于确认 vtable 槽位归属。
#[cfg(windows)]
pub(crate) fn describe_addr(addr: usize) -> String {
    hooks::describe_addr(addr)
}

#[cfg(windows)]
#[no_mangle]
pub extern "system" fn DllMain(
    module: *mut std::ffi::c_void,
    reason: u32,
    _reserved: *mut std::ffi::c_void,
) -> i32 {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        unsafe {
            use windows::Win32::Foundation::HMODULE;
            use windows::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
            use windows::Win32::System::Threading::{CreateThread, THREAD_CREATION_FLAGS};
            MODULE_HANDLE.store(module as isize, std::sync::atomic::Ordering::Release);
            let _ = DisableThreadLibraryCalls(HMODULE(module));
            let _ = CreateThread(
                None,
                0,
                Some(bootstrap::thread_main),
                None,
                THREAD_CREATION_FLAGS(0),
                None,
            );
        }
    }
    1
}

#[cfg(windows)]
#[no_mangle]
pub extern "C" fn copper_mod_abi_version() -> u32 {
    ABI_VERSION
}

#[cfg(windows)]
#[no_mangle]
pub extern "C" fn copper_mod_init() -> i32 {
    i32::from(CORE.get().is_some())
}

#[cfg(windows)]
#[no_mangle]
pub extern "C" fn copper_mod_shutdown() {
    VISIBLE.store(false, std::sync::atomic::Ordering::Release);
    // 卸载后钩子可能还在：清掉覆盖状态，避免残留的吞输入。
    crate::input::reset();
}
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn copper_mod_abi_version() -> u32 {
    ABI_VERSION
}

#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn copper_mod_init() -> i32 {
    0
}

#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn copper_mod_shutdown() {}

/// 独立液态玻璃验证程序使用的绘制列表（不依赖游戏进程）。
#[cfg(windows)]
#[doc(hidden)]
pub fn glass_demo_list(width: f32, height: f32) -> copper_mod_render::DrawList {
    overlay::build(None, width, height)
}

/// 独立验证程序用：强制指定导航项、「调整位置」模式、弹层与详情页，便于逐页截图自检。
#[cfg(windows)]
#[doc(hidden)]
pub fn glass_demo_list_at(
    width: f32,
    height: f32,
    page: usize,
    adjust: bool,
    popover: Option<&str>,
    detail: Option<&str>,
) -> copper_mod_render::DrawList {
    use overlay::DemoPage;
    use overlay_data::Popover;
    let popover = popover.and_then(|name| match name {
        "queue" => Some(Popover::Queue),
        "add" => Some(Popover::AddToPlaylist),
        "quality" => Some(Popover::Quality),
        "device" => Some(Popover::Device),
        _ => None,
    });
    let detail = detail.and_then(|name| match name {
        "search" => Some(DemoPage::Search),
        "playlist" => Some(DemoPage::Playlist),
        "localplaylist" => Some(DemoPage::LocalPlaylist),
        "artist" => Some(DemoPage::Artist),
        "discover" => Some(DemoPage::Discover),
        "square" => Some(DemoPage::Square),
        "library" => Some(DemoPage::Library),
        "settings" => Some(DemoPage::Settings),
        "login" => Some(DemoPage::Login),
        _ => None,
    });
    overlay::build_at(
        None,
        width,
        height,
        overlay::DemoScene {
            page,
            adjust,
            popover,
            detail,
        },
    )
}

/// 独立验证程序用：基础设施自检页（文本输入 + 长列表滚动 + Toast）。
#[cfg(windows)]
#[doc(hidden)]
pub fn infra_demo_list(width: f32, height: f32) -> copper_mod_render::DrawList {
    infra_demo::build(width, height)
}

/// 独立验证程序用：安装鼠标与键盘钩子，让自检页能接收真实输入。
#[cfg(windows)]
#[doc(hidden)]
pub fn demo_input_start() {
    input::start();
}

/// 独立验证程序用：启动封面拉取线程（`COPPER_DEMO_COVER` 自检封面流时用）。
#[cfg(windows)]
#[doc(hidden)]
pub fn demo_cover_stream_start() {
    images::start();
}

/// 独立验证程序用：设定主界面开关（`COPPER_DEMO_GAME=1` 自检正常游戏模式时用）。
#[cfg(windows)]
#[doc(hidden)]
pub fn demo_set_main_open(open: bool) {
    hotkey::set_main_open(open);
}

/// 独立验证程序的渲染入口，复用游戏内模组的 D3D11 玻璃管线。
#[cfg(windows)]
#[doc(hidden)]
pub fn render_draw_list(
    swapchain: &windows::Win32::Graphics::Dxgi::IDXGISwapChain,
    list: &copper_mod_render::DrawList,
    backdrop: bool,
) {
    d3d11::render_list(swapchain, list, backdrop);
}
