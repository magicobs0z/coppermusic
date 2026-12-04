use player_domain::{EpochMillis, PlayerError, ProviderId, Track};

#[derive(Debug, Clone)]
pub enum PlaybackEvent {
    State(Box<player_domain::PlaybackState>),
    Position {
        position_ms: u64,
        sampled_at_epoch_ms: EpochMillis,
        rate: f64,
    },
    TrackStarted {
        track: Box<Track>,
        provider: ProviderId,
        fallback: bool,
    },
    Error(PlayerError),
}
