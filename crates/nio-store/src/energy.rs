//! Energy persistence mirroring the SQLite half of `scripts/energy-log.ts`:
//! geofence creation/list, position-derived charge/swap sessions, cost recompute,
//! session list/detail and summaries.

use std::collections::BTreeMap;

use nio_core::energy::{CHARGE_MAX_GAP_MS, SWAP_MAX_GAP_MS};
use nio_core::{
    build_energy_segments, calculate_geofence_cost, duration_min_of, effective_cost,
    match_geofence, round2, state_of_position, BuiltEnergySegment, Confidence, CostSource,
    EnergyKind, EnergySample, EnergySessionRecord, EnergySource, GeofenceRecord, SessionSource,
    VehicleLogPosition, DEFAULT_USABLE_KWH,
};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{Result, Store, StoreError};

const SHANGHAI_OFFSET_MS: i64 = 8 * 3600 * 1000;
const GEOFENCE_ERROR: &str = "地理围栏参数无效";
const POSITION_COLUMNS: &str = "sampled_at, lat, lng, soc, range_km, actual_range_km, mileage, \
    vehicle_state, charge_state, charging_power_w, inside_temp, outside_temp, software_version";
const SESSION_COLUMNS: &str =
    "id, profile, vehicle_id, kind, source, start_at, end_at, duration_min, \
    start_soc, end_soc, start_range_km, end_range_km, start_mileage, end_mileage, energy_kwh, \
    energy_source, max_power_w, station_name, address, lat, lng, geofence_id, geofence_name, \
    order_no, order_cost, geofence_cost, manual_cost, cost, cost_source, currency, notes, \
    confidence, created_at, updated_at";
