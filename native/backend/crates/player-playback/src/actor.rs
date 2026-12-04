use crate::clock::Clock;
use crate::events::PlaybackEvent;
use crate::mode;
use crate::queue::Queue;
use crate::resolve::TrackResolver;
use player_audio::{AudioEngine, AudioSource};
use player_cache::Cache;
use player_domain::{
    ErrorCode, OutputDeviceList, PlaybackState, PlaybackStatus, PlayerError, PlayerResult, Quality,
    RepeatMode, ResolverInfo, Track,
};
use player_source::Resolution;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

#[derive(Debug, Clone)]
pub struct PlaybackConfig {
    pub volume: f64,
    pub quality: Quality,
    pub repeat: RepeatMode,
    pub shuffle: bool,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            volume: 1.0,
            quality: Quality::K320,
            repeat: RepeatMode::Off,
            shuffle: false,
        }
    }
}

enum Command {
    Play {
        tracks: Vec<Track>,
        start_index: usize,
        quality: Option<Quality>,
    },
    PlayNow(Track),
    Pause,
    Resume,
    Toggle,
    Next,
    Previous,
    Seek(u64),
    SetVolume(f64),
    SetMode {
        repeat: Option<RepeatMode>,
        shuffle: Option<bool>,
    },
    SetQuality(Quality),
    Enqueue {
        tracks: Vec<Track>,
        position: Option<usize>,
    },
    Remove(usize),
    Move {
        from: usize,
        to: usize,
    },
    Jump(usize),
    Clear,
    Devices(oneshot::Sender<PlayerResult<OutputDeviceList>>),
    SetDevice(Option<String>, oneshot::Sender<PlayerResult<()>>),
    State(oneshot::Sender<PlaybackState>),
}

enum Message {
    Command(Command),
    Opened {
        generation: u64,
        resolution: Resolution,
        duration_ms: Option<u64>,
    },
    Failed {
        generation: u64,
        error: PlayerError,
    },
}

pub struct PlaybackHandle {
    tx: mpsc::Sender<Message>,
    state: watch::Receiver<PlaybackState>,
    events: broadcast::Sender<PlaybackEvent>,
}

impl PlaybackHandle {
    pub fn state(&self) -> PlaybackState {
        self.state.borrow().clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PlaybackEvent> {
        self.events.subscribe()
    }

    async fn apply(&self, command: Command) -> PlayerResult<PlaybackState> {
        self.tx
            .send(Message::Command(command))
            .await
            .map_err(|_| shutting_down())?;
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(Message::Command(Command::State(tx)))
            .await
            .map_err(|_| shutting_down())?;
        rx.await.map_err(|_| shutting_down())
    }

    pub async fn play(
        &self,
        tracks: Vec<Track>,
        start_index: usize,
        quality: Option<Quality>,
    ) -> PlayerResult<PlaybackState> {
        self.apply(Command::Play {
            tracks,
            start_index,
            quality,
        })
        .await
    }

    pub async fn play_now(&self, track: Track) -> PlayerResult<PlaybackState> {
        self.apply(Command::PlayNow(track)).await
    }

    pub async fn pause(&self) -> PlayerResult<PlaybackState> {
        self.apply(Command::Pause).await
    }

    pub async fn resume(&self) -> PlayerResult<PlaybackState> {
        self.apply(Command::Resume).await
    }

    pub async fn toggle(&self) -> PlayerResult<PlaybackState> {
        self.apply(Command::Toggle).await
    }

    pub async fn next(&self) -> PlayerResult<PlaybackState> {
        self.apply(Command::Next).await
    }

    pub async fn previous(&self) -> PlayerResult<PlaybackState> {
        self.apply(Command::Previous).await
    }

    pub async fn seek(&self, position_ms: u64) -> PlayerResult<PlaybackState> {
        self.apply(Command::Seek(position_ms)).await
    }

    pub async fn set_volume(&self, volume: f64) -> PlayerResult<PlaybackState> {
        self.apply(Command::SetVolume(volume)).await
    }

    pub async fn set_mode(
        &self,
        repeat: Option<RepeatMode>,
        shuffle: Option<bool>,
    ) -> PlayerResult<PlaybackState> {
        self.apply(Command::SetMode { repeat, shuffle }).await
    }

    pub async fn set_quality(&self, quality: Quality) -> PlayerResult<PlaybackState> {
        self.apply(Command::SetQuality(quality)).await
    }

    pub async fn enqueue(
        &self,
        tracks: Vec<Track>,
        position: Option<usize>,
    ) -> PlayerResult<PlaybackState> {
        self.apply(Command::Enqueue { tracks, position }).await
    }

    pub async fn remove(&self, index: usize) -> PlayerResult<PlaybackState> {
        self.apply(Command::Remove(index)).await
    }

    pub async fn move_track(&self, from: usize, to: usize) -> PlayerResult<PlaybackState> {
        self.apply(Command::Move { from, to }).await
    }

    pub async fn jump(&self, index: usize) -> PlayerResult<PlaybackState> {
        self.apply(Command::Jump(index)).await
    }

    pub async fn clear(&self) -> PlayerResult<PlaybackState> {
        self.apply(Command::Clear).await
    }

    pub async fn devices(&self) -> PlayerResult<OutputDeviceList> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(Message::Command(Command::Devices(tx)))
            .await
            .map_err(|_| shutting_down())?;
        rx.await.map_err(|_| shutting_down())?
    }

