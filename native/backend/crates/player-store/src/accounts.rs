use crate::db::{map_err, now_ms, Store};
use player_domain::{Account, ErrorCode, PlayerError, PlayerResult, ProviderId};
use rusqlite::{params, OptionalExtension};
use std::collections::BTreeMap;

impl Store {
    pub fn accounts(&self) -> PlayerResult<BTreeMap<ProviderId, Account>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare("SELECT provider, account_json FROM accounts")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(map_err)?;
        let mut accounts = BTreeMap::new();
        for row in rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(map_err)?
        {
            let Some(provider) = ProviderId::parse(&row.0) else {
                continue;
            };
            let account = serde_json::from_str(&row.1).map_err(|error| {
                PlayerError::new(ErrorCode::StorageCorrupt, format!("账号信息损坏: {error}"))
            })?;
            accounts.insert(provider, account);
        }
        Ok(accounts)
    }

    pub fn account(&self, provider: ProviderId) -> PlayerResult<Option<Account>> {
        let conn = self.conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT account_json FROM accounts WHERE provider = ?1",
                [provider.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_err)?;
        match raw {
            None => Ok(None),
            Some(raw) => serde_json::from_str(&raw).map(Some).map_err(|error| {
                PlayerError::new(ErrorCode::StorageCorrupt, format!("账号信息损坏: {error}"))
            }),
        }
    }

    pub fn set_account(&self, provider: ProviderId, account: &Account) -> PlayerResult<()> {
        let json = serde_json::to_string(account)
            .map_err(|error| PlayerError::internal(format!("账号信息无法序列化: {error}")))?;
        self.conn()
            .execute(
                "INSERT INTO accounts (provider, account_json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(provider) DO UPDATE SET
                    account_json = excluded.account_json, updated_at = excluded.updated_at",
                params![provider.as_str(), json, now_ms()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn remove_account(&self, provider: ProviderId) -> PlayerResult<()> {
        self.conn()
            .execute(
                "DELETE FROM accounts WHERE provider = ?1",
                [provider.as_str()],
            )
            .map_err(map_err)?;
        Ok(())
    }
}