const GEOFENCE_COLUMNS: &str = "id, profile, vehicle_id, name, lat, lng, radius_m, cost_per_kwh, \
    cost_per_minute, session_fee, notes, created_at, updated_at";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeofenceInput {
    pub name: Option<String>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub radius_m: Option<f64>,
    pub cost_per_kwh: Option<f64>,
    pub cost_per_minute: Option<f64>,
    pub session_fee: Option<f64>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergyListQuery {
    pub kind: Option<EnergyKind>,
    pub from: Option<f64>,
    pub to: Option<f64>,
    pub limit: Option<f64>,
    pub offset: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySummaryQuery {
    pub kind: Option<EnergyKind>,
    pub from: Option<f64>,
    pub to: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnergySyncResult {
    pub charge: u32,
    pub swap: u32,
    pub samples: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySessionList {
    pub sessions: Vec<EnergySessionRecord>,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySessionDetail {
    pub session: EnergySessionRecord,
    pub samples: Vec<EnergySample>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySummaryBucket {
    pub session_count: i64,
    pub charge_count: i64,
    pub swap_count: i64,
    pub energy_kwh: f64,
    pub charge_energy_kwh: f64,
    pub swap_energy_kwh: f64,
    pub cost: f64,
    pub charge_cost: f64,
    pub swap_cost: f64,
    pub duration_min: f64,
    pub charge_duration_min: f64,
    pub swap_duration_min: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergyMonthlyBucket {
    #[serde(flatten)]
    pub bucket: EnergySummaryBucket,
    pub month: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySummary {
    #[serde(flatten)]
    pub bucket: EnergySummaryBucket,
    pub from: Option<f64>,
    pub to: Option<f64>,
    pub currency: String,
    pub avg_cost_per_kwh: Option<f64>,
    pub monthly: Vec<EnergyMonthlyBucket>,
}

struct NormalizedGeofence {
    name: String,
    lat: f64,
    lng: f64,
    radius_m: f64,
    cost_per_kwh: f64,
    cost_per_minute: f64,
    session_fee: f64,
    notes: Option<String>,
}

type SessionCostRow = (
    String,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<i64>,
);

fn invalid_geofence() -> StoreError {
    StoreError::Invalid(GEOFENCE_ERROR.to_string())
}

fn js_len(value: &str) -> usize {
    value.encode_utf16().count()
}

fn normalize_geofence_input(input: &GeofenceInput) -> Result<NormalizedGeofence> {
    let name = input.name.as_deref().ok_or_else(invalid_geofence)?.trim();
    if name.is_empty() || js_len(name) > 80 {
        return Err(invalid_geofence());
    }
    let lat = input
        .lat
        .filter(|value| value.is_finite() && (-90.0..=90.0).contains(value))
        .ok_or_else(invalid_geofence)?;
    let lng = input
        .lng
        .filter(|value| value.is_finite() && (-180.0..=180.0).contains(value))
        .ok_or_else(invalid_geofence)?;
    let radius_m = input
        .radius_m
        .filter(|value| value.is_finite() && *value > 0.0 && *value <= 100_000.0)
        .ok_or_else(invalid_geofence)?;
    let rate = |value: Option<f64>| -> Result<f64> {
        match value {
            None => Ok(0.0),
            Some(value) if value.is_finite() && (0.0..=100_000.0).contains(&value) => Ok(value),
            Some(_) => Err(invalid_geofence()),
        }
    };
    let notes = match input.notes.as_deref() {
        None => None,
        Some(raw) => {
            let trimmed = raw.trim();
            if js_len(trimmed) > 500 {
                return Err(invalid_geofence());
            }
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
    };
    Ok(NormalizedGeofence {
        name: name.to_string(),
        lat,
        lng,
        radius_m,
        cost_per_kwh: rate(input.cost_per_kwh)?,
        cost_per_minute: rate(input.cost_per_minute)?,
        session_fee: rate(input.session_fee)?,
        notes,
    })
}

fn row_to_geofence(row: &rusqlite::Row<'_>) -> rusqlite::Result<GeofenceRecord> {
    Ok(GeofenceRecord {
        id: row.get(0)?,
        profile: row.get(1)?,
        vehicle_id: row.get(2)?,
        name: row.get(3)?,
        lat: row.get(4)?,
        lng: row.get(5)?,
        radius_m: row.get(6)?,
        cost_per_kwh: row.get::<_, Option<f64>>(7)?.unwrap_or(0.0),
        cost_per_minute: row.get::<_, Option<f64>>(8)?.unwrap_or(0.0),
        session_fee: row.get::<_, Option<f64>>(9)?.unwrap_or(0.0),
        notes: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn row_to_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<EnergySessionRecord> {
    let kind: String = row.get(3)?;
    let source: Option<String> = row.get(4)?;
    let energy_source: Option<String> = row.get(15)?;
    let cost_source: Option<String> = row.get(28)?;
    let confidence: Option<String> = row.get(31)?;
    Ok(EnergySessionRecord {
        id: row.get(0)?,
        profile: row.get(1)?,
        vehicle_id: row.get(2)?,
        kind: if kind == "swap" {
            EnergyKind::Swap
        } else {
            EnergyKind::Charge
        },
        source: match source.as_deref() {
            Some("swap_order") => SessionSource::SwapOrder,
            Some("merged") => SessionSource::Merged,
            _ => SessionSource::Positions,
        },
        start_at: row.get(5)?,
        end_at: row.get(6)?,
        duration_min: row.get(7)?,
        start_soc: row.get(8)?,
        end_soc: row.get(9)?,
        start_range_km: row.get(10)?,
        end_range_km: row.get(11)?,
        start_mileage: row.get(12)?,
        end_mileage: row.get(13)?,
        energy_kwh: row.get(14)?,
        energy_source: if energy_source.as_deref() == Some("soc_delta") {
            EnergySource::SocDelta
        } else {
            EnergySource::None
        },
        max_power_w: row.get(16)?,
        station_name: row.get(17)?,
        address: row.get(18)?,
        lat: row.get(19)?,
        lng: row.get(20)?,
        geofence_id: row.get(21)?,
        geofence_name: row.get(22)?,
        order_no: row.get(23)?,
        order_cost: row.get(24)?,
        geofence_cost: row.get(25)?,
        manual_cost: row.get(26)?,
        cost: row.get(27)?,
        cost_source: match cost_source.as_deref() {
            Some("order") => CostSource::Order,
            Some("geofence") => CostSource::Geofence,
            Some("manual") => CostSource::Manual,
            _ => CostSource::None,
        },
        currency: "CNY".to_string(),
        notes: row.get(30)?,
        confidence: match confidence.as_deref() {
            Some("medium") => Confidence::Medium,
            Some("low") => Confidence::Low,
            _ => Confidence::High,
        },
        created_at: row.get(32)?,
        updated_at: row.get(33)?,
    })
}

fn row_to_position(
    row: &rusqlite::Row<'_>,
    profile: &str,
    vehicle_id: &str,
) -> rusqlite::Result<VehicleLogPosition> {
    Ok(VehicleLogPosition {
        profile: Some(profile.to_string()),
        vehicle_id: vehicle_id.to_string(),
        ts: row.get(0)?,
        lat: row.get(1)?,
        lng: row.get(2)?,
        soc: row.get(3)?,
        range_km: row.get(4)?,
        actual_range_km: row.get(5)?,
        mileage: row.get(6)?,
        vehicle_state: row.get(7)?,
        charge_state: row.get(8)?,
        charging_power_w: row.get(9)?,
        inside_temp: row.get(10)?,
        outside_temp: row.get(11)?,
        software_version: row
            .get::<_, Option<String>>(12)?
            .filter(|value| !value.is_empty()),
    })
}

fn row_to_sample(row: &rusqlite::Row<'_>) -> rusqlite::Result<EnergySample> {
    Ok(EnergySample {
        sampled_at: row.get(0)?,
        power_w: row.get(1)?,
        soc: row.get(2)?,
        range_km: row.get(3)?,
        inside_temp: row.get(4)?,
        outside_temp: row.get(5)?,
    })
}

fn load_geofences(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
) -> Result<Vec<GeofenceRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {GEOFENCE_COLUMNS} FROM geofences WHERE profile = ?1 AND vehicle_id = ?2
         ORDER BY created_at ASC, name ASC"
    ))?;
    let rows = stmt.query_map(params![profile, vehicle_id], row_to_geofence)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn load_samples(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
    session_id: &str,
) -> Result<Vec<EnergySample>> {
    let mut stmt = conn.prepare(
        "SELECT sampled_at, charging_power_w, soc, range_km, inside_temp, outside_temp
         FROM energy_samples WHERE session_id = ?1 AND profile = ?2 AND vehicle_id = ?3
         ORDER BY sampled_at ASC",
    )?;
    let rows = stmt.query_map(params![session_id, profile, vehicle_id], row_to_sample)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn replace_samples(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
    session_id: &str,
    samples: &[EnergySample],
) -> Result<()> {
    conn.execute(
        "DELETE FROM energy_samples WHERE session_id = ?1 AND profile = ?2 AND vehicle_id = ?3",
        params![session_id, profile, vehicle_id],
    )?;
    if samples.is_empty() {
        return Ok(());
    }
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO energy_samples
         (session_id, profile, vehicle_id, sampled_at, charging_power_w, soc, range_km,
          inside_temp, outside_temp)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;
    for sample in samples {
        stmt.execute(params![
            session_id,
            profile,
            vehicle_id,
            sample.sampled_at,
            sample.power_w,
            sample.soc,
            sample.range_km,
            sample.inside_temp,
            sample.outside_temp,
        ])?;
    }
    Ok(())
}

fn load_all_positions(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
) -> Result<Vec<VehicleLogPosition>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {POSITION_COLUMNS} FROM positions WHERE profile = ?1 AND vehicle_id = ?2
         ORDER BY sampled_at ASC"
    ))?;
    let rows = stmt.query_map(params![profile, vehicle_id], |row| {
        row_to_position(row, profile, vehicle_id)
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn position_before(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
    ts: i64,
) -> Result<Option<VehicleLogPosition>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {POSITION_COLUMNS} FROM positions
         WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at < ?3
         ORDER BY sampled_at DESC LIMIT 1"
    ))?;
    let row = stmt
        .query_row(params![profile, vehicle_id, ts], |row| {
            row_to_position(row, profile, vehicle_id)
        })
        .optional()?;
    Ok(row)
}

fn load_positions_from(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
    from: i64,
) -> Result<Vec<VehicleLogPosition>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {POSITION_COLUMNS} FROM positions
         WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at >= ?3
         ORDER BY sampled_at ASC"
    ))?;
    let rows = stmt.query_map(params![profile, vehicle_id, from], |row| {
        row_to_position(row, profile, vehicle_id)
    })?;
    let mut included = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let Some(pred) = position_before(conn, profile, vehicle_id, from)? else {
        return Ok(included);
    };
    let pred_state = state_of_position(&pred);
    let mut earliest = pred.clone();
    included.insert(0, pred);
    if pred_state == "charging" || pred_state == "swap" {
        let max_gap = if pred_state == "swap" {
            SWAP_MAX_GAP_MS
        } else {
            CHARGE_MAX_GAP_MS
        };
        while let Some(prev) = position_before(conn, profile, vehicle_id, earliest.ts)? {
            if state_of_position(&prev) != pred_state {
                break;
            }
            let gap = earliest.ts - prev.ts;
            if gap > max_gap || gap < 0 {
                break;
            }
            earliest = prev.clone();
            included.insert(0, prev);
        }
    }
    Ok(included)
}

fn month_key(start_at: i64) -> String {
    let days = (start_at + SHANGHAI_OFFSET_MS).div_euclid(86_400_000);
    let (year, month, _) = civil_from_days(days);
    format!("{year:04}-{month:02}")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    (year, month as u32, day as u32)
}

fn add_to_bucket(bucket: &mut EnergySummaryBucket, session: &EnergySessionRecord) {
    bucket.session_count += 1;
    if session.kind == EnergyKind::Charge {
        bucket.charge_count += 1;
    } else {
        bucket.swap_count += 1;
    }
    if let Some(energy) = session.energy_kwh {
        bucket.energy_kwh += energy;
        if session.kind == EnergyKind::Charge {
            bucket.charge_energy_kwh += energy;
        } else {
            bucket.swap_energy_kwh += energy;
        }
    }
    if let Some(cost) = session.cost {
        bucket.cost += cost;
        if session.kind == EnergyKind::Charge {
            bucket.charge_cost += cost;
        } else {
            bucket.swap_cost += cost;
        }
    }
    if let Some(duration) = session.duration_min {
        let duration = duration as f64;
        bucket.duration_min += duration;
        if session.kind == EnergyKind::Charge {
            bucket.charge_duration_min += duration;
        } else {
            bucket.swap_duration_min += duration;
        }
    }
}

fn round_bucket(bucket: &EnergySummaryBucket) -> EnergySummaryBucket {
    EnergySummaryBucket {
        session_count: bucket.session_count,
        charge_count: bucket.charge_count,
        swap_count: bucket.swap_count,
        energy_kwh: round2(bucket.energy_kwh),
        charge_energy_kwh: round2(bucket.charge_energy_kwh),
        swap_energy_kwh: round2(bucket.swap_energy_kwh),
        cost: round2(bucket.cost),
        charge_cost: round2(bucket.charge_cost),
        swap_cost: round2(bucket.swap_cost),
        duration_min: round2(bucket.duration_min),
        charge_duration_min: round2(bucket.charge_duration_min),
        swap_duration_min: round2(bucket.swap_duration_min),
    }
}

impl Store {
    pub fn create_geofence(
        &self,
        profile: &str,
        vehicle_id: &str,
        input: &GeofenceInput,
        id: &str,
        now: i64,
    ) -> Result<GeofenceRecord> {
        let normalized = normalize_geofence_input(input)?;
        let record = GeofenceRecord {
            id: id.to_string(),
            profile: profile.to_string(),
            vehicle_id: vehicle_id.to_string(),
            name: normalized.name,
            lat: normalized.lat,
            lng: normalized.lng,
            radius_m: normalized.radius_m,
            cost_per_kwh: normalized.cost_per_kwh,
            cost_per_minute: normalized.cost_per_minute,
            session_fee: normalized.session_fee,
            notes: normalized.notes,
            created_at: now,
            updated_at: now,
        };
        self.conn.execute(
            "INSERT INTO geofences
             (id, profile, vehicle_id, name, lat, lng, radius_m, cost_per_kwh, cost_per_minute,
              session_fee, notes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                &record.id,
                &record.profile,
                &record.vehicle_id,
                &record.name,
                record.lat,
                record.lng,
                record.radius_m,
                record.cost_per_kwh,
                record.cost_per_minute,
                record.session_fee,
                &record.notes,
                record.created_at,
                record.updated_at,
            ],
        )?;
        self.recompute_energy_costs(profile, vehicle_id, now)?;
        Ok(record)
    }

    pub fn list_geofences(&self, profile: &str, vehicle_id: &str) -> Result<Vec<GeofenceRecord>> {
        load_geofences(&self.conn, profile, vehicle_id)
    }

    pub fn recompute_energy_costs(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<()> {
        let fences = load_geofences(&self.conn, profile, vehicle_id)?;
        let rows: Vec<SessionCostRow> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, lat, lng, manual_cost, order_cost, energy_kwh, duration_min
                 FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2",
            )?;
            let mapped = stmt.query_map(params![profile, vehicle_id], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            })?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut update = tx.prepare(
                "UPDATE energy_sessions
                 SET geofence_id = ?1, geofence_name = ?2, geofence_cost = ?3, cost = ?4,
                     cost_source = ?5, updated_at = ?6
                 WHERE id = ?7 AND profile = ?8 AND vehicle_id = ?9",
            )?;
            for (id, lat, lng, manual_cost, order_cost, energy_kwh, duration_min) in rows {
                let fence = match_geofence(&fences, lat, lng);
                let geofence_cost = fence.map(|fence| {
                    calculate_geofence_cost(
                        energy_kwh,
                        duration_min.map(|value| value as f64),
                        fence,
                    )
                });
                let (cost, cost_source) = effective_cost(manual_cost, order_cost, geofence_cost);
                update.execute(params![
                    fence.map(|fence| fence.id.as_str()),
                    fence.map(|fence| fence.name.as_str()),
                    geofence_cost,
                    cost,
                    cost_source.as_str(),
                    now,
                    id,
                    profile,
                    vehicle_id,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn sync_energy_from_positions(
        &self,
        profile: &str,
        vehicle_id: &str,
        from: Option<i64>,
        now: i64,
    ) -> Result<EnergySyncResult> {
        let usable_kwh = self
            .read_usable_kwh(profile, vehicle_id)?
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(DEFAULT_USABLE_KWH);
        let positions = match from {
            Some(from) => load_positions_from(&self.conn, profile, vehicle_id, from)?,
            None => load_all_positions(&self.conn, profile, vehicle_id)?,
        };
        let segments = build_energy_segments(&positions, usable_kwh);
        let emit: Vec<BuiltEnergySegment> = match from {
            Some(from) => segments
                .into_iter()
                .filter(|segment| segment.end_at >= from)
                .collect(),
            None => segments,
        };
        let fences = load_geofences(&self.conn, profile, vehicle_id)?;
        let tx = self.conn.unchecked_transaction()?;
        let mut charge = 0u32;
        let mut swap = 0u32;
        let mut samples_written = 0usize;
        let mut wrote = false;
        {
            let mut prev_stmt = tx.prepare(
                "SELECT manual_cost, notes, created_at FROM energy_sessions
                 WHERE id = ?1 AND profile = ?2 AND vehicle_id = ?3",
            )?;
            let mut upsert = tx.prepare(
                "INSERT INTO energy_sessions (
                    id, profile, vehicle_id, kind, source, start_at, end_at, duration_min,
                    start_soc, end_soc, start_range_km, end_range_km, start_mileage, end_mileage,
                    energy_kwh, energy_source, max_power_w, station_name, address, lat, lng,
                    geofence_id, geofence_name, order_no, order_cost, geofence_cost, manual_cost,
                    cost, cost_source, currency, notes, confidence, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                           ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28,
                           ?29, ?30, ?31, ?32, ?33, ?34)
                 ON CONFLICT(id) DO UPDATE SET
                    source = excluded.source,
                    start_at = excluded.start_at,
                    end_at = excluded.end_at,
                    duration_min = excluded.duration_min,
                    start_soc = excluded.start_soc,
                    end_soc = excluded.end_soc,
                    start_range_km = excluded.start_range_km,
                    end_range_km = excluded.end_range_km,
                    start_mileage = excluded.start_mileage,
                    end_mileage = excluded.end_mileage,
                    energy_kwh = excluded.energy_kwh,
                    energy_source = excluded.energy_source,
                    max_power_w = excluded.max_power_w,
                    lat = excluded.lat,
                    lng = excluded.lng,
                    geofence_id = excluded.geofence_id,
                    geofence_name = excluded.geofence_name,
                    order_cost = excluded.order_cost,
                    geofence_cost = excluded.geofence_cost,
                    cost = excluded.cost,
                    cost_source = excluded.cost_source,
                    confidence = excluded.confidence,
                    updated_at = excluded.updated_at",
            )?;
            for segment in &emit {
                let session_id = match segment.kind {
                    EnergyKind::Charge => {
                        format!("charge:{profile}:{vehicle_id}:{}", segment.start_at)
                    }
                    EnergyKind::Swap => {
                        format!("swap:{profile}:{vehicle_id}:pos:{}", segment.start_at)
                    }
                };
                let duration_min = duration_min_of(segment.start_at, Some(segment.end_at));
                let prev = prev_stmt
                    .query_row(params![&session_id, profile, vehicle_id], |row| {
                        Ok((
                            row.get::<_, Option<f64>>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, i64>(2)?,
                        ))
                    })
                    .optional()?;
                let (existing_manual, existing_notes, created_at) = match prev {
                    Some((manual, notes, created_at)) => (manual, notes, created_at),
                    None => (None, None, now),
                };
                let fence = match_geofence(&fences, segment.lat, segment.lng);
                let geofence_cost = fence.map(|fence| {
                    calculate_geofence_cost(
                        segment.energy_kwh,
                        duration_min.map(|value| value as f64),
                        fence,
                    )
                });
                let (cost, cost_source) = effective_cost(existing_manual, None, geofence_cost);
                upsert.execute(params![
                    &session_id,
                    profile,
                    vehicle_id,
                    segment.kind.as_str(),
                    "positions",
                    segment.start_at,
                    Some(segment.end_at),
                    duration_min,
                    segment.start_soc,
                    segment.end_soc,
                    segment.start_range_km,
                    segment.end_range_km,
                    segment.start_mileage,
                    segment.end_mileage,
                    segment.energy_kwh,
                    segment.energy_source.as_str(),
                    segment.max_power_w,
                    Option::<String>::None,
                    Option::<String>::None,
                    segment.lat,
                    segment.lng,
                    fence.map(|fence| fence.id.as_str()),
                    fence.map(|fence| fence.name.as_str()),
                    Option::<String>::None,
                    Option::<f64>::None,
                    geofence_cost,
                    existing_manual,
                    cost,
                    cost_source.as_str(),
                    "CNY",
                    existing_notes.as_deref(),
                    segment.confidence.as_str(),
                    created_at,
                    now,
                ])?;
                replace_samples(&tx, profile, vehicle_id, &session_id, &segment.samples)?;
                samples_written += segment.samples.len();
                match segment.kind {
                    EnergyKind::Charge => charge += 1,
                    EnergyKind::Swap => swap += 1,
                }
                wrote = true;
            }
        }
        tx.commit()?;
        if wrote {
            self.recompute_energy_costs(profile, vehicle_id, now)?;
        }
        Ok(EnergySyncResult {
            charge,
            swap,
            samples: samples_written as u32,
        })
    }

    pub fn list_energy_sessions(
        &self,
        profile: &str,
        vehicle_id: &str,
        query: Option<&EnergyListQuery>,
    ) -> Result<EnergySessionList> {
        let query = query.cloned().unwrap_or_default();
        let limit = query
            .limit
            .filter(|value| value.is_finite())
            .map(|value| value.trunc().clamp(1.0, 500.0) as i64)
            .unwrap_or(100);
        let offset = query
            .offset
            .filter(|value| value.is_finite())
            .map(|value| value.trunc().max(0.0) as i64)
            .unwrap_or(0);
        let mut where_sql = String::from("profile = ? AND vehicle_id = ?");
        let mut where_params = vec![
            SqlValue::Text(profile.to_string()),
            SqlValue::Text(vehicle_id.to_string()),
        ];
        if let Some(kind) = query.kind {
            where_sql.push_str(" AND kind = ?");
            where_params.push(SqlValue::Text(kind.as_str().to_string()));
        }
        if let Some(from) = query.from.filter(|value| value.is_finite()) {
            where_sql.push_str(" AND start_at >= ?");
            where_params.push(SqlValue::Real(from));
        }
        if let Some(to) = query.to.filter(|value| value.is_finite()) {
            where_sql.push_str(" AND start_at < ?");
            where_params.push(SqlValue::Real(to));
        }
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM energy_sessions WHERE {where_sql}"),
            params_from_iter(where_params.iter()),
            |row| row.get(0),
        )?;
        let mut list_params = where_params.clone();
        list_params.push(SqlValue::Integer(limit));
        list_params.push(SqlValue::Integer(offset));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} FROM energy_sessions WHERE {where_sql}
             ORDER BY start_at DESC, id ASC LIMIT ? OFFSET ?"
        ))?;
        let rows = stmt.query_map(params_from_iter(list_params.iter()), row_to_session)?;
        let sessions = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(EnergySessionList { sessions, total })
    }

    pub fn get_energy_session(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
    ) -> Result<Option<EnergySessionDetail>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} FROM energy_sessions
             WHERE id = ?1 AND profile = ?2 AND vehicle_id = ?3"
        ))?;
        let session = stmt
            .query_row(params![id, profile, vehicle_id], row_to_session)
            .optional()?;
        let Some(session) = session else {
            return Ok(None);
        };
        let samples = load_samples(&self.conn, profile, vehicle_id, id)?;
        Ok(Some(EnergySessionDetail { session, samples }))
    }

    pub fn summarize_energy(
        &self,
        profile: &str,
        vehicle_id: &str,
        query: Option<&EnergySummaryQuery>,
    ) -> Result<EnergySummary> {
        let query = query.cloned().unwrap_or_default();
        let mut where_sql = String::from("profile = ? AND vehicle_id = ?");
        let mut where_params = vec![
            SqlValue::Text(profile.to_string()),
            SqlValue::Text(vehicle_id.to_string()),
        ];
        if let Some(kind) = query.kind {
            where_sql.push_str(" AND kind = ?");
            where_params.push(SqlValue::Text(kind.as_str().to_string()));
        }
        if let Some(from) = query.from.filter(|value| value.is_finite()) {
            where_sql.push_str(" AND start_at >= ?");
            where_params.push(SqlValue::Real(from));
        }
        if let Some(to) = query.to.filter(|value| value.is_finite()) {
            where_sql.push_str(" AND start_at < ?");
            where_params.push(SqlValue::Real(to));
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} FROM energy_sessions WHERE {where_sql}"
        ))?;
        let rows = stmt.query_map(params_from_iter(where_params.iter()), row_to_session)?;
        let sessions = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut total = EnergySummaryBucket::default();
        let mut monthly: BTreeMap<String, EnergySummaryBucket> = BTreeMap::new();
        for session in &sessions {
            let month = month_key(session.start_at);
            add_to_bucket(&mut total, session);
            add_to_bucket(monthly.entry(month).or_default(), session);
        }
        let bucket = round_bucket(&total);
        let avg_cost_per_kwh = if bucket.energy_kwh > 0.0 {
            Some(round2(bucket.cost / bucket.energy_kwh))
        } else {
            None
        };
        let monthly = monthly
            .into_iter()
            .map(|(month, bucket)| EnergyMonthlyBucket {
                bucket: round_bucket(&bucket),
                month,
            })
            .collect();
        Ok(EnergySummary {
            bucket,
            from: query.from.filter(|value| value.is_finite()),
            to: query.to.filter(|value| value.is_finite()),
            currency: "CNY".to_string(),
            avg_cost_per_kwh,
            monthly,
        })
    }
}
