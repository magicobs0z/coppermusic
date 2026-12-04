//! 应用层：把平台、播放、存储、缓存组装成前端可调用的用例。

mod art;
mod auth;
mod cache;
mod catalog;
mod events;
mod library;
mod playback;
mod ports;
mod service;
mod settings;
mod system;
mod track_cache;

pub use art::decode_art_key;
pub use cache::CacheInfo;
pub use catalog::{CoverResponse, HomeResponse, PlaylistBundle};
pub use events::AppEvent;
pub use ports::{GameInjector, NoopInjector};
pub use service::{platform_id, PlayerService};
pub use system::{Diagnostics, EndpointInfo, HelloFeatures, HelloResponse, RPC_VERSION};

pub use player_playback::PlaybackEvent;
pub use player_source::{MusicProvider, ProviderRegistry, Resolver};
