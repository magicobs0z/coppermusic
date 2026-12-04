use player_domain::Track;
use std::collections::{HashMap, VecDeque};

/// 记住最近出现过的曲目，让 `catalog.lyric` / `catalog.cover` 只凭 trackId 也能工作。
pub struct TrackCache {
    capacity: usize,
    order: VecDeque<String>,
    tracks: HashMap<String, Track>,
}

impl TrackCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(16),
            order: VecDeque::new(),
            tracks: HashMap::new(),
        }
    }

    pub fn remember(&mut self, track: &Track) {
        if track.id.is_empty() {
            return;
        }
        if self
            .tracks
            .insert(track.id.clone(), track.clone())
            .is_none()
        {
            self.order.push_back(track.id.clone());
        }
        while self.order.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.tracks.remove(&oldest);
            }
        }
    }

    pub fn get(&self, track_id: &str) -> Option<Track> {
        self.tracks.get(track_id).cloned()
    }
}

impl Default for TrackCache {
    fn default() -> Self {
        Self::new(2048)
    }
}
