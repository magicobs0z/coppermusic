use crate::service::PlayerService;
use player_domain::{
    ArtistDetail, Board, ErrorCode, HomeItem, HomeSection, HomeSectionKind, Lyrics, Page,
    PageRequest, PlayerError, PlayerResult, PlaylistDetail, PlaylistSquare, ProviderId, SearchPage,
    Track,
};
use player_source::{aggregate, MusicProvider};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverResponse {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistBundle {
    pub playlist: PlaylistDetail,
    pub tracks: Page<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeResponse {
    pub sections: Vec<HomeSection>,
}

impl PlayerService {
    pub async fn search(
        &self,
        query: &str,
        provider: Option<ProviderId>,
        page: PageRequest,
    ) -> PlayerResult<SearchPage> {
        let query = query.trim();
        if query.is_empty() {
            return Err(PlayerError::invalid_param("搜索关键词不能为空"));
        }
        let mut result = match provider {
            Some(provider) => {
                self.ensure_enabled(provider)?;
                let entry = self.registry.get(provider)?;
                SearchPage::from_page(entry.search(query, page).await?)
            }
            None => {
                aggregate::search_all(&self.registry, &self.enabled_providers(), query, page).await
            }
        };
        result.items = self.decorate_tracks(result.items);
        Ok(result)
    }

    pub async fn suggest(
        &self,
        query: &str,
        provider: Option<ProviderId>,
    ) -> PlayerResult<Vec<String>> {
        match provider {
            Some(provider) => {
                self.ensure_enabled(provider)?;
                self.registry.get(provider)?.suggest(query).await
            }
            None => {
                Ok(aggregate::suggest_all(&self.registry, &self.enabled_providers(), query).await)
            }
        }
    }

    pub async fn hot_keywords(&self, provider: Option<ProviderId>) -> PlayerResult<Vec<String>> {
        match provider {
            Some(provider) => {
                self.ensure_enabled(provider)?;
                self.registry.get(provider)?.hot_keywords().await
            }
            None => {
                Ok(aggregate::hot_keywords_all(&self.registry, &self.enabled_providers()).await)
            }
        }
    }

    pub async fn home(&self, provider: ProviderId) -> PlayerResult<HomeResponse> {
        self.ensure_enabled(provider)?;
        let entry = self.registry.get(provider)?;
        let boards = entry.leaderboards().await?;
        let mut sections = Vec::new();
        let mut first_error = None;
        for board in boards.into_iter().take(2) {
            match entry.leaderboard(&board.id, PageRequest::new(1, 6)).await {
                Ok(page) => {
                    let items = self
                        .decorate_tracks(page.items)
                        .into_iter()
                        .map(HomeItem::Track)
                        .collect();
                    sections.push(HomeSection {
                        id: format!("board:{}", board.id),
                        title: board.title,
                        kind: HomeSectionKind::Tracks,
                        items,
                    });
                }
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        match entry
            .playlist_square(None, None, PageRequest::new(1, 12))
            .await
        {
            Ok(square) => {
                if !square.items.is_empty() {
                    sections.push(HomeSection {
                        id: "playlists".into(),
                        title: "推荐歌单".into(),
                        kind: HomeSectionKind::Playlists,
                        items: square
                            .items
                            .into_iter()
                            .map(|item| HomeItem::Playlist(self.decorate_playlist_summary(item)))
                            .collect(),
                    });
                }
            }
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
        if sections.is_empty() {
            if let Some(error) = first_error {
                return Err(error);
            }
        }
        Ok(HomeResponse { sections })
    }

    pub async fn leaderboards(&self, provider: ProviderId) -> PlayerResult<Vec<Board>> {
        self.ensure_enabled(provider)?;
        self.registry.get(provider)?.leaderboards().await
    }

    pub async fn leaderboard(
        &self,
        provider: ProviderId,
        board_id: &str,
        page: PageRequest,
    ) -> PlayerResult<Page<Track>> {
        self.ensure_enabled(provider)?;
        let mut result = self
            .registry
            .get(provider)?
            .leaderboard(board_id, page)
            .await?;
        result.items = self.decorate_tracks(result.items);
        Ok(result)
    }

    pub async fn playlist_square(
        &self,
        provider: ProviderId,
        sort_id: Option<&str>,
        tag_id: Option<&str>,
        page: PageRequest,
    ) -> PlayerResult<PlaylistSquare> {
        self.ensure_enabled(provider)?;
        let mut square = self
            .registry
            .get(provider)?
            .playlist_square(sort_id, tag_id, page)
            .await?;
        square.items = square
            .items
            .into_iter()
            .map(|item| self.decorate_playlist_summary(item))
            .collect();
        Ok(square)
    }

    pub async fn playlist(
        &self,
        provider: ProviderId,
        playlist_id: &str,
        page: PageRequest,
    ) -> PlayerResult<PlaylistBundle> {
        self.ensure_enabled(provider)?;
        let bundle = self
            .registry
            .get(provider)?
            .playlist(playlist_id, page)
            .await?;
        Ok(PlaylistBundle {
            playlist: PlaylistDetail {
                summary: self.decorate_playlist_summary(bundle.playlist.summary),
                ..bundle.playlist
            },
            tracks: Page {
                items: self.decorate_tracks(bundle.tracks.items),
                ..bundle.tracks
            },
        })
    }

    pub async fn artist(
        &self,
        provider: ProviderId,
        artist_id: &str,
        page: PageRequest,
    ) -> PlayerResult<ArtistDetail> {
        self.ensure_enabled(provider)?;
        let mut detail = self.registry.get(provider)?.artist(artist_id, page).await?;
        detail.hot_songs = self.decorate_tracks(detail.hot_songs);
        if let Some(avatar) = detail.artist.avatar_url.as_deref() {
            if let Some(proxied) = self.proxy_cover(avatar) {
                detail.artist.avatar_url = Some(proxied);
            }
        }
        Ok(detail)
    }

    pub async fn lyric(&self, provider: ProviderId, track_id: &str) -> PlayerResult<Lyrics> {
        self.ensure_enabled(provider)?;
        let track = self.lookup_track(provider, track_id)?;
        self.registry.get(provider)?.lyrics(&track).await
    }

    pub async fn cover(
        &self,
        provider: ProviderId,
        track_id: &str,
        px: u32,
    ) -> PlayerResult<CoverResponse> {
        self.ensure_enabled(provider)?;
        let track = self.lookup_track(provider, track_id)?;
        let remote = self
            .registry
            .get(provider)?
            .cover(&track, px)
            .await?
            .unwrap_or_default();
        if remote.is_empty() {
            return Err(PlayerError::not_found("该曲目没有封面"));
        }
        let url = self.proxy_cover(&remote).unwrap_or_else(|| remote.clone());
        Ok(CoverResponse {
            url,
            data_url: None,
        })
    }

    pub(crate) fn lookup_track(&self, provider: ProviderId, track_id: &str) -> PlayerResult<Track> {
        let track = self.cached_track(track_id).ok_or_else(|| {
            PlayerError::new(ErrorCode::NotFound, "曲目不在最近列表中，请刷新列表后重试")
        })?;
        if track.provider != provider {
            return Err(PlayerError::invalid_param("provider 与 trackId 不匹配"));
        }
        Ok(track)
    }
}
