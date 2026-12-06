//! 覆盖层的数据层：播放快照、歌词、RPC 视图、队列视图与意图派发。
//!
//! 渲染线程只读这里的状态：
//! - 播放数据来自共享内存快照（每帧 `refresh`，纯内存读）；
//! - 目录 / 资料库 / 队列写操作来自异步 RPC 缓存（`request` 入队、`poll` 读结果）。
//!
//! 两处都不阻塞、不做网络 IO。写操作先在本地乐观更新，命令结果回来后校正，
//! 失败用 Toast 呈现，不静默吞掉。

use copper_mod_core::{Entry, ModCore, Poll, RequestOptions};
use copper_mod_render::components::{Toast, ToastKind};
use copper_mod_render::i18n;
use player_ipc::{
    flags, lyric_flags, quality as quality_code, repeat, status, QueueItemSnapshot, StateSnapshot,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// 音质档位：显示名与后端码一一对应。
pub const QUALITIES: [(&str, u8); 5] = [
    ("128k", quality_code::K128),
    ("320k", quality_code::K320),
    ("FLAC", quality_code::FLAC),
    ("FLAC 24", quality_code::FLAC24),
    ("Hi-Res", quality_code::HIRES),
];

/// `set_quality` 接受的字符串。
pub const QUALITY_KEYS: [&str; 5] = ["128k", "320k", "flac", "flac24bit", "hires"];

/// 独立验证程序的占位歌词（修订号固定，只在无后端时使用）。
const DEMO_LYRIC_HASH: u64 = 1;
const DEMO_LYRICS: [(&str, &str, u32); 6] = [
    ("把夜色折成一条河", "Fold the night into a river", 0),
    ("铜色的灯在窗外沉默", "Copper lamps keep quiet outside", 18_000),
    ("我们踩着同一段节拍", "We step on the same beat", 42_000),
    ("直到潮水退回海岸", "Until the tide returns to shore", 66_000),
    ("旧城的钟敲了又停", "The old town bell rings and stops", 96_000),
    ("天亮之前再唱一遍", "Sing it once more before dawn", 128_000),
];

/// 播放模式：循环档位与随机组合成四态，播放栏一个按钮循环切换。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayMode {
    pub repeat: u8,
    pub shuffle: bool,
}

impl PlayMode {
    pub fn of(repeat: u8, shuffle: bool) -> Self {
        Self { repeat, shuffle }
    }

    /// 顺序 → 列表循环 → 单曲循环 → 随机 → 顺序。
    pub fn next(self) -> Self {
        match (self.repeat, self.shuffle) {
            (repeat::OFF, false) => Self::of(repeat::ALL, false),
            (repeat::ALL, false) => Self::of(repeat::ONE, false),
            (repeat::ONE, false) => Self::of(repeat::OFF, true),
            _ => Self::of(repeat::OFF, false),
        }
    }

    pub fn label(self) -> &'static str {
        match (self.repeat, self.shuffle) {
            (_, true) => i18n::t("modeShuffle"),
            (repeat::ALL, _) => i18n::t("modeLoopAll"),
            (repeat::ONE, _) => i18n::t("modeLoopOne"),
            _ => i18n::t("modeSequential"),
        }
    }
}

/// 一帧需要的播放数据。
pub struct Data {
    /// 是否连上了后端（没有后端时是独立验证程序的占位数据）。
    pub connected: bool,
    pub track_id: String,
    pub title: String,
    pub artists: String,
    pub album: String,
    pub progress: f32,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub has_cover: bool,
    /// 频谱电平（0..1）。后端 IPC 目前没有频谱数据，恒为空，频谱条保持静止。
    pub spectrum: Vec<f32>,
    pub status: u8,
    pub repeat: u8,
    pub shuffle: bool,
    pub quality: u8,
    pub volume: f32,
    pub can_seek: bool,
    pub queue: Vec<QueueItemSnapshot>,
    pub queue_index: usize,
    pub queue_version: u32,
}

