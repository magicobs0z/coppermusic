//! 模组核心：发现后端 → 打开共享内存通道（失败回退 WS）→ 状态镜像与命令。

pub mod descriptor;
pub mod discovery;
pub mod state;
pub mod transport;
mod ws;

pub use descriptor::ChannelInfo;
pub use discovery::EndpointFile;
pub use state::{now_epoch_ms, StateMirror};
pub use transport::ChannelTransport;

use player_ipc::{
    ops, quality as quality_code, stable_hash64, status, CommandV1, CoverImage, LyricLineData,
    MemoryChannel, QueueItemSnapshot, StateSnapshot,
};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ws::WsClient;

/// 内核主题令牌快照：`theme.get` 的 JSON 原文与通道修订号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemePayload {
    pub revision: u64,
    pub json: String,
}

pub struct ModCore {
    info: Option<ChannelInfo>,
    transport: Option<ChannelTransport>,
    ws: Option<WsClient>,
    token_hash: u64,
    state: Mutex<StateMirror>,
    lyrics: Mutex<Option<Arc<(u64, u16, Vec<LyricLineData>)>>>,
    cover: Mutex<Option<Arc<(u64, CoverImage)>>>,
    theme: Mutex<Option<Arc<ThemePayload>>>,
    block_track: Mutex<(String, u8)>,
    last_poll_ms: AtomicU64,
    next_seq: AtomicU64,
}

