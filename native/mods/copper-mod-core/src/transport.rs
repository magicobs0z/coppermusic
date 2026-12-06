use crate::descriptor::ChannelInfo;
use player_ipc::{CommandV1, CoverImage, LyricLineData, MemoryChannel, StateSnapshot};
use std::time::Duration;

#[cfg(windows)]
#[path = "win_client.rs"]
mod win_client;

/// 热路径传输。打开失败由调用方整体回退 WebSocket。
pub enum ChannelTransport {
    Memory(MemoryChannel),
    #[cfg(windows)]
    Win(win_client::WinClient),
}

impl ChannelTransport {
    pub fn open(info: &ChannelInfo) -> Option<Self> {
        if info.version != 1 {
            return None;
        }
        match info.kind.as_str() {
            #[cfg(windows)]
            "shm" => win_client::WinClient::open(info).ok().map(Self::Win),
            // 同进程测试由 `ModCore::with_memory` 注入；跨进程内存通道不存在。
            _ => None,
        }
    }

    pub fn read_state(&self) -> Option<StateSnapshot> {
        match self {
            Self::Memory(channel) => channel.read_state(),
            #[cfg(windows)]
            Self::Win(client) => client.read_state(),
        }
    }

    pub fn read_lyric(&self) -> Option<(u64, u16, Vec<LyricLineData>)> {
        match self {
            Self::Memory(channel) => channel.read_lyric(),
            #[cfg(windows)]
            Self::Win(client) => client.read_lyric(),
        }
    }

    pub fn read_cover(&self) -> Option<(u64, CoverImage)> {
        match self {
            Self::Memory(channel) => channel.read_cover(),
            #[cfg(windows)]
            Self::Win(client) => client.read_cover(),
        }
    }

    /// 主题令牌 JSON 原文与修订号；后端没有主题段时为 `None`。
    pub fn read_theme(&self) -> Option<(u64, String)> {
        match self {
            Self::Memory(channel) => channel.read_theme(),
            #[cfg(windows)]
            Self::Win(client) => client.read_theme(),
        }
    }

    /// 只读修订号，渲染线程每帧调用。
    pub fn theme_revision(&self) -> Option<u64> {
        match self {
            Self::Memory(channel) => channel.theme_revision(),
            #[cfg(windows)]
            Self::Win(client) => client.theme_revision(),
        }
    }

    /// 等待状态事件；`timeout == 0` 表示只检查当前事件。
    pub fn wait_state(&self, timeout: Duration) -> bool {
        match self {
            Self::Memory(channel) => channel.wait_state(timeout),
            #[cfg(windows)]
            Self::Win(client) => client.wait_state(timeout),
        }
    }

    pub fn send(&self, command: CommandV1) -> bool {
        match self {
            Self::Memory(channel) => channel.push_command(command),
            #[cfg(windows)]
            Self::Win(client) => client.send(command),
        }
    }
}
