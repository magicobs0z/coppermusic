//! 五个平台适配器。目录部分包装 vendored 洛雪 crate；登录与播放链接按 DangoMusic 行为移植。

pub(crate) mod convert;
pub(crate) mod lx_backend;
pub(crate) mod lyric_parse;

mod artist;
mod kugou;
mod netease;
mod qq;

use crate::auth::{new_session_id, qr_data_url, PendingQr};
use crate::http::{map_lx, HttpClient};
use crate::provider::{MusicProvider, PlaylistBundle, QrPollResult, ResolvedUrl};
use crate::providers::convert::{board, playlist_summary, to_music_info, track_page};
use crate::providers::lx_backend::LxBackend;
use crate::providers::lyric_parse::lyrics_from_lx;
use async_trait::async_trait;
use player_domain::{
    Account, ArtistDetail, Board, IdName, Lyrics, Page, PageRequest, PlayerError, PlayerResult,
    PlaylistDetail, PlaylistSquare, PlaylistSummary, ProviderCaps, ProviderId, ProviderInfo,
    QrSession, Quality, Track,
};
use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    Wy,
    Tx,
    Kg,
    Kw,
    Mg,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 5] = [
        ProviderKind::Wy,
        ProviderKind::Tx,
        ProviderKind::Kg,
        ProviderKind::Kw,
        ProviderKind::Mg,
    ];

    pub fn id(self) -> ProviderId {
        match self {
            ProviderKind::Wy => ProviderId::Wy,
            ProviderKind::Tx => ProviderId::Tx,
            ProviderKind::Kg => ProviderId::Kg,
            ProviderKind::Kw => ProviderId::Kw,
            ProviderKind::Mg => ProviderId::Mg,
        }
    }

    pub fn from_id(id: ProviderId) -> Self {
        match id {
            ProviderId::Wy => ProviderKind::Wy,
            ProviderId::Tx => ProviderKind::Tx,
            ProviderId::Kg => ProviderKind::Kg,
            ProviderId::Kw => ProviderKind::Kw,
            ProviderId::Mg => ProviderKind::Mg,
        }
    }

    pub fn can_play(self) -> bool {
        matches!(self, ProviderKind::Wy | ProviderKind::Tx | ProviderKind::Kg)
    }

    pub fn caps(self) -> ProviderCaps {
        match self {
            ProviderKind::Wy => ProviderCaps {
                artist: true,
                login: true,
                playback: true,
                like: true,
                playlist_write: true,
                ..ProviderCaps::CATALOG
            },
            ProviderKind::Tx | ProviderKind::Kg => ProviderCaps {
                login: true,
                playback: true,
                ..ProviderCaps::CATALOG
            },
            ProviderKind::Kw | ProviderKind::Mg => ProviderCaps::CATALOG,
        }
    }

    pub fn qualities(self) -> Vec<Quality> {
        match self {
            ProviderKind::Wy => vec![
                Quality::K128,
                Quality::K320,
                Quality::Flac,
                Quality::Flac24Bit,
                Quality::HiRes,
            ],
            _ => vec![Quality::K128, Quality::K320, Quality::Flac],
        }
    }

    pub fn lx(self) -> LxBackend {
        LxBackend {
            provider: self.id(),
        }
    }
}

pub struct Provider {
    pub(crate) kind: ProviderKind,
    pub(crate) cookie: RwLock<Option<String>>,
    pub(crate) pending: Mutex<HashMap<String, PendingQr>>,
    pub(crate) http: HttpClient,
}

impl Provider {
    pub fn new(kind: ProviderKind, http: HttpClient) -> Self {
        Self {
            kind,
            cookie: RwLock::new(None),
            pending: Mutex::new(HashMap::new()),
            http,
        }
    }

    pub(crate) fn cookie(&self) -> Option<String> {
        self.cookie
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn require_cookie(&self) -> PlayerResult<String> {
        self.cookie()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                PlayerError::new(
                    player_domain::ErrorCode::AuthRequired,
                    format!("请先登录{}", self.id().label()),
                )
            })
    }

    pub(crate) fn pending(&self) -> std::sync::MutexGuard<'_, HashMap<String, PendingQr>> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn new_pending(&self, key: impl Into<String>) -> (String, PendingQr) {
        let session_id = new_session_id();
        let pending = PendingQr::new(key);
        self.pending().insert(session_id.clone(), pending.clone());
        (session_id, pending)
    }

    pub(crate) fn take_pending(&self, session_id: &str) -> Option<PendingQr> {
        self.pending().remove(session_id)
    }

    pub(crate) fn get_pending(&self, session_id: &str) -> Option<PendingQr> {
        self.pending().get(session_id).cloned()
    }

    pub(crate) fn drop_pending(&self, session_id: &str) {
        self.pending().remove(session_id);
    }

    pub(crate) fn qr_session(&self, session_id: String, content: &str) -> PlayerResult<QrSession> {
        Ok(QrSession {
            provider: self.kind.id(),
            session_id,
            qr_data_url: qr_data_url(content)?,
            expires_at_epoch_ms: player_domain::now_epoch_ms() + crate::auth::QR_TTL_MS,
        })
    }
}

