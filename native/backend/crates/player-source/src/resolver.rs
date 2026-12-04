//! 寻址容灾：首选平台 → 降一档音质 → 已登录平台同名同歌手并发互备。

use crate::provider::{MusicProvider, ResolvedUrl};
use crate::registry::ProviderRegistry;
use futures::stream::{FuturesUnordered, StreamExt};
use player_domain::{
    ErrorCode, PageRequest, PlayerError, PlayerResult, ProviderId, Quality, Track,
};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Resolution {
    pub url: ResolvedUrl,
    pub provider: ProviderId,
    pub fallback: bool,
}

pub struct Resolver {
    registry: Arc<ProviderRegistry>,
    enabled: std::sync::RwLock<Vec<ProviderId>>,
}

impl Resolver {
    pub fn new(registry: Arc<ProviderRegistry>) -> Self {
        Self {
            registry,
            enabled: std::sync::RwLock::new(Vec::new()),
        }
    }

    /// 空列表表示全部启用；应用层设置变化时同步。
    pub fn set_enabled(&self, enabled: Vec<ProviderId>) {
        *self
            .enabled
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = enabled;
    }

    fn is_enabled(&self, provider: ProviderId) -> bool {
        let enabled = self
            .enabled
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        enabled.is_empty() || enabled.contains(&provider)
    }

    pub async fn resolve(&self, track: &Track, quality: Quality) -> PlayerResult<Resolution> {
        let primary = self.registry.get(track.provider)?;
        let mut last_error = None;
        // 1. 首选平台按目标音质，失败降一档。
        for quality in std::iter::once(quality).chain(lower_quality(quality)) {
            match MusicProvider::resolve_url(primary.as_ref(), track, quality).await {
                Ok(url) => match probe(primary.as_ref(), &url).await {
                    Ok(()) => {
                        return Ok(Resolution {
                            url,
                            provider: track.provider,
                            fallback: false,
                        })
                    }
                    Err(error) => last_error = Some(error),
                },
                Err(error) => last_error = Some(error),
            }
        }

        // 2. 已登录的其他平台找同名同歌手、时长差 ≤5 秒的版本并发解析。
        if let Ok(resolution) = self.cross_provider(track, quality).await {
            return Ok(resolution);
        }

        Err(last_error
            .unwrap_or_else(|| {
                PlayerError::new(
                    ErrorCode::PlaybackUrlUnavailable,
                    "没有可用的播放地址，请检查登录状态或换一首歌",
                )
            })
            .retryable(false))
    }

    async fn cross_provider(&self, track: &Track, quality: Quality) -> PlayerResult<Resolution> {
        let mut candidates: Vec<(ProviderId, Track)> = Vec::new();
        for provider in self.registry.all() {
            if provider.id() == track.provider
                || provider.cookie().is_none()
                || !self.is_enabled(provider.id())
            {
                continue;
            }
            if !provider.info().capabilities.playback {
                continue;
            }
            let Ok(result) = MusicProvider::search(
                provider.as_ref(),
                &format!("{} {}", track.title, track.artist_names()),
                PageRequest::new(1, 8),
            )
            .await
            else {
                continue;
            };
            for candidate in result.items {
                if same_recording(track, &candidate) {
                    candidates.push((provider.id(), candidate));
                    break;
                }
            }
        }
        if candidates.is_empty() {
            return Err(PlayerError::new(
                ErrorCode::PlaybackUrlUnavailable,
                "其他平台没有找到同名版本",
            ));
        }

        let mut futures = FuturesUnordered::new();
        for (provider_id, candidate) in candidates {
            let Ok(provider) = self.registry.get(provider_id) else {
                continue;
            };
            futures.push(async move {
                match MusicProvider::resolve_url(provider.as_ref(), &candidate, quality).await {
                    Ok(url) => match probe(provider.as_ref(), &url).await {
                        Ok(()) => Ok(Resolution {
                            url,
                            provider: provider.id(),
                            fallback: true,
                        }),
                        Err(error) => Err(error),
                    },
                    Err(error) => Err(error),
                }
            });
        }
        while let Some(result) = futures.next().await {
            if let Ok(resolution) = result {
                return Ok(resolution);
            }
        }
        Err(PlayerError::new(
            ErrorCode::PlaybackUrlUnavailable,
            "其他平台的同名版本也无法播放",
        ))
    }
}

fn lower_quality(quality: Quality) -> Option<Quality> {
    match quality {
        Quality::HiRes => Some(Quality::Flac24Bit),
        Quality::Flac24Bit => Some(Quality::Flac),
        Quality::Flac => Some(Quality::K320),
        Quality::K320 => Some(Quality::K128),
        Quality::K128 => None,
    }
}

/// 16 字节 Range 探测。CDN 对 Range 返回 200/206 都算可用，416 说明地址存在但不支持该范围。
pub async fn probe(provider: &dyn MusicProvider, url: &ResolvedUrl) -> PlayerResult<()> {
    let mut owned: Vec<(String, String)> = url.headers.clone();
    owned.push(("Range".into(), "bytes=0-15".into()));
    let headers: Vec<(&str, String)> = owned
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect();
    let response = provider
        .http()
        .get(&url.url, &headers, None, 64 * 1024)
        .await?;
    if matches!(response.status, 200 | 206 | 416) {
        return Ok(());
    }
    Err(PlayerError::new(
        ErrorCode::PlaybackUrlUnavailable,
        format!("播放地址返回 HTTP {}", response.status),
    )
    .retryable(false))
}

pub fn same_recording(original: &Track, candidate: &Track) -> bool {
    if normalize(&original.title) != normalize(&candidate.title) {
        return false;
    }
    if !original.artists.is_empty()
        && !candidate.artists.is_empty()
        && !original.artists.iter().any(|a| {
            candidate
                .artists
                .iter()
                .any(|b| normalize(&a.name) == normalize(&b.name))
        })
    {
        return false;
    }
    if original.duration_ms > 5_000
        && candidate.duration_ms > 5_000
        && original.duration_ms.abs_diff(candidate.duration_ms) > 5_000
    {
        return false;
    }
    true
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub async fn resolve_with_timeout(
    resolver: &Resolver,
    track: &Track,
    quality: Quality,
    timeout: Duration,
) -> PlayerResult<Resolution> {
    tokio::time::timeout(timeout, resolver.resolve(track, quality))
        .await
        .map_err(|_| PlayerError::new(ErrorCode::Timeout, "播放链接解析超时").retryable(true))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_domain::TrackArtist;

    fn track(title: &str, artist: &str, duration: u64) -> Track {
        let mut track = Track::new(ProviderId::Wy, "1");
        track.title = title.into();
        track.artists = vec![TrackArtist {
            id: String::new(),
            name: artist.into(),
        }];
        track.duration_ms = duration;
        track
    }

    #[test]
    fn matches_same_recording() {
        assert!(same_recording(
            &track("晴天 (Live)", "周杰伦", 269_000),
            &track("晴天 (Live)", "周杰伦", 270_000)
        ));
        assert!(!same_recording(
            &track("晴天", "周杰伦", 269_000),
            &track("晴天", "周杰伦", 300_000)
        ));
        assert!(!same_recording(
            &track("晴天", "周杰伦", 269_000),
            &track("七里香", "周杰伦", 269_000)
        ));
    }
}
