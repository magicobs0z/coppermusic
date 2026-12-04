use crate::migrations;
use player_domain::{ErrorCode, PlayerError, PlayerResult};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const DB_FILE: &str = "player.db";

pub struct Store {
    pub(crate) conn: Mutex<Connection>,
    pub(crate) path: PathBuf,
}

impl Store {
    pub fn open(data_dir: &Path) -> PlayerResult<Self> {
        std::fs::create_dir_all(data_dir).map_err(|error| {
            PlayerError::new(
                ErrorCode::Internal,
                format!("无法创建模块数据目录: {error}"),
            )
        })?;
        let path = data_dir.join(DB_FILE);
        let mut conn = Connection::open(&path).map_err(map_err)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(map_err)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(map_err)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(map_err)?;
        migrations::apply(&mut conn).map_err(map_err)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn db_version(&self) -> u64 {
        let conn = self.conn();
        conn.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))
            .map(u64::from)
            .unwrap_or(0)
    }

    pub(crate) fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub(crate) fn map_err(error: rusqlite::Error) -> PlayerError {
    match error {
        rusqlite::Error::SqliteFailure(_, _) => {
            PlayerError::new(ErrorCode::StorageCorrupt, format!("数据库错误: {error}"))
        }
        other => PlayerError::new(ErrorCode::StorageCorrupt, format!("数据库错误: {other}")),
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
