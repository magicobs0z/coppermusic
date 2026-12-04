use crate::ids::{ProviderId, TrackId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// 音质档位。数值越大越好，用于"降一档"与默认音质选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Quality {
    #[serde(rename = "128k")]
    K128,
    #[serde(rename = "320k")]
    K320,
    #[serde(rename = "flac")]
    Flac,
    #[serde(rename = "flac24bit")]
    Flac24Bit,
    #[serde(rename = "hires")]
    HiRes,
}

impl Quality {
    pub const ALL: [Quality; 5] = [
        Quality::K128,
        Quality::K320,
        Quality::Flac,
        Quality::Flac24Bit,
        Quality::HiRes,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Quality::K128 => "128k",
            Quality::K320 => "320k",
            Quality::Flac => "flac",
            Quality::Flac24Bit => "flac24bit",
            Quality::HiRes => "hires",
        }
    }

    pub const fn rank(self) -> u8 {
        match self {
            Quality::K128 => 1,
            Quality::K320 => 2,
            Quality::Flac => 3,
            Quality::Flac24Bit => 4,
            Quality::HiRes => 5,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "128k" => Some(Quality::K128),
            "320k" => Some(Quality::K320),
            "flac" => Some(Quality::Flac),
            "flac24bit" => Some(Quality::Flac24Bit),
            "hires" => Some(Quality::HiRes),
            _ => None,
        }
    }

    /// 目标音质不可用时按档位递减，选曲目实际拥有的最高档。
    pub fn pick_available(target: Quality, available: &[Quality]) -> Option<Quality> {
        let mut best: Option<Quality> = None;
        for quality in available {
            if quality.rank() <= target.rank() && best.map_or(true, |b| quality.rank() > b.rank()) {
                best = Some(*quality);
            }
        }
        best
    }
}

impl fmt::Display for Quality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Quality {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value).ok_or_else(|| format!("unknown quality: {value}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    #[serde(default)]
    pub id: String,
    pub name: String,
}

impl Artist {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    #[serde(default)]
    pub id: String,
    pub name: String,
}

/// 前端与模组看到的曲目。`id` 与 `provider`/`nativeId` 始终一致，由构造器保证。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub provider: ProviderId,
    pub native_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artists: Vec<Artist>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<Album>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub vip: bool,
    #[serde(default = "default_true")]
    pub playable: bool,
    #[serde(default)]
    pub quality_tags: Vec<Quality>,
    /// 平台私有但寻址必需的信息（kg 的 hash、tx 的 media mid 等）。
    /// 不参与前端展示，但会随歌单/历史一起持久化。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

fn default_true() -> bool {
    true
}

impl Default for Track {
    fn default() -> Self {
        Self {
            id: String::new(),
            provider: ProviderId::Wy,
            native_id: String::new(),
            title: String::new(),
            artists: Vec::new(),
            album: None,
            duration_ms: 0,
            cover_url: None,
            vip: false,
            playable: true,
            quality_tags: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl Track {
    pub fn new(provider: ProviderId, native_id: impl Into<String>) -> Self {
        let native_id = native_id.into();
        Self {
            id: TrackId::new(provider, native_id.clone()).to_string(),
            provider,
            native_id,
            playable: true,
            ..Default::default()
        }
    }

    pub fn track_id(&self) -> TrackId {
        TrackId::new(self.provider, self.native_id.clone())
    }

    pub fn artist_names(&self) -> String {
        self.artists
            .iter()
            .map(|artist| artist.name.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    }

    pub fn highest_quality(&self) -> Option<Quality> {
        self.quality_tags
            .iter()
            .copied()
            .max_by_key(|quality| quality.rank())
    }

    pub fn cover_or_default(&self) -> &str {
        self.cover_url.as_deref().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_json_matches_contract_shape() {
        let mut track = Track::new(ProviderId::Wy, "123");
        track.title = "晴天".into();
        track.artists.push(Artist::new("wy:1", "周杰伦"));
        track.quality_tags = vec![Quality::K320, Quality::Flac];
        let value = serde_json::to_value(&track).unwrap();
        assert_eq!(value["id"], "wy:123");
        assert_eq!(value["provider"], "wy");
        assert_eq!(value["nativeId"], "123");
        assert_eq!(value["qualityTags"][0], "320k");
        assert!(value.get("extra").is_none());
        assert_eq!(track.highest_quality(), Some(Quality::Flac));
    }

    #[test]
    fn quality_ladder_picks_within_target() {
        let available = [Quality::K128, Quality::K320, Quality::Flac];
        assert_eq!(
            Quality::pick_available(Quality::K320, &available),
            Some(Quality::K320)
        );
        assert_eq!(
            Quality::pick_available(Quality::HiRes, &available),
            Some(Quality::Flac)
        );
    }
}
