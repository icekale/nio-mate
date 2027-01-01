//! Vehicle states together with what the battery did meanwhile.

use nio_core::energy::SWAP_SOC_BRACKET_MS;
use nio_core::{match_geofence, state_of_position, VehicleLogPosition, VehicleStateRecord};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

use crate::earlier_charges::MIN_GAIN;
use crate::place_names::address_at;
use crate::{Result, Store};

/// Lower values of `defender_mode` mean that guard mode is off.
const GUARD_ON: f64 = 2.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateDetail {
    #[serde(flatten)]
    pub state: VehicleStateRecord,
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    pub start_range_km: Option<f64>,
    pub end_range_km: Option<f64>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    /// Name of the geofence, otherwise the address.
    pub place: Option<String>,
    /// The odometer went on, so the car was driven without being seen.
    pub moved: bool,
    /// Guard mode was on at some point; `None` when that was not recorded.
    pub guarded: Option<bool>,
}

impl Store {
    /// Where the car stood before `until`, worked out from NIO's trips, oldest first.
    pub fn earlier_parked(
        &self,
        profile: &str,
        vehicle_id: &str,
        until: i64,
    ) -> Result<Vec<StateDetail>> {
        let fences = self.list_geofences(profile, vehicle_id)?;
        let names = self.place_names(profile, vehicle_id)?;
        let stays = self.earlier_stays(profile, vehicle_id, until)?.into_iter();
        let stays = stays.filter(|stay| stay.to > stay.from).map(|stay| {
            let (lat, lng) = (Some(stay.lat), Some(stay.lng));
            let fence = match_geofence(&fences, lat, lng);
            StateDetail {
                state: VehicleStateRecord {
                    id: stay.id,
                    profile: profile.to_string(),
                    vehicle_id: vehicle_id.to_string(),
                    state: "parked".to_string(),
                    start_at: stay.from,
                    end_at: Some(stay.to),
                },
                start_soc: stay.start_soc,
                end_soc: stay.end_soc,
                start_range_km: None,
                end_range_km: None,
                lat,
                lng,
                place: fence
                    .map(|fence| fence.name.clone())
                    .or(stay.address)
                    .or_else(|| address_at(&names, lat, lng)),
                moved: false,
                guarded: None,
            }
        });
        Ok(stays.collect())
    }

