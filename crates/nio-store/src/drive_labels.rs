//! Drive categories: set by hand, or by rules between geofences. Rules are applied when drives are
//! read, so they also cover older drives, and a category set by hand always wins.

use nio_core::parking::build_stays;
use nio_core::{match_geofence, DriveRecord, GeofenceRecord, DAY_MS};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::drive_joins::inside;
use crate::place_names::address_at;
use crate::trip_energy::ListedTrip;
use crate::trip_routes::trips_of;
use crate::{Result, Store, StoreError};

const MAX_RULES: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveRule {
    /// Geofence id; `None` matches any place.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub both_ways: bool,
    pub category: String,
}

impl DriveRule {
    pub(crate) fn matches(&self, start: Option<&str>, end: Option<&str>) -> bool {
        let side =
            |want: &Option<String>, place: Option<&str>| want.is_none() || want.as_deref() == place;
        (side(&self.from, start) && side(&self.to, end))
            || (self.both_ways && side(&self.from, end) && side(&self.to, start))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelledDrive {
    #[serde(flatten)]
    pub drive: DriveRecord,
    /// Names of the geofences the drive started and ended in.
    pub start_place: Option<String>,
    pub end_place: Option<String>,
    /// Looked up on the map, for ends outside of any geofence.
    pub start_address: Option<String>,
    pub end_address: Option<String>,
    /// `None` when nothing applies; empty when the user chose "no category".
    pub category: Option<String>,
    /// `manual` or `rule`.
    pub category_source: Option<&'static str>,
    pub note: Option<String>,
    /// Made of several drives the owner joined.
    pub joined: bool,
}

fn clean(text: &str, max: usize, error: &str) -> Result<String> {
    let text = text.trim();
    if text.chars().count() > max {
        return Err(StoreError::Invalid(error.to_string()));
    }
    Ok(text.to_string())
}

impl Store {
    pub fn labelled_drives(
        &self,
        profile: &str,
        vehicle_id: &str,
        limit: u32,
    ) -> Result<Vec<LabelledDrive>> {
        let drives = self.list_drives(profile, vehicle_id, Some(limit))?;
        let fences = self.list_geofences(profile, vehicle_id)?;
        let rules = self.drive_rules(profile, vehicle_id)?;
        let mut stmt = self.conn.prepare(
            "SELECT drive_id, category, note FROM drive_labels
             WHERE profile = ?1 AND vehicle_id = ?2",
        )?;
        let labels = stmt
            .query_map(params![profile, vehicle_id], |row| {
                Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
            })?
            .collect::<rusqlite::Result<HashMap<String, (Option<String>, Option<String>)>>>()?;
        let names = self.place_names(profile, vehicle_id)?;
        let joins = self.drive_joins(profile, vehicle_id)?;
        let oldest = drives.iter().map(|drive| drive.start_at).min();
        let trips = self.named_trips(profile, vehicle_id, oldest.unwrap_or(i64::MAX) - DAY_MS)?;
        let stays = if fences.is_empty() && names.is_empty() {
            Vec::new()
        } else {
            build_stays(&self.read_positions(profile, vehicle_id)?)
        };
        // The first driving sample can be minutes away from where the car was parked, so the
        // places come from the stays around the drive.
        let place = |(lat, lng)| -> Option<&GeofenceRecord> { match_geofence(&fences, lat, lng) };
        let address = |(lat, lng)| address_at(&names, lat, lng);
        Ok(drives
            .into_iter()
            .map(|drive| {
                let next = stays.partition_point(|stay| stay.start_at < drive.end_at);
                let before = stays[..next]
                    .last()
                    .filter(|stay| stay.end_at == Some(drive.start_at));
                let after = stays.get(next);
                let start_at = match before {
                    Some(stay) => (Some(stay.lat), Some(stay.lng)),
                    None => (drive.start_lat, drive.start_lng),
                };
                let end_at = match after {
                    Some(stay) => (Some(stay.lat), Some(stay.lng)),
                    None => (drive.end_lat, drive.end_lng),
                };
                let (start, end) = (place(start_at), place(end_at));
                let (manual, note) = labels.get(&drive.id).cloned().unwrap_or_default();
                let rule = || {
                    let id = |fence: Option<&GeofenceRecord>| fence.map(|fence| fence.id.clone());
                    let (start, end) = (id(start), id(end));
                    rules
                        .iter()
                        .find(|rule| rule.matches(start.as_deref(), end.as_deref()))
                        .map(|rule| (rule.category.clone(), "rule"))
                };
                // NIO names the building or the shop, the map service only the road.
                let first = trips
                    .0
                    .partition_point(|trip| trip.start_at < drive.start_at - DAY_MS);
                let last = trips
                    .0
                    .partition_point(|trip| trip.start_at <= drive.end_at);
                let time = (drive.start_at, drive.end_at);
                let parts = trips_of(&trips.0[first..last], time, drive.distance_km);
                let named = |trip: Option<&&ListedTrip>| trips.1.get(&trip?.id);
                let from = named(parts.first()).and_then(|ends| ends.0.clone());
                let to = named(parts.last()).and_then(|ends| ends.1.clone());
                let category = manual.map(|name| (name, "manual")).or_else(rule);
                LabelledDrive {
                    start_place: start.map(|fence| fence.name.clone()),
                    end_place: end.map(|fence| fence.name.clone()),
                    start_address: from.or_else(|| address(start_at)),
                    end_address: to.or_else(|| address(end_at)),
                    category_source: category.as_ref().map(|(_, source)| *source),
                    category: category.map(|(name, _)| name),
                    note,
                    joined: joins.iter().any(|join| inside(&drive, *join)),
                    drive,
                }
            })
            .collect())
    }

    /// `category: None` hands the drive back to the rules. Returns false for an unknown drive.
    pub fn save_drive_label(
        &self,
        profile: &str,
        vehicle_id: &str,
        drive_id: &str,
        category: Option<&str>,
        note: Option<&str>,
        now: i64,
    ) -> Result<bool> {
        if self
            .get_drive_detail(profile, vehicle_id, drive_id)?
            .is_none()
        {
            return Ok(false);
        }
        let category = category
            .map(|text| clean(text, 20, "分类最多 20 个字"))
            .transpose()?;
        let note = note
            .map(|text| clean(text, 200, "备注最多 200 个字"))
            .transpose()?
            .filter(|text| !text.is_empty());
        self.conn.execute(
            "INSERT INTO drive_labels (drive_id, profile, vehicle_id, category, note, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(drive_id) DO UPDATE SET
                category = excluded.category, note = excluded.note,
                updated_at = excluded.updated_at",
            params![drive_id, profile, vehicle_id, category, note, now],
        )?;
        Ok(true)
    }

    /// Sets the category of several drives at once and keeps their notes; `None` hands them back
    /// to the rules. Drives that no longer exist are left out. Returns how many were set.
    pub fn save_drive_categories(
        &self,
        profile: &str,
        vehicle_id: &str,
        drive_ids: &[String],
        category: Option<&str>,
        now: i64,
    ) -> Result<usize> {
        let category = category
            .map(|text| clean(text, 20, "分类最多 20 个字"))
            .transpose()?;
        let tx = self.conn.unchecked_transaction()?;
        let mut saved = 0;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO drive_labels (drive_id, profile, vehicle_id, category, updated_at)
                 SELECT id, profile, vehicle_id, ?4, ?5 FROM drives
                 WHERE id = ?1 AND profile = ?2 AND vehicle_id = ?3
                 ON CONFLICT(drive_id) DO UPDATE SET
                    category = excluded.category, updated_at = excluded.updated_at",
            )?;
            for id in drive_ids {
                saved += stmt.execute(params![id, profile, vehicle_id, category, now])?;
            }
        }
        tx.commit()?;
        Ok(saved)
    }

