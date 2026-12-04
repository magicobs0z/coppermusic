use player_domain::{Quality, Track};

#[derive(Debug, Clone, Default)]
pub struct Queue {
    pub tracks: Vec<Track>,
    pub index: usize,
    pub quality: Option<Quality>,
}

impl Queue {
    pub fn current(&self) -> Option<&Track> {
        self.tracks.get(self.index)
    }

    pub fn set_tracks(&mut self, tracks: Vec<Track>, start: usize) {
        self.tracks = tracks;
        self.index = if self.tracks.is_empty() {
            0
        } else {
            start.min(self.tracks.len() - 1)
        };
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
        self.index = 0;
        self.quality = None;
    }

    pub fn enqueue(&mut self, tracks: Vec<Track>, position: Option<usize>) {
        let position = position
            .map(|position| position.min(self.tracks.len()))
            .unwrap_or(self.tracks.len());
        if position <= self.index && !self.tracks.is_empty() {
            self.index += tracks.len();
        }
        for (offset, track) in tracks.into_iter().enumerate() {
            self.tracks.insert(position + offset, track);
        }
    }

    pub fn remove(&mut self, index: usize) -> Option<Track> {
        if index >= self.tracks.len() {
            return None;
        }
        let removed = self.tracks.remove(index);
        if self.index >= self.tracks.len() && !self.tracks.is_empty() {
            self.index = self.tracks.len() - 1;
        }
        Some(removed)
    }

    pub fn move_track(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tracks.len() || to >= self.tracks.len() || from == to {
            return false;
        }
        let track = self.tracks.remove(from);
        self.tracks.insert(to, track);
        if self.index == from {
            self.index = to;
        } else if from < self.index && to >= self.index {
            self.index -= 1;
        } else if from > self.index && to <= self.index {
            self.index += 1;
        }
        true
    }
}
