//! One car's part of the database, for the backup file.

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Map, Value};

use crate::trip_answers::TripAnswers;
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

/// These hold what belongs to the whole account or to this installation, not to one car.
const SHARED: [&str; 2] = ["checkin_records", "global_settings"];
/// What NIO answered about the trips, from the database beside this one, see [`TripAnswers`].
const ANSWERS: &str = "answers";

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

/// These belong to the account that made them, not to where the records of the car are.
const OF_ACCOUNT: [&str; 2] = ["checkin_records", "orders"];
/// The names of rows that begin with whose they are, as in `charge:<profile>:<vehicle>:<time>`.
const NAMES: [&str; 3] = ["id", "session_id", "drive_id"];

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
    /// `account` is the one that reads the car, `profile` where its records are.
    pub fn export_vehicle(&self, profile: &str, account: &str, vehicle_id: &str) -> Result<Value> {
        // One read transaction, so that all tables show the same moment.
        let tx = self.conn.unchecked_transaction()?;
        let mut tables = Map::new();
        for table in TABLES {
            let (mut owner, columns) = columns(&tx, table)?;
            let mut sql = format!("SELECT {} FROM {table} WHERE 1", columns.join(", "));
            if table == "orders" {
                // With those that other accounts made for this car.
                sql.push_str(
                    " AND (profile = ? OR json_valid(json) AND TRIM(json ->> '$.vehicleId') = ?)",
                );
                owner.push("vehicle_id".to_string());
            } else {
                for name in &owner {
                    sql.push_str(&format!(" AND {name} = ?"));
                }
            }
            let mut stmt = tx.prepare(&sql)?;
            let whose = if OF_ACCOUNT.contains(&table) {
                account
            } else {
                profile
            };
            let mut found =
                stmt.query(params_from_iter(owner_values(&owner, whose, vehicle_id)))?;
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
        if let Some(answers) = TripAnswers::export(self, profile, vehicle_id)? {
            tables.insert(ANSWERS.to_string(), answers);
        }
        Ok(json!({
            "profile": profile, "account": account, "vehicleId": vehicle_id, "tables": tables,
        }))
    }

    /// Adds the rows of a backup and replaces those with the same key. Newer records stay.
    /// Writes everything or nothing. `left_at` is for a car that is not in the account any more: only
    /// what is about this car is taken then, because its backup may be years old, and it is listed
    /// among the former cars.
    ///
    /// The car may have been in another account then. What is not about the car stays with that one.
    pub fn import_vehicle(
        &self,
        profile: &str,
        account: &str,
        vehicle_id: &str,
        backup: &Value,
        left_at: Option<i64>,
    ) -> Result<()> {
        let Some(before) = backup["profile"]
            .as_str()
            .filter(|_| backup["vehicleId"] == vehicle_id)
        else {
            return Err(StoreError::Invalid(
                "这份备份属于另一辆车，请先登录它的账号，车还在账号里时再切换到它".to_string(),
            ));
        };
        let made_by = backup["account"].as_str().unwrap_or(before);
        let car_only = left_at.is_some() || made_by != account;
        let named = [before, profile].map(|profile| format!(":{profile}:{vehicle_id}:"));
        let answers = backup["tables"].get(ANSWERS);
        let kept = answers.map(|_| TripAnswers::beside(self)).transpose()?;
        let kept_tx = kept.as_ref().map(|kept| kept.conn.unchecked_transaction());
        let kept_tx = kept_tx.transpose()?;
        if let (Some(kept), Some(answers)) = (&kept, answers) {
            let read = kept.import(profile, vehicle_id, answers)?;
            read.ok_or_else(invalid)?;
        }
        let tx = crate::write_tx(&self.conn)?;
        for table in TABLES {
            if car_only && SHARED.contains(&table) {
                continue;
            }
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
            // The orders of the whole account are in one table.
            let order = names.iter().position(|name| *name == "json");
            let order = order.filter(|_| car_only && table == "orders");
            for row in saved["rows"].as_array().ok_or_else(invalid)? {
                let row = row.as_array().filter(|row| row.len() == names.len());
                let row = row.ok_or_else(invalid)?;
                if let Some(index) = order {
                    let order: Value = serde_json::from_str(row[index].as_str().unwrap_or(""))
                        .map_err(|_| invalid())?;
                    if order["vehicleId"].as_str() != Some(vehicle_id) {
                        continue;
                    }
                }
                let whose = match table {
                    // They stay with whoever ordered.
                    "orders" => made_by,
                    "checkin_records" => account,
                    _ => profile,
                };
                let mut values = owner_values(&owner, whose, vehicle_id);
                for (name, value) in names.iter().zip(row) {
                    values.push(match value {
                        Value::String(id) if NAMES.contains(name) => {
                            SqlValue::Text(id.replacen(&named[0], &named[1], 1))
                        }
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
        if let Some(at) = left_at {
            self.mark_left(profile, vehicle_id, at)?;
        }
        // The backup may be from before geofences could be marked as free.
        crate::energy::forget_unpriced_costs(&tx)?;
        tx.commit()?;
        if let Some(tx) = kept_tx {
            tx.commit()?;
        }
        // The backup may be from before joined trips were taken apart. Everything is restored by now:
        // when NIO's answers cannot be read here, the next start tries again.
        let _ = self.split_joined_trips();
        self.rebuild_derived(profile, vehicle_id)
    }
}
