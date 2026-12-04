//! 基础设施层：SQLite（歌单/收藏/历史/设置/账号索引）与 DPAPI 凭据保险箱。

mod accounts;
mod cache_index;
mod db;
mod favorites;
mod history;
mod migrations;
mod playlists;
mod secrets;
mod settings;

pub use cache_index::CacheIndexEntry;
pub use db::{Store, DB_FILE};
pub use secrets::Secrets;

#[cfg(test)]
mod tests {
    use super::*;
    use player_domain::{PageRequest, ProviderId, Quality, Track};

    fn temp_store() -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("cgl-store-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir).unwrap();
        (dir, store)
    }

    fn track(id: &str) -> Track {
        let mut track = Track::new(ProviderId::Wy, id);
        track.title = format!("song-{id}");
        track.quality_tags = vec![Quality::K320];
        track
    }

    #[test]
    fn playlists_persist_and_reorder() {
        let (dir, store) = temp_store();
        let playlist = store.create_playlist("测试歌单").unwrap();
        assert_eq!(playlist.provider, None);
        store
            .add_playlist_tracks(&playlist.id, &[track("1"), track("2"), track("3")])
            .unwrap();
        // 重复添加同一首不会被插入两次。
        store
            .add_playlist_tracks(&playlist.id, &[track("1")])
            .unwrap();
        let page = store
            .playlist_tracks(&playlist.id, PageRequest::default())
            .unwrap();
        assert_eq!(page.items.len(), 3);
        store.reorder_playlist_track(&playlist.id, 2, 0).unwrap();
        let page = store
            .playlist_tracks(&playlist.id, PageRequest::default())
            .unwrap();
        assert_eq!(page.items[0].id, "wy:3");
        drop(store);

        // 重新打开同一数据目录，歌单仍在。
        let reopened = Store::open(&dir).unwrap();
        assert_eq!(reopened.list_local_playlists().unwrap().len(), 1);
        let page = reopened
            .playlist_tracks(&playlist.id, PageRequest::default())
            .unwrap();
        assert_eq!(page.items.len(), 3);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn favorites_history_and_settings_roundtrip() {
        let (dir, store) = temp_store();
        store.favorite_set(&track("1"), true).unwrap();
        let liked = store
            .favorites_exist(&["wy:1".into(), "wy:2".into()])
            .unwrap();
        assert_eq!(liked.get("wy:1"), Some(&true));
        assert_eq!(liked.get("wy:2"), Some(&false));
        store.history_record(&track("1")).unwrap();
        let history = store.history_page(PageRequest::default()).unwrap();
        assert_eq!(history.items.len(), 1);

        let mut settings = store.load_settings().unwrap();
        settings.volume = 0.42;
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings().unwrap().volume, 0.42);

        store.history_clear().unwrap();
        assert_eq!(
            store
                .history_page(PageRequest::default())
                .unwrap()
                .items
                .len(),
            0
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn accounts_and_cache_index() {
        let (dir, store) = temp_store();
        let account = player_domain::Account {
            nickname: "听歌的人".into(),
            avatar_url: Some("https://example.invalid/a.png".into()),
            vip: true,
        };
        store.set_account(ProviderId::Wy, &account).unwrap();
        assert_eq!(store.account(ProviderId::Wy).unwrap(), Some(account));
        assert_eq!(store.accounts().unwrap().len(), 1);

        store
            .cache_index_upsert(&[CacheIndexEntry {
                key: "k1".into(),
                kind: "audio".into(),
                bytes: 1024,
                last_used: 1,
            }])
            .unwrap();
        assert_eq!(store.cache_index_totals("audio").unwrap(), (1024, 1));
        assert_eq!(store.cache_index_clear("audio").unwrap(), 1024);
        std::fs::remove_dir_all(dir).ok();
    }
}