    pub async fn set_device(&self, device_id: Option<String>) -> PlayerResult<()> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(Message::Command(Command::SetDevice(device_id, tx)))
            .await
            .map_err(|_| shutting_down())?;
        rx.await.map_err(|_| shutting_down())?
    }
}

pub fn spawn(
    config: PlaybackConfig,
    resolver: Arc<dyn TrackResolver>,
    engine: Arc<dyn AudioEngine>,
    cache: Option<Arc<Cache>>,
) -> PlaybackHandle {
    let (tx, rx) = mpsc::channel(64);
    let mut state = PlaybackState::idle(format!("session-{}", uuid::Uuid::new_v4()));
    state.volume = config.volume.clamp(0.0, 1.0);
    state.quality = config.quality;
    state.repeat = config.repeat;
    state.shuffle = config.shuffle;
    let (state_tx, state_rx) = watch::channel(state.clone());
    let (events_tx, _) = broadcast::channel(128);
    let actor = Actor {
        queue: Queue {
            tracks: Vec::new(),
            index: 0,
            quality: Some(config.quality),
        },
        state,
        clock: Clock::new(),
        engine,
        resolver,
        cache,
        generation: 0,
        resolve_task: None,
        events: events_tx.clone(),
        state_tx,
        tx: tx.clone(),
    };
    tokio::spawn(actor.run(rx));
    PlaybackHandle {
        tx,
        state: state_rx,
        events: events_tx,
    }
}

struct Actor {
    queue: Queue,
    state: PlaybackState,
    clock: Clock,
    engine: Arc<dyn AudioEngine>,
    resolver: Arc<dyn TrackResolver>,
    cache: Option<Arc<Cache>>,
    generation: u64,
    resolve_task: Option<tokio::task::JoinHandle<()>>,
    events: broadcast::Sender<PlaybackEvent>,
    state_tx: watch::Sender<PlaybackState>,
    tx: mpsc::Sender<Message>,
}

