//! 播放端唯一出口：解码、输出、位置时钟。
//!
//! Windows 使用 rodio（cpal/WASAPI），播放时把 HTTP 流边下边播并同步写缓存；
//! 其他平台没有可用输出，明确返回 `AUDIO_DEVICE`，绝不假装成功。

#[cfg(windows)]
mod stream;

#[cfg(windows)]
mod windows;

use async_trait::async_trait;
use player_domain::{OutputDevice, PlayerError, PlayerResult};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct AudioSource {
    /// 远程地址与本地文件二选一。
    pub url: Option<String>,
    pub file: Option<PathBuf>,
    pub headers: Vec<(String, String)>,
    /// 边下边播时同时落盘的目标路径。
    pub cache_target: Option<PathBuf>,
    pub extension: Option<String>,
}

impl AudioSource {
    pub fn from_url(url: impl Into<String>, headers: Vec<(String, String)>) -> Self {
        Self {
            url: Some(url.into()),
            file: None,
            headers,
            cache_target: None,
            extension: None,
        }
    }

    pub fn from_file(path: PathBuf) -> Self {
        Self {
            url: None,
            file: Some(path),
            headers: Vec::new(),
            cache_target: None,
            extension: None,
        }
    }

    pub fn with_cache_target(mut self, target: Option<PathBuf>) -> Self {
        self.cache_target = target;
        self
    }

    pub fn with_extension(mut self, extension: Option<String>) -> Self {
        self.extension = extension;
        self
    }
}

#[async_trait]
pub trait AudioEngine: Send + Sync {
    fn name(&self) -> &'static str;

    async fn devices(&self) -> PlayerResult<Vec<OutputDevice>>;
    async fn current_device(&self) -> Option<String>;
    async fn set_device(&self, device_id: Option<&str>) -> PlayerResult<()>;

    /// 打开一个音源；返回时解码器已就绪，但尚未出声。
    async fn open(&self, source: AudioSource, volume: f64) -> PlayerResult<()>;
    async fn play(&self) -> PlayerResult<()>;
    async fn pause(&self) -> PlayerResult<()>;
    async fn stop(&self) -> PlayerResult<()>;
    async fn seek(&self, position_ms: u64) -> PlayerResult<()>;
    async fn set_volume(&self, volume: f64) -> PlayerResult<()>;

    fn position_ms(&self) -> u64;
    fn duration_ms(&self) -> Option<u64>;
    /// 当前音源是否已经播完。
    fn finished(&self) -> bool;
}

pub fn create_engine() -> Arc<dyn AudioEngine> {
    #[cfg(windows)]
    {
        Arc::new(windows::RodioEngine::new())
    }
    #[cfg(not(windows))]
    {
        Arc::new(NoAudioEngine)
    }
}

#[cfg(not(windows))]
pub struct NoAudioEngine;

#[cfg(not(windows))]
#[async_trait]
impl AudioEngine for NoAudioEngine {
    fn name(&self) -> &'static str {
        "unavailable"
    }

    async fn devices(&self) -> PlayerResult<Vec<OutputDevice>> {
        Err(device_error(
            "当前平台没有音频输出后端；请在 Windows 启动器内使用播放功能",
        ))
    }

    async fn current_device(&self) -> Option<String> {
        None
    }

    async fn set_device(&self, _device_id: Option<&str>) -> PlayerResult<()> {
        Err(device_error("当前平台没有音频输出后端"))
    }

    async fn open(&self, _source: AudioSource, _volume: f64) -> PlayerResult<()> {
        Err(device_error("当前平台没有音频输出后端"))
    }

    async fn play(&self) -> PlayerResult<()> {
        Err(device_error("当前平台没有音频输出后端"))
    }

    async fn pause(&self) -> PlayerResult<()> {
        Ok(())
    }

    async fn stop(&self) -> PlayerResult<()> {
        Ok(())
    }

    async fn seek(&self, _position_ms: u64) -> PlayerResult<()> {
        Err(device_error("当前平台没有音频输出后端"))
    }

    async fn set_volume(&self, _volume: f64) -> PlayerResult<()> {
        Ok(())
    }

    fn position_ms(&self) -> u64 {
        0
    }

    fn duration_ms(&self) -> Option<u64> {
        None
    }

    fn finished(&self) -> bool {
        false
    }
}

fn device_error(message: &str) -> PlayerError {
    PlayerError::new(player_domain::ErrorCode::AudioDevice, message)
}