impl ModCore {
    /// 读取启动器写下的 endpoint.json，协商通道并拉取初始状态。
    pub fn start(endpoint_path: &Path) -> Result<Self, String> {
        let endpoint = EndpointFile::read(endpoint_path)?;
        let ws = WsClient::new(endpoint.ws_url());
        let mut info = None;
        let mut token = endpoint.token.clone();
        // 后端可能比游戏晚就绪：最多重试约 1 秒，再回退 WS。
        let mut value = None;
        for attempt in 0..5 {
            match ws.endpoint() {
                Ok(response) => {
                    value = Some(response);
                    break;
                }
                Err(error) if attempt == 4 => {
                    eprintln!("[copper-mod] system.endpoint 失败，使用 WS 回退: {error}")
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
            }
        }
        if let Some(value) = value {
            if let Some(value) = value.get("token").and_then(Value::as_str) {
                token = value.to_owned();
            }
            info = value
                .get("channel")
                .and_then(|channel| serde_json::from_value::<ChannelInfo>(channel.clone()).ok())
                .filter(ChannelInfo::supported);
        }
        let transport = info.as_ref().and_then(ChannelTransport::open);
        let core = Self::new(info, transport, Some(ws), &token);
        core.refresh();
        Ok(core)
    }

    /// 同进程测试入口：直接注入内存通道。
    pub fn with_memory(channel: MemoryChannel, token: &str) -> Self {
        Self::new(None, Some(ChannelTransport::Memory(channel)), None, token)
    }

    fn new(
        info: Option<ChannelInfo>,
        transport: Option<ChannelTransport>,
        ws: Option<WsClient>,
        token: &str,
    ) -> Self {
        Self {
            info,
            transport,
            ws,
            token_hash: stable_hash64(token),
            state: Mutex::new(StateMirror::default()),
            lyrics: Mutex::new(None),
            cover: Mutex::new(None),
            theme: Mutex::new(None),
            block_track: Mutex::new((String::new(), 0)),
            last_poll_ms: AtomicU64::new(0),
            next_seq: AtomicU64::new(0),
        }
    }

    pub fn info(&self) -> Option<&ChannelInfo> {
        self.info.as_ref()
    }

    pub fn has_channel(&self) -> bool {
        self.transport.is_some()
    }

    /// 渲染线程每帧调用：只读共享内存，绝不做网络 IO。
    pub fn refresh(&self) {
        let Some(transport) = &self.transport else {
            return;
        };
        self.refresh_theme(transport);
        let Some(state) = transport.read_state() else {
            return;
        };
        let track_id = state.track_id.clone();
        {
            let mut mirror = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            mirror.update(state);
        }
        self.refresh_blocks(&track_id);
    }

    /// 无通道时由后台线程调用，避免渲染线程被本机网络阻塞。
    pub fn refresh_ws(&self) {
        if self.transport.is_some() {
            return;
        }
        let Some(state) = self.poll_ws_state() else {
            return;
        };
        let track_id = state.track_id.clone();
        {
            let mut mirror = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            mirror.update(state);
        }
        self.refresh_blocks(&track_id);
    }

    /// 启动 500 ms 的 WS 轮询线程（仅在没有共享内存通道时）。
    pub fn spawn_ws_poller(self: &Arc<Self>) {
        if self.transport.is_some() {
            return;
        }
        let core = Arc::clone(self);
        std::thread::Builder::new()
            .name("copper-mod-ws".into())
            .spawn(move || loop {
                core.refresh_ws();
                std::thread::sleep(std::time::Duration::from_millis(500));
            })
            .ok();
    }

    fn poll_ws_state(&self) -> Option<StateSnapshot> {
        let now = now_epoch_ms();
        let last = self.last_poll_ms.load(Ordering::Relaxed);
        if now.saturating_sub(last) < 500 {
            return None;
        }
        self.last_poll_ms.store(now, Ordering::Relaxed);
        let ws = self.ws.as_ref()?;
        let value = ws.state().ok()?;
        snapshot_from_json(&value)
    }

    fn refresh_blocks(&self, track_id: &str) {
        let Some(transport) = &self.transport else {
            return;
        };
        if track_id.is_empty() {
            return;
        }
        let hash = stable_hash64(track_id);
        let mut last = self
            .block_track
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if last.0 != track_id {
            *last = (track_id.to_owned(), 0);
        }
        // 切歌后歌词/封面块可能晚于状态到达；最多重试约 4 秒。
        if last.1 >= 240 {
            return;
        }
        last.1 += 1;
        if let Some(lyric @ (lyric_hash, _, _)) = transport.read_lyric() {
            if lyric_hash == hash {
                *self
                    .lyrics
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(lyric));
            }
        }
        if let Some(cover @ (cover_hash, _)) = transport.read_cover() {
            if cover_hash == hash {
                *self
                    .cover
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(cover));
            }
        }
    }

    /// 主题块只在修订号变化时重新读取；每帧只读一个 u64，不产生分配。
    fn refresh_theme(&self, transport: &ChannelTransport) {
        let Some(revision) = transport.theme_revision() else {
            return;
        };
        if revision == 0 {
            return;
        }
        {
            let current = self
                .theme
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if current.as_ref().is_some_and(|theme| theme.revision == revision) {
                return;
            }
        }
        if let Some((revision, json)) = transport.read_theme() {
            *self
                .theme
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                Some(Arc::new(ThemePayload { revision, json }));
        }
    }

    /// 内核主题令牌；后端没有主题段或尚未发布时为 `None`（调用方回退内置令牌表）。
    pub fn theme(&self) -> Option<Arc<ThemePayload>> {
        self.theme
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn snapshot(&self) -> Option<StateSnapshot> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot()
            .cloned()
    }

    pub fn position_ms(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .position_ms()
    }

    pub fn lyrics(&self) -> Option<Arc<(u64, u16, Vec<LyricLineData>)>> {
        self.lyrics
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn cover(&self) -> Option<Arc<(u64, CoverImage)>> {
        self.cover
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    // ------------------------------------------------------------ commands

    pub fn toggle(&self) -> bool {
        self.dispatch(ops::TOGGLE, 0, 0, 0, 0, "playback.toggle", json!({}))
    }

    pub fn set_playing(&self, playing: bool) -> bool {
        self.dispatch(
            ops::SET_PLAYING,
            0,
            0,
            0,
            u16::from(playing),
            if playing {
                "playback.resume"
            } else {
                "playback.pause"
            },
            json!({}),
        )
    }

    pub fn next(&self) -> bool {
        self.dispatch(ops::NEXT, 0, 0, 0, 0, "playback.next", json!({}))
    }

    pub fn previous(&self) -> bool {
        self.dispatch(ops::PREVIOUS, 0, 0, 0, 0, "playback.previous", json!({}))
    }

    pub fn seek(&self, position_ms: u64) -> bool {
        self.dispatch(
            ops::SEEK,
            position_ms,
            0,
            0,
            0,
            "playback.seek",
            json!({ "positionMs": position_ms }),
        )
    }

    pub fn set_volume(&self, volume: f32) -> bool {
        let volume = volume.clamp(0.0, 1.0);
        self.dispatch(
            ops::VOLUME,
            volume.to_bits() as u64,
            0,
            0,
            0,
            "playback.setVolume",
            json!({ "volume": volume }),
        )
    }

    /// `repeat`: 0 关 / 1 全部 / 2 单曲；`shuffle` 为 `None` 表示不改。
    pub fn set_mode(&self, repeat: Option<u8>, shuffle: Option<bool>) -> bool {
        let mut a = repeat.unwrap_or(0) as u64;
        let mut flags = 0u16;
        if repeat.is_some() {
            flags |= 1;
        }
        if let Some(shuffle) = shuffle {
            a |= (shuffle as u64) << 8;
            flags |= 2;
        }
        let repeat_text = match repeat.unwrap_or(0) {
            1 => "all",
            2 => "one",
            _ => "off",
        };
        let mut params = serde_json::Map::new();
        if repeat.is_some() {
            params.insert("repeat".into(), json!(repeat_text));
        }
        if let Some(shuffle) = shuffle {
            params.insert("shuffle".into(), json!(shuffle));
        }
        self.dispatch(
            ops::MODE,
            a,
            0,
            0,
            flags,
            "playback.setMode",
            Value::Object(params),
        )
    }

    pub fn set_quality(&self, quality: &str) -> bool {
        let code = match quality {
            "128k" => quality_code::K128,
            "320k" => quality_code::K320,
            "flac" => quality_code::FLAC,
            "flac24bit" => quality_code::FLAC24,
            "hires" => quality_code::HIRES,
            _ => return false,
        };
        self.dispatch(
            ops::QUALITY,
            code as u64,
            0,
            0,
            0,
            "playback.setQuality",
            json!({ "quality": quality }),
        )
    }

    pub fn jump(&self, index: usize) -> bool {
        self.dispatch(
            ops::JUMP,
            index as u64,
            0,
            0,
            0,
            "playback.jump",
            json!({ "index": index }),
        )
    }

    pub fn clear_queue(&self) -> bool {
        self.dispatch(ops::CLEAR, 0, 0, 0, 0, "playback.clearQueue", json!({}))
    }

    fn dispatch(
        &self,
        op: u16,
        a: u64,
        b: u64,
        c: u64,
        flags: u16,
        ws_method: &str,
        ws_params: Value,
    ) -> bool {
        if let Some(transport) = &self.transport {
            let seq = self.next_seq.fetch_add(1, Ordering::Relaxed) + 1;
            let command = CommandV1 {
                op,
                flags,
                seq,
                a,
                b,
                c,
                token_hash: self.token_hash,
            };
            if transport.send(command) {
                return true;
            }
        }
        self.ws
            .as_ref()
            .is_some_and(|ws| ws.call(ws_method, ws_params).is_ok())
    }
}

/// WS 回退时把 `playback.state` 的 JSON 映射成同一份快照。
fn snapshot_from_json(value: &Value) -> Option<StateSnapshot> {
    let status = match value.get("status").and_then(Value::as_str)? {
        "idle" => status::IDLE,
        "loading" => status::LOADING,
        "playing" => status::PLAYING,
        "paused" => status::PAUSED,
        "error" => status::ERROR,
        _ => status::IDLE,
    };
    let repeat = match value.get("repeat").and_then(Value::as_str).unwrap_or("off") {
        "all" => player_ipc::repeat::ALL,
        "one" => player_ipc::repeat::ONE,
        _ => player_ipc::repeat::OFF,
    };
    let quality = match value
        .get("quality")
        .and_then(Value::as_str)
        .unwrap_or("320k")
    {
        "128k" => quality_code::K128,
        "flac" => quality_code::FLAC,
        "flac24bit" => quality_code::FLAC24,
        "hires" => quality_code::HIRES,
        _ => quality_code::K320,
    };
    let track = value.get("track");
    let track_id = track
        .and_then(|track| track.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let queue = value
        .get("queue")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .take(64)
                .map(|item| QueueItemSnapshot {
                    id: item
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    title: item
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    artists: item
                        .get("artists")
                        .and_then(Value::as_array)
                        .map(|artists| {
                            artists
                                .iter()
                                .filter_map(|artist| artist.get("name").and_then(Value::as_str))
                                .collect::<Vec<_>>()
                                .join(" / ")
                        })
                        .unwrap_or_default(),
                    duration_ms: item
                        .get("durationMs")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .min(u32::MAX as u64) as u32,
                })
                .collect()
        })
        .unwrap_or_default();
    Some(StateSnapshot {
        status,
        repeat,
        shuffle: value
            .get("shuffle")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        quality,
        flags: player_ipc::flags::CAN_SEEK
            | if value
                .get("resolver")
                .and_then(|r| r.get("fallback"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                player_ipc::flags::RESOLVER_FALLBACK
            } else {
                0
            },
        volume: value.get("volume").and_then(Value::as_f64).unwrap_or(1.0) as f32,
        rate: value.get("rate").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        position_ms: value.get("positionMs").and_then(Value::as_u64).unwrap_or(0),
        sampled_at_epoch_ms: value
            .get("sampledAtEpochMs")
            .and_then(Value::as_i64)
            .unwrap_or(now_epoch_ms() as i64),
        duration_ms: track
            .and_then(|track| track.get("durationMs"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        queue_index: value.get("index").and_then(Value::as_u64).unwrap_or(0) as u32,
        queue_length: value
            .get("queue")
            .and_then(Value::as_array)
            .map(|items| items.len() as u32)
            .unwrap_or(0),
        accent_rgb: 0,
        error_code: u16::from(value.get("error").is_some_and(|error| !error.is_null())),
        track_id: track_id.clone(),
        title: track
            .and_then(|track| track.get("title"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        artists: track
            .and_then(|track| track.get("artists"))
            .and_then(Value::as_array)
            .map(|artists| {
                artists
                    .iter()
                    .filter_map(|artist| artist.get("name").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(" / ")
            })
            .unwrap_or_default(),
        album: track
            .and_then(|track| track.get("album"))
            .and_then(|album| album.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        cover_key: track_id,
        queue_version: 0,
        queue,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_ipc::layout::StateSnapshot;

    fn playing_snapshot() -> StateSnapshot {
        StateSnapshot {
            status: status::PLAYING,
            title: "song".into(),
            track_id: "wy:1".into(),
            position_ms: 1_000,
            duration_ms: 10_000,
            rate: 1.0,
            sampled_at_epoch_ms: now_epoch_ms() as i64,
            queue: vec![QueueItemSnapshot {
                id: "wy:1".into(),
                title: "song".into(),
                artists: "artist".into(),
                duration_ms: 10_000,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn memory_channel_state_and_commands() {
        let server = MemoryChannel::create();
        let core = ModCore::with_memory(server.attach(), "token");
        server.publish_state(&playing_snapshot());
        core.refresh();
        let snapshot = core.snapshot().unwrap();
        assert_eq!(snapshot.title, "song");
        assert!(core.position_ms() >= 1_000);
        assert!(core.position_ms() <= 10_000);

        assert!(core.toggle());
        let command = server.try_next_command().unwrap();
        assert_eq!(command.op, ops::TOGGLE);
        assert_eq!(command.token_hash, stable_hash64("token"));
    }

    #[test]
    fn memory_channel_lyric_and_cover_follow_track() {
        let server = MemoryChannel::create();
        let core = ModCore::with_memory(server.attach(), "token");
        server.publish_state(&playing_snapshot());
        server.publish_lyric(
            stable_hash64("wy:1"),
            1,
            &[LyricLineData {
                start_ms: 0,
                end_ms: 500,
                flags: 0,
                text: "hello".into(),
            }],
        );
        server.publish_cover(
            stable_hash64("wy:1"),
            &CoverImage {
                width: 1,
                height: 1,
                stride: 4,
                bgra: vec![1, 2, 3, 4],
            },
        );
        core.refresh();
        assert_eq!(core.lyrics().unwrap().2[0].text, "hello");
        assert_eq!(core.cover().unwrap().1.bgra, vec![1, 2, 3, 4]);
    }

    #[test]
    fn ws_snapshot_mapping() {
        let value = json!({
            "status": "playing",
            "repeat": "all",
            "shuffle": true,
            "quality": "flac",
            "volume": 0.5,
            "rate": 1.0,
            "positionMs": 1234,
            "sampledAtEpochMs": 1000,
            "index": 0,
            "canSeek": true,
            "track": {
                "id": "wy:1",
                "title": "song",
                "artists": [{"name": "a"}, {"name": "b"}],
                "album": {"name": "album"},
                "durationMs": 5000
            },
            "queue": [{
                "id": "wy:1", "title": "song",
                "artists": [{"name": "a"}], "durationMs": 5000
            }]
        });
        let snapshot = snapshot_from_json(&value).unwrap();
        assert_eq!(snapshot.status, status::PLAYING);
        assert_eq!(snapshot.repeat, player_ipc::repeat::ALL);
        assert_eq!(snapshot.artists, "a / b");
        assert_eq!(snapshot.quality, quality_code::FLAC);
        assert_eq!(snapshot.queue.len(), 1);
    }

    #[test]
    fn theme_follows_channel_revision() {
        let server = MemoryChannel::create();
        let core = ModCore::with_memory(server.attach(), "token");
        assert!(core.theme().is_none());

        server.publish_theme(1, r#"{"mode":"dark"}"#);
        core.refresh();
        let theme = core.theme().unwrap();
        assert_eq!(theme.revision, 1);
        assert_eq!(theme.json, r#"{"mode":"dark"}"#);

        server.publish_theme(2, r#"{"mode":"light"}"#);
        core.refresh();
        assert_eq!(core.theme().unwrap().revision, 2);
        assert_eq!(core.theme().unwrap().json, r#"{"mode":"light"}"#);
    }
}
