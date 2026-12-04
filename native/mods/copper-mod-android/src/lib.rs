#![allow(non_snake_case)]
//! Android 模组 cdylib 入口：JNI 壳、EGL/GLES 后端（GLSL ES 300）。

#[cfg(target_os = "android")]
mod egl;
#[cfg(target_os = "android")]
mod gles;
#[cfg(target_os = "android")]
mod jni;

#[cfg(target_os = "android")]
use copper_mod_core::ModCore;
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "android")]
use std::sync::{Arc, OnceLock};

pub const ABI_VERSION: u32 = 1;

#[cfg(target_os = "android")]
pub static CORE: OnceLock<Arc<ModCore>> = OnceLock::new();
#[cfg(target_os = "android")]
pub static VISIBLE: AtomicBool = AtomicBool::new(true);

#[no_mangle]
pub extern "C" fn copper_mod_abi_version() -> u32 {
    ABI_VERSION
}

/// `endpoint_path` 为启动器写下的 endpoint.json 绝对路径（NUL 结尾）。
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn copper_mod_init(endpoint_path: *const std::ffi::c_char) -> i32 {
    if endpoint_path.is_null() {
        return -1;
    }
    let path = match std::ffi::CStr::from_ptr(endpoint_path).to_str() {
        Ok(path) => path,
        Err(_) => return -2,
    };
    match ModCore::start(std::path::Path::new(path)) {
        Ok(core) => {
            let core = Arc::new(core);
            core.spawn_ws_poller();
            let _ = CORE.set(core);
            0
        }
        Err(error) => {
            eprintln!("[copper-mod] 连接后端失败: {error}");
            -3
        }
    }
}

/// 由桥接层在游戏帧结束后调用（EGL 钩子不可用时的显式入口）。
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn copper_mod_render_frame(width: i32, height: i32) -> i32 {
    if !VISIBLE.load(Ordering::Relaxed) {
        return 0;
    }
    if CORE.get().is_none() {
        return -1;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        egl::render_with_current_context(width, height);
    }));
    0
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn copper_mod_set_visible(visible: bool) {
    VISIBLE.store(visible, Ordering::Release);
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn copper_mod_shutdown() {
    VISIBLE.store(false, Ordering::Release);
}

#[cfg(not(target_os = "android"))]
#[no_mangle]
pub extern "C" fn copper_mod_init() -> i32 {
    0
}

#[cfg(not(target_os = "android"))]
#[no_mangle]
pub extern "C" fn copper_mod_shutdown() {}
