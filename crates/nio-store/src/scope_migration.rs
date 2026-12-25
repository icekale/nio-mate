//! Legacy `account` -> `default` scope migration (`docs/contracts/scope.md` §6).
//!
//! Dry-run reports legacy rows and primary/unique-key conflicts without writing.
//! Apply refuses to run when conflicts exist, then updates `vehicle_id = 'account'`
//! to `'default'` inside one transaction and is idempotent on repeat runs.

use std::path::Path;

use rusqlite::{params, Connection, OpenFlags};
use serde::Serialize;

use crate::{Result, StoreError};

struct ScopeTable {
    name: &'static str,
    /// Column participating in a scope-scoped unique key, when applicable.
    key_column: Option<&'static str>,
    /// Table primary key is `(profile, vehicle_id)`.
    scope_pk: bool,
}

const SCOPE_TABLES: &[ScopeTable] = &[
    ScopeTable {
        name: "vehicle_snapshots",
        key_column: Some("sampled_at"),
        scope_pk: true,
    },
    ScopeTable {
        name: "vehicle_daily",
        key_column: Some("day"),
        scope_pk: true,
    },
    ScopeTable {
        name: "positions",
        key_column: Some("sampled_at"),
        scope_pk: true,
    },
    ScopeTable {
        name: "drives",
        key_column: Some("start_at"),
        scope_pk: false,
    },
    ScopeTable {
        name: "vehicle_states",
        key_column: None,
        scope_pk: false,
    },
    ScopeTable {
        name: "software_updates",
        key_column: None,
        scope_pk: false,
    },
    ScopeTable {
        name: "car_settings",
        key_column: None,
        scope_pk: true,
    },
    ScopeTable {
        name: "energy_sessions",
        key_column: Some("order_no"),
        scope_pk: false,
    },
    ScopeTable {
        name: "energy_samples",
        key_column: None,
        scope_pk: false,
    },
    ScopeTable {
        name: "geofences",
        key_column: None,
        scope_pk: false,
    },
    ScopeTable {
        name: "energy_backfill_state",
        key_column: None,
        scope_pk: true,
    },
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeMigrationTable {
    pub table: String,
    pub account_rows: u64,
    pub conflicts: u64,
    pub migrated_rows: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeMigrationReport {
    pub database: String,
    pub apply: bool,
    pub total_account_rows: u64,
    pub total_conflicts: u64,
    pub migrated_rows: u64,
    pub tables: Vec<ScopeMigrationTable>,
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![table],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn count_conflicts(conn: &Connection, spec: &ScopeTable) -> Result<u64> {
    let sql = if let Some(column) = spec.key_column {
        format!(
            "SELECT COUNT(*) FROM {table} a
             WHERE a.vehicle_id = 'account' AND a.{column} IS NOT NULL
               AND EXISTS (
                 SELECT 1 FROM {table} d
                 WHERE d.profile = a.profile AND d.vehicle_id = 'default'
                   AND d.{column} = a.{column}
               )",
            table = spec.name,
            column = column
        )
    } else if spec.scope_pk {
        format!(
            "SELECT COUNT(*) FROM {table} a
             WHERE a.vehicle_id = 'account'
               AND EXISTS (
                 SELECT 1 FROM {table} d
                 WHERE d.profile = a.profile AND d.vehicle_id = 'default'
               )",
            table = spec.name
        )
    } else {
        return Ok(0);
    };
    let count: i64 = conn.query_row(&sql, [], |row| row.get(0))?;
    Ok(count as u64)
}

/// Inspect or migrate legacy `vehicle_id = 'account'` rows in `db_path`.
pub fn migrate_legacy_scope(db_path: &Path, apply: bool) -> Result<ScopeMigrationReport> {
    if !db_path.exists() {
        return Err(StoreError::Invalid(format!(
            "数据库不存在: {}",
            db_path.display()
        )));
    }
    let mut conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    if !apply {
        conn.execute_batch("PRAGMA query_only = ON;")?;
    }

    let mut present = Vec::new();
    for spec in SCOPE_TABLES {
        if table_exists(&conn, spec.name)? {
            present.push(spec);
        }
    }

    let mut tables = Vec::new();
    let mut total_account_rows = 0u64;
    let mut total_conflicts = 0u64;
    for spec in &present {
        let account_rows: i64 = conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM {} WHERE vehicle_id = 'account'",
                spec.name
            ),
            [],
            |row| row.get(0),
        )?;
        let conflicts = count_conflicts(&conn, spec)?;
        let account_rows = account_rows as u64;
        total_account_rows += account_rows;
        total_conflicts += conflicts;
        tables.push(ScopeMigrationTable {
            table: spec.name.to_string(),
            account_rows,
            conflicts,
            migrated_rows: 0,
        });
    }

    let mut migrated_rows = 0u64;
    if apply {
        if total_conflicts > 0 {
            return Err(StoreError::Invalid(format!(
                "作用域回填存在 {total_conflicts} 条主键/唯一键冲突，未修改数据库"
            )));
        }
        let tx = conn.transaction()?;
        for spec in &present {
            let changed = tx.execute(
                &format!(
                    "UPDATE {} SET vehicle_id = 'default' WHERE vehicle_id = 'account'",
                    spec.name
                ),
                [],
            )?;
            migrated_rows += changed as u64;
            if let Some(entry) = tables.iter_mut().find(|entry| entry.table == spec.name) {
                entry.migrated_rows = changed as u64;
            }
        }
        tx.commit()?;
    }

    Ok(ScopeMigrationReport {
        database: db_path.display().to_string(),
        apply,
        total_account_rows,
        total_conflicts,
        migrated_rows,
        tables,
    })
}
