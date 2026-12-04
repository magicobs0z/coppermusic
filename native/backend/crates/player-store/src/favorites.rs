use crate::db::{map_err, now_ms, Store};
use player_domain::{ErrorCode, Page, PageRequest, PlayerError, PlayerResult, Track};
use rusqlite::params;
use std::collections::BTreeMap;

fn track_from_json(json: &str) -> PlayerResult<Track> {
    serde_json::from_str(json).map_err(|error| {
        PlayerError::new(ErrorCode::StorageCorrupt, format!("收藏曲目损坏: {error}"))
    })
}

impl Store {
    pub fn favorites_page(&self, page: PageRequest) -> PlayerResult<Page<Track>> {
        let page = page.normalized();
        let conn = self.conn();
        let total: u64 = conn
            .query_row("SELECT COUNT(*) FROM favorites", [], |row| row.get(0))
            .map_err(map_err)?;
        let mut stmt = conn
            .prepare("SELECT track_json FROM favorites ORDER BY created_at DESC LIMIT ?1 OFFSET ?2")
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![page.limit, page.offset()], |row| {
                row.get::<_, String>(0)
            })
            .map_err(map_err)?;
        let items = rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_err)?
            .iter()
            .map(|json| track_from_json(json))
            .collect::<PlayerResult<Vec<_>>>()?;
        Ok(Page::new(items, page, Some(total)))
    }

    pub fn favorites_exist(&self, track_ids: &[String]) -> PlayerResult<BTreeMap<String, bool>> {
        let mut result = BTreeMap::new();
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT 1 FROM favorites WHERE track_id = ?1")
            .map_err(map_err)?;
        for track_id in track_ids {
            let exists = stmt
                .query_row([track_id], |_| Ok(()))
                .map(|_| true)
                .or_else(|error| match error {
                    rusqlite::Error::QueryReturnedNoRows => Ok(false),
                    other => Err(map_err(other)),
                })?;
            result.insert(track_id.clone(), exists);
        }
        Ok(result)
    }

    pub fn favorite_set(&self, track: &Track, liked: bool) -> PlayerResult<bool> {
        let conn = self.conn();
        if liked {
            let json = serde_json::to_string(track)
                .map_err(|error| PlayerError::internal(format!("曲目无法序列化: {error}")))?;
            conn.execute(
                "INSERT INTO favorites (track_id, track_json, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(track_id) DO UPDATE SET track_json = excluded.track_json",
                params![track.id, json, now_ms()],
            )
            .map_err(map_err)?;
        } else {
            conn.execute("DELETE FROM favorites WHERE track_id = ?1", [&track.id])
                .map_err(map_err)?;
        }
        Ok(liked)
    }
}
