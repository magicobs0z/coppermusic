use crate::events::AppEvent;
use crate::ports::GameInjector;
use crate::track_cache::TrackCache;
use player_cache::Cache;
use player_domain::{
    AuthStatus, ChannelDescriptor, EpochMillis, ErrorCode, PlayerError, PlayerResult, ProviderId,
    Settings, Track,
};
use player_playback::{PlaybackConfig, PlaybackEvent, PlaybackHandle, SourceResolver};
use player_source::{MusicProvider, ProviderRegistry, Resolver};
use player_store::{CacheIndexEntry, Secrets, Store};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::broadcast;

pub struct PlayerService {
    pub(crate) data_dir: PathBuf,
    pub(crate) store: Arc<Store>,
    pub(crate) cache: Arc<Cache>,
    pub(crate) registry: Arc<ProviderRegistry>,
    pub(crate) resolver: Arc<Resolver>,
    pub(crate) playback: PlaybackHandle,
    pub(crate) secrets: Arc<Secrets>,
    pub(crate) settings: RwLock<Settings>,
    pub(crate) injector: Arc<dyn GameInjector>,
    pub(crate) art: RwLock<Option<crate::art::ArtEndpoint>>,
    pub(crate) channel: RwLock<Option<ChannelDescriptor>>,
    /// 内核主题令牌 JSON（`theme.get` 原文）与单调修订号；无宿主能力时为 `None`。
    pub(crate) theme: RwLock<Option<(u64, Arc<str>)>>,
    pub(crate) track_cache: Arc<Mutex<TrackCache>>,
    pub(crate) started_at_epoch_ms: EpochMillis,
    pub(crate) db_version: u64,
    pub(crate) events: broadcast::Sender<AppEvent>,
}

impl PlayerService {
    pub fn new(data_dir: PathBuf, injector: Arc<dyn GameInjector>) -> PlayerResult<Self> {
        let store = Arc::new(Store::open(&data_dir)?);
        let cache = Arc::new(Cache::open(&data_dir)?);
        let settings = store.load_settings()?;
        let secrets = Arc::new(Secrets::open(&data_dir));
        let registry = Arc::new(ProviderRegistry::new(&settings.enabled_providers));
        for provider in registry.all() {
            if let Some(cookie) = secrets.get(provider.id()) {
                provider.set_cookie(Some(cookie));
            }
        }
        let resolver = Arc::new(Resolver::new(Arc::clone(&registry)));
        resolver.set_enabled(settings.enabled_providers.clone());
        let engine = player_audio::create_engine();
        let playback = player_playback::spawn(
            PlaybackConfig {
                volume: settings.volume,
                quality: settings.default_quality,
                repeat: settings.repeat,
                shuffle: settings.shuffle,
            },
            Arc::new(SourceResolver::new(Arc::clone(&resolver))),
            engine,
            Some(Arc::clone(&cache)),
        );
        let (events, _) = broadcast::channel(256);
        let track_cache = Arc::new(Mutex::new(TrackCache::default()));
        let service = Self {
            data_dir,
            store,
            cache,
            registry,
            resolver,
            playback,
            secrets,
            settings: RwLock::new(settings),
            injector,
            art: RwLock::new(None),
            channel: RwLock::new(None),
            theme: RwLock::new(None),
            track_cache,
            started_at_epoch_ms: player_domain::now_epoch_ms(),
            db_version: 0,
            events,
        };
        let db_version = service.store.db_version();
        let service = Self {
            db_version,
            ..service
        };
        service.spawn_playback_listener();
        Ok(service)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.events.subscribe()
    }

    pub fn data_dir(&self) -> &std::path::Path {
        &self.data_dir
    }

    pub fn set_channel(&self, descriptor: Option<ChannelDescriptor>) {
        *self
            .channel
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = descriptor;
    }

