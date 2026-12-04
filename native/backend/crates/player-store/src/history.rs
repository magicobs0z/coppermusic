use crate::db::{map_err, now_ms, Store};
use player_domain::{ErrorCode, HistoryEntry, Page, PageRequest, PlayerError, PlayerResult, Track};
use rusqlite::params;

fn track_from_json(json: &str) -> PlayerResult<Track> {
    serde_json::from_str(json).map_err(|error| {
        PlayerError::new(ErrorCode::StorageCorrupt, format!("历史记录损坏: {error}"))
    })
}

impl Store {
    pub fn history_record(&self, track: &Track) -> PlayerResult<()> {
        let json = serde_json::to_string(track)
            .map_err(|error| PlayerError::internal(format!("曲目无法序列化: {error}")))?;
        self.conn()
            .execute(
                "INSERT INTO history (track_id, track_json, played_at) VALUES (?1, ?2, ?3)",
                params![track.id, json, now_ms()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn history_page(&self, page: PageRequest) -> PlayerResult<Page<HistoryEntry>> {
        let page = page.normalized();
        let conn = self.conn();
        let total: u64 = conn
            .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
            .map_err(map_err)?;
        let mut stmt = conn
            .prepare(
                "SELECT track_json, played_at FROM history ORDER BY played_at DESC, id DESC LIMIT ?1 OFFSET ?2",
            )
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![page.limit, page.offset()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
            })
            .map_err(map_err)?;
        let mut items = Vec::new();
        for row in rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_err)?
        {
            items.push(HistoryEntry {
                track: track_from_json(&row.0)?,
                played_at_epoch_ms: row.1,
            });
        }
        Ok(Page::new(items, page, Some(total)))
    }

    pub fn history_clear(&self) -> PlayerResult<()> {
        self.conn()
            .execute("DELETE FROM history", [])
            .map_err(map_err)?;
        Ok(())
    }
}