impl Data {
    /// 独立验证程序（`glass-demo`）的占位数据：只在没有后端时使用，用于检查排版。
    pub fn placeholder() -> Self {
        let queue = ["星港", "潮汐", "旧城", "夜航", "铜色黎明", "回声"]
            .iter()
            .enumerate()
            .map(|(index, title)| QueueItemSnapshot {
                id: format!("demo:{index}"),
                title: (*title).to_owned(),
                artists: "铜傀儡播放器".to_owned(),
                duration_ms: 180_000 + index as u32 * 24_000,
            })
            .collect();
        Self {
            connected: false,
            track_id: "demo:1".into(),
            title: "潮汐".into(),
            artists: "铜傀儡播放器".into(),
            album: "夜航".into(),
            progress: 0.36,
            position_ms: 64_000,
            duration_ms: 178_000,
            has_cover: false,
            spectrum: Vec::new(),
            status: status::PAUSED,
            repeat: repeat::ALL,
            shuffle: false,
            quality: quality_code::FLAC,
            volume: 0.72,
            can_seek: true,
            queue,
            queue_index: 1,
            queue_version: 1,
        }
    }

    pub fn collect(core: &ModCore) -> Self {
        let position = core.position_ms();
        let Some(snapshot) = core.snapshot() else {
            return Self {
                connected: true,
                track_id: String::new(),
                title: String::new(),
                artists: String::new(),
                album: String::new(),
                progress: 0.0,
                position_ms: 0,
                duration_ms: 0,
                has_cover: false,
                spectrum: Vec::new(),
                status: status::IDLE,
                repeat: repeat::OFF,
                shuffle: false,
                quality: quality_code::K320,
                volume: 1.0,
                can_seek: false,
                queue: Vec::new(),
                queue_index: 0,
                queue_version: 0,
            };
        };
        Self::from_snapshot(snapshot, position, core.cover().is_some())
    }

    fn from_snapshot(snapshot: StateSnapshot, position: u64, has_cover: bool) -> Self {
        let duration = snapshot.duration_ms;
        let progress = if duration > 0 {
            (position as f32 / duration as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            connected: true,
            track_id: snapshot.track_id,
            title: snapshot.title,
            artists: snapshot.artists,
            album: snapshot.album,
            progress,
            position_ms: position,
            duration_ms: duration,
            has_cover,
            spectrum: Vec::new(),
            status: snapshot.status,
            repeat: snapshot.repeat,
            shuffle: snapshot.shuffle,
            quality: snapshot.quality,
            volume: snapshot.volume.clamp(0.0, 1.0),
            can_seek: snapshot.flags & flags::CAN_SEEK != 0,
            queue: snapshot.queue,
            queue_index: snapshot.queue_index as usize,
            queue_version: snapshot.queue_version,
        }
    }

    pub fn playing(&self) -> bool {
        self.status == status::PLAYING
    }

    /// 播放模式（循环档位 + 随机）。
    pub fn mode(&self) -> PlayMode {
        PlayMode::of(self.repeat, self.shuffle)
    }

    /// 当前音质档位下标；未知码回退到 320k。
    pub fn quality_index(&self) -> usize {
        QUALITIES
            .iter()
            .position(|item| item.1 == self.quality)
            .unwrap_or(1)
    }

    pub fn quality_label(&self) -> &'static str {
        QUALITIES
            .get(self.quality_index())
            .map(|item| item.0)
            .unwrap_or("320k")
    }

    pub fn title_or_placeholder(&self) -> &str {
        if self.title.is_empty() {
            i18n::t("nothingPlaying")
        } else {
            &self.title
        }
    }

    pub fn artists_or_placeholder(&self) -> &str {
        if self.artists.is_empty() {
            i18n::t("unknownArtist")
        } else {
            &self.artists
        }
    }

