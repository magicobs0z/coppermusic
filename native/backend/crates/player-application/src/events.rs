use player_domain::{AuthStatus, Lyrics, PlayerError, ProviderId};
use player_playback::PlaybackEvent;

#[derive(Debug, Clone)]
pub enum AppEvent {
    Playback(PlaybackEvent),
    Auth(Vec<AuthStatus>),
    Providers {
        provider: ProviderId,
        status: String,
    },
    Lyric {
        track_id: String,
        lyrics: Lyrics,
    },
    Error(PlayerError),
}
