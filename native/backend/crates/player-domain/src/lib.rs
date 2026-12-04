//! 后端领域层：只放数据类型、错误码与规则，不依赖 IO、网络或数据库。

pub mod account;
pub mod catalog;
pub mod channel;
pub mod error;
pub mod ids;
pub mod lyric;
pub mod module;
pub mod page;
pub mod playback;
pub mod settings;
pub mod time;
pub mod track;

pub use account::{
    Account, AuthPoll, AuthPollStatus, AuthStatus, ProviderCaps, ProviderInfo, QrSession,
};
pub use catalog::{
    AlbumSummary, Artist, ArtistDetail, Board, HomeItem, HomeSection, HomeSectionKind, IdName,
    KeywordList, PlaylistDetail, PlaylistSquare, PlaylistSummary, ProviderHits, SearchPage,
};
pub use channel::ChannelDescriptor;
pub use error::{ErrorCode, PlayerError, PlayerResult};
pub use ids::{PlaylistId, ProviderId, TrackId};
pub use lyric::{LyricFormat, LyricLine, LyricWord, Lyrics};
pub use module::{ModRegistration, ModStatus};
pub use page::{Page, PageRequest, DEFAULT_LIMIT, DEFAULT_PAGE, MAX_LIMIT};
pub use playback::{
    HistoryEntry, OutputDevice, OutputDeviceList, PlaybackState, PlaybackStatus, RepeatMode,
    ResolverInfo,
};
pub use settings::{Settings, SettingsPatch, DEFAULT_CACHE_LIMIT_BYTES};
pub use time::{now_epoch_ms, EpochMillis, Millis};
pub use track::{Album, Artist as TrackArtist, Quality, Track};