    /// 顶栏右侧的状态文字。
    pub fn status_text(&self) -> &'static str {
        if !self.connected {
            return i18n::t("backendUnavailable");
        }
        match self.status {
            status::PLAYING => i18n::t("statusPlaying"),
            status::PAUSED => i18n::t("statusPaused"),
            status::LOADING => i18n::t("statusLoading"),
            status::ERROR => i18n::t("statusError"),
            _ => i18n::t("statusIdle"),
        }
    }
}

/// 当前歌词：按歌词块修订号缓存，行文本只在换词时重建。
#[derive(Debug, Default)]
pub struct Lyrics {
    pub hash: u64,
    pub lines: Vec<String>,
    /// 与 `lines` 等长；没有翻译的行是空串。
    pub translations: Vec<String>,
    pub starts: Vec<u32>,
}

/// 歌词块换了才重建行文本；每帧只做一次修订号比较。
///
/// 独立验证程序（没有后端）用一组占位歌词检查排版，真实运行时只会用后端的歌词块。
/// 歌词块里带翻译的行，文本以 `\0` 分隔主歌词与翻译。
pub fn sync_lyrics(lyrics: &mut Lyrics, core: Option<&ModCore>) {
    let source = core.and_then(ModCore::lyrics);
    let hash = match source.as_ref() {
        Some(item) => item.0,
        None if core.is_none() => DEMO_LYRIC_HASH,
        None => 0,
    };
    if hash == lyrics.hash {
        return;
    }
    lyrics.hash = hash;
    lyrics.lines.clear();
    lyrics.translations.clear();
    lyrics.starts.clear();
    if let Some(source) = source {
        for line in source.2.iter() {
            let mut parts = line.text.split('\0');
            let text = parts.next().unwrap_or_default().trim();
            if text.is_empty() {
                continue;
            }
            let translation = if line.flags & lyric_flags::HAS_TRANSLATION != 0 {
                parts.next().unwrap_or_default().trim()
            } else {
                ""
            };
            lyrics.lines.push(text.to_owned());
            lyrics.translations.push(translation.to_owned());
            lyrics.starts.push(line.start_ms);
        }
        return;
    }
    if core.is_none() {
        for (text, translation, start) in DEMO_LYRICS {
            lyrics.lines.push(text.to_owned());
            lyrics.translations.push(translation.to_owned());
            lyrics.starts.push(start);
        }
    }
}

/// 当前行：最后一行起始时间不晚于播放位置。
pub fn current_line(lyrics: &Lyrics, position_ms: u64) -> usize {
    let index = lyrics
        .starts
        .partition_point(|start| (*start as u64) <= position_ms);
    index.saturating_sub(1)
}

/// 本地歌单摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistItem {
    pub id: String,
    pub name: String,
    pub track_count: u64,
}

/// 输出设备。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceItem {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// 需要 UI 呈现的一次性反馈。
#[derive(Debug, Clone, PartialEq)]
pub struct Feedback {
    pub text: String,
    pub kind: ToastKind,
}

impl Feedback {
    pub(crate) fn success(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: ToastKind::Success,
        }
    }

    pub(crate) fn error(detail: Option<&str>) -> Self {
        let base = i18n::t("operationFailed");
        let text = match detail.map(str::trim).filter(|value| !value.is_empty()) {
            Some(detail) => format!("{base}：{detail}"),
            None => base.to_owned(),
        };
        Self {
            text,
            kind: ToastKind::Error,
        }
    }
}

/// 一条在途的写命令。
#[derive(Debug, Clone)]
enum CommandKind {
    Favorite { track_id: String },
    AddToPlaylist { name: String },
    QueueRemove,
    QueueMove,
    SetDevice { name: String },
}

#[derive(Debug, Clone)]
struct Command {
    key: String,
    kind: CommandKind,
}

