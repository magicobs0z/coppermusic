use crate::service::PlayerService;
use player_domain::{
    HistoryEntry, Page, PageRequest, PlayerResult, PlaylistSummary, ProviderId, Track,
};
use player_source::MusicProvider;
use std::collections::BTreeMap;

impl PlayerService {
    pub fn local_playlists(&self) -> PlayerResult<Vec<PlaylistSummary>> {
        self.store.list_local_playlists()
    }

    pub fn create_playlist(&self, name: &str) -> PlayerResult<PlaylistSummary> {
        self.store.create_playlist(name)
    }

    pub fn rename_playlist(&self, playlist_id: &str, name: &str) -> PlayerResult<PlaylistSummary> {
        self.store.rename_playlist(playlist_id, name)
    }

    pub fn delete_playlist(&self, playlist_id: &str) -> PlayerResult<()> {
        self.store.delete_playlist(playlist_id)
    }

    pub fn playlist_tracks(
        &self,
        playlist_id: &str,
        page: PageRequest,
    ) -> PlayerResult<Page<Track>> {
        let mut page = self.store.playlist_tracks(playlist_id, page)?;
        page.items = self.decorate_tracks(page.items);
        Ok(page)
    }

    pub fn add_playlist_tracks(
        &self,
        playlist_id: &str,
        tracks: &[Track],
    ) -> PlayerResult<PlaylistSummary> {
        self.remember_tracks(tracks);
        self.store.add_playlist_tracks(playlist_id, tracks)
    }

    pub fn remove_playlist_tracks(
        &self,
        playlist_id: &str,
        track_ids: &[String],
    ) -> PlayerResult<PlaylistSummary> {
        self.store.remove_playlist_tracks(playlist_id, track_ids)
    }

    pub fn reorder_playlist(
        &self,
        playlist_id: &str,
        from: usize,
        to: usize,
    ) -> PlayerResult<PlaylistSummary> {
        self.store.reorder_playlist_track(playlist_id, from, to)
    }

    pub fn favorites(&self, page: PageRequest) -> PlayerResult<Page<Track>> {
        let mut page = self.store.favorites_page(page)?;
        page.items = self.decorate_tracks(page.items);
        Ok(page)
    }

    pub fn favorites_has(&self, tracks: &[Track]) -> PlayerResult<BTreeMap<String, bool>> {
        let ids: Vec<String> = tracks.iter().map(|track| track.id.clone()).collect();
        self.store.favorites_exist(&ids)
    }

    pub fn favorite_set(&self, track: &Track, liked: bool) -> PlayerResult<bool> {
        self.remember_track(track);
        self.store.favorite_set(track, liked)
    }

    pub fn history(&self, page: PageRequest) -> PlayerResult<Page<HistoryEntry>> {
        let mut page = self.store.history_page(page)?;
        let mut items = Vec::with_capacity(page.items.len());
        for entry in page.items {
            self.remember_track(&entry.track);
            let track = self.decorate_track(entry.track);
            items.push(HistoryEntry {
                track,
                played_at_epoch_ms: entry.played_at_epoch_ms,
            });
        }
        page.items = items;
        Ok(page)
    }

    pub fn history_clear(&self) -> PlayerResult<()> {
        self.store.history_clear()
    }

    pub async fn provider_playlists(
        &self,
        provider: ProviderId,
    ) -> PlayerResult<Vec<PlaylistSummary>> {
        self.ensure_enabled(provider)?;
        let items = self.registry.get(provider)?.provider_playlists().await?;
        Ok(items
            .into_iter()
            .map(|item| self.decorate_playlist_summary(item))
            .collect())
    }

    pub async fn provider_playlist_add(
        &self,
        provider: ProviderId,
        playlist_id: &str,
        track: &Track,
    ) -> PlayerResult<bool> {
        self.ensure_enabled(provider)?;
        self.remember_track(track);
        self.registry
            .get(provider)?
            .playlist_add(playlist_id, track)
            .await
    }

    pub async fn provider_like(
        &self,
        provider: ProviderId,
        track: &Track,
        liked: bool,
    ) -> PlayerResult<bool> {
        self.ensure_enabled(provider)?;
        self.remember_track(track);
        self.registry.get(provider)?.like(track, liked).await
    }
}
