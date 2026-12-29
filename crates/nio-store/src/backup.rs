//! One car's part of the database, for the backup file.

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};

use crate::{Result, Store, StoreError};

/// Trips, vehicle states and software versions are left out: they are rebuilt from the positions.
const TABLES: [&str; 15] = [
    "positions",
    "vehicle_snapshots",
    "vehicle_daily",
    "energy_sessions",
    "energy_samples",
    "geofences",
    "geofence_rules",
    "drive_labels",
    "drive_rules",
    "trip_energy",
    "vehicle_documents",
    "car_settings",
    "global_settings",
    "checkin_records",
    "orders",
];

fn invalid() -> StoreError {
    StoreError::Invalid("备份里的数据库内容无效，没有恢复任何数据".to_string())
}

/// The columns that say whose row it is, and all others.
fn columns(conn: &Connection, table: &str) -> Result<(Vec<String>, Vec<String>)> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?;
    let names = stmt
        .query_map([table], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names
        .into_iter()
        .partition(|name| name == "profile" || name == "vehicle_id"))
}

fn owner_values(owner: &[String], profile: &str, vehicle_id: &str) -> Vec<SqlValue> {
    let value = |name: &String| {
        if name == "profile" {
            profile
        } else {
            vehicle_id
        }
    };
    owner
        .iter()
        .map(|name| SqlValue::Text(value(name).to_string()))
        .collect()
}

impl Store {
    pub fn export_vehicle(&self, profile: &str, vehicle_id: &str) -> Result<Value> {
        // One read transaction, so that all tables show the same moment.
        let tx = self.conn.unchecked_transaction()?;
        let mut tables = Map::new();
        for table in TABLES {
            let (owner, columns) = columns(&tx, table)?;
            let mut sql = format!("SELECT {} FROM {table} WHERE 1", columns.join(", "));
            for name in &owner {
                sql.push_str(&format!(" AND {name} = ?"));
            }
            let mut stmt = tx.prepare(&sql)?;
            let mut found =
                stmt.query(params_from_iter(owner_values(&owner, profile, vehicle_id)))?;
            let mut rows = Vec::new();
            while let Some(row) = found.next()? {
                let mut out = Vec::with_capacity(columns.len());
                for index in 0..columns.len() {
                    out.push(match row.get_ref(index)? {
                        ValueRef::Integer(value) => json!(value),
                        ValueRef::Real(value) => json!(value),
                        ValueRef::Text(value) => json!(String::from_utf8_lossy(value)),
                        ValueRef::Null | ValueRef::Blob(_) => Value::Null,
                    });
                }
                rows.push(Value::Array(out));
            }
            if !rows.is_empty() {
                tables.insert(table.to_string(), json!({"columns": columns, "rows": rows}));
            }
        }
        Ok(json!({"profile": profile, "vehicleId": vehicle_id, "tables": tables}))
    }

    /// Adds the rows of a backup and replaces those with the same key. Newer records stay.
    /// Writes everything or nothing.
    pub fn import_vehicle(&self, profile: &str, vehicle_id: &str, backup: &Value) -> Result<()> {
        if backup["profile"] != profile || backup["vehicleId"] != vehicle_id {
            return Err(StoreError::Invalid(
                "这份备份属于另一辆车，请先切换到对应的账号和车辆".to_string(),
            ));
        }
        let tx = self.conn.unchecked_transaction()?;
        for table in TABLES {
            let Some(saved) = backup["tables"].get(table) else {
                continue;
            };
            let (owner, known) = columns(&tx, table)?;
            let names: Vec<&str> = saved["columns"]
                .as_array()
                .and_then(|list| list.iter().map(Value::as_str).collect())
                .ok_or_else(invalid)?;
            if names.iter().any(|name| !known.iter().any(|k| k == name)) {
                return Err(invalid());
            }
            let all: Vec<&str> = owner
                .iter()
                .map(String::as_str)
                .chain(names.clone())
                .collect();
            let mut insert = tx.prepare(&format!(
                "INSERT OR REPLACE INTO {table} ({}) VALUES ({})",
                all.join(", "),
                vec!["?"; all.len()].join(", "),
            ))?;
            for row in saved["rows"].as_array().ok_or_else(invalid)? {
                let row = row.as_array().filter(|row| row.len() == names.len());
                let mut values = owner_values(&owner, profile, vehicle_id);
                for value in row.ok_or_else(invalid)? {
                    values.push(match value {
                        Value::Null => SqlValue::Null,
                        Value::String(text) => SqlValue::Text(text.clone()),
                        Value::Number(number) => match number.as_i64() {
                            Some(whole) => SqlValue::Integer(whole),
                            None => SqlValue::Real(number.as_f64().ok_or_else(invalid)?),
                        },
                        _ => return Err(invalid()),
                    });
                }
                insert
                    .execute(params_from_iter(values))
                    .map_err(|_| invalid())?;
            }
        }
        tx.commit()?;
        self.rebuild_derived(profile, vehicle_id)
    }
}
