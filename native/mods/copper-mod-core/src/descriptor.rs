use serde::Deserialize;

/// `system.endpoint` 返回的通道描述。模组只依赖这个 JSON 形状。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    pub kind: String,
    pub version: u16,
    pub state_name: String,
    pub command_name: String,
    pub lyric_name: String,
    pub cover_name: String,
    /// 主题块映射名；缺省表示后端没有主题段，模组回退内置令牌表。
    #[serde(default)]
    pub theme_name: Option<String>,
    pub event_name: String,
    #[serde(default)]
    pub command_event_name: Option<String>,
    pub state_bytes: u32,
    pub command_slots: u32,
    pub lyric_bytes: u32,
    pub cover_bytes: u32,
    #[serde(default)]
    pub theme_bytes: u32,
}

impl ChannelInfo {
    pub fn supported(&self) -> bool {
        self.version == 1 && self.kind == "shm"
    }

    pub fn command_event_name(&self) -> String {
        self.command_event_name
            .clone()
            .unwrap_or_else(|| format!("{}.cmd", self.event_name))
    }
}