    pub fn drive_rules(&self, profile: &str, vehicle_id: &str) -> Result<Vec<DriveRule>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT rules FROM drive_rules WHERE profile = ?1 AND vehicle_id = ?2",
                params![profile, vehicle_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn save_drive_rules(
        &self,
        profile: &str,
        vehicle_id: &str,
        rules: Vec<DriveRule>,
        now: i64,
    ) -> Result<Vec<DriveRule>> {
        let invalid = || StoreError::Invalid("分类规则无效".to_string());
        if rules.len() > MAX_RULES {
            return Err(invalid());
        }
        let rules = rules
            .into_iter()
            .map(|rule| {
                let category = clean(&rule.category, 20, "分类最多 20 个字")?;
                if category.is_empty() {
                    return Err(StoreError::Invalid("请填写规则的分类".to_string()));
                }
                Ok(DriveRule { category, ..rule })
            })
            .collect::<Result<Vec<_>>>()?;
        let text = serde_json::to_string(&rules).map_err(|_| invalid())?;
        self.conn.execute(
            "INSERT INTO drive_rules (profile, vehicle_id, rules, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(profile, vehicle_id) DO UPDATE SET
                rules = excluded.rules, updated_at = excluded.updated_at",
            params![profile, vehicle_id, text, now],
        )?;
        Ok(rules)
    }
}
