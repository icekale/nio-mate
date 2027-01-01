//! Orders repository mirroring `recordOrdersToDb` / `loadProfileSwapOrders` in
//! `scripts/analytics-store.ts` and `scripts/energy-log.ts`.

use std::collections::BTreeSet;

use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use crate::{Result, Store};

pub(crate) fn order_no_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn number(order: &Value) -> Option<String> {
    order_no_text(&order["orderNo"])
}

fn created_at_value(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|number| number as i64))
}

impl Store {
    /// `recordOrdersToDb`: upsert each order object keyed by `(profile, order_no)`.
    pub fn record_orders_to_db(&self, profile: &str, orders: &[Value], now: i64) -> Result<usize> {
        let who = if profile.is_empty() { "local" } else { profile };
        let mut stmt = self.conn.prepare(
            "INSERT INTO orders (profile, order_no, created_at, json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(profile, order_no) DO UPDATE SET
                created_at = excluded.created_at,
                json = excluded.json,
                updated_at = excluded.updated_at",
        )?;
        let mut written = 0usize;
        for order in orders {
            let Some(order_no) = order.get("orderNo").and_then(order_no_text) else {
                continue;
            };
            if order_no.is_empty() {
                continue;
            }
            let created_at = created_at_value(order.get("createTime"));
            let json = serde_json::to_string(order)
                .map_err(|err| crate::StoreError::Invalid(err.to_string()))?;
            stmt.execute(params![who, order_no, created_at, json, now])?;
            written += 1;
        }
        Ok(written)
    }

    /// Rows from `orders` for one profile as parsed JSON, ordered by `created_at DESC`;
    /// corrupt rows are skipped like `loadProfileSwapOrders`.
    pub(crate) fn load_profile_orders(&self, profile: &str) -> Result<Vec<Value>> {
        let sql = "SELECT json FROM orders WHERE profile = ?1 ORDER BY created_at DESC";
        self.load_orders(sql, &[&profile])
    }

    pub(crate) fn load_orders(
        &self,
        sql: &str,
        asked: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(asked, |row| row.get::<_, String>(0))?;
        let mut orders = Vec::new();
        for row in rows {
            let raw = row?;
            if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                if parsed.is_object() {
                    orders.push(parsed);
                }
            }
        }
        Ok(orders)
    }

    /// What other accounts than `profile` ordered for this car, newest first. The accounts it was in
    /// before or is in now have orders of their own, while its records are in one place.
    pub fn orders_elsewhere(&self, profile: &str, vehicle_id: &str) -> Result<Vec<Value>> {
        let sql = "SELECT json FROM orders WHERE profile <> ?1 AND json_valid(json)
                     AND TRIM(json ->> '$.vehicleId') = ?2 ORDER BY created_at DESC";
        self.load_orders(sql, &[&profile, &vehicle_id])
    }

    /// What anybody ordered for this car, newest first and each order once.
    pub fn orders_naming(&self, vehicle_id: &str) -> Result<Vec<Value>> {
        let mut orders = self.orders_elsewhere("", vehicle_id)?;
        let mut known = BTreeSet::new();
        orders.retain(|order| known.insert(number(order)));
        Ok(orders)
    }

    /// The orders of the account that keeps the records of this car, and those that other accounts
    /// made for it. Newest first.
    pub(crate) fn orders_for_car(&self, profile: &str, vehicle_id: &str) -> Result<Vec<Value>> {
        let mut orders = self.load_profile_orders(profile)?;
        let others = self.orders_elsewhere(profile, vehicle_id)?;
        if !others.is_empty() {
            let mut known: BTreeSet<_> = orders.iter().map(number).collect();
            orders.extend(
                others
                    .into_iter()
                    .filter(|order| known.insert(number(order))),
            );
            let at = |order: &Value| created_at_value(order.get("createTime"));
            orders.sort_by_key(|order| std::cmp::Reverse(at(order)));
        }
        Ok(orders)
    }

    /// Everybody with orders, `first` ahead.
    pub(crate) fn order_accounts(&self, first: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT DISTINCT profile FROM orders")?;
        let found = stmt.query_map([], |row| row.get(0))?;
        let mut found = found.collect::<rusqlite::Result<Vec<String>>>()?;
        found.sort_by_key(|profile| profile != first);
        Ok(found)
    }

    /// One order, whichever of these accounts has it.
    pub(crate) fn order_of(&self, accounts: &[String], number: &str) -> Result<Option<String>> {
        let sql = "SELECT json FROM orders WHERE profile = ?1 AND order_no = ?2";
        let mut stmt = self.conn.prepare_cached(sql)?;
        for profile in accounts {
            let found = stmt.query_row(params![profile, number], |row| row.get(0));
            if let Some(order) = found.optional()? {
                return Ok(Some(order));
            }
        }
        Ok(None)
    }

    /// Whether this account made the order; NIO shows its details to nobody else.
    pub fn has_order(&self, profile: &str, number: &str) -> Result<bool> {
        Ok(self.order_of(&[profile.to_string()], number)?.is_some())
    }
}
