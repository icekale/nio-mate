//! How far a car drove, and how often it parked, with NIO's driving assistance, and the milestones
//! NIO gives for that. NIO adds everything up itself and counts a day on the next one.

use std::collections::BTreeMap;

use nio_core::{day_bounds_from_key, local_day_key, shift_month, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::{Result, Store};

const DOCUMENT: &str = "assisted_driving";
const TODAY_DOCUMENT: &str = "assisted_today";
/// NIO updates the numbers once a day, but does not say when.
pub const ASK_AGAIN_MS: i64 = 8 * 60 * 60 * 1000;
/// Read this long after its end, a month does not change any more.
const SETTLED_MS: i64 = 2 * DAY_MS;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistedUse {
    /// With any of the assistants that steer.
    pub km: f64,
    /// With NOP+ on motorways and in cities. Before 2026-03-20 NIO did not tell the two apart.
    pub highway_km: f64,
    pub city_km: f64,
    pub unsplit_km: f64,
    /// Everything the car drove meanwhile.
    pub driven_km: f64,
    /// Trips with NOP+ on which the driver did not have to step in, or did not brake hard.
    pub zero_touch: i64,
    pub zero_brake: i64,
    /// Times the car parked itself, and how often in one go.
    pub parkings: i64,
    pub one_go: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_at: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MilestoneLevel {
    pub value: f64,
    /// The day the car got there.
    pub reached: Option<String>,
    /// Of the owners, in percent.
    pub percent: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssistedMilestone {
    /// NIO's name for it, such as `nop_distance`.
    pub kind: String,
    /// On the way to the next level; empty after the last one.
    pub progress: Option<f64>,
    pub levels: Vec<MilestoneLevel>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistedDriving {
    /// When NIO last answered, and when it last did not want to.
    pub checked_at: i64,
    pub refused_at: i64,
    /// Since the car was handed over.
    pub total: AssistedUse,
    /// Kilometres and seconds of each day with any use.
    pub days: BTreeMap<String, (f64, i64)>,
    pub months: BTreeMap<String, AssistedUse>,
    /// Days driven in a row with NOP+, by NIO's count.
    pub streak: i64,
    pub best_streak: i64,
    pub milestones: Vec<AssistedMilestone>,
}

/// Whether the car was driven today without NOP+, which would end a streak.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssistedToday {
    pub day: String,
    pub at: i64,
    pub used: bool,
    pub missed: bool,
    pub told: bool,
}

/// The first moment after the month.
pub fn month_end(month: &str) -> Option<i64> {
    let next = format!("{}-01", shift_month(month, 1)?);
    Some(day_bounds_from_key(&next, SHANGHAI_OFFSET_MS)?.0)
}

impl Store {
    pub fn assisted_driving(&self, profile: &str, vehicle_id: &str) -> Result<AssistedDriving> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    pub fn save_assisted_driving(
        &self,
        profile: &str,
        vehicle_id: &str,
        saved: &AssistedDriving,
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(saved).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)
    }

    /// Newest first, back to the first trip, up to yesterday.
    pub fn unread_assisted_months(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<String>> {
        let saved = self.assisted_driving(profile, vehicle_id)?;
        let trip: Option<i64> = self.conn.query_row(
            "SELECT MIN(start_at) FROM trip_energy WHERE profile = ?1 AND vehicle_id = ?2",
            params![profile, vehicle_id],
            |row| row.get(0),
        )?;
        let trip = trip.map(|at| local_day_key(at, SHANGHAI_OFFSET_MS));
        let Some(first) = trip
            .into_iter()
            .chain(saved.days.keys().next().cloned())
            .min()
        else {
            return Ok(Vec::new());
        };
        let known = |month: &str| {
            let read_at = saved.months.get(month)?.read_at?;
            let end = month_end(month)?;
            (read_at >= end + SETTLED_MS || now - read_at < ASK_AGAIN_MS).then_some(())
        };
        let mut out = Vec::new();
        let mut month = Some(local_day_key(now - DAY_MS, SHANGHAI_OFFSET_MS)[..7].to_string());
        while let Some(name) = month.filter(|name| name.as_str() >= &first[..7]) {
            month = shift_month(&name, -1);
            if known(&name).is_none() {
                out.push(name);
            }
        }
        Ok(out)
    }

    pub fn assisted_today(&self, profile: &str, vehicle_id: &str) -> Result<AssistedToday> {
        let saved = self.read_document(profile, vehicle_id, TODAY_DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    pub fn save_assisted_today(
        &self,
        profile: &str,
        vehicle_id: &str,
        today: &AssistedToday,
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(today).unwrap_or_default();
        self.write_document(profile, vehicle_id, TODAY_DOCUMENT, Some(&value), now)
    }
}
