//! 引导线程：DllMain 只负责创建本线程，所有可能阻塞/分配的工作都在这里。

use crate::{hooks, CORE};
use copper_mod_core::ModCore;
use std::path::PathBuf;
use std::sync::Arc;

pub unsafe extern "system" fn thread_main(_parameter: *mut std::ffi::c_void) -> u32 {
    let result = std::panic::catch_unwind(start);
    if result.is_err() {
        eprintln!("[copper-mod] 引导线程 panic，模组保持禁用");
    }
    0
}

fn start() {
    let path = endpoint_path();
    match ModCore::start(&path) {
        Ok(core) => {
            eprintln!("[copper-mod] 已连接后端，通道={}", core.has_channel());
            let core = Arc::new(core);
            core.spawn_ws_poller();
            let _ = CORE.set(core);
        }
        Err(error) => {
            eprintln!("[copper-mod] 连接后端失败（{}）: {error}", path.display());
        }
    }
    hooks::install_swapchain_hook();
    hooks::install_hotkey();
}

fn endpoint_path() -> PathBuf {
    if let Ok(dir) = std::env::var("LOCALAPPDATA") {
        let path = PathBuf::from(dir)
            .join("CopperGolemPlayer")
            .join("endpoint.json");
        if path.exists() {
            return path;
        }
    }
    if let Ok(module) = std::env::current_exe() {
        if let Some(parent) = module.parent() {
            let path = parent.join("endpoint.json");
            if path.exists() {
                return path;
            }
            return parent
                .join("..")
                .join("..")
                .join("copper-player")
                .join("endpoint.json");
        }
    }
    PathBuf::from("endpoint.json")
}
