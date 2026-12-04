use crate::db::{map_err, now_ms, Store};
use player_domain::PlayerResult;
use rusqlite::params;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheIndexEntry {
    pub key: String,
    /// `audio` 或 `cover`。
    pub kind: String,
    pub bytes: u64,
    pub last_used: u64,
}

impl Store {
    pub fn cache_index_upsert(&self, entries: &[CacheIndexEntry]) -> PlayerResult<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(map_err)?;
        for entry in entries {
            tx.execute(
                "INSERT INTO cache_index (key, kind, bytes, last_used) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(key) DO UPDATE SET
                    kind = excluded.kind, bytes = excluded.bytes, last_used = excluded.last_used",
                params![
                    entry.key,
                    entry.kind,
                    entry.bytes as i64,
                    entry.last_used.max(now_ms()) as i64
                ],
            )
            .map_err(map_err)?;
        }
        tx.commit().map_err(map_err)?;
        Ok(())
    }

    pub fn cache_index_touch(&self, key: &str) -> PlayerResult<()> {
        self.conn()
            .execute(
                "UPDATE cache_index SET last_used = ?2 WHERE key = ?1",
                params![key, now_ms() as i64],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn cache_index_remove(&self, keys: &[String]) -> PlayerResult<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(map_err)?;
        for key in keys {
            tx.execute("DELETE FROM cache_index WHERE key = ?1", [key])
                .map_err(map_err)?;
        }
        tx.commit().map_err(map_err)?;
        Ok(())
    }

    pub fn cache_index_totals(&self, kind: &str) -> PlayerResult<(u64, u64)> {
        let conn = self.conn();
        let (bytes, count): (u64, u64) = conn
            .query_row(
                "SELECT COALESCE(SUM(bytes), 0), COUNT(*) FROM cache_index WHERE kind = ?1",
                [kind],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(map_err)?;
        Ok((bytes, count))
    }

    pub fn cache_index_clear(&self, kind: &str) -> PlayerResult<u64> {
        let conn = self.conn();
        let bytes: u64 = conn
            .query_row(
                "SELECT COALESCE(SUM(bytes), 0) FROM cache_index WHERE kind = ?1",
                [kind],
                |row| row.get(0),
            )
            .map_err(map_err)?;
        let sql = if kind == "all" {
            "DELETE FROM cache_index"
        } else {
            "DELETE FROM cache_index WHERE kind = ?1"
        };
        if kind == "all" {
            conn.execute(sql, []).map_err(map_err)?;
        } else {
            conn.execute(sql, [kind]).map_err(map_err)?;
        }
        Ok(bytes)
    }

    pub fn cache_index_entries(&self) -> PlayerResult<Vec<CacheIndexEntry>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT key, kind, bytes, last_used FROM cache_index ORDER BY last_used ASC")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(CacheIndexEntry {
                    key: row.get(0)?,
                    kind: row.get(1)?,
                    bytes: row.get::<_, i64>(2)?.max(0) as u64,
                    last_used: row.get::<_, i64>(3)?.max(0) as u64,
                })
            })
            .map_err(map_err)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(map_err)
    }
}
