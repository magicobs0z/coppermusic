use crate::wire::Event;
use player_application::{AppEvent, PlayerService};
use player_playback::PlaybackEvent;
use serde_json::json;

pub fn to_wire(event: &AppEvent, service: &PlayerService) -> Option<Event> {
    match event {
        AppEvent::Playback(PlaybackEvent::State(state)) => Some(Event::new(
            "state",
            json!(service.decorate_state((**state).clone())),
        )),
        AppEvent::Playback(PlaybackEvent::Position {
            position_ms,
            sampled_at_epoch_ms,
            rate,
        }) => Some(Event::new(
            "position",
            json!({
                "positionMs": position_ms,
                "sampledAtEpochMs": sampled_at_epoch_ms,
                "rate": rate
            }),
        )),
        AppEvent::Playback(PlaybackEvent::TrackStarted { .. }) => None,
        AppEvent::Playback(PlaybackEvent::Error(error)) | AppEvent::Error(error) => {
            Some(Event::new(
                "error",
                json!({
                    "code": error.code.to_string(),
                    "message": error.message,
                    "retryable": error.retryable
                }),
            ))
        }
        AppEvent::Auth(statuses) => Some(Event::new("auth", json!(statuses))),
        AppEvent::Providers { provider, status } => Some(Event::new(
            "providers",
            json!({ "provider": provider, "status": status }),
        )),
        AppEvent::Lyric { track_id, lyrics } => Some(Event::new(
            "lyric",
            json!({ "trackId": track_id, "lyrics": lyrics }),
        )),
    }
}
