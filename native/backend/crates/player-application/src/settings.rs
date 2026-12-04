use crate::service::PlayerService;
use player_domain::{PlayerResult, Settings, SettingsPatch};

impl PlayerService {
    pub fn get_settings(&self) -> Settings {
        self.settings_snapshot()
    }

    pub async fn set_settings(&self, patch: SettingsPatch) -> PlayerResult<Settings> {
        let old = self.settings_snapshot();
        let mut next = old.clone();
        next.apply(patch);
        next = next.normalized();
        self.store.save_settings(&next)?;
        *self
            .settings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = next.clone();

        if (old.volume - next.volume).abs() > f64::EPSILON {
            self.playback.set_volume(next.volume).await?;
        }
        if old.repeat != next.repeat || old.shuffle != next.shuffle {
            self.playback
                .set_mode(Some(next.repeat), Some(next.shuffle))
                .await?;
        }
        if old.default_quality != next.default_quality {
            self.playback.set_quality(next.default_quality).await?;
        }
        if old.enabled_providers != next.enabled_providers {
            self.resolver.set_enabled(next.enabled_providers.clone());
        }
        if old.cache_limit_bytes != next.cache_limit_bytes {
            let report = self.cache.enforce_limit(next.cache_limit_bytes);
            if !report.removed.is_empty() {
                let keys: Vec<String> =
                    report.removed.iter().map(|file| file.key.clone()).collect();
                self.store.cache_index_remove(&keys)?;
            }
        }
        Ok(next)
    }
}
