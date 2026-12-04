use crate::service::PlayerService;
use player_domain::{
    OutputDeviceList, PlaybackState, PlayerResult, Quality, RepeatMode, SettingsPatch, Track,
};

impl PlayerService {
    pub fn playback_state(&self) -> PlaybackState {
        self.decorate_state(self.playback.state())
    }

    pub async fn play(
        &self,
        tracks: Vec<Track>,
        start_index: Option<usize>,
        quality: Option<Quality>,
    ) -> PlayerResult<PlaybackState> {
        self.remember_tracks(&tracks);
        let state = self
            .playback
            .play(tracks, start_index.unwrap_or(0), quality)
            .await?;
        Ok(self.decorate_state(state))
    }

    pub async fn play_now(&self, track: Track) -> PlayerResult<PlaybackState> {
        self.remember_track(&track);
        let state = self.playback.play_now(track).await?;
        Ok(self.decorate_state(state))
    }

    pub async fn pause(&self) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.pause().await?))
    }

    pub async fn resume(&self) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.resume().await?))
    }

    pub async fn toggle(&self) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.toggle().await?))
    }

    pub async fn next(&self) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.next().await?))
    }

    pub async fn previous(&self) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.previous().await?))
    }

    pub async fn seek(&self, position_ms: u64) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.seek(position_ms).await?))
    }

    pub async fn set_volume(&self, volume: f64) -> PlayerResult<PlaybackState> {
        let mut settings = self.settings_snapshot();
        settings.volume = volume.clamp(0.0, 1.0);
        self.store.save_settings(&settings)?;
        *self
            .settings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        Ok(self.decorate_state(self.playback.set_volume(volume).await?))
    }

    pub async fn set_mode(
        &self,
        repeat: Option<RepeatMode>,
        shuffle: Option<bool>,
    ) -> PlayerResult<PlaybackState> {
        let mut settings = self.settings_snapshot();
        if let Some(repeat) = repeat {
            settings.repeat = repeat;
        }
        if let Some(shuffle) = shuffle {
            settings.shuffle = shuffle;
        }
        self.store.save_settings(&settings)?;
        *self
            .settings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        Ok(self.decorate_state(self.playback.set_mode(repeat, shuffle).await?))
    }

    pub async fn set_quality(&self, quality: Quality) -> PlayerResult<PlaybackState> {
        let mut settings = self.settings_snapshot();
        settings.default_quality = quality;
        self.store.save_settings(&settings)?;
        *self
            .settings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        Ok(self.decorate_state(self.playback.set_quality(quality).await?))
    }

    pub async fn enqueue(
        &self,
        tracks: Vec<Track>,
        position: Option<usize>,
    ) -> PlayerResult<PlaybackState> {
        self.remember_tracks(&tracks);
        Ok(self.decorate_state(self.playback.enqueue(tracks, position).await?))
    }

    pub async fn remove(&self, index: usize) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.remove(index).await?))
    }

    pub async fn move_track(&self, from: usize, to: usize) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.move_track(from, to).await?))
    }

    pub async fn jump(&self, index: usize) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.jump(index).await?))
    }

    pub async fn clear_queue(&self) -> PlayerResult<PlaybackState> {
        Ok(self.decorate_state(self.playback.clear().await?))
    }

    pub async fn output_devices(&self) -> PlayerResult<OutputDeviceList> {
        self.playback.devices().await
    }

    pub async fn set_output_device(
        &self,
        device_id: Option<String>,
    ) -> PlayerResult<PlaybackState> {
        self.playback.set_device(device_id.clone()).await?;
        self.set_settings(SettingsPatch {
            output_device_id: Some(device_id.unwrap_or_default()),
            ..SettingsPatch::default()
        })
        .await?;
        Ok(self.playback_state())
    }
}
