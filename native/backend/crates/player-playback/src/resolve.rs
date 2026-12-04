use async_trait::async_trait;
use player_domain::{PlayerResult, Quality, Track};
use player_source::{Resolution, Resolver};
use std::sync::Arc;
use std::time::Duration;

/// 播放层只依赖这个抽象；测试与未来的自定义源都换实现即可。
#[async_trait]
pub trait TrackResolver: Send + Sync {
    async fn resolve(&self, track: &Track, quality: Quality) -> PlayerResult<Resolution>;
}

pub struct SourceResolver {
    resolver: Arc<Resolver>,
    timeout: Duration,
}

impl SourceResolver {
    pub fn new(resolver: Arc<Resolver>) -> Self {
        Self {
            resolver,
            timeout: Duration::from_secs(30),
        }
    }
}

#[async_trait]
impl TrackResolver for SourceResolver {
    async fn resolve(&self, track: &Track, quality: Quality) -> PlayerResult<Resolution> {
        player_source::resolve_with_timeout(&self.resolver, track, quality, self.timeout).await
    }
}
