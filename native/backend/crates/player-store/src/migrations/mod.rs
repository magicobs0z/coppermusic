use rusqlite::Connection;

/// 按 `PRAGMA user_version` 递增应用迁移；每个迁移整体成功才提交。
pub fn apply(conn: &mut Connection) -> rusqlite::Result<()> {
    const MIGRATIONS: &[&str] = &[include_str!("0001_init.sql")];
    let current: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let version = index as u32 + 1;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}
