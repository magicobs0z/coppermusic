use crate::service::PlayerService;
use player_domain::PlayerResult;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheInfo {
    pub audio_bytes: u64,
    pub audio_count: u64,
    pub cover_bytes: u64,
    pub cover_count: u64,
    pub limit_bytes: u64,
}

impl PlayerService {
    pub fn cache_info(&self) -> CacheInfo {
        let usage = self.cache.usage();
        CacheInfo {
            audio_bytes: usage.audio_bytes,
            audio_count: usage.audio_count,
            cover_bytes: usage.cover_bytes,
            cover_count: usage.cover_count,
            limit_bytes: self.settings_snapshot().cache_limit_bytes,
        }
    }

    pub fn clear_cache(&self, kind: &str) -> PlayerResult<u64> {
        let kind = match kind {
            "audio" | "cover" | "all" => kind,
            _ => "all",
        };
        let report = self.cache.clear(kind)?;
        self.store.cache_index_clear(kind)?;
        Ok(report.freed_bytes)
    }
}