impl Actor {
    async fn run(mut self, mut rx: mpsc::Receiver<Message>) {
        let mut ticker = tokio::time::interval(Duration::from_millis(500));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                message = rx.recv() => {
                    match message {
                        Some(Message::Command(command)) => {
                            if !self.handle(command).await {
                                break;
                            }
                        }
                        Some(Message::Opened { generation, resolution, duration_ms }) => {
                            self.opened(generation, resolution, duration_ms);
                        }
                        Some(Message::Failed { generation, error }) => {
                            self.failed(generation, error);
                        }
                        None => break,
                    }
                }
                _ = ticker.tick() => self.tick().await,
            }
        }
    }

    async fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Play {
                tracks,
                start_index,
                quality,
            } => {
                if tracks.is_empty() {
                    self.state.error =
                        Some(PlayerError::new(ErrorCode::InvalidParam, "播放列表为空"));
                    self.publish();
                    return true;
                }
                if let Some(quality) = quality {
                    self.queue.quality = Some(quality);
                    self.state.quality = quality;
                }
                self.queue.set_tracks(tracks, start_index);
                self.state.session_id = format!("session-{}", uuid::Uuid::new_v4());
                self.state.index = self.queue.index;
                self.state.queue = self.queue.tracks.clone();
                self.state.track = self.queue.current().cloned();
                self.state.position_ms = 0;
                self.state.resolved_quality = None;
                self.state.resolver = None;
                self.state.error = None;
                self.start_resolve();
            }
            Command::PlayNow(track) => {
                if self.queue.tracks.is_empty() {
                    self.queue.set_tracks(vec![track], 0);
                } else {
                    let position = self.queue.index + 1;
                    self.queue.enqueue(vec![track], Some(position));
                    self.queue.index = position;
                }
                self.state.index = self.queue.index;
                self.state.queue = self.queue.tracks.clone();
                self.state.track = self.queue.current().cloned();
                self.state.position_ms = 0;
                self.state.error = None;
                self.start_resolve();
            }
            Command::Pause => self.pause().await,
            Command::Resume => self.resume().await,
            Command::Toggle => {
                if self.state.status == PlaybackStatus::Playing {
                    self.pause().await;
                } else {
                    self.resume().await;
                }
            }
            Command::Next => {
                self.advance(true).await;
            }
            Command::Previous => {
                if self.current_position() > 3_000 {
                    self.seek(0).await;
                } else if let Some(index) = mode::previous_index(
                    self.queue.tracks.len(),
                    self.queue.index,
                    self.state.repeat,
                ) {
                    self.jump_to(index);
                }
            }
            Command::Seek(position) => {
                self.seek(position).await;
            }
            Command::SetVolume(volume) => {
                self.state.volume = volume.clamp(0.0, 1.0);
                let _ = self.engine.set_volume(self.state.volume).await;
                self.publish();
            }
            Command::SetMode { repeat, shuffle } => {
                if let Some(repeat) = repeat {
                    self.state.repeat = repeat;
                }
                if let Some(shuffle) = shuffle {
                    self.state.shuffle = shuffle;
                }
                self.publish();
            }
            Command::SetQuality(quality) => {
                self.state.quality = quality;
                self.queue.quality = Some(quality);
                if self.queue.current().is_some() && self.state.status != PlaybackStatus::Idle {
                    self.start_resolve();
                } else {
                    self.publish();
                }
            }
            Command::Enqueue { tracks, position } => {
                let was_empty = self.queue.tracks.is_empty();
                self.queue.enqueue(tracks, position);
                if was_empty {
                    self.queue.index = 0;
                    self.state.index = 0;
                    self.state.track = self.queue.current().cloned();
                }
                self.state.queue = self.queue.tracks.clone();
                self.publish();
            }
            Command::Remove(index) => {
                let was_current = index == self.queue.index;
                if self.queue.remove(index).is_none() {
                    self.state.error =
                        Some(PlayerError::new(ErrorCode::InvalidParam, "队列下标越界"));
                    self.publish();
                    return true;
                }
                if self.queue.tracks.is_empty() {
                    let _ = self.engine.stop().await;
                    self.queue.clear();
                    self.reset_idle();
                    self.publish();
                } else {
                    self.state.index = self.queue.index;
                    self.state.queue = self.queue.tracks.clone();
                    if was_current {
                        self.state.track = self.queue.current().cloned();
                        self.state.position_ms = 0;
                        self.start_resolve();
                    } else {
                        self.publish();
                    }
                }
            }
            Command::Move { from, to } => {
                if self.queue.move_track(from, to) {
                    self.state.index = self.queue.index;
                    self.state.queue = self.queue.tracks.clone();
                } else {
                    self.state.error =
                        Some(PlayerError::new(ErrorCode::InvalidParam, "队列下标越界"));
                }
                self.publish();
            }
            Command::Jump(index) => {
                if index >= self.queue.tracks.len() {
                    self.state.error =
                        Some(PlayerError::new(ErrorCode::InvalidParam, "队列下标越界"));
                    self.publish();
                } else {
                    self.jump_to(index);
                }
            }
            Command::Clear => {
                if let Some(task) = self.resolve_task.take() {
                    task.abort();
                }
                let _ = self.engine.stop().await;
                self.queue.clear();
                self.reset_idle();
                self.publish();
            }
            Command::Devices(reply) => {
                let devices = self.engine.devices().await;
                let current = self.engine.current_device().await;
                let _ = reply.send(devices.map(|devices| OutputDeviceList {
                    devices,
                    current_id: current,
                }));
            }
            Command::SetDevice(device, reply) => {
                let result = self.engine.set_device(device.as_deref()).await;
                let _ = reply.send(result);
            }
            Command::State(reply) => {
                self.sync_clock();
                let _ = reply.send(self.state.clone());
            }
        }
        true
    }

    fn start_resolve(&mut self) {
        if let Some(task) = self.resolve_task.take() {
            task.abort();
        }
        let Some(track) = self.queue.current().cloned() else {
            return;
        };
        self.generation += 1;
        let generation = self.generation;
        self.state.status = PlaybackStatus::Loading;
        self.state.error = None;
        self.state.track = Some(track.clone());
        self.state.index = self.queue.index;
        self.state.queue = self.queue.tracks.clone();
        self.state.position_ms = 0;
        self.state.rate = 0.0;
        self.state.resolved_quality = None;
        self.state.resolver = None;
        self.publish();

        let resolver = Arc::clone(&self.resolver);
        let engine = Arc::clone(&self.engine);
        let cache = self.cache.clone();
        let quality = self.queue.quality.unwrap_or(self.state.quality);
        let volume = self.state.volume;
        let tx = self.tx.clone();
        self.resolve_task = Some(tokio::spawn(async move {
            let result = async {
                let resolution = resolver.resolve(&track, quality).await?;
                let source = build_source(cache.as_deref(), &track, quality, &resolution);
                engine.open(source, volume).await?;
                engine.play().await?;
                Ok::<_, PlayerError>(resolution)
            }
            .await;
            let message = match result {
                Ok(resolution) => Message::Opened {
                    generation,
                    resolution,
                    duration_ms: engine.duration_ms(),
                },
                Err(error) => Message::Failed { generation, error },
            };
            let _ = tx.send(message).await;
        }));
    }

    fn opened(&mut self, generation: u64, resolution: Resolution, duration_ms: Option<u64>) {
        if generation != self.generation {
            return;
        }
        self.state.status = PlaybackStatus::Playing;
        self.state.resolved_quality = Some(resolution.url.quality);
        self.state.resolver = Some(ResolverInfo {
            provider: resolution.provider,
            fallback: resolution.fallback,
        });
        self.state.position_ms = 0;
        self.state.rate = 1.0;
        self.state.sampled_at_epoch_ms = player_domain::now_epoch_ms();
        self.state.can_seek = true;
        self.state.error = None;
        if let Some(duration) = duration_ms {
            if let Some(track) = self.state.track.as_mut() {
                if track.duration_ms == 0 {
                    track.duration_ms = duration;
                }
            }
        }
        self.clock.set(0, 1.0);
        if let Some(track) = self.state.track.clone() {
            let _ = self.events.send(PlaybackEvent::TrackStarted {
                track: Box::new(track),
                provider: resolution.provider,
                fallback: resolution.fallback,
            });
        }
        self.publish();
    }

    fn failed(&mut self, generation: u64, error: PlayerError) {
        if generation != self.generation {
            return;
        }
        self.state.status = PlaybackStatus::Error;
        self.state.rate = 0.0;
        self.state.error = Some(error.clone());
        self.state.sampled_at_epoch_ms = player_domain::now_epoch_ms();
        let _ = self.events.send(PlaybackEvent::Error(error));
        self.publish();
    }

    async fn advance(&mut self, manual: bool) {
        let len = self.queue.tracks.len();
        let repeat = if manual && self.state.repeat == RepeatMode::One {
            RepeatMode::Off
        } else {
            self.state.repeat
        };
        if let Some(index) = mode::next_index(len, self.queue.index, repeat, self.state.shuffle) {
            self.jump_to(index);
        } else if !manual && self.state.repeat == RepeatMode::One {
            if let Some(track) = self.queue.current().cloned() {
                let _ = self.engine.seek(0).await;
                self.state.track = Some(track);
                self.state.position_ms = 0;
                self.state.status = PlaybackStatus::Playing;
                self.clock.set(0, 1.0);
                self.publish();
            }
        } else {
            let duration = self
                .engine
                .duration_ms()
                .or_else(|| self.state.track.as_ref().map(|track| track.duration_ms));
            if let Some(duration) = duration {
                self.state.position_ms = duration;
            }
            if self.state.status == PlaybackStatus::Playing {
                let _ = self.engine.pause().await;
                self.state.status = PlaybackStatus::Paused;
            }
            self.state.rate = 0.0;
            self.clock.pause(self.state.position_ms);
            self.publish();
        }
    }

    fn jump_to(&mut self, index: usize) {
        if index >= self.queue.tracks.len() {
            return;
        }
        self.queue.index = index;
        self.start_resolve();
    }

    async fn seek(&mut self, position: u64) {
        let duration = self
            .engine
            .duration_ms()
            .or_else(|| self.state.track.as_ref().map(|track| track.duration_ms));
        let position = duration
            .filter(|duration| *duration > 0)
            .map(|duration| position.min(duration))
            .unwrap_or(position);
        if self.engine.seek(position).await.is_ok() {
            self.state.position_ms = position;
            self.state.sampled_at_epoch_ms = player_domain::now_epoch_ms();
            self.state.rate = if self.state.status == PlaybackStatus::Playing {
                1.0
            } else {
                0.0
            };
            self.clock.set(position, self.state.rate);
            self.publish();
        }
    }

    fn current_position(&mut self) -> u64 {
        if self.state.status == PlaybackStatus::Playing {
            let engine_position = self.engine.position_ms();
            if engine_position > 0 {
                self.clock.set(engine_position, 1.0);
                return engine_position;
            }
            return self.clock.position_ms();
        }
        self.state.position_ms
    }

    async fn tick(&mut self) {
        if self.state.status == PlaybackStatus::Playing {
            let position = self.current_position();
            self.state.position_ms = position;
            self.state.rate = 1.0;
            self.state.sampled_at_epoch_ms = player_domain::now_epoch_ms();
            let _ = self.events.send(PlaybackEvent::Position {
                position_ms: position,
                sampled_at_epoch_ms: self.state.sampled_at_epoch_ms,
                rate: 1.0,
            });
            let duration = self
                .engine
                .duration_ms()
                .or_else(|| self.state.track.as_ref().map(|track| track.duration_ms));
            let ended = self.engine.finished()
                || duration.is_some_and(|duration| duration > 0 && position >= duration);
            if ended {
                self.advance(false).await;
            }
        }
    }

    async fn pause(&mut self) {
        if self.state.status == PlaybackStatus::Playing {
            let position = self.current_position();
            let _ = self.engine.pause().await;
            self.state.position_ms = position;
            self.state.rate = 0.0;
            self.state.sampled_at_epoch_ms = player_domain::now_epoch_ms();
            self.state.status = PlaybackStatus::Paused;
            self.clock.pause(position);
            self.publish();
        }
    }

    async fn resume(&mut self) {
        if self.state.status == PlaybackStatus::Paused {
            if self.engine.play().await.is_ok() {
                self.state.status = PlaybackStatus::Playing;
                self.state.rate = 1.0;
                self.clock.set(self.state.position_ms, 1.0);
                self.publish();
            }
        }
    }

    fn sync_clock(&mut self) {
        if self.state.status == PlaybackStatus::Playing {
            let position = self.current_position();
            self.state.position_ms = position;
            self.state.rate = 1.0;
            self.state.sampled_at_epoch_ms = player_domain::now_epoch_ms();
        } else {
            self.state.rate = 0.0;
            self.state.sampled_at_epoch_ms = player_domain::now_epoch_ms();
        }
    }

    fn reset_idle(&mut self) {
        // 让仍在途的 Opened/Failed 失效：abort 只能阻止尚未发出的消息，
        // 已经进入队列的消息必须靠 generation 丢弃。
        self.generation += 1;
        if let Some(task) = self.resolve_task.take() {
            task.abort();
        }
        let volume = self.state.volume;
        let quality = self.state.quality;
        let repeat = self.state.repeat;
        let shuffle = self.state.shuffle;
        let session = format!("session-{}", uuid::Uuid::new_v4());
        self.state = PlaybackState::idle(session);
        self.state.volume = volume;
        self.state.quality = quality;
        self.state.repeat = repeat;
        self.state.shuffle = shuffle;
        self.state.status = PlaybackStatus::Idle;
        self.clock.reset();
    }

    fn publish(&mut self) {
        let _ = self.state_tx.send(self.state.clone());
        let _ = self
            .events
            .send(PlaybackEvent::State(Box::new(self.state.clone())));
    }
}