    pub fn channel(&self) -> Option<ChannelDescriptor> {
        self.channel
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// 记录内核主题令牌；内容未变时不推进修订号，避免通道每帧重发。
    pub fn set_theme(&self, json: &str) {
        let mut theme = self
            .theme
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if theme.as_ref().is_some_and(|(_, current)| **current == *json) {
            return;
        }
        let revision = theme.as_ref().map_or(1, |(revision, _)| revision + 1);
        *theme = Some((revision, Arc::from(json)));
    }

    pub fn theme(&self) -> Option<(u64, Arc<str>)> {
        self.theme
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn settings_snapshot(&self) -> Settings {
        self.settings
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn enabled_providers(&self) -> Vec<ProviderId> {
        self.settings_snapshot().enabled_providers
    }

    pub(crate) fn ensure_enabled(&self, provider: ProviderId) -> PlayerResult<()> {
        let enabled = self.enabled_providers();
        if enabled.is_empty() || enabled.contains(&provider) {
            Ok(())
        } else {
            Err(PlayerError::new(
                ErrorCode::ProviderUnsupported,
                format!("{} 未启用", provider.label()),
            ))
        }
    }

    pub(crate) fn remember_track(&self, track: &Track) {
        self.track_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remember(track);
    }

    pub(crate) fn remember_tracks(&self, tracks: &[Track]) {
        let mut cache = self
            .track_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for track in tracks {
            cache.remember(track);
        }
    }

    pub(crate) fn cached_track(&self, track_id: &str) -> Option<Track> {
        self.track_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(track_id)
    }

    /// 供 `/art/{key}` 使用：抓到的封面写入缓存并登记索引，返回本地文件。
    pub fn store_cover(&self, url: &str, px: u32, bytes: &[u8]) -> PlayerResult<PathBuf> {
        let (key, path) = self.cache.write_cover(url, px, bytes)?;
        let bytes_len = path.metadata().map(|meta| meta.len()).unwrap_or(0);
        self.store.cache_index_upsert(&[CacheIndexEntry {
            key,
            kind: "cover".into(),
            bytes: bytes_len,
            last_used: player_domain::now_epoch_ms(),
        }])?;
        Ok(path)
    }

    pub fn cached_cover_path(&self, url: &str, px: u32) -> Option<PathBuf> {
        self.cache.cover_file(url, px)
    }

    pub fn platform_id(&self) -> &'static str {
        platform_id()
    }

    pub fn uptime_ms(&self) -> u64 {
        player_domain::now_epoch_ms().saturating_sub(self.started_at_epoch_ms)
    }

    pub fn db_version(&self) -> u64 {
        self.db_version
    }

    pub fn auth_statuses(&self) -> Vec<AuthStatus> {
        let enabled = self.enabled_providers();
        self.registry
            .all()
            .into_iter()
            .filter(|provider| enabled.is_empty() || enabled.contains(&provider.id()))
            .map(|provider| {
                let logged_in = provider.cookie().is_some_and(|cookie| !cookie.is_empty());
                let account = self.store.account(provider.id()).ok().flatten();
                AuthStatus {
                    provider: provider.id(),
                    logged_in,
                    account,
                }
            })
            .collect()
    }

    pub(crate) fn broadcast_auth(&self) {
        let _ = self.events.send(AppEvent::Auth(self.auth_statuses()));
    }

    fn spawn_playback_listener(&self) {
        let mut receiver = self.playback.subscribe();
        let events = self.events.clone();
        let store = Arc::clone(&self.store);
        let registry = Arc::clone(&self.registry);
        let track_cache = Arc::clone(&self.track_cache);
        tokio::spawn(async move {
            loop {
                match receiver.recv().await {
                    Ok(PlaybackEvent::TrackStarted { track, .. }) => {
                        {
                            let mut cache = track_cache
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            cache.remember(&track);
                        }
                        if let Err(error) = store.history_record(&track) {
                            let _ = events.send(AppEvent::Error(error));
                        }
                        if let Ok(provider) = registry.get(track.provider) {
                            if let Ok(lyrics) = provider.lyrics(&track).await {
                                if !lyrics.is_empty() {
                                    let _ = events.send(AppEvent::Lyric {
                                        track_id: track.id.clone(),
                                        lyrics,
                                    });
                                }
                            }
                        }
                    }
                    Ok(event) => {
                        let _ = events.send(AppEvent::Playback(event));
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
}

pub fn platform_id() -> &'static str {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "windows-x86_64"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "windows-aarch64"
    } else if cfg!(all(target_os = "android", target_arch = "aarch64")) {
        "android-aarch64"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux-x86_64"
    } else {
        "unknown"
    }
}
