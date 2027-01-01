//! When the car stood with camping mode on or powered something outside, and what that took.
//! Worked out from the recorded positions each time it is asked for.

use nio_core::energy::round2;
use nio_core::parking::build_stays;
use nio_core::{match_geofence, state_of_position, VehicleLogPosition, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::Serialize;
use std::collections::HashMap;

use crate::place_names::address_at;
use crate::{Result, Store};

const HOUR_MS: i64 = 3_600_000;
/// Off for longer than this, and the next time on the same spot is another record.
const BREAK_MS: i64 = 12 * HOUR_MS;
/// A longer silence says nothing about how long it stayed on.
const MAX_GAP_MS: i64 = 6 * HOUR_MS;
/// A night spent in the car is one where it was on at 3 o'clock.
const NIGHT_MS: i64 = 3 * HOUR_MS - SHANGHAI_OFFSET_MS;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CampingRecord {
    pub start_at: i64,
    /// `None` while it is still on.
    pub end_at: Option<i64>,
    /// The last sample that belongs to it.
    pub last_at: i64,
    pub lat: f64,
    pub lng: f64,
    /// Name of the geofence, otherwise the address.
    pub place: Option<String>,
    /// How long either was on; breaks do not count.
    pub minutes: i64,
    pub camping_minutes: i64,
    pub discharge_minutes: i64,
    pub nights: i64,
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    /// Charge it took, in percentage points, and the minutes that took it.
    pub used_soc: f64,
    pub used_minutes: i64,
    /// The car was charged meanwhile, which hides what it took in that time.
    pub charged: bool,
    pub used_kwh: f64,
    /// What went out of the car, from the power at each sample; `None` when it was not reported.
    pub discharge_kwh: Option<f64>,
    pub max_discharge_w: Option<f64>,
    /// Lowest and highest temperature outside.
    pub outside: Option<(f64, f64)>,
}

/// What a sample says while camping mode or the discharge is on.
struct Mode {
    camping: bool,
    discharging: bool,
    watts: Option<f64>,
}

/// Firefly also reports volts and amperes, which leave no doubt about the unit.
fn watts(power: Option<f64>, volts: Option<f64>, amperes: Option<f64>) -> Option<f64> {
    let product = volts.zip(amperes).map(|(volts, amperes)| volts * amperes);
    product.filter(|watts| *watts > 0.0).or(power)
}

impl CampingRecord {
    fn add(&mut self, pos: &VehicleLogPosition, mode: &Mode) {
        self.last_at = pos.ts;
        self.end_at = None;
        self.end_soc = pos.soc.or(self.end_soc);
        if let Some(now) = pos.outside_temp {
            let (low, high) = self.outside.unwrap_or((now, now));
            self.outside = Some((low.min(now), high.max(now)));
        }
        if let Some(watts) = mode.watts {
            self.max_discharge_w = Some(self.max_discharge_w.unwrap_or(0.0).max(watts));
        }
    }

    /// The time from a sample to the next one, in milliseconds until all are added. `after` is what
    /// the next one says while either is still on.
    fn add_until(
        &mut self,
        pos: &VehicleLogPosition,
        mode: &Mode,
        next: &VehicleLogPosition,
        after: Option<&Mode>,
    ) {
        if after.is_none() {
            self.end_at = Some(next.ts);
        }
        let gap = next.ts - pos.ts;
        if gap > MAX_GAP_MS {
            return;
        }
        self.minutes += gap;
        if mode.camping {
            self.camping_minutes += gap;
            let nights = |ts: i64| (ts - NIGHT_MS).div_euclid(DAY_MS);
            self.nights += nights(next.ts) - nights(pos.ts);
        }
        if mode.discharging {
            self.discharge_minutes += gap;
        }
        if let Some(watts) = mode.watts {
            let later = after.and_then(|mode| mode.watts).unwrap_or(watts);
            let kwh = (watts + later) / 2.0 * gap as f64 / HOUR_MS as f64 / 1000.0;
            *self.discharge_kwh.get_or_insert(0.0) += kwh;
        }
        let states = [pos, next].map(state_of_position);
        self.charged |= states.contains(&"charging");
        let parked = states == ["parked", "parked"];
        if let (true, Some((before, left))) = (parked, pos.soc.zip(next.soc)) {
            self.end_soc = Some(left);
            self.used_soc += before - left;
            self.used_minutes += gap;
        }
    }
}

impl Store {
    /// The samples with either on, and `None` for those that do not say: the widget, read when the
    /// live status cannot be, leaves the modes out.
    fn camping_modes(&self, profile: &str, vehicle_id: &str) -> Result<HashMap<i64, Option<Mode>>> {
        let mut stmt = self.conn.prepare(
            "SELECT sampled_at, details ->> '$.camping', details ->> '$.v2l',
                    details ->> '$.v2lPower', details ->> '$.v2lVoltage', details ->> '$.v2lCurrent'
             FROM (SELECT sampled_at, CASE WHEN json_valid(details) THEN details END AS details
                   FROM positions WHERE profile = ?1 AND vehicle_id = ?2)
             WHERE details ->> '$.camping' IS NULL OR details ->> '$.camping' > 0
                OR details ->> '$.v2l' > 0 OR details ->> '$.v2lPower' > 0",
        )?;
        let modes = stmt.query_map(params![profile, vehicle_id], |row| {
            let on = |value: Option<f64>| value.is_some_and(|value| value > 0.0);
            let power = row.get(3)?;
            let camping = on(row.get(1)?);
            let discharging = on(row.get(2)?) || on(power);
            let watts = watts(power, row.get(4)?, row.get(5)?);
            let mode = (camping || discharging).then_some(Mode {
                camping,
                discharging,
                watts,
            });
            Ok((row.get(0)?, mode))
        })?;
        Ok(modes.collect::<rusqlite::Result<_>>()?)
    }

    /// Newest first.
    pub fn camping_records(&self, profile: &str, vehicle_id: &str) -> Result<Vec<CampingRecord>> {
        let modes = self.camping_modes(profile, vehicle_id)?;
        let mut records: Vec<CampingRecord> = Vec::new();
        if modes.values().all(Option::is_none) {
            return Ok(records);
        }
        let positions = self.read_positions(profile, vehicle_id)?;
        let fences = self.list_geofences(profile, vehicle_id)?;
        let names = self.place_names(profile, vehicle_id)?;
        let capacity = self.read_capacity(profile, vehicle_id)?;
        for stay in build_stays(&positions) {
            let first = records.len();
            let from = positions.partition_point(|pos| pos.ts < stay.start_at);
            let end = stay.end_at.unwrap_or(i64::MAX);
            let to = positions.partition_point(|pos| pos.ts <= end);
            let says = |pos: &&VehicleLogPosition| !matches!(modes.get(&pos.ts), Some(None));
            let samples: Vec<_> = positions[from..to].iter().filter(says).collect();
            let mode_at = |pos: &VehicleLogPosition| modes.get(&pos.ts).and_then(Option::as_ref);
            for (index, pos) in samples.iter().enumerate() {
                let Some(mode) = mode_at(pos) else {
                    continue;
                };
                // The last sample of a stay can be the first one of the drive.
                if state_of_position(pos) == "driving" {
                    continue;
                }
                let goes_on = records[first..]
                    .last()
                    .is_some_and(|record| pos.ts - record.last_at <= BREAK_MS);
                if !goes_on {
                    let (lat, lng) = (Some(stay.lat), Some(stay.lng));
                    records.push(CampingRecord {
                        start_at: pos.ts,
                        lat: stay.lat,
                        lng: stay.lng,
                        place: match_geofence(&fences, lat, lng)
                            .map(|fence| fence.name.clone())
                            .or_else(|| address_at(&names, lat, lng)),
                        start_soc: pos.soc,
                        ..CampingRecord::default()
                    });
                }
                let record = records.last_mut().expect("a record was just added");
                record.add(pos, mode);
                if let Some(next) = samples.get(index + 1) {
                    record.add_until(pos, mode, next, mode_at(next));
                }
            }
            for record in &mut records[first..] {
                record.end_at = record.end_at.or(stay.end_at);
            }
        }
        for record in &mut records {
            for time in [
                &mut record.minutes,
                &mut record.camping_minutes,
                &mut record.discharge_minutes,
                &mut record.used_minutes,
            ] {
                *time = (*time + 30_000) / 60_000;
            }
            record.used_soc = round2(record.used_soc.max(0.0));
            let full = capacity.at(record.start_at);
            record.used_kwh = round2(record.used_soc / 100.0 * full);
            record.discharge_kwh = record.discharge_kwh.map(round2);
        }
        records.retain(|record| record.minutes > 0 || record.end_at.is_none());
        records.reverse();
        Ok(records)
    }

    /// The power a car gives out used to be only in the raw snapshots. Copies what is still there
    /// to the samples, which stay.
    pub fn keep_discharge_readings(&self) -> Result<usize> {
        const SOC: &str = "$.data.status.soc_status";
        Ok(self.conn.execute(
            "UPDATE positions SET details = json_patch(
                CASE WHEN json_valid(details) THEN details ELSE '{}' END,
                json_object('v2l', s.json ->> (?1 || '.v2l_status'),
                            'v2lPower', s.json ->> (?1 || '.v2l_dischrg_pwr')))
             FROM vehicle_snapshots s
             WHERE s.profile = positions.profile AND s.vehicle_id = positions.vehicle_id
               AND s.sampled_at = positions.sampled_at
               AND CASE WHEN json_valid(s.json) THEN s.json ->> (?1 || '.v2l_status') > 0
                   OR s.json ->> (?1 || '.v2l_dischrg_pwr') > 0 END
               AND CASE WHEN json_valid(positions.details)
                   THEN positions.details ->> '$.v2l' IS NULL
                    AND positions.details ->> '$.v2lPower' IS NULL ELSE 1 END",
            [SOC],
        )?)
    }
}
