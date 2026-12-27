//! Drives the owner joined into one, for example around a short stop. Only the start times of the
//! later parts are kept; the drives themselves are derived from the positions again.

use nio_core::DriveRecord;
use rusqlite::params;

use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "drive_joins";
const MAX_STOP_MS: i64 = 3 * 60 * 60 * 1000;

impl Store {
    pub(crate) fn drive_joins(&self, profile: &str, vehicle_id: &str) -> Result<Vec<i64>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    fn save_drive_joins(
        &self,
        profile: &str,
        vehicle_id: &str,
        joins: &[i64],
        now: i64,
    ) -> Result<()> {
        let value = serde_json::json!(joins);
        let value = (!joins.is_empty()).then_some(&value);
        self.write_document(profile, vehicle_id, DOCUMENT, value, now)?;
        self.rebuild_derived(profile, vehicle_id)
    }

    /// Joins a drive to the one before it and returns the id of the result.
    pub fn join_drive(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
        now: i64,
    ) -> Result<Option<String>> {
        let drives = self.list_drives(profile, vehicle_id, Some(100_000))?;
        let Some(index) = drives.iter().position(|drive| drive.id == id) else {
            return Ok(None);
        };
        let refuse = |reason: &str| Err(StoreError::Invalid(reason.to_string()));
        // Newest first.
        let Some(before) = drives.get(index + 1) else {
            return refuse("前面没有可以合并的行程");
        };
        let start_at = drives[index].start_at;
        if start_at - before.end_at > MAX_STOP_MS {
            return refuse("两次行程间隔超过 3 小时，不能合并");
        }
        let charges: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2
               AND start_at < ?4 AND COALESCE(end_at, start_at) >= ?3",
            params![profile, vehicle_id, before.end_at, start_at],
            |row| row.get(0),
        )?;
        if charges > 0 {
            return refuse("两次行程之间有充电或换电，不能合并");
        }
        let result = before.id.clone();
        let mut joins = self.drive_joins(profile, vehicle_id)?;
        joins.push(start_at);
        self.save_drive_joins(profile, vehicle_id, &joins, now)?;
        Ok(Some(result))
    }

    /// Takes a joined drive apart again. Returns false for an unknown drive.
    pub fn split_drive(&self, profile: &str, vehicle_id: &str, id: &str, now: i64) -> Result<bool> {
        let Some(found) = self.get_drive_detail(profile, vehicle_id, id)? else {
            return Ok(false);
        };
        let joins = self.drive_joins(profile, vehicle_id)?;
        let rest: Vec<i64> = joins
            .iter()
            .copied()
            .filter(|join| !inside(&found.drive, *join))
            .collect();
        if rest.len() != joins.len() {
            self.save_drive_joins(profile, vehicle_id, &rest, now)?;
        }
        Ok(true)
    }
}

pub(crate) fn inside(drive: &DriveRecord, join: i64) -> bool {
    join > drive.start_at && join <= drive.end_at
}
