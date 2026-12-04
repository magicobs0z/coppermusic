//! 直接复用 vendored 洛雪适配器的目录能力（Apache-2.0）。

use lx_core::{
    BoardItem, BoardListResult, LyricInfo, MusicInfo, SearchResult, SongListDetail, SongListPage,
    SongListSort, TagsResult,
};
use player_domain::ProviderId;

#[derive(Debug, Clone, Copy)]
pub struct LxBackend {
    pub provider: ProviderId,
}

impl LxBackend {
    pub async fn search(self, query: &str, page: u32, limit: u32) -> anyhow::Result<SearchResult> {
        let page = page.max(1);
        let limit = limit.max(1);
        match self.provider {
            ProviderId::Wy => lx_wy::search(query, page, limit).await,
            ProviderId::Tx => lx_tx::search(query, page, limit).await,
            ProviderId::Kg => lx_kg::search(query, page, limit).await,
            ProviderId::Kw => lx_kw::search(query, page, limit).await,
            ProviderId::Mg => lx_mg::search(query, page, limit).await,
        }
    }

    pub async fn suggest(self, query: &str) -> anyhow::Result<Vec<String>> {
        match self.provider {
            ProviderId::Wy => lx_wy::tip_search(query).await,
            ProviderId::Tx => lx_tx::tip_search(query).await,
            ProviderId::Kg => lx_kg::tip_search(query).await,
            ProviderId::Kw => lx_kw::tip_search(query).await,
            ProviderId::Mg => lx_mg::tip_search(query).await,
        }
    }

    pub async fn hot_keywords(self) -> anyhow::Result<Vec<String>> {
        match self.provider {
            ProviderId::Wy => lx_wy::hot_search().await,
            ProviderId::Tx => lx_tx::hot_search().await,
            ProviderId::Kg => lx_kg::hot_search().await,
            ProviderId::Kw => lx_kw::hot_search().await,
            ProviderId::Mg => lx_mg::hot_search().await,
        }
    }

    pub async fn leaderboards(self) -> anyhow::Result<Vec<BoardItem>> {
        match self.provider {
            ProviderId::Wy => lx_wy::leaderboards().await,
            ProviderId::Tx => lx_tx::leaderboards().await,
            ProviderId::Kg => lx_kg::leaderboards().await,
            ProviderId::Kw => lx_kw::leaderboards().await,
            ProviderId::Mg => lx_mg::leaderboards().await,
        }
    }

    pub async fn leaderboard(self, board_id: &str, page: u32) -> anyhow::Result<BoardListResult> {
        let page = page.max(1);
        match self.provider {
            ProviderId::Wy => lx_wy::leaderboard_list(board_id, page).await,
            ProviderId::Tx => lx_tx::leaderboard_list(board_id, page).await,
            ProviderId::Kg => lx_kg::leaderboard_list(board_id, page).await,
            ProviderId::Kw => lx_kw::leaderboard_list(board_id, page).await,
            ProviderId::Mg => lx_mg::leaderboard_list(board_id, page).await,
        }
    }

    pub fn songlist_sorts(self) -> Vec<SongListSort> {
        match self.provider {
            ProviderId::Wy => lx_wy::songlist_sorts(),
            ProviderId::Tx => lx_tx::songlist_sorts(),
            ProviderId::Kg => lx_kg::songlist_sorts(),
            ProviderId::Kw => lx_kw::songlist_sorts(),
            ProviderId::Mg => lx_mg::songlist_sorts(),
        }
    }

    pub async fn songlist_tags(self) -> anyhow::Result<TagsResult> {
        match self.provider {
            ProviderId::Wy => lx_wy::songlist_tags().await,
            ProviderId::Tx => lx_tx::songlist_tags().await,
            ProviderId::Kg => lx_kg::songlist_tags().await,
            ProviderId::Kw => lx_kw::songlist_tags().await,
            ProviderId::Mg => lx_mg::songlist_tags().await,
        }
    }

    pub async fn songlist_list(
        self,
        sort_id: &str,
        tag_id: &str,
        page: u32,
    ) -> anyhow::Result<SongListPage> {
        let page = page.max(1);
        match self.provider {
            ProviderId::Wy => lx_wy::songlist_list(sort_id, tag_id, page).await,
            ProviderId::Tx => lx_tx::songlist_list(sort_id, tag_id, page).await,
            ProviderId::Kg => lx_kg::songlist_list(sort_id, tag_id, page).await,
            ProviderId::Kw => lx_kw::songlist_list(sort_id, tag_id, page).await,
            ProviderId::Mg => lx_mg::songlist_list(sort_id, tag_id, page).await,
        }
    }

    pub async fn songlist_detail(
        self,
        playlist_id: &str,
        page: u32,
    ) -> anyhow::Result<SongListDetail> {
        let page = page.max(1);
        match self.provider {
            ProviderId::Wy => lx_wy::songlist_detail(playlist_id, page).await,
            ProviderId::Tx => lx_tx::songlist_detail(playlist_id, page).await,
            ProviderId::Kg => lx_kg::songlist_detail(playlist_id, page).await,
            ProviderId::Kw => lx_kw::songlist_detail(playlist_id, page).await,
            ProviderId::Mg => lx_mg::songlist_detail(playlist_id, page).await,
        }
    }

    pub async fn lyric(self, info: &MusicInfo) -> anyhow::Result<LyricInfo> {
        match self.provider {
            ProviderId::Wy => lx_wy::lyric(info).await,
            ProviderId::Tx => lx_tx::lyric(info).await,
            ProviderId::Kg => lx_kg::lyric(info).await,
            ProviderId::Kw => lx_kw::lyric(info).await,
            ProviderId::Mg => lx_mg::lyric(info).await,
        }
    }

    pub async fn pic(self, info: &MusicInfo) -> anyhow::Result<Option<String>> {
        match self.provider {
            ProviderId::Wy => lx_wy::pic(info).await,
            ProviderId::Tx => lx_tx::pic(info).await,
            ProviderId::Kg => lx_kg::pic(info).await,
            ProviderId::Kw => lx_kw::pic(info).await,
            ProviderId::Mg => lx_mg::pic(info).await,
        }
    }

    pub fn resize_pic(self, url: &str, px: u32) -> String {
        if url.is_empty() {
            return String::new();
        }
        match self.provider {
            ProviderId::Wy => lx_wy::resize_pic(url, px),
            ProviderId::Tx => lx_tx::resize_pic(url, px),
            ProviderId::Kg => lx_kg::resize_pic(url, px),
            ProviderId::Kw => lx_kw::resize_pic(url, px),
            ProviderId::Mg => lx_mg::resize_pic(url, px),
        }
    }
}
