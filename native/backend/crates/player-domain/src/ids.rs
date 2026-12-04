use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

/// 内置音乐平台标识。线上格式固定为小写短名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Wy,
    Tx,
    Kg,
    Kw,
    Mg,
}

impl ProviderId {
    pub const ALL: [ProviderId; 5] = [
        ProviderId::Wy,
        ProviderId::Tx,
        ProviderId::Kg,
        ProviderId::Kw,
        ProviderId::Mg,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ProviderId::Wy => "wy",
            ProviderId::Tx => "tx",
            ProviderId::Kg => "kg",
            ProviderId::Kw => "kw",
            ProviderId::Mg => "mg",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            ProviderId::Wy => "网易云",
            ProviderId::Tx => "QQ 音乐",
            ProviderId::Kg => "酷狗",
            ProviderId::Kw => "酷我",
            ProviderId::Mg => "咪咕",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "wy" => Some(ProviderId::Wy),
            "tx" => Some(ProviderId::Tx),
            "kg" => Some(ProviderId::Kg),
            "kw" => Some(ProviderId::Kw),
            "mg" => Some(ProviderId::Mg),
            _ => None,
        }
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProviderId {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value).ok_or_else(|| format!("unknown provider: {value}"))
    }
}

/// `<provider>:<nativeId>`，跨平台不共用 ID。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackId {
    pub provider: ProviderId,
    pub native_id: String,
}

impl TrackId {
    pub fn new(provider: ProviderId, native_id: impl Into<String>) -> Self {
        Self {
            provider,
            native_id: native_id.into(),
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let (provider, native_id) = value.split_once(':')?;
        if native_id.is_empty() {
            return None;
        }
        Some(Self {
            provider: ProviderId::parse(provider)?,
            native_id: native_id.to_owned(),
        })
    }
}

impl fmt::Display for TrackId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.provider, self.native_id)
    }
}

impl Serialize for TrackId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for TrackId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TrackIdVisitor;
        impl Visitor<'_> for TrackIdVisitor {
            type Value = TrackId;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a track id like \"wy:123\"")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                TrackId::parse(value).ok_or_else(|| E::custom("invalid track id"))
            }
        }
        deserializer.deserialize_str(TrackIdVisitor)
    }
}

/// `local:<uuid>` 或 `<provider>:<id>`。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlaylistId {
    Provider { provider: ProviderId, id: String },
    Local(String),
}

impl PlaylistId {
    pub fn provider(provider: ProviderId, id: impl Into<String>) -> Self {
        Self::Provider {
            provider,
            id: id.into(),
        }
    }

    pub fn local(id: impl Into<String>) -> Self {
        Self::Local(id.into())
    }

    pub fn parse(value: &str) -> Option<Self> {
        let (prefix, id) = value.split_once(':')?;
        if id.is_empty() {
            return None;
        }
        if prefix == "local" {
            return Some(Self::Local(id.to_owned()));
        }
        Some(Self::Provider {
            provider: ProviderId::parse(prefix)?,
            id: id.to_owned(),
        })
    }

    pub fn local_id(&self) -> Option<&str> {
        match self {
            Self::Local(id) => Some(id),
            Self::Provider { .. } => None,
        }
    }

    pub fn native_id(&self) -> &str {
        match self {
            Self::Local(id) | Self::Provider { id, .. } => id,
        }
    }
}

impl fmt::Display for PlaylistId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local(id) => write!(f, "local:{id}"),
            Self::Provider { provider, id } => write!(f, "{provider}:{id}"),
        }
    }
}

impl Serialize for PlaylistId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for PlaylistId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PlaylistIdVisitor;
        impl Visitor<'_> for PlaylistIdVisitor {
            type Value = PlaylistId;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a playlist id like \"local:uuid\" or \"wy:123\"")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                PlaylistId::parse(value).ok_or_else(|| E::custom("invalid playlist id"))
            }
        }
        deserializer.deserialize_str(PlaylistIdVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_id_roundtrips_through_json_string() {
        let id = TrackId::new(ProviderId::Wy, "123");
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"wy:123\"");
        assert_eq!(serde_json::from_str::<TrackId>(&json).unwrap(), id);
        assert!(serde_json::from_str::<TrackId>("\"nope:1\"").is_err());
        assert!(TrackId::parse("wy:").is_none());
        assert!(TrackId::parse("wy").is_none());
    }

    #[test]
    fn playlist_id_covers_local_and_provider() {
        assert_eq!(
            PlaylistId::parse("local:abc").unwrap(),
            PlaylistId::local("abc")
        );
        assert_eq!(
            PlaylistId::parse("kg:42").unwrap(),
            PlaylistId::provider(ProviderId::Kg, "42")
        );
        assert_eq!(PlaylistId::local("abc").to_string(), "local:abc");
        assert!(PlaylistId::parse("local:").is_none());
    }
}
