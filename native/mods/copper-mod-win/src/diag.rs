//! 游戏内诊断日志：写入模块数据目录，便于在游戏进程内排查“无效果/崩溃”。
//!
//! 路径推导与 `bootstrap::endpoint_path` 一致：
//! `<data>/modules/<id>/mods/<平台>/<dll>` → `<data>/module_data/<id>/logs/inject.log`。
//! 日志上限 512 KiB，超出后重建，避免无限增长。

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

pub fn log(message: &str) {
    eprintln!("[copper-mod] {message}");
    let Some(path) = PATH.get_or_init(resolve) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::metadata(path)
        .map(|meta| meta.len() > 512 * 1024)
        .unwrap_or(false)
    {
        let _ = std::fs::File::create(path);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{}] {message}", timestamp());
    }
}

fn timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis())
        .unwrap_or_default()
}

fn resolve() -> Option<PathBuf> {
    if let Some(exe) = crate::module_dll_path() {
        let mods_dir = exe.parent()?.parent()?;
        let module_dir = mods_dir.parent()?;
        let modules_root = module_dir.parent()?;
        let data_root = modules_root.parent()?;
        let is_module_layout = mods_dir
            .file_name()
            .map(|name| name == "mods")
            .unwrap_or(false)
            && modules_root
                .file_name()
                .map(|name| name == "modules")
                .unwrap_or(false);
        if is_module_layout {
            if let Some(module_id) = module_dir.file_name() {
                return Some(
                    data_root
                        .join("module_data")
                        .join(module_id)
                        .join("logs")
                        .join("inject.log"),
                );
            }
        }
    }
    Some(std::env::temp_dir().join("copper-mod-inject.log"))
}
