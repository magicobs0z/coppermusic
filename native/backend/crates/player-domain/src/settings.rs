use crate::ids::ProviderId;
use crate::playback::RepeatMode;
use crate::track::Quality;
use serde::{Deserialize, Serialize};

pub const DEFAULT_CACHE_LIMIT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

fn default_quality() -> Quality {
    Quality::K320
}

fn default_cache_limit() -> u64 {
    DEFAULT_CACHE_LIMIT_BYTES
}

fn default_volume() -> f64 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_providers() -> Vec<ProviderId> {
    ProviderId::ALL.to_vec()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default = "default_quality")]
    pub default_quality: Quality,
    #[serde(default = "default_cache_limit")]
    pub cache_limit_bytes: u64,
    #[serde(default = "default_providers")]
    pub enabled_providers: Vec<ProviderId>,
    #[serde(default = "default_volume")]
    pub volume: f64,
    #[serde(default)]
    pub repeat: RepeatMode,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_device_id: Option<String>,
    #[serde(default = "default_true")]
    pub auto_play: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_quality: default_quality(),
            cache_limit_bytes: default_cache_limit(),
            enabled_providers: default_providers(),
            volume: default_volume(),
            repeat: RepeatMode::Off,
            shuffle: false,
            output_device_id: None,
            auto_play: true,
        }
    }
}

impl Settings {
    pub fn normalized(mut self) -> Self {
        self.volume = self.volume.clamp(0.0, 1.0);
        self.cache_limit_bytes = self.cache_limit_bytes.max(64 * 1024 * 1024);
        self.enabled_providers
            .retain(|provider| ProviderId::ALL.contains(provider));
        self.enabled_providers.sort();
        self.enabled_providers.dedup();
        if self.enabled_providers.is_empty() {
            self.enabled_providers = default_providers();
        }
        self
    }
}

/// `settings.set` 的补丁；`None` 表示不改。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_quality: Option<Quality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_limit_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_providers: Option<Vec<ProviderId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<RepeatMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shuffle: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_play: Option<bool>,
}

impl Settings {
    pub fn apply(&mut self, patch: SettingsPatch) {
        if let Some(value) = patch.default_quality {
            self.default_quality = value;
        }
        if let Some(value) = patch.cache_limit_bytes {
            self.cache_limit_bytes = value;
        }
        if let Some(value) = patch.enabled_providers {
            self.enabled_providers = value;
        }
        if let Some(value) = patch.volume {
            self.volume = value;
        }
        if let Some(value) = patch.repeat {
            self.repeat = value;
        }
        if let Some(value) = patch.shuffle {
            self.shuffle = value;
        }
        if let Some(value) = patch.output_device_id {
            self.output_device_id = (!value.is_empty()).then_some(value);
        }
        if let Some(value) = patch.auto_play {
            self.auto_play = value;
        }
        *self = std::mem::take(self).normalized();
    }
}
