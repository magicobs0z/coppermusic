use crate::error::PlayerError;
use crate::ids::ProviderId;
use crate::time::EpochMillis;
use crate::track::{Quality, Track};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

impl Default for RepeatMode {
    fn default() -> Self {
        RepeatMode::Off
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackStatus {
    Idle,
    Loading,
    Playing,
    Paused,
    Error,
}

impl PlaybackStatus {
    pub fn is_active(self) -> bool {
        matches!(self, PlaybackStatus::Playing | PlaybackStatus::Paused)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolverInfo {
    pub provider: ProviderId,
    pub fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackState {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
    #[serde(default)]
    pub queue: Vec<Track>,
    pub index: usize,
    pub status: PlaybackStatus,
    pub position_ms: u64,
    pub sampled_at_epoch_ms: EpochMillis,
    pub rate: f64,
    pub volume: f64,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub quality: Quality,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_quality: Option<Quality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolver: Option<ResolverInfo>,
    pub can_seek: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<PlayerError>,
}

impl PlaybackState {
    pub fn idle(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            track: None,
            queue: Vec::new(),
            index: 0,
            status: PlaybackStatus::Idle,
            position_ms: 0,
            sampled_at_epoch_ms: crate::time::now_epoch_ms(),
            rate: 0.0,
            volume: 1.0,
            repeat: RepeatMode::Off,
            shuffle: false,
            quality: Quality::K320,
            resolved_quality: None,
            resolver: None,
            can_seek: false,
            error: None,
        }
    }

    /// 两次状态之间的位置由客户端插值：position + (now - sampledAt) * rate。
    pub fn with_clock(mut self, position_ms: u64, rate: f64) -> Self {
        self.position_ms = position_ms;
        self.rate = rate;
        self.sampled_at_epoch_ms = crate::time::now_epoch_ms();
        self
    }
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self::idle("")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub track: Track,
    pub played_at_epoch_ms: EpochMillis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputDeviceList {
    pub devices: Vec<OutputDevice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_id: Option<String>,
}
