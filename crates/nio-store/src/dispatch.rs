//! What it takes to decide between several cars: how long each has been standing, what it lost
//! meanwhile, its 12 V battery, and the conditions at home, which differ from owner to owner.

use nio_core::energy::round2;
use nio_core::parking::{build_stays, idle_soc};
use nio_core::{match_geofence, state_of_position};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::place_names::address_at;
use crate::{Result, Store, StoreError};

/// Kept with the global settings: they belong to the owner's home, not to one car.
const SETTING: &str = "dispatch";

fn long_park_days() -> f64 {
    7.0
}

fn low_voltage_soc() -> f64 {
    60.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchSettings {
    /// How many cars can charge at home at once; 0 without a home charger, `None` until answered.
    #[serde(default)]
    pub home_chargers: Option<u32>,
    /// Cars below this charge are due; `None` leaves the choice to the page.
    #[serde(default)]
    pub charge_below: Option<f64>,
    #[serde(default = "long_park_days")]
    pub long_park_days: f64,
    #[serde(default = "low_voltage_soc")]
    pub low_voltage_soc: f64,
}

impl Default for DispatchSettings {
    fn default() -> Self {
        Self {
            home_chargers: None,
            charge_below: None,
            long_park_days: long_park_days(),
            low_voltage_soc: low_voltage_soc(),
        }
    }
}

/// Charge of the 12 V batteries in percent; most cars report none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LowVoltage {
    pub front: Option<f64>,
    pub rear: Option<f64>,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CarStanding {
    pub id: String,
    /// `None` while the car is on the road or was never seen.
    pub parked_since: Option<i64>,
    /// Its arrival was not seen, so it has been there for longer.
    pub at_least: bool,
    /// Name of the geofence, otherwise the address.
    pub place: Option<String>,
    /// Charge lost while standing, in percentage points.
    pub idle_soc: f64,
    pub low_voltage: Option<LowVoltage>,
}

impl Store {
    pub fn dispatch_settings(&self) -> Result<DispatchSettings> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM global_settings WHERE key = ?1",
                [SETTING],
                |row| row.get(0),
            )
            .optional()?;
        Ok(text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn save_dispatch_settings(
        &self,
        settings: DispatchSettings,
        now: i64,
    ) -> Result<DispatchSettings> {
        let percent = |value: f64| (1.0..=100.0).contains(&value);
        let valid = settings.home_chargers.is_none_or(|count| count <= 20)
            && settings.charge_below.is_none_or(percent)
            && (1.0..=365.0).contains(&settings.long_park_days)
            && percent(settings.low_voltage_soc);
        if !valid {
            return Err(StoreError::Invalid("调度设置无效".to_string()));
        }
        let text = serde_json::to_string(&settings).unwrap_or_default();
        self.conn.execute(
            "INSERT INTO global_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![SETTING, text, now],
        )?;
        Ok(settings)
    }

    pub fn car_standing(&self, profile: &str, vehicle_id: &str) -> Result<CarStanding> {
        let positions = self.read_positions(profile, vehicle_id)?;
        let on_the_road = positions
            .last()
            .is_some_and(|pos| state_of_position(pos) == "driving");
        let stay = build_stays(&positions)
            .pop()
            .filter(|stay| stay.end_at.is_none() && !on_the_road);
        let mut standing = CarStanding {
            id: vehicle_id.to_string(),
            parked_since: None,
            at_least: false,
            place: None,
            idle_soc: 0.0,
            low_voltage: self.low_voltage(profile, vehicle_id)?,
        };
        if let Some(stay) = stay {
            let fences = self.list_geofences(profile, vehicle_id)?;
            let names = self.place_names(profile, vehicle_id)?;
            let (lat, lng) = (Some(stay.lat), Some(stay.lng));
            let from = positions.partition_point(|pos| pos.ts < stay.start_at);
            standing.parked_since = Some(stay.start_at);
            standing.at_least = stay.approximate || from == 0;
            standing.place = match_geofence(&fences, lat, lng)
                .map(|fence| fence.name.clone())
                .or_else(|| address_at(&names, lat, lng));
            standing.idle_soc = round2(idle_soc(&positions[from..]));
        }
        Ok(standing)
    }

    fn low_voltage(&self, profile: &str, vehicle_id: &str) -> Result<Option<LowVoltage>> {
        let percent = |value: Option<f64>| value.filter(|value| (0.0..=100.0).contains(value));
        let latest = self
            .conn
            .query_row(
                "SELECT sampled_at, json_extract(details, '$.lvFront'),
                        json_extract(details, '$.lvRear')
                 FROM positions
                 WHERE profile = ?1 AND vehicle_id = ?2 AND CASE WHEN json_valid(details) THEN
                    COALESCE(json_extract(details, '$.lvFront'),
                             json_extract(details, '$.lvRear')) IS NOT NULL END
                 ORDER BY sampled_at DESC LIMIT 1",
                params![profile, vehicle_id],
                |row| {
                    Ok(LowVoltage {
                        at: row.get(0)?,
                        front: percent(row.get(1)?),
                        rear: percent(row.get(2)?),
                    })
                },
            )
            .optional()?;
        Ok(latest.filter(|reading| reading.front.is_some() || reading.rear.is_some()))
    }

    /// Readings of the 12 V batteries used to be only in the raw snapshots, which are deleted
    /// after 90 days. Copies those that are still there to the samples, which stay.
    pub fn keep_low_voltage_readings(&self) -> Result<usize> {
        const STATUS: &str = "$.data.status.lv_batt_status";
        Ok(self.conn.execute(
            "UPDATE positions SET details = json_set(
                CASE WHEN json_valid(details) THEN details ELSE '{}' END,
                '$.lvFront', json_extract(s.json, ?1 || '.lv_batt_soc_fr'),
                '$.lvRear', json_extract(s.json, ?1 || '.lv_batt_soc_re'))
             FROM vehicle_snapshots s
             WHERE s.profile = positions.profile AND s.vehicle_id = positions.vehicle_id
               AND s.sampled_at = positions.sampled_at
               AND CASE WHEN json_valid(s.json)
                   THEN json_type(s.json, ?1 || '.lv_batt_soc_fr') IN ('integer', 'real') END
               AND CASE WHEN json_valid(positions.details)
                   THEN json_type(positions.details, '$.lvFront') IS NULL ELSE 1 END",
            [STATUS],
        )?)
    }
}
