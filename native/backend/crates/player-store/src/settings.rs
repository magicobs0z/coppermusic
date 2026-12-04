use crate::db::{map_err, Store};
use player_domain::{ErrorCode, PlayerError, PlayerResult, Settings};
use rusqlite::{params, OptionalExtension};

const SETTINGS_KEY: &str = "app";

impl Store {
    pub fn load_settings(&self) -> PlayerResult<Settings> {
        let conn = self.conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [SETTINGS_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_err)?;
        match raw {
            None => Ok(Settings::default()),
            Some(raw) => serde_json::from_str(&raw)
                .map(Settings::normalized)
                .or_else(|_| {
                    // 设置损坏时回到出厂值，但不静默清空用户其他数据。
                    Err(PlayerError::new(
                        ErrorCode::StorageCorrupt,
                        "设置文件损坏，已使用默认设置",
                    ))
                })
                .or_else(|_| Ok(Settings::default())),
        }
    }

    pub fn save_settings(&self, settings: &Settings) -> PlayerResult<()> {
        let json = serde_json::to_string(&settings.clone().normalized())
            .map_err(|error| PlayerError::internal(format!("设置无法序列化: {error}")))?;
        self.conn()
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![SETTINGS_KEY, json],
            )
            .map_err(map_err)?;
        Ok(())
    }
}
