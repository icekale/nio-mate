//! Vehicle snapshot repository and retention policy mirroring
//! `recordVehicleSnapshot` / `pruneVehicleSnapshots` in `scripts/analytics-store.ts`.

use std::collections::BTreeMap;

use nio_core::scope::{canonical_profile, canonical_vehicle_id};
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::Serialize;
use serde_json::Value;

use crate::settings::js_truthy;
use crate::{Result, Store};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneSnapshotsResult {
    pub aggregated_days: u64,
    pub deduped_rows: u64,
    pub removed_old_rows: u64,
}

type OldSnapshotRow = (String, String, i64, Option<f64>, Option<f64>, Option<f64>);

struct DailyAgg {
    profile: String,
    vehicle_id: String,
    day: String,
    samples: u64,
    soc_min: Option<f64>,
    soc_max: Option<f64>,
    soc_sum: f64,
    soc_count: u64,
    range_min: Option<f64>,
    range_max: Option<f64>,
    mileage_max: Option<f64>,
}

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub fn record_vehicle_snapshot(
        &self,
        profile: Option<&str>,
        vehicle_id: Option<&str>,
        ts: i64,
        soc: Option<f64>,
        range: Option<f64>,
        mileage: Option<f64>,
        raw: Option<&Value>,
    ) -> Result<()> {
        let who = canonical_profile(profile);
        let vehicle = canonical_vehicle_id(vehicle_id);
        let raw_json = match raw {
            Some(value) if js_truthy(value) => Some(
                serde_json::to_string(value)
                    .map_err(|err| crate::StoreError::Invalid(err.to_string()))?,
            ),
            _ => None,
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO vehicle_snapshots
                (profile, vehicle_id, sampled_at, soc, range_km, mileage, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![who, vehicle, ts, soc, range, mileage, raw_json],
        )?;
        Ok(())
    }

    pub fn prune_vehicle_snapshots(&self, now: i64) -> Result<PruneSnapshotsResult> {
        let old_cutoff = now - 90 * DAY_MS;
        let recent_cutoff = now - 7 * DAY_MS;
        let tx = self.conn.unchecked_transaction()?;

        let old_rows: Vec<OldSnapshotRow> = {
            let mut stmt = tx.prepare(
                "SELECT profile, vehicle_id, sampled_at, soc, range_km, mileage
                 FROM vehicle_snapshots WHERE sampled_at < ?1 ORDER BY sampled_at ASC",
            )?;
            let rows = stmt.query_map(params![old_cutoff], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut groups: BTreeMap<(String, String, String), DailyAgg> = BTreeMap::new();
        for (profile, vehicle_id, sampled_at, soc, range, mileage) in &old_rows {
            let day = local_day_key(*sampled_at, SHANGHAI_OFFSET_MS);
            let key = (profile.clone(), vehicle_id.clone(), day.clone());
            let agg = groups.entry(key).or_insert_with(|| DailyAgg {
                profile: profile.clone(),
                vehicle_id: vehicle_id.clone(),
                day,
                samples: 0,
                soc_min: None,
                soc_max: None,
                soc_sum: 0.0,
                soc_count: 0,
                range_min: None,
                range_max: None,
                mileage_max: None,
            });
            agg.samples += 1;
            if let Some(soc) = soc.filter(|value| value.is_finite()) {
                agg.soc_min = Some(match agg.soc_min {
                    Some(current) => current.min(soc),
                    None => soc,
                });
                agg.soc_max = Some(match agg.soc_max {
                    Some(current) => current.max(soc),
                    None => soc,
                });
                agg.soc_sum += soc;
                agg.soc_count += 1;
            }
            if let Some(range) = range.filter(|value| value.is_finite()) {
                agg.range_min = Some(match agg.range_min {
                    Some(current) => current.min(range),
                    None => range,
                });
                agg.range_max = Some(match agg.range_max {
                    Some(current) => current.max(range),
                    None => range,
                });
            }
            if let Some(mileage) = mileage.filter(|value| value.is_finite()) {
                agg.mileage_max = Some(match agg.mileage_max {
                    Some(current) => current.max(mileage),
                    None => mileage,
                });
            }
        }

        {
            let mut upsert = tx.prepare(
                "INSERT OR REPLACE INTO vehicle_daily
                    (profile, vehicle_id, day, samples, soc_min, soc_max, soc_avg,
                     range_min, range_max, mileage_max)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for agg in groups.values() {
                upsert.execute(params![
                    agg.profile,
                    agg.vehicle_id,
                    agg.day,
                    agg.samples as i64,
                    agg.soc_min,
                    agg.soc_max,
                    if agg.soc_count > 0 {
                        Some(agg.soc_sum / agg.soc_count as f64)
                    } else {
                        None
                    },
                    agg.range_min,
                    agg.range_max,
                    agg.mileage_max,
                ])?;
            }
        }
        let aggregated_days = groups.len() as u64;

        let removed_old_rows = if old_rows.is_empty() {
            0
        } else {
            tx.execute(
                "DELETE FROM vehicle_snapshots WHERE sampled_at < ?1",
                params![old_cutoff],
            )?;
            old_rows.len() as u64
        };

        let mid_rows: Vec<(String, String, i64)> = {
            let mut stmt = tx.prepare(
                "SELECT profile, vehicle_id, sampled_at FROM vehicle_snapshots
                 WHERE sampled_at >= ?1 AND sampled_at < ?2 ORDER BY sampled_at ASC",
            )?;
            let rows = stmt.query_map(params![old_cutoff, recent_cutoff], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut latest_by_day: BTreeMap<(String, String, String), i64> = BTreeMap::new();
        let mut to_delete: Vec<(String, String, i64)> = Vec::new();
        for (profile, vehicle_id, ts) in mid_rows {
            let day = local_day_key(ts, SHANGHAI_OFFSET_MS);
            let key = (profile.clone(), vehicle_id.clone(), day);
            if let Some(previous) = latest_by_day.insert(key, ts) {
                to_delete.push((profile, vehicle_id, previous));
            }
        }
        {
            let mut delete = tx.prepare(
                "DELETE FROM vehicle_snapshots
                 WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at = ?3",
            )?;
            for (profile, vehicle_id, ts) in &to_delete {
                delete.execute(params![profile, vehicle_id, ts])?;
            }
        }
        let deduped_rows = to_delete.len() as u64;
        tx.commit()?;
        Ok(PruneSnapshotsResult {
            aggregated_days,
            deduped_rows,
            removed_old_rows,
        })
    }
}
