//! 共享内存通道服务端。
//!
//! Windows 上用命名文件映射 + 命名事件实现真正的跨进程通道；其他平台用
//! [`player_ipc::MemoryChannel`] 提供同进程/CI 实现。两端共用 `player-ipc`
//! 的固定布局与 seqlock。

use player_domain::ChannelDescriptor;
#[cfg(not(windows))]
use player_ipc::MemoryChannel;
use player_ipc::{
    stable_hash64, CommandV1, CoverImage, LyricLineData, StateSnapshot, COMMAND_SLOTS, COVER_BYTES,
    LYRIC_BYTES, RING_BYTES, STATE_BYTES, THEME_BYTES,
};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod win;

pub type ChannelResult<T> = Result<T, String>;

pub enum Backend {
    #[cfg(not(windows))]
    Memory(MemoryChannel),
    #[cfg(windows)]
    Win(win::WinChannel),
}

pub struct ChannelServer {
    backend: Backend,
    descriptor: ChannelDescriptor,
    token_hash: u64,
    pending: Mutex<VecDeque<CommandV1>>,
}

impl ChannelServer {
    /// 创建通道。失败不影响后端启动，只是模组回退 WebSocket。
    pub fn create(token: &str) -> ChannelResult<Self> {
        let descriptor = descriptor_for(token);
        let backend = Backend::create(&descriptor)?;
        Ok(Self {
            backend,
            token_hash: stable_hash64(token),
            descriptor,
            pending: Mutex::new(VecDeque::new()),
        })
    }

    pub fn descriptor(&self) -> &ChannelDescriptor {
        &self.descriptor
    }

    pub fn token_hash(&self) -> u64 {
        self.token_hash
    }

    pub fn publish_state(&self, snapshot: &StateSnapshot) {
        self.backend.publish_state(snapshot);
    }

    pub fn publish_lyric(
        &self,
        track_hash: u64,
        format: u16,
        lines: &[LyricLineData],
    ) -> (u32, u32) {
        self.backend.publish_lyric(track_hash, format, lines)
    }

    pub fn publish_cover(&self, track_hash: u64, image: &CoverImage) -> bool {
        self.backend.publish_cover(track_hash, image)
    }

    /// 发布内核主题令牌 JSON；`revision` 由调用方单调递增。
    pub fn publish_theme(&self, revision: u64, json: &str) -> bool {
        self.backend.publish_theme(revision, json)
    }

    /// 阻塞等待一条通过 token 校验的命令。
    pub fn wait_command(&self, timeout: Duration) -> Option<CommandV1> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(command) = self.pop_pending() {
                return Some(command);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let batch = self.backend.wait_commands(remaining);
            if batch.is_empty() {
                // 等待超时或事件被其他读取者消费。
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return None;
                }
                std::thread::sleep(remaining.min(Duration::from_millis(1)));
                continue;
            }
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for command in batch {
                pending.push_back(command);
            }
        }
    }

    fn pop_pending(&self) -> Option<CommandV1> {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while let Some(command) = pending.pop_front() {
            if command.token_hash == self.token_hash {
                return Some(command);
            }
        }
        None
    }

    /// 非 Windows 的测试/同进程客户端。
    #[cfg(not(windows))]
    pub fn local_channel(&self) -> Option<MemoryChannel> {
        match &self.backend {
            Backend::Memory(channel) => Some(channel.attach()),
        }
    }
}

impl Backend {
    fn create(descriptor: &ChannelDescriptor) -> ChannelResult<Self> {
        #[cfg(windows)]
        {
            win::WinChannel::create(descriptor).map(Backend::Win)
        }
        #[cfg(not(windows))]
        {
            let _ = descriptor;
            Ok(Backend::Memory(MemoryChannel::create()))
        }
    }

    fn publish_state(&self, snapshot: &StateSnapshot) {
        match self {
            #[cfg(not(windows))]
            Backend::Memory(channel) => channel.publish_state(snapshot),
            #[cfg(windows)]
            Backend::Win(channel) => channel.publish_state(snapshot),
        }
    }

    fn publish_lyric(&self, track_hash: u64, format: u16, lines: &[LyricLineData]) -> (u32, u32) {
        match self {
            #[cfg(not(windows))]
            Backend::Memory(channel) => channel.publish_lyric(track_hash, format, lines),
            #[cfg(windows)]
            Backend::Win(channel) => channel.publish_lyric(track_hash, format, lines),
        }
    }

