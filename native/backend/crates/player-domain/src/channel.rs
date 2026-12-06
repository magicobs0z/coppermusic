use serde::{Deserialize, Serialize};

/// 共享内存通道描述，随 `system.endpoint` 返回。
///
/// 方法表不新增方法；客户端只有在 `version == 1` 且所有映射/事件打开成功时
/// 才启用热路径，否则整体回退本机 WebSocket。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDescriptor {
    /// `shm`（Windows 命名映射）或 `memory`（同进程/CI 测试）。
    pub kind: String,
    pub version: u16,
    pub state_name: String,
    pub command_name: String,
    pub lyric_name: String,
    pub cover_name: String,
    /// 主题块映射名。缺省表示后端没有主题段（模组回退内置令牌表）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_name: Option<String>,
    /// 状态/歌词/封面更新使用的自动重置事件。
    pub event_name: String,
    /// 命令可读事件（自动重置）。缺省时客户端按 `eventName + ".cmd"` 约定。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_event_name: Option<String>,
    pub state_bytes: u32,
    pub command_slots: u32,
    pub lyric_bytes: u32,
    pub cover_bytes: u32,
    #[serde(default)]
    pub theme_bytes: u32,
}

impl ChannelDescriptor {
    pub fn command_event_name(&self) -> String {
        self.command_event_name
            .clone()
            .unwrap_or_else(|| format!("{}.cmd", self.event_name))
    }
}
