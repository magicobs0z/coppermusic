use crate::ids::ProviderId;
use crate::time::EpochMillis;
use crate::track::Quality;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCaps {
    pub search: bool,
    pub charts: bool,
    pub playlists: bool,
    pub lyrics: bool,
    pub artist: bool,
    pub login: bool,
    pub playback: bool,
    pub like: bool,
    pub playlist_write: bool,
}

impl ProviderCaps {
    pub const CATALOG: Self = Self {
        search: true,
        charts: true,
        playlists: true,
        lyrics: true,
        artist: false,
        login: false,
        playback: false,
        like: false,
        playlist_write: false,
    };

    pub const FULL: Self = Self {
        search: true,
        charts: true,
        playlists: true,
        lyrics: true,
        artist: true,
        login: true,
        playback: true,
        like: true,
        playlist_write: true,
    };

    pub fn supports(&self, capability: &str) -> bool {
        match capability {
            "search" => self.search,
            "charts" => self.charts,
            "playlists" => self.playlists,
            "lyrics" => self.lyrics,
            "artist" => self.artist,
            "login" => self.login,
            "playback" => self.playback,
            "like" => self.like,
            "playlistWrite" => self.playlist_write,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: ProviderId,
    pub label: String,
    pub capabilities: ProviderCaps,
    #[serde(default)]
    pub qualities: Vec<Quality>,
}

impl ProviderInfo {
    pub fn new(id: ProviderId, capabilities: ProviderCaps, qualities: Vec<Quality>) -> Self {
        Self {
            id,
            label: id.label().to_owned(),
            capabilities,
            qualities,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    #[serde(default)]
    pub nickname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub vip: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    pub provider: ProviderId,
    pub logged_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
}

impl AuthStatus {
    pub fn logged_out(provider: ProviderId) -> Self {
        Self {
            provider,
            logged_in: false,
            account: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthPollStatus {
    Pending,
    Scanned,
    Confirmed,
    Expired,
    Canceled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QrSession {
    pub provider: ProviderId,
    pub session_id: String,
    pub qr_data_url: String,
    pub expires_at_epoch_ms: EpochMillis,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthPoll {
    pub status: AuthPollStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
}

impl AuthPoll {
    pub fn status(status: AuthPollStatus) -> Self {
        Self {
            status,
            account: None,
        }
    }
}
