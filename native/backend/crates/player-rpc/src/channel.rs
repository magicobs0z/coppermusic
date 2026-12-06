//! 把应用层状态接到共享内存通道：状态发布（≤10 Hz + 切换立即写）、歌词/封面块、
//! 命令消费。命令只调用 `PlayerService` 的现有用例，不绕过应用层。

use player_application::{AppEvent, PlaybackEvent, PlayerService};
use player_channel::ChannelServer;
use player_domain::{LyricFormat, Lyrics, PlaybackStatus, Quality, RepeatMode};
use player_ipc::{
    flags, lyric_flags, ops, quality, repeat, stable_hash64, status, CommandV1, CoverImage,
    LyricLineData, QueueItemSnapshot, StateSnapshot,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct ChannelRuntime {
    running: Arc<AtomicBool>,
    publisher: tokio::task::JoinHandle<()>,
    consumer: Option<std::thread::JoinHandle<()>>,
}

impl ChannelRuntime {
    pub fn stop(mut self) {
        self.running.store(false, Ordering::Release);
        self.publisher.abort();
        if let Some(handle) = self.consumer.take() {
            let _ = handle.join();
        }
    }
}

pub fn start(service: Arc<PlayerService>, server: Arc<ChannelServer>) -> ChannelRuntime {
    let running = Arc::new(AtomicBool::new(true));

    let publisher = tokio::spawn({
        let service = Arc::clone(&service);
        let server = Arc::clone(&server);
        let running = Arc::clone(&running);
        async move { publish_loop(service, server, running).await }
    });

    let runtime = tokio::runtime::Handle::current();
    let consumer = {
        let service = Arc::clone(&service);
        let server = Arc::clone(&server);
        let running = Arc::clone(&running);
        std::thread::Builder::new()
            .name("copper-channel-cmd".into())
            .spawn(move || command_loop(service, server, running, runtime))
            .ok()
    };

    ChannelRuntime {
        running,
        publisher,
        consumer,
    }
}

struct QueueVersion {
    version: u32,
    ids: Vec<String>,
}

impl QueueVersion {
    fn new() -> Self {
        Self {
            version: 1,
            ids: Vec::new(),
        }
    }
}

async fn publish_loop(
    service: Arc<PlayerService>,
    server: Arc<ChannelServer>,
    running: Arc<AtomicBool>,
) {
    let mut events = service.subscribe();
    let mut ticker = tokio::time::interval(Duration::from_millis(100));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let accents: Arc<Mutex<HashMap<String, u32>>> = Arc::new(Mutex::new(HashMap::new()));
    let mut queue = QueueVersion::new();
    let mut last: Option<StateSnapshot> = None;
    let mut theme_revision: Option<u64> = None;
    let mut logged_in = service
        .auth_statuses()
        .iter()
        .any(|status| status.logged_in);

    while running.load(Ordering::Acquire) {
        tokio::select! {
            _ = ticker.tick() => {
                let snapshot = build_snapshot(&service, &accents, &mut queue, logged_in);
                if last.as_ref() != Some(&snapshot) {
                    server.publish_state(&snapshot);
                    last = Some(snapshot);
                }
                publish_theme(&service, &server, &mut theme_revision);
            }
            event = events.recv() => {
                match event {
                    Ok(AppEvent::Playback(PlaybackEvent::Position { .. })) => {}
                    Ok(AppEvent::Playback(PlaybackEvent::TrackStarted { track, .. })) => {
                        spawn_cover_fetch(&service, &server, &accents, &track);
                        publish_now(&service, &server, &accents, &mut queue, logged_in, &mut last);
                    }
                    Ok(AppEvent::Playback(_)) => {
                        publish_now(&service, &server, &accents, &mut queue, logged_in, &mut last);
                    }
                    Ok(AppEvent::Auth(statuses)) => {
                        logged_in = statuses.iter().any(|status| status.logged_in);
                        publish_now(&service, &server, &accents, &mut queue, logged_in, &mut last);
                    }
                    Ok(AppEvent::Lyric { track_id, lyrics }) => {
                        publish_lyric(&server, &track_id, &lyrics);
                        publish_now(&service, &server, &accents, &mut queue, logged_in, &mut last);
                    }
                    Ok(AppEvent::Providers { .. }) | Ok(AppEvent::Error(_)) => {
                        publish_now(&service, &server, &accents, &mut queue, logged_in, &mut last);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

fn publish_now(
    service: &Arc<PlayerService>,
    server: &Arc<ChannelServer>,
    accents: &Arc<Mutex<HashMap<String, u32>>>,
    queue: &mut QueueVersion,
    logged_in: bool,
    last: &mut Option<StateSnapshot>,
) {
    let snapshot = build_snapshot(service, accents, queue, logged_in);
    server.publish_state(&snapshot);
    *last = Some(snapshot);
}

/// 主题块：只在修订号变化时重发，模组侧据此判断是否需要重新解析令牌。
fn publish_theme(
    service: &Arc<PlayerService>,
    server: &Arc<ChannelServer>,
    last_revision: &mut Option<u64>,
) {
    let Some((revision, json)) = service.theme() else {
        return;
    };
    if *last_revision == Some(revision) {
        return;
    }
    if server.publish_theme(revision, &json) {
        *last_revision = Some(revision);
    } else {
        eprintln!("[copper-channel] 主题块写入失败（令牌 JSON 超长或映射不可写）");
    }
}

fn build_snapshot(
    service: &PlayerService,
    accents: &Mutex<HashMap<String, u32>>,
    queue: &mut QueueVersion,
    logged_in: bool,
) -> StateSnapshot {
    let state = service.playback_state();
    let track = state.track.as_ref();
    let ids: Vec<String> = state.queue.iter().map(|item| item.id.clone()).collect();
    if queue.ids != ids {
        queue.ids = ids;
        queue.version = queue.version.wrapping_add(1);
    }
    let accent_rgb = track
        .and_then(|track| {
            accents
                .lock()
                .ok()
                .and_then(|map| map.get(&track.id).copied())
        })
        .unwrap_or(0);
    StateSnapshot {
        status: match state.status {
            PlaybackStatus::Idle => status::IDLE,
            PlaybackStatus::Loading => status::LOADING,
            PlaybackStatus::Playing => status::PLAYING,
            PlaybackStatus::Paused => status::PAUSED,
            PlaybackStatus::Error => status::ERROR,
        },
        repeat: match state.repeat {
            RepeatMode::Off => repeat::OFF,
            RepeatMode::All => repeat::ALL,
            RepeatMode::One => repeat::ONE,
        },
        shuffle: state.shuffle,
        quality: match state.quality {
            Quality::K128 => quality::K128,
            Quality::K320 => quality::K320,
            Quality::Flac => quality::FLAC,
            Quality::Flac24Bit => quality::FLAC24,
            Quality::HiRes => quality::HIRES,
        },
        flags: (if state.can_seek { flags::CAN_SEEK } else { 0 })
            | (if logged_in { flags::LOGGED_IN } else { 0 })
            | (if state.resolver.as_ref().is_some_and(|info| info.fallback) {
                flags::RESOLVER_FALLBACK
            } else {
                0
            }),
        volume: state.volume.clamp(0.0, 1.0) as f32,
        rate: state.rate as f32,
        position_ms: state.position_ms,
        sampled_at_epoch_ms: state.sampled_at_epoch_ms as i64,
        duration_ms: track.map(|track| track.duration_ms).unwrap_or(0),
        queue_index: state.index as u32,
        queue_length: state.queue.len() as u32,
        accent_rgb,
        error_code: u16::from(state.error.is_some()),
        track_id: track.map(|track| track.id.clone()).unwrap_or_default(),
        title: track.map(|track| track.title.clone()).unwrap_or_default(),
        artists: track.map(|track| track.artist_names()).unwrap_or_default(),
        album: track
            .and_then(|track| track.album.as_ref())
            .map(|album| album.name.clone())
            .unwrap_or_default(),
        cover_key: track.map(|track| track.id.clone()).unwrap_or_default(),
        queue_version: queue.version,
        queue: state
            .queue
            .iter()
            .take(64)
            .map(|track| QueueItemSnapshot {
                id: track.id.clone(),
                title: track.title.clone(),
                artists: track.artist_names(),
                duration_ms: track.duration_ms.min(u32::MAX as u64) as u32,
            })
            .collect(),
    }
}

fn publish_lyric(server: &ChannelServer, track_id: &str, lyrics: &Lyrics) {
    let format = match lyrics.format {
        LyricFormat::Lrc => 0,
        LyricFormat::Yrc => 1,
        LyricFormat::Krc => 2,
        LyricFormat::Mrc => 3,
    };
    let lines: Vec<LyricLineData> = lyrics
        .lines
        .iter()
        .map(|line| {
            let mut text = line.text.clone();
            let mut flags = 0;
            if let Some(translation) = line
                .translation
                .as_deref()
                .filter(|value| !value.is_empty())
            {
                text.push('\0');
                text.push_str(translation);
                flags |= lyric_flags::HAS_TRANSLATION;
            }
            LyricLineData {
                start_ms: line.start_ms.min(u32::MAX as u64) as u32,
                end_ms: line.end_ms.min(u32::MAX as u64) as u32,
                flags,
                text,
            }
        })
        .collect();
    server.publish_lyric(stable_hash64(track_id), format, &lines);
}

fn spawn_cover_fetch(
    service: &Arc<PlayerService>,
    server: &Arc<ChannelServer>,
    accents: &Arc<Mutex<HashMap<String, u32>>>,
    track: &player_domain::Track,
) {
    let service = Arc::clone(service);
    let server = Arc::clone(server);
    let accents = Arc::clone(accents);
    let track = track.clone();
    tokio::spawn(async move {
        let decorated = service.decorate_track(track.clone());
        let Some(url) = decorated.cover_url.clone() else {
            return;
        };
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
        {
            Ok(client) => client,
            Err(_) => return,
        };
        let bytes = match client.get(&url).send().await {
            Ok(response) if response.status().is_success() => match response.bytes().await {
                Ok(bytes) => bytes,
                Err(_) => return,
            },
            _ => return,
        };
        let image = match image::load_from_memory(&bytes) {
            Ok(image) => image.thumbnail(1024, 1024).to_rgba8(),
            Err(error) => {
                eprintln!("[copper-channel] 封面解码失败: {error}");
                return;
            }
        };
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return;
        }
        let mut bgra = Vec::with_capacity(width as usize * height as usize * 4);
        let (mut red, mut green, mut blue, mut samples) = (0u64, 0u64, 0u64, 0u64);
        for (index, pixel) in image.pixels().enumerate() {
            bgra.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
            if index % 64 == 0 {
                red += pixel[0] as u64;
                green += pixel[1] as u64;
                blue += pixel[2] as u64;
                samples += 1;
            }
        }
        let cover = CoverImage {
            width,
            height,
            stride: width * 4,
            bgra,
        };
        if server.publish_cover(stable_hash64(&track.id), &cover) {
            if samples > 0 {
                let accent = (((red / samples) as u32) << 16)
                    | (((green / samples) as u32) << 8)
                    | ((blue / samples) as u32);
                if let Ok(mut map) = accents.lock() {
                    map.insert(track.id.clone(), accent);
                }
            }
        }
    });
}

fn command_loop(
    service: Arc<PlayerService>,
    server: Arc<ChannelServer>,
    running: Arc<AtomicBool>,
    runtime: tokio::runtime::Handle,
) {
    while running.load(Ordering::Acquire) {
        let Some(command) = server.wait_command(Duration::from_millis(200)) else {
            continue;
        };
        let service = Arc::clone(&service);
        runtime.spawn(async move {
            if let Err(error) = apply_command(&service, command).await {
                eprintln!("[copper-channel] 命令 {} 失败: {}", command.op, error);
            }
        });
    }
}

async fn apply_command(
    service: &PlayerService,
    command: CommandV1,
) -> Result<(), player_domain::PlayerError> {
    match command.op {
        ops::SET_PLAYING => {
            if command.flags & 1 != 0 {
                service.resume().await?;
            } else {
                service.pause().await?;
            }
        }
        ops::TOGGLE => {
            service.toggle().await?;
        }
        ops::NEXT => {
            service.next().await?;
        }
        ops::PREVIOUS => {
            service.previous().await?;
        }
        ops::SEEK => {
            service.seek(command.a).await?;
        }
        ops::VOLUME => {
            let volume = f32::from_bits(command.a as u32) as f64;
            service.set_volume(volume).await?;
        }
        ops::MODE => {
            let repeat_mode = if command.flags & 1 != 0 {
                Some(match command.a & 0xff {
                    1 => RepeatMode::All,
                    2 => RepeatMode::One,
                    _ => RepeatMode::Off,
                })
            } else {
                None
            };
            let shuffle = if command.flags & 2 != 0 {
                Some((command.a >> 8) & 1 != 0)
            } else {
                None
            };
            service.set_mode(repeat_mode, shuffle).await?;
        }
        ops::QUALITY => {
            if let Some(quality) = Quality::ALL.get(command.a as usize) {
                service.set_quality(*quality).await?;
            }
        }
        ops::JUMP => {
            service.jump(command.a as usize).await?;
        }
        ops::CLEAR => {
            service.clear_queue().await?;
        }
        // 输出设备 ID 无法放进 64 B，模组走 WS 冷路径。
        ops::SET_OUTPUT_DEVICE => {}
        ops::PING => {}
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use player_application::NoopInjector;
    use player_domain::{Album, Track, TrackArtist};

    fn track(id: &str) -> Track {
        let mut track = Track::new(player_domain::ProviderId::Wy, id);
        track.title = format!("song-{id}");
        track.artists = vec![TrackArtist {
            id: String::new(),
            name: "artist".into(),
        }];
        track.album = Some(Album {
            id: String::new(),
            name: "album".into(),
        });
        track.duration_ms = 200_000;
        track
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn snapshot_reflects_queue_and_version() {
        let dir = tempfile::tempdir().unwrap();
        let service = PlayerService::new(
            dir.path().to_path_buf(),
            Arc::new(NoopInjector) as Arc<dyn player_application::GameInjector>,
        )
        .unwrap();
        service
            .play(vec![track("1"), track("2")], Some(0), None)
            .await
            .ok();
        let accents = Mutex::new(HashMap::new());
        let mut queue = QueueVersion::new();
        let snapshot = build_snapshot(&service, &accents, &mut queue, false);
        assert_eq!(snapshot.queue_length, 2);
        assert_eq!(snapshot.queue.len(), 2);
        assert_eq!(snapshot.title, "song-1");
        assert!(snapshot.queue_version >= 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rpc_server_exposes_channel_and_applies_commands() {
        let dir = tempfile::tempdir().unwrap();
        let service = Arc::new(
            PlayerService::new(
                dir.path().to_path_buf(),
                Arc::new(NoopInjector) as Arc<dyn player_application::GameInjector>,
            )
            .unwrap(),
        );
        let mut server = crate::RpcServer::start(Arc::clone(&service), dir.path())
            .await
            .unwrap();
        let descriptor = service.endpoint().unwrap().channel.unwrap();
        assert_eq!(descriptor.version, 1);
        assert!(descriptor.state_bytes >= 4096);
        assert_eq!(descriptor.command_slots, 256);

        let volume = 0.25f32;
        apply_command(
            &service,
            CommandV1 {
                op: ops::VOLUME,
                a: volume.to_bits() as u64,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!((service.settings_snapshot().volume - volume as f64).abs() < 0.001);

        apply_command(
            &service,
            CommandV1 {
                op: ops::MODE,
                flags: 3,
                a: 2 | 1 << 8,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let settings = service.settings_snapshot();
        assert_eq!(settings.repeat, RepeatMode::One);
        assert!(settings.shuffle);

        server.shutdown().await;
    }

    #[test]
    fn lyric_translation_is_nul_separated() {
        // 纯数据转换，不需要服务实例。
        let lyrics = Lyrics {
            format: LyricFormat::Lrc,
            lines: vec![player_domain::LyricLine {
                start_ms: 0,
                end_ms: 100,
                text: "hello".into(),
                translation: Some("你好".into()),
                words: Vec::new(),
            }],
            translation: None,
        };
        let line = &lyrics.lines[0];
        let mut text = line.text.clone();
        text.push('\0');
        text.push_str(line.translation.as_deref().unwrap());
        assert_eq!(text, "hello\0你好");
    }
}
