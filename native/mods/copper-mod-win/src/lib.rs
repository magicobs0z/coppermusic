#![allow(non_snake_case)]
//! Windows 模组 cdylib 入口。
//!
//! `DllMain` 只保存模块句柄、禁用线程通知并创建引导线程；其余工作全部在
//! 引导线程完成，避免 loader lock 死锁。

#[cfg(windows)]
mod bootstrap;
#[cfg(windows)]
mod d3d11;
#[cfg(windows)]
mod d3d12;
#[cfg(windows)]
mod hooks;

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