/// RPC 视图：当前曲目的完整信息、喜欢状态、本地歌单、输出设备与在途命令。
///
/// 所有方法都在渲染线程调用：`request` 只入队，`poll` 只读缓存。
#[derive(Debug, Default)]
pub struct RpcView {
    /// 快照给出的当前曲目 id；换歌时重置曲目相关缓存。
    track_id: String,
    /// 完整 Track JSON（`playback.state`），收藏与加歌都要用它。
    track: Option<Value>,
    /// 「加入歌单」的目标曲目；为空时用当前曲目。
    add_target: Option<Value>,
    /// 当前曲目的 `playback.state` 是否已经报过错：同一条错误只提示一次。
    track_failed: bool,
    /// 喜欢状态；`None` 表示未知（加载中或失败）。
    liked: Option<bool>,
    liked_track: String,
    playlists: Vec<PlaylistItem>,
    playlists_ready: bool,
    playlists_error: Option<String>,
    devices: Vec<DeviceItem>,
    device_current: Option<String>,
    devices_ready: bool,
    devices_error: Option<String>,
    commands: Vec<Command>,
    next_command: u64,
    feedback: Option<Feedback>,
    /// 本帧结算成功的队列写命令数。
    queue_settled: usize,
    /// 是否有队列写命令失败（队列视图需要立刻重新同步）。
    queue_failed: bool,
}

