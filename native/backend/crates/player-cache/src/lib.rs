//! 文件缓存：音频边下边播落盘、封面缩略图、按字节上限 LRU 淘汰。

mod audio;
mod cover;
mod lru;
mod paths;

pub use lru::{CacheUsage, EvictionReport, RemovedFile};
pub use paths::{audio_key, cover_key};

use player_domain::{ErrorCode, PlayerError, PlayerResult};
use std::path::{Path, PathBuf};

pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn open(data_dir: &Path) -> PlayerResult<Self> {
        let root = data_dir.join("cache");
        std::fs::create_dir_all(root.join("audio")).map_err(|error| {
            PlayerError::new(
                ErrorCode::Internal,
                format!("无法创建音频缓存目录: {error}"),
            )
        })?;
        std::fs::create_dir_all(root.join("covers")).map_err(|error| {
            PlayerError::new(
                ErrorCode::Internal,
                format!("无法创建封面缓存目录: {error}"),
            )
        })?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 播放层在开始边下边播前就知道缓存应该落在哪。
    pub fn planned_audio(
        &self,
        provider: player_domain::ProviderId,
        native_id: &str,
        quality: &str,
        extension: Option<&str>,
    ) -> PathBuf {
        paths::audio_path(
            &self.root,
            provider,
            native_id,
            quality,
            extension.unwrap_or("bin"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_domain::ProviderId;

    fn temp_cache() -> (PathBuf, Cache) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("cgl-cache-{}-{unique}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = Cache::open(&dir).unwrap();
        (dir, cache)
    }

    #[test]
    fn writes_audio_and_cover_and_reports_usage() {
        let (dir, cache) = temp_cache();
        let (key, path) = cache
            .write_audio(ProviderId::Wy, "123/../x", "320k", "mp3", b"hello")
            .unwrap();
        assert!(key.starts_with("audio:wy:"));
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        assert!(cache
            .find_audio(ProviderId::Wy, "123/../x", "320k")
            .is_some());

        let url = "https://p1.music.126.net/a.jpg";
        cache.write_cover(url, 300, b"png").unwrap();
        assert!(cache.cover_file(url, 300).is_some());

        let usage = cache.usage();
        assert_eq!(usage.audio_bytes, 5);
        assert_eq!(usage.cover_bytes, 3);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn evicts_oldest_until_under_limit() {
        let (dir, cache) = temp_cache();
        cache
            .write_audio(ProviderId::Wy, "old", "128k", "mp3", &[0u8; 100])
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        cache
            .write_audio(ProviderId::Wy, "new", "128k", "mp3", &[0u8; 100])
            .unwrap();
        let report = cache.enforce_limit(120);
        assert_eq!(report.removed.len(), 1);
        assert!(report.removed[0].key.contains("old"));
        assert!(cache.find_audio(ProviderId::Wy, "new", "128k").is_some());

        let cleared = cache.clear("all").unwrap();
        assert!(cleared.freed_bytes >= 100);
        std::fs::remove_dir_all(dir).ok();
    }
}
