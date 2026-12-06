//! 引导线程：DllMain 只负责创建本线程，所有可能阻塞/分配的工作都在这里。

use crate::{diag, hooks, CORE};
use copper_mod_core::ModCore;
use std::path::PathBuf;
use std::sync::Arc;

pub unsafe extern "system" fn thread_main(_parameter: *mut std::ffi::c_void) -> u32 {
    let result = std::panic::catch_unwind(start);
    if result.is_err() {
        diag::log("引导线程 panic，模组保持禁用");
    }
    0
}

fn start() {
    let path = endpoint_path();
    diag::log(&format!("模块引导：端点 {}（存在={}）", path.display(), path.exists()));
    match ModCore::start(&path) {
        Ok(core) => {
            diag::log(&format!("已连接后端，通道={}", core.has_channel()));
            let core = Arc::new(core);
            core.spawn_ws_poller();
            // 目录 / 资料库 / 队列写操作走异步 RPC 通道，渲染线程只读缓存。
            core.spawn_rpc();
            // 登录二维码的图片形式在后台线程用 WIC 解码。
            crate::qr::start();
            // 封面在后台线程拉取并解码，渲染线程只做图集写入。
            crate::images::start();
            let _ = CORE.set(core);
        }
        Err(error) => {
            diag::log(&format!("连接后端失败（{}）: {error}", path.display()));
        }
    }
    if crate::has_marker("disable-hook") {
        diag::log("检测到 disable-hook 标记：只连接后端，不安装钩子/热键");
        return;
    }
    hooks::install_veh();
    hooks::install_swapchain_hook();
    hooks::install_hotkey();
    crate::input::start();
}

fn endpoint_path() -> PathBuf {
    // 1) 启动器显式交接的端点（COPPER_MOD_ENDPOINT）。
    if let Ok(path) = std::env::var("COPPER_MOD_ENDPOINT") {
        let path = PathBuf::from(path);
        if path.exists() {
            return path;
        }
    }
    // 2) 模块随包分发的原生模组：DLL 位于 <data>/modules/<id>/mods/<平台>/，
    //    后端端点在 <data>/module_data/<id>/endpoint.json。
    if let Some(module) = crate::module_dll_path() {
        if let Some(path) = module_layout_endpoint(&module) {
            return path;
        }
    }
    if let Ok(dir) = std::env::var("LOCALAPPDATA") {
        let path = PathBuf::from(dir)
            .join("CopperGolemPlayer")
            .join("endpoint.json");
        if path.exists() {
            return path;
        }
    }
    if let Some(module) = crate::module_dll_path() {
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

/// 由模块安装布局推导端点：`<data>/modules/<id>/mods/<平台>/<dll>`。
fn module_layout_endpoint(dll: &std::path::Path) -> Option<PathBuf> {
    let module_dir = dll.parent()?.parent()?.parent()?;
    let modules_root = module_dir.parent()?;
    let data_root = modules_root.parent()?;
    let id = module_dir.file_name()?;
    let path = data_root.join("module_data").join(id).join("endpoint.json");
    path.exists().then_some(path)
}
