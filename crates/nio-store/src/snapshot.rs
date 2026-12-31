//! The whole database as one file, for the automatic backup.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::{Result, Store, StoreError, SCHEMA_VERSION};

impl Store {
    /// Copies everything as it is at one moment, while others go on writing. `file` must not exist.
    pub fn snapshot(&self, file: &Path) -> Result<()> {
        let name = file.to_string_lossy();
        self.connection().execute("VACUUM INTO ?1", [&*name])?;
        Ok(())
    }
}

/// Whether this file is an undamaged database that this version can read.
pub fn check_snapshot(file: &Path) -> Result<()> {
    let conn = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let found: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if found != "ok" {
        return Err(StoreError::Invalid(format!("数据库已损坏：{found}")));
    }
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        let message = "这份备份来自更新的版本，请先更新 NIO Mate";
        return Err(StoreError::Invalid(message.to_string()));
    }
    Ok(())
}