#[async_trait]
impl MusicProvider for Provider {
    fn id(&self) -> ProviderId {
        self.kind.id()
    }

    fn info(&self) -> ProviderInfo {
        ProviderInfo::new(self.kind.id(), self.kind.caps(), self.kind.qualities())
    }

    fn set_cookie(&self, cookie: Option<String>) {
        *self
            .cookie
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = cookie;
    }

    fn cookie(&self) -> Option<String> {
        self.cookie
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn http(&self) -> &HttpClient {
        &self.http
    }

    async fn search(&self, query: &str, page: PageRequest) -> PlayerResult<Page<Track>> {
        let page = page.normalized();
        let result = self
            .kind
            .lx()
            .search(query, page.page, page.limit)
            .await
            .map_err(|error| map_lx(self.id().as_str(), error))?;
        Ok(track_page(
            self.id(),
            &result.list,
            page,
            result.total,
            self.kind.can_play(),
        ))
    }

    async fn suggest(&self, query: &str) -> PlayerResult<Vec<String>> {
        self.kind
            .lx()
            .suggest(query)
            .await
            .map_err(|error| map_lx(self.id().as_str(), error))
    }

    async fn hot_keywords(&self) -> PlayerResult<Vec<String>> {
        self.kind
            .lx()
            .hot_keywords()
            .await
            .map_err(|error| map_lx(self.id().as_str(), error))
    }

    async fn leaderboards(&self) -> PlayerResult<Vec<Board>> {
        let items = self
            .kind
            .lx()
            .leaderboards()
            .await
            .map_err(|error| map_lx(self.id().as_str(), error))?;
        Ok(items
            .into_iter()
            .map(|item| board(self.id(), item))
            .collect())
    }

    async fn leaderboard(&self, board_id: &str, page: PageRequest) -> PlayerResult<Page<Track>> {
        let page = page.normalized();
        let result = self
            .kind
            .lx()
            .leaderboard(board_id, page.page)
            .await
            .map_err(|error| map_lx(self.id().as_str(), error))?;
        Ok(track_page(
            self.id(),
            &result.list,
            page,
            result.total,
            self.kind.can_play(),
        ))
    }

    async fn playlist_square(
        &self,
        sort_id: Option<&str>,
        tag_id: Option<&str>,
        page: PageRequest,
    ) -> PlayerResult<PlaylistSquare> {
        let page = page.normalized();
        let backend = self.kind.lx();
        let default_sort = backend
            .songlist_sorts()
            .first()
            .map(|sort| sort.id.clone())
            .unwrap_or_default();
        let sort = sort_id
            .filter(|value| !value.is_empty())
            .unwrap_or(&default_sort);
        let tag = tag_id.unwrap_or("");
        let (tags_result, list_result) = tokio::join!(
            backend.songlist_tags(),
            backend.songlist_list(sort, tag, page.page)
        );
        let tags = tags_result
            .map(|result| {
                result
                    .tags
                    .into_iter()
                    .flat_map(|group| group.list)
                    .map(|tag| IdName {
                        id: tag.id,
                        name: tag.name,
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let sorts = backend
            .songlist_sorts()
            .into_iter()
            .map(|sort| IdName {
                id: sort.id,
                name: sort.name,
            })
            .collect();
        let list = list_result.map_err(|error| map_lx(self.id().as_str(), error))?;
        let items: Vec<PlaylistSummary> = list
            .list
            .iter()
            .map(|item| playlist_summary(self.id(), item))
            .collect();
        let has_more = list.total > 0 && (page.offset() as u64 + items.len() as u64) < list.total;
        Ok(PlaylistSquare {
            sorts,
            tags,
            items,
            has_more,
        })
    }

    async fn playlist(&self, playlist_id: &str, page: PageRequest) -> PlayerResult<PlaylistBundle> {
        let page = page.normalized();
        let detail = self
            .kind
            .lx()
            .songlist_detail(playlist_id, page.page)
            .await
            .map_err(|error| map_lx(self.id().as_str(), error))?;
        let tracks = track_page(
            self.id(),
            &detail.list,
            page,
            detail.total,
            self.kind.can_play(),
        );
        let playlist = PlaylistDetail {
            summary: PlaylistSummary {
                id: playlist_id.to_owned(),
                provider: Some(self.id()),
                name: detail.info.name.clone(),
                cover_url: detail.info.img.clone(),
                track_count: detail.total,
                creator: (!detail.info.author.is_empty()).then(|| detail.info.author.clone()),
            },
            description: detail.info.desc.clone().unwrap_or_default(),
            tags: Vec::new(),
        };
        Ok(PlaylistBundle { playlist, tracks })
    }

    async fn artist(&self, artist_id: &str, page: PageRequest) -> PlayerResult<ArtistDetail> {
        artist::artist(self, artist_id, page).await
    }

    async fn lyrics(&self, track: &Track) -> PlayerResult<Lyrics> {
        let info = to_music_info(track);
        let lyric = self
            .kind
            .lx()
            .lyric(&info)
            .await
            .map_err(|error| map_lx(self.id().as_str(), error))?;
        Ok(lyrics_from_lx(&lyric))
    }

    async fn cover(&self, track: &Track, px: u32) -> PlayerResult<Option<String>> {
        let mut url = track
            .extra
            .get("picUrl")
            .cloned()
            .or_else(|| track.cover_url.clone())
            .filter(|value| !value.is_empty());
        if url.is_none() {
            let info = to_music_info(track);
            url = self
                .kind
                .lx()
                .pic(&info)
                .await
                .map_err(|error| map_lx(self.id().as_str(), error))?;
        }
        Ok(url.map(|url| {
            if px > 0 {
                let resized = self.kind.lx().resize_pic(&url, px);
                if resized.is_empty() {
                    url
                } else {
                    resized
                }
            } else {
                url
            }
        }))
    }

    async fn qr_begin(&self) -> PlayerResult<QrSession> {
        match self.kind {
            ProviderKind::Wy => netease::qr_begin(self).await,
            ProviderKind::Tx => qq::qr_begin(self).await,
            ProviderKind::Kg => kugou::qr_begin(self).await,
            ProviderKind::Kw | ProviderKind::Mg => {
                Err(PlayerError::unsupported_capability("扫码登录"))
            }
        }
    }

    async fn qr_poll(&self, session_id: &str) -> PlayerResult<QrPollResult> {
        match self.kind {
            ProviderKind::Wy => netease::qr_poll(self, session_id).await,
            ProviderKind::Tx => qq::qr_poll(self, session_id).await,
            ProviderKind::Kg => kugou::qr_poll(self, session_id).await,
            ProviderKind::Kw | ProviderKind::Mg => {
                Err(PlayerError::unsupported_capability("扫码登录"))
            }
        }
    }

    async fn qr_cancel(&self, session_id: &str) -> PlayerResult<()> {
        self.take_pending(session_id);
        Ok(())
    }

    async fn account(&self) -> PlayerResult<Option<Account>> {
        match self.kind {
            ProviderKind::Wy => netease::account(self).await,
            ProviderKind::Tx => qq::account(self).await,
            ProviderKind::Kg => kugou::account(self).await,
            ProviderKind::Kw | ProviderKind::Mg => Ok(None),
        }
    }

    async fn resolve_url(&self, track: &Track, quality: Quality) -> PlayerResult<ResolvedUrl> {
        match self.kind {
            ProviderKind::Wy => netease::resolve(self, track, quality).await,
            ProviderKind::Tx => qq::resolve(self, track, quality).await,
            ProviderKind::Kg => kugou::resolve(self, track, quality).await,
            ProviderKind::Kw | ProviderKind::Mg => Err(PlayerError::new(
                player_domain::ErrorCode::ProviderUnsupported,
                format!("{} 暂不提供播放链接", self.id().label()),
            )),
        }
    }

    async fn provider_playlists(&self) -> PlayerResult<Vec<PlaylistSummary>> {
        match self.kind {
            ProviderKind::Wy => netease::provider_playlists(self).await,
            _ => Err(PlayerError::unsupported_capability("读取平台歌单")),
        }
    }

    async fn like(&self, track: &Track, liked: bool) -> PlayerResult<bool> {
        match self.kind {
            ProviderKind::Wy => netease::like(self, track, liked).await,
            _ => Err(PlayerError::unsupported_capability("平台红心")),
        }
    }

    async fn playlist_add(&self, playlist_id: &str, track: &Track) -> PlayerResult<bool> {
        match self.kind {
            ProviderKind::Wy => netease::playlist_add(self, playlist_id, track).await,
            _ => Err(PlayerError::unsupported_capability("写入平台歌单")),
        }
    }
}

/// 让外部（应用层）能按平台构造。`quality_tags` 在目录转换时已经填好。
pub fn can_play(provider: ProviderId) -> bool {
    ProviderKind::from_id(provider).can_play()
}