fn build_source(
    cache: Option<&Cache>,
    track: &Track,
    quality: Quality,
    resolution: &Resolution,
) -> AudioSource {
    if let Some(cache) = cache {
        if let Some(path) = cache.find_audio(track.provider, &track.native_id, quality.as_str()) {
            return AudioSource::from_file(path);
        }
        let target = cache.planned_audio(
            track.provider,
            &track.native_id,
            quality.as_str(),
            resolution.url.extension.as_deref(),
        );
        return AudioSource::from_url(resolution.url.url.clone(), resolution.url.headers.clone())
            .with_cache_target(Some(target))
            .with_extension(resolution.url.extension.clone());
    }
    AudioSource::from_url(resolution.url.url.clone(), resolution.url.headers.clone())
        .with_extension(resolution.url.extension.clone())
}

fn shutting_down() -> PlayerError {
    PlayerError::new(ErrorCode::ShuttingDown, "播放服务正在关闭")
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use player_domain::{OutputDevice, ProviderId, Quality, RepeatMode, Track, TrackArtist};
    use player_source::{Resolution, ResolvedUrl};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeEngine {
        position: AtomicU64,
        duration: AtomicU64,
        playing: AtomicBool,
        finished: AtomicBool,
        volume: Mutex<f64>,
    }

    #[async_trait]
    impl AudioEngine for FakeEngine {
        fn name(&self) -> &'static str {
            "fake"
        }
        async fn devices(&self) -> PlayerResult<Vec<OutputDevice>> {
            Ok(vec![OutputDevice {
                id: "fake".into(),
                name: "Fake".into(),
                is_default: true,
            }])
        }
        async fn current_device(&self) -> Option<String> {
            Some("fake".into())
        }
        async fn set_device(&self, _device_id: Option<&str>) -> PlayerResult<()> {
            Ok(())
        }
        async fn open(&self, _source: AudioSource, volume: f64) -> PlayerResult<()> {
            self.duration.store(180_000, Ordering::Relaxed);
            self.position.store(0, Ordering::Relaxed);
            self.finished.store(false, Ordering::Relaxed);
            *self.volume.lock().unwrap() = volume;
            Ok(())
        }
        async fn play(&self) -> PlayerResult<()> {
            self.playing.store(true, Ordering::Relaxed);
            self.finished.store(false, Ordering::Relaxed);
            Ok(())
        }
        async fn pause(&self) -> PlayerResult<()> {
            self.playing.store(false, Ordering::Relaxed);
            Ok(())
        }
        async fn stop(&self) -> PlayerResult<()> {
            self.playing.store(false, Ordering::Relaxed);
            self.position.store(0, Ordering::Relaxed);
            Ok(())
        }
        async fn seek(&self, position_ms: u64) -> PlayerResult<()> {
            self.position.store(position_ms, Ordering::Relaxed);
            self.finished.store(false, Ordering::Relaxed);
            Ok(())
        }
        async fn set_volume(&self, volume: f64) -> PlayerResult<()> {
            *self.volume.lock().unwrap() = volume;
            Ok(())
        }
        fn position_ms(&self) -> u64 {
            self.position.load(Ordering::Relaxed)
        }
        fn duration_ms(&self) -> Option<u64> {
            Some(self.duration.load(Ordering::Relaxed))
        }
        fn finished(&self) -> bool {
            self.finished.load(Ordering::Relaxed)
        }
    }

    struct FakeResolver;

    #[async_trait]
    impl TrackResolver for FakeResolver {
        async fn resolve(&self, _track: &Track, quality: Quality) -> PlayerResult<Resolution> {
            Ok(Resolution {
                url: ResolvedUrl {
                    url: "https://example.invalid/a.mp3".into(),
                    quality,
                    extension: Some("mp3".into()),
                    headers: Vec::new(),
                },
                provider: ProviderId::Wy,
                fallback: false,
            })
        }
    }

    fn tracks(count: usize) -> Vec<Track> {
        (0..count)
            .map(|index| {
                let mut track = Track::new(ProviderId::Wy, index.to_string());
                track.title = format!("song-{index}");
                track.duration_ms = 180_000;
                track.artists = vec![TrackArtist {
                    id: String::new(),
                    name: "artist".into(),
                }];
                track
            })
            .collect()
    }

    fn handle() -> (PlaybackHandle, Arc<FakeEngine>) {
        let engine = Arc::new(FakeEngine::default());
        let handle = spawn(
            PlaybackConfig::default(),
            Arc::new(FakeResolver),
            engine.clone(),
            None,
        );
        (handle, engine)
    }

    async fn wait_playing(handle: &PlaybackHandle) {
        for _ in 0..50 {
            if handle.state().status == PlaybackStatus::Playing {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!(
            "playback did not reach Playing: {:?}",
            handle.state().status
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn play_next_previous_and_repeat_work() {
        let (handle, engine) = handle();
        let state = handle.play(tracks(3), 0, None).await.unwrap();
        assert_eq!(state.queue.len(), 3);
        wait_playing(&handle).await;
        assert_eq!(handle.state().index, 0);
        assert!(engine.playing.load(Ordering::Relaxed));

        let state = handle.next().await.unwrap();
        assert_eq!(state.index, 1);
        wait_playing(&handle).await;

        handle.set_mode(Some(RepeatMode::All), None).await.unwrap();
        handle.jump(2).await.unwrap();
        wait_playing(&handle).await;
        let state = handle.next().await.unwrap();
        assert_eq!(state.index, 0);

        let state = handle.previous().await.unwrap();
        assert_eq!(state.index, 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pause_resume_seek_volume() {
        let (handle, engine) = handle();
        handle.play(tracks(2), 0, None).await.unwrap();
        wait_playing(&handle).await;

        let state = handle.pause().await.unwrap();
        assert_eq!(state.status, PlaybackStatus::Paused);
        assert!(!engine.playing.load(Ordering::Relaxed));

        let state = handle.seek(5_000).await.unwrap();
        assert_eq!(state.position_ms, 5_000);

        handle.set_volume(0.25).await.unwrap();
        assert!((*engine.volume.lock().unwrap() - 0.25).abs() < f64::EPSILON);

        let state = handle.resume().await.unwrap();
        assert_eq!(state.status, PlaybackStatus::Playing);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn queue_editing_and_clear() {
        let (handle, _engine) = handle();
        handle.play(tracks(2), 0, None).await.unwrap();
        wait_playing(&handle).await;

        let state = handle.enqueue(tracks(1), None).await.unwrap();
        assert_eq!(state.queue.len(), 3);

        let state = handle.remove(0).await.unwrap();
        assert_eq!(state.queue.len(), 2);
        wait_playing(&handle).await;

        let state = handle.move_track(0, 1).await.unwrap();
        assert_eq!(state.queue.len(), 2);

        let state = handle
            .play_now(tracks(1).into_iter().next().unwrap())
            .await
            .unwrap();
        assert_eq!(state.queue.len(), 3);

        let state = handle.clear().await.unwrap();
        assert_eq!(state.status, PlaybackStatus::Idle);
        assert!(state.queue.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn auto_advances_when_track_finishes() {
        let (handle, engine) = handle();
        handle.play(tracks(2), 0, None).await.unwrap();
        wait_playing(&handle).await;
        engine.finished.store(true, Ordering::Relaxed);
        for _ in 0..80 {
            if handle.state().index == 1 && handle.state().status == PlaybackStatus::Playing {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("did not auto-advance: {:?}", handle.state());
    }
}
