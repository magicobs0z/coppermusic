use crate::http::HttpClient;
use async_trait::async_trait;
use player_domain::{
    Account, ArtistDetail, AuthPollStatus, Board, ErrorCode, Lyrics, Page, PageRequest,
    PlayerError, PlayerResult, PlaylistDetail, PlaylistSquare, PlaylistSummary, ProviderId,
    ProviderInfo, QrSession, Quality, Track,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedUrl {
    pub url: String,
    pub quality: Quality,
    pub extension: Option<String>,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct QrPollResult {
    pub status: AuthPollStatus,
    pub account: Option<Account>,
    /// 只在应用层落盘时使用，绝不进入 RPC 响应。
    pub cookie: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PlaylistBundle {
    pub playlist: PlaylistDetail,
    pub tracks: Page<Track>,
}

/// 唯一平台边界。目录能力所有平台都实现；登录与播放按平台能力可选。
#[async_trait]
pub trait MusicProvider: Send + Sync {
    fn id(&self) -> ProviderId;
    fn info(&self) -> ProviderInfo;
    fn set_cookie(&self, cookie: Option<String>);
    fn cookie(&self) -> Option<String>;
    fn http(&self) -> &HttpClient;

    async fn search(&self, query: &str, page: PageRequest) -> PlayerResult<Page<Track>>;
    async fn suggest(&self, query: &str) -> PlayerResult<Vec<String>>;
    async fn hot_keywords(&self) -> PlayerResult<Vec<String>>;
    async fn leaderboards(&self) -> PlayerResult<Vec<Board>>;
    async fn leaderboard(&self, board_id: &str, page: PageRequest) -> PlayerResult<Page<Track>>;
    async fn playlist_square(
        &self,
        sort_id: Option<&str>,
        tag_id: Option<&str>,
        page: PageRequest,
    ) -> PlayerResult<PlaylistSquare>;
    async fn playlist(&self, playlist_id: &str, page: PageRequest) -> PlayerResult<PlaylistBundle>;
    async fn artist(&self, artist_id: &str, page: PageRequest) -> PlayerResult<ArtistDetail>;
    async fn lyrics(&self, track: &Track) -> PlayerResult<Lyrics>;
    async fn cover(&self, track: &Track, px: u32) -> PlayerResult<Option<String>>;

    async fn qr_begin(&self) -> PlayerResult<QrSession> {
        Err(PlayerError::unsupported_capability("扫码登录"))
    }
    async fn qr_poll(&self, _session_id: &str) -> PlayerResult<QrPollResult> {
        Err(PlayerError::unsupported_capability("扫码登录"))
    }
    async fn qr_cancel(&self, _session_id: &str) -> PlayerResult<()> {
        Err(PlayerError::unsupported_capability("扫码登录"))
    }
    async fn account(&self) -> PlayerResult<Option<Account>> {
        Ok(None)
    }
    async fn resolve_url(&self, _track: &Track, _quality: Quality) -> PlayerResult<ResolvedUrl> {
        Err(PlayerError::new(
            ErrorCode::ProviderUnsupported,
            format!("{} 不支持播放链接解析", self.id().label()),
        ))
    }
    async fn provider_playlists(&self) -> PlayerResult<Vec<PlaylistSummary>> {
        Err(PlayerError::unsupported_capability("读取平台歌单"))
    }
    async fn like(&self, _track: &Track, _liked: bool) -> PlayerResult<bool> {
        Err(PlayerError::unsupported_capability("平台红心"))
    }
    async fn playlist_add(&self, _playlist_id: &str, _track: &Track) -> PlayerResult<bool> {
        Err(PlayerError::unsupported_capability("写入平台歌单"))
    }

    fn require_cookie(&self) -> PlayerResult<String> {
        self.cookie()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                PlayerError::new(
                    ErrorCode::AuthRequired,
                    format!("请先登录{}", self.id().label()),
                )
            })
    }
}