impl RpcView {
    /// 每帧调用：按当前曲目维护曲目 / 喜欢缓存，并结算在途命令。
    pub fn update(&mut self, core: Option<&ModCore>, data: &Data) {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            return;
        };
        if data.connected && !data.track_id.is_empty() {
            if self.track_id != data.track_id {
                self.track_id = data.track_id.clone();
                self.track = None;
                self.track_failed = false;
                self.liked = None;
                self.liked_track.clear();
            }
            let key = track_key(&self.track_id);
            core.request(&key, "playback.state", json!({}), RequestOptions::cached(120_000));
            if let Some(entry) = ready(core, &key) {
                match entry.value.as_ref().and_then(|value| value.get("state")) {
                    Some(state) => {
                        self.track = state.get("track").cloned().filter(|track| !track.is_null());
                        if self.liked_track != self.track_id {
                            self.request_liked(core);
                        }
                    }
                    None => {
                        self.track = None;
                        if !self.track_failed {
                            self.track_failed = true;
                            if let Some(error) = entry.error.as_deref() {
                                self.push(Feedback::error(Some(error)));
                            }
                        }
                    }
                }
            }
        } else if !self.track_id.is_empty() {
            self.track_id.clear();
            self.track = None;
            self.track_failed = false;
            self.liked = None;
            self.liked_track.clear();
        }
        self.settle(core);
    }

    fn request_liked(&mut self, core: &ModCore) {
        let Some(track) = self.track.clone() else {
            return;
        };
        let key = liked_key(&self.track_id);
        core.request(
            &key,
            "library.favorites.has",
            json!({ "tracks": [track] }),
            RequestOptions::cached(120_000),
        );
        if let Some(entry) = ready(core, &key) {
            self.liked_track = self.track_id.clone();
            self.liked = entry
                .value
                .as_ref()
                .and_then(|value| value.get("liked"))
                .and_then(|liked| liked.get(&self.track_id))
                .and_then(Value::as_bool);
            if let Some(error) = entry.error.as_deref() {
                self.push(Feedback::error(Some(error)));
            }
        }
    }

    /// 打开「加入歌单」弹层时每帧调用：命中缓存不会重复请求。
    pub fn request_playlists(&mut self, core: Option<&ModCore>) {
        let Some(core) = core else {
            // 独立验证程序没有后端：用占位数据检查排版。
            self.playlists = demo_playlists();
            self.playlists_ready = true;
            self.playlists_error = None;
            return;
        };
        if !core.has_rpc() {
            self.playlists_ready = false;
            self.playlists_error = Some(i18n::t("backendUnavailable").to_owned());
            return;
        }
        core.request(
            "library.playlists",
            "library.playlists",
            json!({}),
            RequestOptions::cached(30_000),
        );
        if let Some(entry) = ready(core, "library.playlists") {
            match entry.value.as_ref() {
                Some(value) => {
                    self.playlists = parse_playlists(value);
                    self.playlists_ready = true;
                    self.playlists_error = None;
                }
                None => {
                    self.playlists_ready = false;
                    self.playlists_error = entry.error.clone();
                }
            }
        }
    }

    /// 打开「输出设备」弹层时每帧调用：命中缓存不会重复请求。
    pub fn request_devices(&mut self, core: Option<&ModCore>) {
        let Some(core) = core else {
            self.devices = demo_devices();
            self.device_current = Some("demo:0".to_owned());
            self.devices_ready = true;
            self.devices_error = None;
            return;
        };
        if !core.has_rpc() {
            self.devices_ready = false;
            self.devices_error = Some(i18n::t("backendUnavailable").to_owned());
            return;
        }
        core.request(
            "playback.outputDevices",
            "playback.outputDevices",
            json!({}),
            RequestOptions::cached(15_000),
        );
        if let Some(entry) = ready(core, "playback.outputDevices") {
            match entry.value.as_ref() {
                Some(value) => {
                    let (devices, current) = parse_devices(value);
                    self.devices = devices;
                    self.device_current = current;
                    self.devices_ready = true;
                    self.devices_error = None;
                }
                None => {
                    self.devices_ready = false;
                    self.devices_error = entry.error.clone();
                }
            }
        }
    }

    pub fn liked(&self) -> Option<bool> {
        self.liked
    }

    pub fn playlists(&self) -> &[PlaylistItem] {
        &self.playlists
    }

    pub fn playlists_ready(&self) -> bool {
        self.playlists_ready
    }

    pub fn playlists_error(&self) -> Option<&str> {
        self.playlists_error.as_deref()
    }

    pub fn devices(&self) -> &[DeviceItem] {
        &self.devices
    }

    pub fn device_current(&self) -> Option<&str> {
        self.device_current.as_deref()
    }

    pub fn devices_ready(&self) -> bool {
        self.devices_ready
    }

    pub fn devices_error(&self) -> Option<&str> {
        self.devices_error.as_deref()
    }

    /// 取走本帧产生的一次性反馈。
    pub fn take_feedback(&mut self) -> Option<Feedback> {
        self.feedback.take()
    }

    /// 队列命令失败后要求队列视图立刻重新同步。
    pub fn take_queue_settled(&mut self) -> (usize, bool) {
        (
            std::mem::take(&mut self.queue_settled),
            std::mem::take(&mut self.queue_failed),
        )
    }

    /// 切换喜欢：先本地乐观更新，命令结果回来后校正。
    pub fn toggle_like(&mut self, core: Option<&ModCore>) {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            self.push(Feedback::error(Some(i18n::t("backendUnavailable"))));
            return;
        };
        let Some(track) = self.track.clone() else {
            self.push(Feedback::error(None));
            return;
        };
        let target = !self.liked.unwrap_or(false);
        self.liked = Some(target);
        self.liked_track = self.track_id.clone();
        self.issue(
            core,
            "library.favorites.set",
            json!({ "track": track, "liked": target }),
            CommandKind::Favorite {
                track_id: self.track_id.clone(),
            },
        );
    }

    /// 指定「加入歌单」的目标曲目（列表行发起时用）；`None` 表示用当前曲目。
    pub fn set_add_target(&mut self, track: Option<Value>) {
        self.add_target = track;
    }

    /// 把当前曲目（或列表里指定的曲目）加入本地歌单。
    pub fn add_to_playlist(&mut self, core: Option<&ModCore>, playlist_id: &str, name: &str) {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            self.push(Feedback::error(Some(i18n::t("backendUnavailable"))));
            return;
        };
        let Some(track) = self.add_target.take().or_else(|| self.track.clone()) else {
            self.push(Feedback::error(None));
            return;
        };
        self.issue(
            core,
            "library.playlist.add",
            json!({ "playlistId": playlist_id, "tracks": [track] }),
            CommandKind::AddToPlaylist {
                name: name.to_owned(),
            },
        );
        // 歌单里的曲目数变了：下次打开弹层时重新拉列表。
        core.invalidate("library.playlists");
    }

    /// 从队列移除一首（RPC：共享内存命令环没有 remove）。
    pub fn remove_from_queue(&mut self, core: Option<&ModCore>, index: usize) {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            self.push(Feedback::error(Some(i18n::t("backendUnavailable"))));
            self.queue_failed = true;
            return;
        };
        self.issue(
            core,
            "playback.remove",
            json!({ "index": index }),
            CommandKind::QueueRemove,
        );
    }

    /// 调整队列顺序（RPC：共享内存命令环没有 move）。
    pub fn move_in_queue(&mut self, core: Option<&ModCore>, from: usize, to: usize) {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            self.push(Feedback::error(Some(i18n::t("backendUnavailable"))));
            self.queue_failed = true;
            return;
        };
        self.issue(
            core,
            "playback.move",
            json!({ "from": from, "to": to }),
            CommandKind::QueueMove,
        );
    }

    /// 切换输出设备（`None` 表示系统默认；设备 ID 放不进 64 B 命令，只能走 RPC）。
    pub fn set_device(&mut self, core: Option<&ModCore>, device_id: Option<String>, name: &str) {
        let Some(core) = core.filter(|core| core.has_rpc()) else {
            self.push(Feedback::error(Some(i18n::t("backendUnavailable"))));
            return;
        };
        let params = match device_id.as_deref() {
            Some(id) => json!({ "deviceId": id }),
            None => json!({}),
        };
        self.issue(
            core,
            "playback.setOutputDevice",
            params,
            CommandKind::SetDevice {
                name: name.to_owned(),
            },
        );
        self.device_current = device_id;
    }

    fn issue(&mut self, core: &ModCore, method: &str, params: Value, kind: CommandKind) -> String {
        self.next_command = self.next_command.wrapping_add(1);
        let key = format!("cmd:{}", self.next_command);
        core.request(&key, method, params, RequestOptions::command());
        self.commands.push(Command {
            key: key.clone(),
            kind,
        });
        key
    }

    fn settle(&mut self, core: &ModCore) {
        let mut finished = Vec::new();
        for (index, command) in self.commands.iter().enumerate() {
            if let Some(entry) = ready(core, &command.key) {
                finished.push((index, command.kind.clone(), entry));
            }
        }
        // 从后往前删，避免下标错位。命令结果只读一次，读完就作废，不占缓存。
        for (index, kind, entry) in finished.into_iter().rev() {
            let command = self.commands.remove(index);
            core.invalidate(&command.key);
            self.finish(core, kind, entry);
        }
    }

    fn finish(&mut self, core: &ModCore, kind: CommandKind, entry: Arc<Entry>) {
        let error = entry.error.as_deref();
        match kind {
            CommandKind::Favorite { track_id } => {
                if let Some(error) = error {
                    self.liked = None;
                    self.liked_track.clear();
                    core.invalidate(&liked_key(&track_id));
                    self.push(Feedback::error(Some(error)));
                } else {
                    self.liked = entry
                        .value
                        .as_ref()
                        .and_then(|value| value.get("liked"))
                        .and_then(Value::as_bool)
                        .or(self.liked);
                    let text = if self.liked.unwrap_or(false) {
                        i18n::t("addedToFavorites")
                    } else {
                        i18n::t("removedFromFavorites")
                    };
                    self.push(Feedback::success(text));
                }
            }
            CommandKind::AddToPlaylist { name } => match error {
                Some(error) => self.push(Feedback::error(Some(error))),
                None => self.push(Feedback::success(format!(
                    "{}：{name}",
                    i18n::t("addedToPlaylist")
                ))),
            },
            CommandKind::QueueRemove => match error {
                Some(error) => {
                    self.queue_failed = true;
                    self.push(Feedback::error(Some(error)));
                }
                None => {
                    self.queue_settled += 1;
                    self.push(Feedback::success(i18n::t("removedFromQueue")));
                }
            },
            CommandKind::QueueMove => match error {
                Some(error) => {
                    self.queue_failed = true;
                    self.push(Feedback::error(Some(error)));
                }
                None => {
                    self.queue_settled += 1;
                    self.push(Feedback::success(i18n::t("queueReordered")));
                }
            },
            CommandKind::SetDevice { name } => match error {
                Some(error) => {
                    core.invalidate("playback.outputDevices");
                    self.push(Feedback::error(Some(error)));
                }
                None => self.push(Feedback::success(format!(
                    "{}：{name}",
                    i18n::t("outputDeviceChanged")
                ))),
            },
        }
    }

    fn push(&mut self, feedback: Feedback) {
        self.feedback = Some(feedback);
    }
}

