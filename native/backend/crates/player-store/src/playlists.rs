use crate::db::{map_err, now_ms, Store};
use player_domain::{
    ErrorCode, Page, PageRequest, PlayerError, PlayerResult, PlaylistId, PlaylistSummary, Track,
};
use rusqlite::{params, OptionalExtension};

fn local_id(value: &str) -> PlayerResult<String> {
    match PlaylistId::parse(value) {
        Some(PlaylistId::Local(id)) => Ok(PlaylistId::local(id).to_string()),
        _ => Err(PlayerError::invalid_param("不是有效的本地歌单 ID")),
    }
}

fn track_from_json(json: &str) -> PlayerResult<Track> {
    serde_json::from_str(json).map_err(|error| {
        PlayerError::new(ErrorCode::StorageCorrupt, format!("歌单曲目损坏: {error}"))
    })
}

impl Store {
    fn playlist_summary(&self, playlist_id: &str) -> PlayerResult<PlaylistSummary> {
        let conn = self.conn();
        let (id, name, count): (String, String, u64) = conn
            .query_row(
                "SELECT p.id, p.name,
                        (SELECT COUNT(*) FROM playlist_tracks t WHERE t.playlist_id = p.id)
                 FROM playlists p WHERE p.id = ?1",
                [playlist_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(map_err)?
            .ok_or_else(|| PlayerError::not_found("歌单不存在"))?;
        Ok(PlaylistSummary {
            id,
            provider: None,
            name,
            cover_url: String::new(),
            track_count: count,
            creator: None,
        })
    }

    pub fn list_local_playlists(&self) -> PlayerResult<Vec<PlaylistSummary>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT p.id, p.name,
                        (SELECT COUNT(*) FROM playlist_tracks t WHERE t.playlist_id = p.id)
                 FROM playlists p ORDER BY p.created_at ASC",
            )
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(PlaylistSummary {
                    id: row.get(0)?,
                    provider: None,
                    name: row.get(1)?,
                    cover_url: String::new(),
                    track_count: row.get(2)?,
                    creator: None,
                })
            })
            .map_err(map_err)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(map_err)
    }

    pub fn create_playlist(&self, name: &str) -> PlayerResult<PlaylistSummary> {
        let name = name.trim();
        if name.is_empty() {
            return Err(PlayerError::invalid_param("歌单名不能为空"));
        }
        let id = PlaylistId::local(uuid::Uuid::new_v4().to_string()).to_string();
        let now = now_ms();
        self.conn()
            .execute(
                "INSERT INTO playlists (id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
                params![id, name, now],
            )
            .map_err(map_err)?;
        self.playlist_summary(&id)
    }

    pub fn rename_playlist(&self, playlist_id: &str, name: &str) -> PlayerResult<PlaylistSummary> {
        let id = local_id(playlist_id)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(PlayerError::invalid_param("歌单名不能为空"));
        }
        let changed = self
            .conn()
            .execute(
                "UPDATE playlists SET name = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, name, now_ms()],
            )
            .map_err(map_err)?;
        if changed == 0 {
            return Err(PlayerError::not_found("歌单不存在"));
        }
        self.playlist_summary(&id)
    }

    pub fn delete_playlist(&self, playlist_id: &str) -> PlayerResult<()> {
        let id = local_id(playlist_id)?;
        let changed = self
            .conn()
            .execute("DELETE FROM playlists WHERE id = ?1", [id])
            .map_err(map_err)?;
        if changed == 0 {
            return Err(PlayerError::not_found("歌单不存在"));
        }
        Ok(())
    }

    pub fn playlist_tracks(
        &self,
        playlist_id: &str,
        page: PageRequest,
    ) -> PlayerResult<Page<Track>> {
        let id = local_id(playlist_id)?;
        let page = page.normalized();
        let conn = self.conn();
        let total: u64 = conn
            .query_row(
                "SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?1",
                [&id],
                |row| row.get(0),
            )
            .map_err(map_err)?;
        if total == 0
            && !conn
                .query_row("SELECT 1 FROM playlists WHERE id = ?1", [&id], |row| {
                    row.get::<_, i64>(0)
                })
                .optional()
                .map_err(map_err)?
                .is_some()
        {
            return Err(PlayerError::not_found("歌单不存在"));
        }
        let mut stmt = conn
            .prepare(
                "SELECT track_json FROM playlist_tracks
                 WHERE playlist_id = ?1 ORDER BY position ASC LIMIT ?2 OFFSET ?3",
            )
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params![id, page.limit, page.offset()], |row| {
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

    pub fn add_playlist_tracks(
        &self,
        playlist_id: &str,
        tracks: &[Track],
    ) -> PlayerResult<PlaylistSummary> {
        let id = local_id(playlist_id)?;
        if tracks.is_empty() {
            return Ok(self.playlist_summary(&id)?);
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(map_err)?;
        let exists: Option<i64> = tx
            .query_row("SELECT 1 FROM playlists WHERE id = ?1", [&id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(map_err)?;
        if exists.is_none() {
            return Err(PlayerError::not_found("歌单不存在"));
        }
        for track in tracks {
            let next: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_tracks WHERE playlist_id = ?1",
                    [&id],
                    |row| row.get(0),
                )
                .map_err(map_err)?;
            let json = serde_json::to_string(track)
                .map_err(|error| PlayerError::internal(format!("曲目无法序列化: {error}")))?;
            tx.execute(
                "INSERT OR IGNORE INTO playlist_tracks (playlist_id, position, track_id, track_json)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, next, track.id, json],
            )
            .map_err(map_err)?;
        }
        tx.execute(
            "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        drop(conn);
        self.playlist_summary(&id)
    }

    pub fn remove_playlist_tracks(
        &self,
        playlist_id: &str,
        track_ids: &[String],
    ) -> PlayerResult<PlaylistSummary> {
        let id = local_id(playlist_id)?;
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(map_err)?;
        let exists: Option<i64> = tx
            .query_row("SELECT 1 FROM playlists WHERE id = ?1", [&id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(map_err)?;
        if exists.is_none() {
            return Err(PlayerError::not_found("歌单不存在"));
        }
        for track_id in track_ids {
            tx.execute(
                "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
                params![id, track_id],
            )
            .map_err(map_err)?;
        }
        renumber(&tx, &id)?;
        tx.execute(
            "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        drop(conn);
        self.playlist_summary(&id)
    }

    pub fn reorder_playlist_track(
        &self,
        playlist_id: &str,
        from: usize,
        to: usize,
    ) -> PlayerResult<PlaylistSummary> {
        let id = local_id(playlist_id)?;
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(map_err)?;
        let mut ids: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position ASC")
                .map_err(map_err)?;
            let rows = stmt
                .query_map([&id], |row| row.get::<_, String>(0))
                .map_err(map_err)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(map_err)?
        };
        if from >= ids.len() || to >= ids.len() {
            return Err(PlayerError::invalid_param("排序下标超出歌单长度"));
        }
        let moved = ids.remove(from);
        ids.insert(to, moved);
        // 先把位置整体挪开，避免与主键 (playlist_id, position) 冲突。
        tx.execute(
            "UPDATE playlist_tracks SET position = position + 1000000 WHERE playlist_id = ?1",
            [&id],
        )
        .map_err(map_err)?;
        for (position, track_id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE playlist_tracks SET position = ?3 WHERE playlist_id = ?1 AND track_id = ?2",
                params![id, track_id, position as i64],
            )
            .map_err(map_err)?;
        }
        tx.execute(
            "UPDATE playlists SET updated_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        drop(conn);
        self.playlist_summary(&id)
    }
}

fn renumber(tx: &rusqlite::Transaction<'_>, playlist_id: &str) -> PlayerResult<()> {
    let ids: Vec<String> = {
        let mut stmt = tx
            .prepare(
                "SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position ASC",
            )
            .map_err(map_err)?;
        let rows = stmt
            .query_map([playlist_id], |row| row.get::<_, String>(0))
            .map_err(map_err)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_err)?
    };
    tx.execute(
        "UPDATE playlist_tracks SET position = position + 1000000 WHERE playlist_id = ?1",
        [playlist_id],
    )
    .map_err(map_err)?;
    for (position, track_id) in ids.iter().enumerate() {
        tx.execute(
            "UPDATE playlist_tracks SET position = ?3 WHERE playlist_id = ?1 AND track_id = ?2",
            params![playlist_id, track_id, position as i64],
        )
        .map_err(map_err)?;
    }
    Ok(())
}
