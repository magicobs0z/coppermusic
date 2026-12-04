//! 日志只写 stderr 与 `<data>/logs/player.log`，stdout 永远留给协议帧。

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;

static LOG: OnceLock<Mutex<LogState>> = OnceLock::new();

struct LogState {
    path: Option<PathBuf>,
    file: Option<File>,
}

pub fn init(data_dir: &std::path::Path) {
    let directory = data_dir.join("logs");
    let _ = std::fs::create_dir_all(&directory);
    let path = directory.join("player.log");
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
    let _ = LOG.set(Mutex::new(LogState {
        path: Some(path),
        file,
    }));
    info("backend", &format!("data dir: {}", data_dir.display()));
}

pub fn info(scope: &str, message: &str) {
    write("INFO", scope, message);
}

pub fn warn(scope: &str, message: &str) {
    write("WARN", scope, message);
}

pub fn error(scope: &str, message: &str) {
    write("ERROR", scope, message);
}

fn write(level: &str, scope: &str, message: &str) {
    let line = format!(
        "[{}] {level} {scope}: {message}\n",
        player_domain::now_epoch_ms()
    );
    eprint!("{line}");
    let Some(lock) = LOG.get() else {
        return;
    };
    let Ok(mut state) = lock.lock() else {
        return;
    };
    if state.file.is_none() {
        return;
    }
    if state
        .file
        .as_ref()
        .and_then(|file| file.metadata().ok())
        .map(|meta| meta.len())
        .unwrap_or(0)
        > MAX_LOG_BYTES
    {
        rotate(&mut state);
    }
    if let Some(file) = state.file.as_mut() {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
}

fn rotate(state: &mut LogState) {
    let Some(path) = state.path.clone() else {
        return;
    };
    state.file = None;
    let backup = path.with_extension("log.1");
    let _ = std::fs::remove_file(&backup);
    let _ = std::fs::rename(&path, &backup);
    state.file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
}

pub fn flush() {
    if let Some(lock) = LOG.get() {
        if let Ok(mut state) = lock.lock() {
            if let Some(file) = state.file.as_mut() {
                let _ = file.flush();
            }
        }
    }
}