fn track_key(track_id: &str) -> String {
    format!("playback.state:{track_id}")
}

fn liked_key(track_id: &str) -> String {
    format!("library.favorites.has:{track_id}")
}

fn ready(core: &ModCore, key: &str) -> Option<Arc<Entry>> {
    match core.poll(key) {
        Poll::Ready(entry) => Some(entry),
        Poll::Pending | Poll::Idle => None,
    }
}

/// 独立验证程序（没有后端）用的占位歌单。
fn demo_playlists() -> Vec<PlaylistItem> {
    ["夜航", "铜色黎明", "旧城记事"]
        .iter()
        .enumerate()
        .map(|(index, name)| PlaylistItem {
            id: format!("demo:playlist:{index}"),
            name: (*name).to_owned(),
            track_count: 12 + index as u64 * 7,
        })
        .collect()
}

/// 独立验证程序（没有后端）用的占位输出设备。
fn demo_devices() -> Vec<DeviceItem> {
    [
        ("demo:0", "扬声器（Realtek Audio）", true),
        ("demo:1", "耳机（USB Audio）", false),
    ]
    .iter()
    .map(|(id, name, is_default)| DeviceItem {
        id: (*id).to_owned(),
        name: (*name).to_owned(),
        is_default: *is_default,
    })
    .collect()
}

