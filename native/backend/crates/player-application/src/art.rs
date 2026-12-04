use base64::Engine;
use player_domain::{EpochMillis, Track};

#[derive(Debug, Clone)]
pub struct ArtEndpoint {
    /// 例如 `http://127.0.0.1:53100`。
    pub base_url: String,
    pub token: String,
    pub expires_at_epoch_ms: EpochMillis,
}

impl ArtEndpoint {
    pub fn art_url(&self, remote: &str) -> String {
        format!(
            "{}/art/{}?token={}",
            self.base_url,
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(remote.as_bytes()),
            self.token
        )
    }

    pub fn ws_url(&self) -> String {
        let base = self
            .base_url
            .replacen("http://", "ws://", 1)
            .replacen("https://", "wss://", 1);
        format!("{base}/rpc?token={}", self.token)
    }
}

pub fn decode_art_key(key: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(key)
        .ok()?;
    String::from_utf8(bytes).ok()
}

impl super::PlayerService {
    pub fn set_art_endpoint(
        &self,
        base_url: String,
        token: String,
        expires_at_epoch_ms: EpochMillis,
    ) {
        let mut art = self
            .art
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *art = Some(ArtEndpoint {
            base_url,
            token,
            expires_at_epoch_ms,
        });
    }

    pub fn art_endpoint(&self) -> Option<ArtEndpoint> {
        self.art
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn proxy_cover(&self, remote: &str) -> Option<String> {
        if remote.is_empty() || remote.starts_with("data:") {
            return None;
        }
        self.art_endpoint().map(|art| art.art_url(remote))
    }

    pub fn decorate_track(&self, mut track: Track) -> Track {
        self.remember_track(&track);
        if let Some(cover) = track.cover_url.as_deref() {
            if let Some(proxied) = self.proxy_cover(cover) {
                track.cover_url = Some(proxied);
            }
        }
        track
    }

    pub(crate) fn decorate_tracks(&self, tracks: Vec<Track>) -> Vec<Track> {
        tracks
            .into_iter()
            .map(|track| self.decorate_track(track))
            .collect()
    }

    pub(crate) fn decorate_playlist_summary(
        &self,
        mut summary: player_domain::PlaylistSummary,
    ) -> player_domain::PlaylistSummary {
        if let Some(proxied) = self.proxy_cover(&summary.cover_url) {
            summary.cover_url = proxied;
        }
        summary
    }

    pub fn decorate_state(
        &self,
        mut state: player_domain::PlaybackState,
    ) -> player_domain::PlaybackState {
        if let Some(track) = state.track.take() {
            state.track = Some(self.decorate_track(track));
        }
        state.queue = self.decorate_tracks(state.queue);
        state
    }
}