    /// Keeps readings of one sample that have no column of their own. Raw snapshots are thinned
    /// out after a week; these stay as long as the position.
    pub fn record_sample_details(
        &self,
        profile: &str,
        vehicle_id: &str,
        sampled_at: i64,
        details: &Value,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE positions SET details = ?4
             WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at = ?3",
            params![profile, vehicle_id, sampled_at, details.to_string()],
        )?;
        Ok(())
    }

    /// Once the new software is in, the car goes on reporting the state of a swap for a moment, with
    /// nothing left to install. Whether the last reading before `at` was still part of that: the car
    /// said "swap", it was not taken for one, and it has not moved since.
    pub fn was_upgrading(
        &self,
        profile: &str,
        vehicle_id: &str,
        at: i64,
        mileage: f64,
    ) -> Result<bool> {
        let before: Option<Option<bool>> = self
            .conn
            .query_row(
                "SELECT p.vehicle_state = 2 AND p.mileage = ?4 AND CASE WHEN json_valid(s.json)
                     THEN json_extract(s.json, '$.data.status.exterior_status.vehicle_state') = 4 END
                 FROM positions p LEFT JOIN vehicle_snapshots s
                   ON s.profile = p.profile AND s.vehicle_id = p.vehicle_id
                      AND s.sampled_at = p.sampled_at
                 WHERE p.profile = ?1 AND p.vehicle_id = ?2 AND p.sampled_at < ?3
                 ORDER BY p.sampled_at DESC LIMIT 1",
                params![profile, vehicle_id, at, mileage],
                |row| row.get(0),
            )
            .optional()?;
        Ok(before.flatten() == Some(true))
    }

    /// Samples with the state of a swap after which the battery held the same as before, on the same
    /// kilometre: no battery was swapped there.
    fn unchanged_swaps(&self) -> Result<Vec<(String, String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT profile, vehicle_id FROM positions WHERE vehicle_state = 4",
        )?;
        let cars = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        let mut found = Vec::new();
        for (profile, vehicle_id) in cars {
            let samples = self.read_positions(&profile, &vehicle_id)?;
            let swapping = |pos: &VehicleLogPosition| pos.vehicle_state == Some(4.0);
            let mut next = 0;
            for run in samples.chunk_by(|a, b| swapping(a) == swapping(b)) {
                let from = next;
                next += run.len();
                let Some(before) = from.checked_sub(1).map(|index| &samples[index]) else {
                    continue;
                };
                if !swapping(&run[0]) {
                    continue;
                }
                let until = run[run.len() - 1].ts + SWAP_SOC_BRACKET_MS;
                let after = samples[next..].iter();
                let mut after = after
                    .take_while(|pos| pos.ts <= until && pos.mileage == before.mileage)
                    .peekable();
                let same = |pos: &VehicleLogPosition| {
                    pos.mileage == before.mileage
                        && pos
                            .soc
                            .zip(before.soc)
                            .is_some_and(|(soc, had)| (soc - had).abs() < MIN_GAIN)
                };
                if after.peek().is_some() && run.iter().chain(after).all(same) {
                    found.extend(
                        run.iter()
                            .map(|pos| (profile.clone(), vehicle_id.clone(), pos.ts)),
                    );
                }
            }
        }
        Ok(found)
    }

    /// A car installing new software reports the state of a swap, and earlier versions stored it as
    /// one. Corrects the samples whose raw snapshot says so, and those around which the battery did
    /// not change, and removes the swaps made of them unless the owner entered something. Returns
    /// the number of samples corrected.
    pub fn separate_upgrades_from_swaps(&self) -> Result<usize> {
        let unchanged = self.unchanged_swaps()?;
        let tx = crate::write_tx(&self.conn)?;
        // The rule of `is_upgrading` in `nio-fetch`.
        let mut corrected = tx.execute(
            "UPDATE positions SET vehicle_state = 2 FROM vehicle_snapshots s
             WHERE positions.vehicle_state = 4
               AND s.profile = positions.profile AND s.vehicle_id = positions.vehicle_id
               AND s.sampled_at = positions.sampled_at
               AND CASE WHEN json_valid(s.json)
                   THEN json_extract(s.json, '$.data.status.fota_status.fota_status') IN (3, 4) END",
            [],
        )?;
        for (profile, vehicle_id, at) in &unchanged {
            corrected += tx.execute(
                "UPDATE positions SET vehicle_state = 2
                 WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at = ?3 AND vehicle_state = 4",
                params![profile, vehicle_id, at],
            )?;
        }
        if corrected > 0 {
            let mistaken = "FROM energy_sessions
                 WHERE kind = 'swap' AND source = 'positions'
                   AND manual_cost IS NULL AND notes IS NULL
                   AND EXISTS (SELECT 1 FROM positions p
                       WHERE p.profile = energy_sessions.profile
                         AND p.vehicle_id = energy_sessions.vehicle_id
                         AND p.sampled_at = energy_sessions.start_at AND p.vehicle_state <> 4)";
            tx.execute(
                &format!("DELETE FROM energy_samples WHERE session_id IN (SELECT id {mistaken})"),
                [],
            )?;
            tx.execute(&format!("DELETE {mistaken}"), [])?;
        }
        tx.commit()?;
        Ok(corrected)
    }

    /// The latest states, oldest first.
    pub fn vehicle_state_details(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Vec<StateDetail>> {
        let states = self.list_vehicle_states(profile, vehicle_id, None)?;
        let since = states.first().map_or(i64::MAX, |state| state.start_at);
        let positions = self.read_positions_since(profile, vehicle_id, since)?;
        let fences = self.list_geofences(profile, vehicle_id)?;
        let names = self.place_names(profile, vehicle_id)?;
        let mut stmt = self.conn.prepare(
            "SELECT sampled_at, json_extract(details, '$.defender') FROM positions
             WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at >= ?3
               AND CASE WHEN json_valid(details)
                   THEN json_type(details, '$.defender') IN ('integer', 'real') END",
        )?;
        let guard = stmt
            .query_map(params![profile, vehicle_id, since], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<HashMap<i64, f64>>>()?;
        Ok(states
            .into_iter()
            .map(|state| {
                let from = positions.partition_point(|pos| pos.ts < state.start_at);
                let end = state.end_at.unwrap_or(state.start_at);
                let to = positions.partition_point(|pos| pos.ts <= end);
                // The slice ends with the first sample of the next state.
                let samples = &positions[from..to.max(from)];
                let own = |pos: &&VehicleLogPosition| state_of_position(pos) == state.state;
                let first = samples.iter().find(own);
                // A sleeping car reports rarely. Setting off without a kilometre on the odometer
                // still shows what the battery had left when the stay ended.
                let last = samples.iter().rev().find(|pos| {
                    own(pos)
                        || state.state == "parked"
                            && state_of_position(pos) == "driving"
                            && pos.mileage.is_some()
                            && pos.mileage == first.and_then(|first| first.mileage)
                });
                let (lat, lng) = first.map_or((None, None), |pos| (pos.lat, pos.lng));
                let modes: Vec<f64> = samples
                    .iter()
                    .filter(own)
                    .filter_map(|pos| guard.get(&pos.ts).copied())
                    .collect();
                let km = |pos: Option<&VehicleLogPosition>| pos.and_then(|pos| pos.mileage);
                StateDetail {
                    start_soc: first.and_then(|pos| pos.soc),
                    end_soc: last.and_then(|pos| pos.soc),
                    start_range_km: first.and_then(|pos| pos.range_km),
                    end_range_km: last.and_then(|pos| pos.range_km),
                    lat,
                    lng,
                    place: match_geofence(&fences, lat, lng)
                        .map(|fence| fence.name.clone())
                        .or_else(|| address_at(&names, lat, lng)),
                    moved: km(first)
                        .zip(km(last))
                        .is_some_and(|(first, last)| last > first),
                    guarded: (!modes.is_empty())
                        .then(|| modes.iter().any(|mode| *mode >= GUARD_ON)),
                    state,
                }
            })
            .collect())
    }
}