    fn publish_cover(&self, track_hash: u64, image: &CoverImage) -> bool {
        match self {
            #[cfg(not(windows))]
            Backend::Memory(channel) => channel.publish_cover(track_hash, image),
            #[cfg(windows)]
            Backend::Win(channel) => channel.publish_cover(track_hash, image),
        }
    }

    fn publish_theme(&self, revision: u64, json: &str) -> bool {
        match self {
            #[cfg(not(windows))]
            Backend::Memory(channel) => channel.publish_theme(revision, json),
            #[cfg(windows)]
            Backend::Win(channel) => channel.publish_theme(revision, json),
        }
    }

    fn wait_commands(&self, timeout: Duration) -> Vec<CommandV1> {
        match self {
            #[cfg(not(windows))]
            Backend::Memory(channel) => {
                let mut out = Vec::new();
                if let Some(command) = channel.next_command(timeout) {
                    out.push(command);
                    while out.len() < 64 {
                        match channel.try_next_command() {
                            Some(command) => out.push(command),
                            None => break,
                        }
                    }
                }
                out
            }
            #[cfg(windows)]
            Backend::Win(channel) => channel.wait_commands(timeout),
        }
    }
}

fn descriptor_for(token: &str) -> ChannelDescriptor {
    let pid = std::process::id();
    #[cfg(windows)]
    let (kind, prefix) = ("shm", format!("Local\\CopperPlayer.v1.{pid}.{token}"));
    #[cfg(not(windows))]
    let (kind, prefix) = ("memory", format!("memory\\CopperPlayer.v1.{pid}.{token}"));
    let event_name = format!("{prefix}.evt");
    ChannelDescriptor {
        kind: kind.into(),
        version: 1,
        state_name: format!("{prefix}.state"),
        command_name: format!("{prefix}.cmd"),
        lyric_name: format!("{prefix}.lyric"),
        cover_name: format!("{prefix}.cover"),
        theme_name: Some(format!("{prefix}.theme")),
        command_event_name: Some(format!("{event_name}.cmd")),
        event_name,
        state_bytes: STATE_BYTES as u32,
        command_slots: COMMAND_SLOTS as u32,
        lyric_bytes: LYRIC_BYTES as u32,
        cover_bytes: COVER_BYTES as u32,
        theme_bytes: THEME_BYTES as u32,
    }
}

/// 环大小与描述符保持一致。
pub const CHANNEL_RING_BYTES: usize = RING_BYTES;

#[cfg(test)]
mod tests {
    use super::*;
    use player_ipc::{ops, status};

    #[test]
    fn descriptor_matches_layout() {
        let server = ChannelServer::create("token-123").unwrap();
        let descriptor = server.descriptor();
        assert_eq!(descriptor.version, 1);
        assert_eq!(descriptor.state_bytes as usize, STATE_BYTES);
        assert_eq!(descriptor.command_slots as usize, COMMAND_SLOTS);
        assert_eq!(descriptor.lyric_bytes as usize, LYRIC_BYTES);
        assert_eq!(descriptor.cover_bytes as usize, COVER_BYTES);
        assert_eq!(descriptor.theme_bytes as usize, THEME_BYTES);
        assert!(descriptor.theme_name.is_some());
        assert_ne!(descriptor.event_name, descriptor.command_event_name());
        assert_eq!(server.token_hash(), stable_hash64("token-123"));
    }

    #[cfg(not(windows))]
    #[test]
    fn publishes_state_and_consumes_commands() {
        let server = ChannelServer::create("token").unwrap();
        let client = server.local_channel().unwrap();

        server.publish_state(&StateSnapshot {
            status: status::PLAYING,
            title: "song".into(),
            position_ms: 42,
            ..Default::default()
        });
        let state = client.read_state().unwrap();
        assert_eq!(state.title, "song");
        assert_eq!(state.position_ms, 42);

        assert!(client.push_command(CommandV1::new(ops::TOGGLE, server.token_hash(), 0)));
        let command = server.wait_command(Duration::from_millis(100)).unwrap();
        assert_eq!(command.op, ops::TOGGLE);

        // token 不匹配的命令被丢弃。
        assert!(client.push_command(CommandV1::new(ops::NEXT, 0, 0)));
        assert!(server.wait_command(Duration::from_millis(20)).is_none());
    }
}
