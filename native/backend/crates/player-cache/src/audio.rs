use crate::paths::{audio_dir, audio_key, audio_path};
use crate::Cache;
use player_domain::{ErrorCode, PlayerError, PlayerResult, ProviderId};
use std::path::{Path, PathBuf};

impl Cache {
    /// 同一 native id 已有任意音质的缓存时也可以复用给同档位。
    pub fn find_audio(
        &self,
        provider: ProviderId,
        native_id: &str,
        quality: &str,
    ) -> Option<PathBuf> {
        let dir = audio_dir(&self.root, provider, native_id);
        let prefix = format!("{}.", crate::paths::safe_segment(quality));
        let entries = std::fs::read_dir(dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&prefix) && path.is_file() {
                self.touch(&path);
                return Some(path);
            }
        }
        None
    }

    pub fn write_audio(
        &self,
        provider: ProviderId,
        native_id: &str,
        quality: &str,
        extension: &str,
        bytes: &[u8],
    ) -> PlayerResult<(String, PathBuf)> {
        let path = audio_path(&self.root, provider, native_id, quality, extension);
        write_atomic(&path, bytes)?;
        let key = audio_key(provider, native_id, quality);
        Ok((key, path))
    }

    /// 直接落盘到给定的缓存路径（下载器已经写好的临时文件可以 rename 过来）。
    pub fn promote_audio(&self, from: &Path, to: &Path) -> PlayerResult<()> {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(io_error)?;
        }
        std::fs::rename(from, to).map_err(io_error)
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> PlayerResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| PlayerError::internal("缓存路径没有父目录"))?;
    std::fs::create_dir_all(parent).map_err(io_error)?;
    let temporary = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("bin")
    ));
    std::fs::write(&temporary, bytes).map_err(io_error)?;
    std::fs::rename(&temporary, path).map_err(io_error)
}

pub(crate) fn io_error(error: std::io::Error) -> PlayerError {
    PlayerError::new(ErrorCode::Internal, format!("缓存写入失败: {error}"))
}
