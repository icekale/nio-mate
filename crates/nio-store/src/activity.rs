//! Checkin / notification / snapshot summary repositories mirroring
//! `recordCheckinHistory`, `readCheckinHistory`, `recordNotificationToDb`,
//! `readRecentOrders` and `analyticsSummary` in `scripts/analytics-store.ts`.

use nio_core::scope::canonical_profile;
use rusqlite::params;
use serde::Serialize;
use serde_json::Value;

use crate::{Result, Store};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckinHistoryRecord {
    pub day: String,
    pub checked_in: bool,
    pub continuous_days: i64,
    pub source: String,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsSummary {
    pub profile: String,
    pub checkin_days: i64,
    pub checked_in_days: i64,
    pub last_checkin_day: Option<String>,
    pub orders: i64,
    pub snapshots: i64,
    pub notifications: i64,
    pub latest_snapshot_at: Option<i64>,
}

impl Store {
    pub fn record_checkin_history(
        &self,
        profile: Option<&str>,
        day: &str,
        checked_in: bool,
        continuous_days: i64,
        source: &str,
        at: i64,
    ) -> Result<()> {
        let who = canonical_profile(profile);
        self.conn.execute(
            "INSERT INTO checkin_records (profile, day, checked_in, continuous_days, source, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(profile, day) DO UPDATE SET
                checked_in = excluded.checked_in,
                continuous_days = excluded.continuous_days,
                source = excluded.source,
                at = excluded.at",
            params![
                who,
                day,
                if checked_in { 1 } else { 0 },
                continuous_days,
                source,
                at
            ],
        )?;
        Ok(())
    }

    /// Fills in days from NIO's own check-in calendar. A day already recorded as checked in stays
    /// untouched; a missed day turns into a checked one after a make-up check-in.
    pub fn record_checkin_calendar(
        &self,
        profile: Option<&str>,
        days: &[(&str, bool)],
        at: i64,
    ) -> Result<()> {
        let who = canonical_profile(profile);
        for (day, checked_in) in days {
            self.conn.execute(
                "INSERT INTO checkin_records (profile, day, checked_in, continuous_days, source, at)
                 VALUES (?1, ?2, ?3, 0, 'welfare_calendar', ?4)
                 ON CONFLICT(profile, day) DO UPDATE SET
                    checked_in = 1,
                    continuous_days = 0,
                    source = excluded.source,
                    at = excluded.at
                 WHERE checkin_records.checked_in = 0 AND excluded.checked_in = 1",
                params![who, day, checked_in, at],
            )?;
        }
        Ok(())
    }

    pub fn read_checkin_history(
        &self,
        profile: Option<&str>,
        limit: i64,
    ) -> Result<Vec<CheckinHistoryRecord>> {
        let who = profile.unwrap_or("local");
        let mut stmt = self.conn.prepare(
            "SELECT day, checked_in, continuous_days, source, at
             FROM checkin_records WHERE profile = ?1 ORDER BY day DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![who, limit], |row| {
            Ok(CheckinHistoryRecord {
                day: row.get(0)?,
                checked_in: row.get::<_, Option<i64>>(1)?.unwrap_or(0) == 1,
                continuous_days: row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                source: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                at: row.get::<_, Option<i64>>(4)?.unwrap_or(0),
            })
        })?;
        let mut records = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        records.reverse();
        Ok(records)
    }

    pub fn record_notification_to_db(
        &self,
        tag: &str,
        title: &str,
        body: &str,
        now: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO notifications (at, tag, title, body) VALUES (?1, ?2, ?3, ?4)",
            params![now, tag, title, body],
        )?;
        Ok(())
    }

    pub fn read_recent_orders(&self, profile: &str, limit: i64) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT json FROM orders WHERE profile = ?1 ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![profile, limit], |row| row.get::<_, String>(0))?;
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

    pub fn analytics_summary(&self, profile: &str) -> Result<AnalyticsSummary> {
        let (checkin_days, checked_in_days, last_checkin_day): (i64, i64, Option<String>) =
            self.conn.query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(CASE WHEN checked_in = 1 THEN 1 ELSE 0 END), 0),
                        MAX(day)
                 FROM checkin_records WHERE profile = ?1",
                params![profile],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
        let count = |table: &str| -> Result<i64> {
            Ok(self.conn.query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE profile = ?1"),
                params![profile],
                |row| row.get(0),
            )?)
        };
        let notifications: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM notifications", [], |row| row.get(0))?;
        let latest_snapshot_at: Option<i64> = self.conn.query_row(
            "SELECT MAX(sampled_at) FROM vehicle_snapshots WHERE profile = ?1",
            params![profile],
            |row| row.get(0),
        )?;
        Ok(AnalyticsSummary {
            profile: profile.to_string(),
            checkin_days,
            checked_in_days,
            last_checkin_day,
            orders: count("orders")?,
            snapshots: count("vehicle_snapshots")?,
            notifications,
            latest_snapshot_at: latest_snapshot_at.filter(|value| *value != 0),
        })
    }
}