fn parse_playlists(value: &Value) -> Vec<PlaylistItem> {
    value
        .get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(PlaylistItem {
                        id: item.get("id")?.as_str()?.to_owned(),
                        name: item
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        track_count: item.get("trackCount").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_devices(value: &Value) -> (Vec<DeviceItem>, Option<String>) {
    let devices = value
        .get("devices")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(DeviceItem {
                        id: item.get("id")?.as_str()?.to_owned(),
                        name: item
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        is_default: item
                            .get("isDefault")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let current = value
        .get("currentId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    (devices, current)
}

/// 队列视图：写操作先本地生效，命令结算后以后端快照为准。
#[derive(Debug, Default)]
pub struct QueueView {
    version: u32,
    items: Vec<QueueItemSnapshot>,
    index: usize,
    /// 在途的队列写命令数；大于 0 时不用快照覆盖本地顺序。
    pending: usize,
    /// 连续多少帧没有等到快照变化；超过阈值强制重新同步。
    stale_frames: u32,
}

impl QueueView {
    /// 每帧与快照对齐：没有在途命令且版本变了才重建行。
    pub fn sync(&mut self, data: &Data, force: bool) {
        if self.pending > 0 {
            return;
        }
        let changed = data.queue_version != self.version
            || self.items.len() != data.queue.len()
            || force
            || self.stale_frames > 240;
        if changed {
            self.version = data.queue_version;
            self.items = data.queue.clone();
            self.index = data.queue_index;
            self.stale_frames = 0;
        } else {
            self.index = data.queue_index;
            self.stale_frames = self.stale_frames.saturating_add(1);
        }
    }

    pub fn items(&self) -> &[QueueItemSnapshot] {
        &self.items
    }

    pub fn index(&self) -> usize {
        self.index
    }

    /// 乐观移除一行。
    pub fn remove(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        self.items.remove(index);
        if self.index > index {
            self.index -= 1;
        }
        self.pending += 1;
    }

    /// 乐观调整顺序。
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        if self.index == from {
            self.index = to;
        } else if from < self.index && self.index <= to {
            self.index -= 1;
        } else if to <= self.index && self.index < from {
            self.index += 1;
        }
        self.pending += 1;
    }

    /// 乐观清空（走共享内存快路径，不需要等命令）。
    pub fn clear(&mut self) {
        self.items.clear();
        self.index = 0;
    }

    /// 一条队列命令结算完毕。
    pub fn settle(&mut self) {
        self.pending = self.pending.saturating_sub(1);
    }

    /// 队列命令失败：丢掉本地顺序，下一帧以后端为准。
    pub fn invalidate(&mut self) {
        self.pending = 0;
        self.stale_frames = 1_000;
    }
}

/// 弹层种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Popover {
    Queue,
    AddToPlaylist,
    Quality,
    Device,
}

/// 一帧攒下的意图：画完一帧后统一派发，避免在绘制闭包里持有后端引用。
#[derive(Debug, Default)]
pub struct Intent {
    pub toggle: bool,
    pub next: bool,
    pub previous: bool,
    pub seek_ms: Option<u64>,
    pub volume: Option<f32>,
    pub mode: Option<PlayMode>,
    pub quality: Option<usize>,
    pub jump: Option<usize>,
    pub clear_queue: bool,
    pub like: bool,
    pub add_to_playlist: Option<(String, String)>,
    pub remove_from_queue: Option<usize>,
    pub move_in_queue: Option<(usize, usize)>,
    pub set_device: Option<(Option<String>, String)>,
    /// 用户点了某个弹层按钮；同一弹层再点一次表示关闭。
    pub popover_toggle: Option<Popover>,
}

impl Intent {
    /// 派发：快路径走共享内存命令环，慢路径走 RPC 队列。
    pub fn apply(self, core: Option<&ModCore>, rpc: &mut RpcView, queue: &mut QueueView) {
        if self.like {
            rpc.toggle_like(core);
        }
        if let Some((id, name)) = self.add_to_playlist.as_ref() {
            rpc.add_to_playlist(core, id, name);
        }
        if let Some(index) = self.remove_from_queue {
            queue.remove(index);
            rpc.remove_from_queue(core, index);
        }
        if let Some((from, to)) = self.move_in_queue {
            queue.move_item(from, to);
            rpc.move_in_queue(core, from, to);
        }
        if let Some((device_id, name)) = self.set_device.as_ref() {
            rpc.set_device(core, device_id.clone(), name);
        }
        let Some(core) = core else {
            return;
        };
        if self.toggle {
            core.toggle();
        }
        if self.next {
            core.next();
        }
        if self.previous {
            core.previous();
        }
        if let Some(position) = self.seek_ms {
            core.seek(position);
        }
        if let Some(volume) = self.volume {
            core.set_volume(volume);
        }
        if let Some(mode) = self.mode {
            core.set_mode(Some(mode.repeat), Some(mode.shuffle));
        }
        if let Some(index) = self.quality {
            if let Some(key) = QUALITY_KEYS.get(index) {
                core.set_quality(key);
            }
        }
        if let Some(index) = self.jump {
            core.jump(index);
        }
        if self.clear_queue {
            queue.clear();
            core.clear_queue();
        }
    }
}

/// 把毫秒格式化成 `m:ss`。
pub fn format_time(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// 把 RPC 反馈转成 Toast。
pub fn feedback_toast(feedback: Feedback, now: f32) -> Toast {
    Toast::new(feedback.text, feedback.kind, now)
}
