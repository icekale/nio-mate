//! Energy persistence mirroring the SQLite half of `scripts/energy-log.ts`:
//! geofence creation/list, position-derived charge/swap sessions, order-backed
//! swap session sync, manual cost override, cost recompute, session list/detail
//! and summaries.

use std::collections::{BTreeMap, BTreeSet};

use nio_core::energy::{same_charge, sample_from_position, SWAP_MAX_GAP_MS};
use nio_core::parking::ParkingRule;
use nio_core::tariff::{normalize_tariffs, Tariff};
use nio_core::{
    build_segments_around_swaps, duration_min_of, effective_cost, local_day_key, match_geofence,
    round2, session_geofence_cost, state_of_position, BuiltEnergySegment, Capacity, Confidence,
    CostSource, EnergyKind, EnergySample, EnergySessionRecord, EnergySource, GeofenceRecord,
    SessionSource, VehicleLogPosition, SHANGHAI_OFFSET_MS, SWAP_DEFAULT_WINDOW_MS,
    SWAP_MATCH_GAP_MS, SWAP_SOC_BRACKET_MS,
};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, ErrorCode, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::charge_orders;
use crate::earlier_charges::MIN_GAIN;
use crate::swap_payments::{order_energy, swap_cost, SwapPayments};
use crate::swap_readings::SwapReading;
use crate::{Result, Store, StoreError};

const GEOFENCE_ERROR: &str = "地理围栏参数无效";
const POSITION_COLUMNS: &str = "sampled_at, lat, lng, soc, range_km, actual_range_km, mileage, \
    vehicle_state, charge_state, charging_power_w, inside_temp, outside_temp, software_version";
const SESSION_COLUMNS: &str =
    "id, profile, vehicle_id, kind, source, start_at, end_at, duration_min, \
    start_soc, end_soc, start_range_km, end_range_km, start_mileage, end_mileage, energy_kwh, \
    energy_source, max_power_w, station_name, address, lat, lng, geofence_id, geofence_name, \
    order_no, order_cost, geofence_cost, manual_cost, cost, cost_source, currency, notes, \
    confidence, created_at, updated_at";
const ORDER_SESSION_UPSERT: &str = "INSERT INTO energy_sessions (
        id, profile, vehicle_id, kind, source, start_at, end_at, duration_min,
        start_soc, end_soc, start_range_km, end_range_km, start_mileage, end_mileage,
        energy_kwh, energy_source, max_power_w, station_name, address, lat, lng,
        geofence_id, geofence_name, order_no, order_cost, geofence_cost, manual_cost,
        cost, cost_source, currency, notes, confidence, created_at, updated_at
    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
              ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34)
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
        station_name = excluded.station_name,
        address = excluded.address,
        lat = excluded.lat,
        lng = excluded.lng,
        geofence_id = excluded.geofence_id,
        geofence_name = excluded.geofence_name,
        order_no = excluded.order_no,
        order_cost = excluded.order_cost,
        geofence_cost = excluded.geofence_cost,
        manual_cost = excluded.manual_cost,
        cost = excluded.cost,
        cost_source = excluded.cost_source,
        notes = excluded.notes,
        confidence = excluded.confidence,
        updated_at = excluded.updated_at";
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
    pub tariffs: Option<Vec<Tariff>>,
    pub free: Option<bool>,
    pub parking: Option<ParkingRule>,
    pub notify: Option<bool>,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SwapSyncResult {
    pub upserted: u32,
    pub merged: u32,
    pub ignored: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillState {
    pub profile: String,
    pub vehicle_id: String,
    pub positions_count: i64,
    pub positions_max_at: Option<i64>,
    pub orders_count: i64,
    pub orders_max_updated: Option<i64>,
    pub checked_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BackfillFingerprint {
    positions_count: i64,
    positions_max_at: Option<i64>,
    orders_count: i64,
    orders_max_updated: Option<i64>,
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
    pub samples: Vec<SampleDetail>,
}

/// A sample with what the battery was charged with; older ones have no such readings.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleDetail {
    #[serde(flatten)]
    pub sample: EnergySample,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voltage: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<f64>,
}

fn none(count: &i64) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySummaryBucket {
    pub session_count: i64,
    pub charge_count: i64,
    /// The part of `charge_count` that was worked out from NIO's trips.
    #[serde(skip_serializing_if = "none")]
    pub charge_estimated_count: i64,
    /// How many of those have no price, which is not the same as 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charge_estimated_unpriced_count: Option<i64>,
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
    tariffs: Vec<Tariff>,
    free: bool,
    parking: Option<ParkingRule>,
    notify: bool,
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
    i64,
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
    if input.parking.as_ref().is_some_and(|rule| !rule.is_valid()) {
        return Err(invalid_geofence());
    }
    let tariffs = normalize_tariffs(input.tariffs.clone().unwrap_or_default())
        .ok_or_else(invalid_geofence)?;
    let (cost_per_kwh, cost_per_minute, session_fee) = (
        rate(input.cost_per_kwh)?,
        rate(input.cost_per_minute)?,
        rate(input.session_fee)?,
    );
    let priced = cost_per_kwh > 0.0 || cost_per_minute > 0.0 || session_fee > 0.0;
    Ok(NormalizedGeofence {
        // A price says more than the mark, which may be left from before.
        free: input.free.unwrap_or(false) && !priced && tariffs.is_empty(),
        parking: input.parking.clone(),
        notify: input.notify.unwrap_or(false),
        name: name.to_string(),
        lat,
        lng,
        radius_m,
        cost_per_kwh,
        cost_per_minute,
        session_fee,
        tariffs,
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
        tariffs: Vec::new(),
        free: false,
        parking: None,
        notify: false,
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
    let mut fences = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = conn.prepare(
        "SELECT geofence_id, tariffs, parking, notify, free FROM geofence_rules WHERE profile = ?1 AND vehicle_id = ?2",
    )?;
    let mut rows = stmt.query(params![profile, vehicle_id])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        if let Some(fence) = fences.iter_mut().find(|fence| fence.id == id) {
            let tariffs: String = row.get(1)?;
            fence.tariffs = serde_json::from_str(&tariffs).unwrap_or_default();
            let parking: Option<String> = row.get(2)?;
            fence.parking = parking.and_then(|text| serde_json::from_str(&text).ok());
            fence.notify = row.get(3)?;
            fence.free = row.get(4)?;
        }
    }
    Ok(fences)
}

/// Before geofences could be marked as free, a charge in one without a price was stored as ¥0. It is
/// not known what it cost, by the same rule as `session_geofence_cost`.
pub(crate) fn forget_unpriced_costs(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE energy_sessions SET geofence_cost = NULL,
            cost = CASE cost_source WHEN 'geofence' THEN NULL ELSE cost END,
            cost_source = CASE cost_source WHEN 'geofence' THEN 'none' ELSE cost_source END
         WHERE geofence_cost = 0 AND EXISTS (
            SELECT 1 FROM geofences AS fence
            LEFT JOIN geofence_rules AS rule ON rule.geofence_id = fence.id
            WHERE fence.id = energy_sessions.geofence_id
              AND COALESCE(fence.cost_per_kwh, 0) <= 0 AND COALESCE(fence.cost_per_minute, 0) <= 0
              AND COALESCE(fence.session_fee, 0) <= 0 AND COALESCE(rule.free, 0) = 0
              AND NOT EXISTS (
                SELECT 1 FROM json_each(IIF(json_valid(rule.tariffs), rule.tariffs, '[]')) AS tariff
                WHERE COALESCE(tariff.value ->> '$.from', '')
                    <= date(energy_sessions.start_at / 1000 + 28800, 'unixepoch')))",
        [],
    )?;
    Ok(())
}

fn save_geofence_rules(conn: &Connection, fence: &GeofenceRecord) -> Result<()> {
    let tariffs = serde_json::to_string(&fence.tariffs).map_err(|_| invalid_geofence())?;
    let parking = fence
        .parking
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| invalid_geofence())?;
    conn.execute(
        "INSERT INTO geofence_rules (geofence_id, profile, vehicle_id, tariffs, parking, updated_at, notify, free)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(geofence_id) DO UPDATE SET
            tariffs = excluded.tariffs, parking = excluded.parking,
            updated_at = excluded.updated_at, notify = excluded.notify, free = excluded.free",
        params![
            fence.id,
            fence.profile,
            fence.vehicle_id,
            tariffs,
            parking,
            fence.updated_at,
            fence.notify,
            fence.free
        ],
    )?;
    Ok(())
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
    // Back to the start of a running charge or swap, and one sample further: what the battery
    // gained before the first charging sample counts too.
    let state = state_of_position(&pred);
    let mut earliest = pred.clone();
    included.insert(0, pred);
    if state != "charging" && state != "swap" {
        return Ok(included);
    }
    while let Some(prev) = position_before(conn, profile, vehicle_id, earliest.ts)? {
        let joined = state_of_position(&prev) == state
            && match state {
                "swap" => earliest.ts - prev.ts <= SWAP_MAX_GAP_MS,
                _ => same_charge(&prev, &earliest),
            };
        included.insert(0, prev.clone());
        if !joined {
            break;
        }
        earliest = prev;
    }
    Ok(included)
}

fn month_key(start_at: i64) -> String {
    local_day_key(start_at, SHANGHAI_OFFSET_MS)[..7].to_string()
}

fn add_to_bucket(bucket: &mut EnergySummaryBucket, session: &EnergySessionRecord) {
    bucket.session_count += 1;
    if session.kind == EnergyKind::Charge {
        bucket.charge_count += 1;
        if session.source == SessionSource::Trips {
            bucket.charge_estimated_count += 1;
            *bucket.charge_estimated_unpriced_count.get_or_insert(0) +=
                i64::from(session.cost.is_none());
        }
    } else {
        bucket.swap_count += 1;
    }
    // A swap can return a less charged battery. Keep the signed figure on the record only.
    if let Some(energy) = session
        .energy_kwh
        .filter(|kwh| session.kind == EnergyKind::Charge || *kwh > 0.0)
    {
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
        charge_estimated_count: bucket.charge_estimated_count,
        charge_estimated_unpriced_count: bucket.charge_estimated_unpriced_count,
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

fn finite_or_null(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite())
}

pub(crate) fn js_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn location_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) if number.as_f64().is_some_and(|v| v.is_finite()) => {
            number.to_string()
        }
        _ => String::new(),
    }
}

/// NIO writes `蔚来换电站` before or after the name of the same station.
pub(crate) fn short_station_name(address: &str) -> String {
    const LABEL: &str = "蔚来换电站";
    let name = address.trim();
    let name = name.strip_suffix(LABEL).unwrap_or(name);
    name.strip_prefix(LABEL).unwrap_or(name).trim().to_string()
}

pub(crate) fn safe_order_location(order: &Value) -> String {
    let resource_address = location_text(order.get("resourceAddress"));
    let pick_up_name = location_text(order.get("pickUpName"));
    let return_name = location_text(order.get("returnName"));
    let address = location_text(order.get("address"));
    if !resource_address.is_empty() {
        return short_station_name(&resource_address);
    }
    if !pick_up_name.is_empty() && !return_name.is_empty() {
        return format!(
            "{} → {}",
            short_station_name(&pick_up_name),
            short_station_name(&return_name)
        );
    }
    if !pick_up_name.is_empty() {
        return short_station_name(&pick_up_name);
    }
    if !return_name.is_empty() {
        return short_station_name(&return_name);
    }
    if !address.is_empty() {
        return address;
    }
    if let Some(ext) = order.get("extendInfo").and_then(Value::as_object) {
        if let Some(dealer) = ext.get("dealer_info").and_then(Value::as_object) {
            let name = location_text(dealer.get("dealer_name"));
            if !name.is_empty() {
                return name;
            }
        }
        if let Some(location) = ext
            .get("expected_service_location")
            .and_then(Value::as_object)
        {
            let poi_name = location_text(location.get("poi_name"));
            if !poi_name.is_empty() {
                return poi_name;
            }
            let poi_address = location_text(location.get("poi_address"));
            if !poi_address.is_empty() {
                return poi_address;
            }
        }
    }
    "—".to_string()
}

fn order_finish_raw(order: &Value) -> Option<&Value> {
    order
        .get("extendInfo")?
        .as_object()?
        .get("order_finish_info")?
        .as_object()?
        .get("finish_time")
}

pub(crate) fn epoch_ms(value: Option<&Value>) -> Option<i64> {
    let raw = match value? {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return None;
            }
            trimmed.parse::<f64>().ok()?
        }
        _ => return None,
    };
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let ms = if raw < 1e11 { raw * 1000.0 } else { raw };
    Some(ms as i64)
}

pub(crate) fn is_eligible_swap_order(order: &Value) -> bool {
    if order.get("orderType").and_then(Value::as_str) != Some("pe_shaman_change") {
        return false;
    }
    let status = js_string(order.get("orderStatus"));
    let status = status.trim();
    let name = js_string(order.get("orderStatusName"));
    let cancelled =
        status == "255" || status == "900" || name.contains("取消") || name.contains("终止");
    if cancelled {
        return false;
    }
    status == "100" || status == "1000" || name.contains("完成") || name.contains("已支付")
}

/// The car an order belongs to: the one it names, else `vehicle_id`. `None` while no car is
/// chosen, because the `default` scope is not a real car.
pub(crate) fn order_vehicle<'a>(order: &'a Value, vehicle_id: &'a str) -> Option<&'a str> {
    order
        .get("vehicleId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .or_else(|| (vehicle_id != nio_core::DEFAULT_VEHICLE).then_some(vehicle_id))
}

pub(crate) fn parse_order_cost(order: &Value) -> Option<f64> {
    match order.get("priceCash") {
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                if let Ok(value) = trimmed.parse::<f64>() {
                    if value.is_finite() && value >= 0.0 {
                        return Some(value);
                    }
                }
            }
        }
        Some(Value::Number(number)) => {
            if let Some(value) = number.as_f64() {
                if value.is_finite() && value >= 0.0 {
                    return Some(value);
                }
            }
        }
        _ => {}
    }
    let payment = order
        .get("extendInfo")
        .and_then(Value::as_object)
        .and_then(|ext| ext.get("paymentInfo"))
        .and_then(Value::as_array)?;
    let mut amounts = Vec::new();
    for item in payment {
        let Some(item) = item.as_object() else {
            continue;
        };
        let Some(amount) = item.get("amount").and_then(Value::as_f64) else {
            continue;
        };
        if amount.is_finite() {
            amounts.push(amount);
        }
    }
    if amounts.is_empty() {
        None
    } else {
        Some(round2(amounts.iter().sum()))
    }
}

fn interval_gap(a_start: i64, a_end: i64, b_start: i64, b_end: i64) -> i64 {
    (a_start.max(b_start) - a_end.min(b_end)).max(0)
}

fn interval_overlap(a_start: i64, a_end: i64, b_start: i64, b_end: i64) -> i64 {
    a_end.min(b_end) - a_start.max(b_start)
}

fn has_soc_rise(start_soc: Option<f64>, end_soc: Option<f64>) -> bool {
    match (start_soc, end_soc) {
        (Some(start), Some(end)) if start.is_finite() && end.is_finite() => end > start,
        _ => false,
    }
}

fn is_coherent_swap_energy(
    energy_kwh: Option<f64>,
    start_soc: Option<f64>,
    end_soc: Option<f64>,
) -> bool {
    energy_kwh.is_some() && has_soc_rise(start_soc, end_soc)
}

fn swap_confidence(has_finish: bool, has_soc_bracket: bool) -> Confidence {
    if has_finish && has_soc_bracket {
        Confidence::High
    } else if has_finish || has_soc_bracket {
        Confidence::Medium
    } else {
        Confidence::Low
    }
}

fn order_row_has_finish(row: &EnergySessionRecord) -> bool {
    if row.end_at.is_none() {
        return false;
    }
    match row.confidence {
        Confidence::High => true,
        Confidence::Low => false,
        Confidence::Medium => !is_coherent_swap_energy(row.energy_kwh, row.start_soc, row.end_soc),
    }
}

fn find_overlapping_order_swap_index(
    rows: &[EnergySessionRecord],
    seg_start: i64,
    seg_end: i64,
) -> Option<usize> {
    let mut best: Option<(usize, i64)> = None;
    for (index, row) in rows.iter().enumerate() {
        let order_end = row.end_at.unwrap_or(row.start_at + SWAP_DEFAULT_WINDOW_MS);
        let gap = interval_gap(row.start_at, order_end, seg_start, seg_end);
        if gap > SWAP_MATCH_GAP_MS {
            continue;
        }
        let better = match best {
            None => true,
            Some((best_index, best_gap)) => {
                let best_row = &rows[best_index];
                gap < best_gap
                    || (gap == best_gap && row.start_at < best_row.start_at)
                    || (gap == best_gap
                        && row.start_at == best_row.start_at
                        && row.id < best_row.id)
            }
        };
        if better {
            best = Some((index, gap));
        }
    }
    best.map(|(index, _)| index)
}

struct MergedSwapFields {
    lat: Option<f64>,
    lng: Option<f64>,
    start_soc: Option<f64>,
    end_soc: Option<f64>,
    start_range_km: Option<f64>,
    end_range_km: Option<f64>,
    start_mileage: Option<f64>,
    end_mileage: Option<f64>,
    energy_kwh: Option<f64>,
    energy_source: EnergySource,
    confidence: Confidence,
}

fn merge_order_swap_from_segment(
    row: &EnergySessionRecord,
    seg: &BuiltEnergySegment,
) -> (bool, MergedSwapFields) {
    let has_finish = order_row_has_finish(row);
    let mut start_soc = row.start_soc;
    let mut end_soc = row.end_soc;
    let mut energy_kwh = row.energy_kwh;
    let mut energy_source = row.energy_source;
    if !is_coherent_swap_energy(row.energy_kwh, row.start_soc, row.end_soc) {
        let seg_has_evidence =
            seg.start_soc.is_some() || seg.end_soc.is_some() || seg.energy_kwh.is_some();
        if seg_has_evidence {
            start_soc = seg.start_soc;
            end_soc = seg.end_soc;
            energy_kwh = seg.energy_kwh;
            energy_source = if energy_kwh.is_none() {
                EnergySource::None
            } else {
                seg.energy_source
            };
        }
    }
    let has_soc_bracket = is_coherent_swap_energy(energy_kwh, start_soc, end_soc);
    let confidence = swap_confidence(has_finish, has_soc_bracket);
    let next = MergedSwapFields {
        lat: row.lat.or(seg.lat),
        lng: row.lng.or(seg.lng),
        start_soc,
        end_soc,
        start_range_km: row.start_range_km.or(seg.start_range_km),
        end_range_km: row.end_range_km.or(seg.end_range_km),
        start_mileage: row.start_mileage.or(seg.start_mileage),
        end_mileage: row.end_mileage.or(seg.end_mileage),
        energy_kwh,
        energy_source,
        confidence,
    };
    let changed = next.lat != row.lat
        || next.lng != row.lng
        || next.start_soc != row.start_soc
        || next.end_soc != row.end_soc
        || next.start_range_km != row.start_range_km
        || next.end_range_km != row.end_range_km
        || next.start_mileage != row.start_mileage
        || next.end_mileage != row.end_mileage
        || next.energy_kwh != row.energy_kwh
        || next.energy_source != row.energy_source
        || next.confidence != row.confidence;
    (changed, next)
}

fn load_order_backed_swaps(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
) -> Result<Vec<EnergySessionRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SESSION_COLUMNS} FROM energy_sessions
         WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'swap' AND order_no IS NOT NULL"
    ))?;
    let rows = stmt.query_map(params![profile, vehicle_id], row_to_session)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn pick_provisional_swap<'a>(
    rows: &'a [EnergySessionRecord],
    deleted: &BTreeSet<String>,
    order_start: i64,
    order_end: i64,
) -> Option<&'a EnergySessionRecord> {
    let mut best: Option<(&'a EnergySessionRecord, i64, i64)> = None;
    for row in rows {
        if deleted.contains(&row.id) {
            continue;
        }
        let p_start = row.start_at;
        let p_end = row.end_at.unwrap_or(row.start_at);
        let gap = interval_gap(p_start, p_end, order_start, order_end);
        if gap > SWAP_MATCH_GAP_MS {
            continue;
        }
        let overlap = interval_overlap(p_start, p_end, order_start, order_end);
        let better = match best {
            None => true,
            Some((best_row, best_overlap, best_gap)) => {
                overlap > best_overlap
                    || (overlap == best_overlap && gap < best_gap)
                    || (overlap == best_overlap && gap == best_gap && p_start < best_row.start_at)
                    || (overlap == best_overlap
                        && gap == best_gap
                        && p_start == best_row.start_at
                        && row.id < best_row.id)
            }
        };
        if better {
            best = Some((row, overlap, gap));
        }
    }
    best.map(|(row, _, _)| row)
}

fn pick_swap_location(
    rows: &[VehicleLogPosition],
    window_start: i64,
    window_end: i64,
) -> Option<(f64, f64)> {
    let mut best: Option<(f64, f64)> = None;
    let mut best_score: i128 = i128::MAX;
    for pos in rows {
        let lat = finite_or_null(pos.lat);
        let lng = finite_or_null(pos.lng);
        if !nio_core::is_valid_gps(lat, lng) {
            continue;
        }
        let in_window = pos.ts >= window_start && pos.ts <= window_end;
        let preferred = in_window || pos.vehicle_state == Some(4.0);
        let distance = if in_window {
            0
        } else if pos.ts < window_start {
            window_start - pos.ts
        } else {
            pos.ts - window_end
        };
        let score = if preferred {
            distance as i128
        } else {
            1_000_000_000_000_i128 + distance as i128
        };
        if score < best_score {
            best_score = score;
            best = Some((lat.unwrap_or_default(), lng.unwrap_or_default()));
        }
    }
    best
}

fn merge_energy_samples(existing: &[EnergySample], incoming: &[EnergySample]) -> Vec<EnergySample> {
    let mut by_time: BTreeMap<i64, EnergySample> = BTreeMap::new();
    for sample in existing {
        by_time.insert(sample.sampled_at, sample.clone());
    }
    for sample in incoming {
        by_time.insert(sample.sampled_at, sample.clone());
    }
    by_time.into_values().collect()
}

fn same_energy_sample(a: &EnergySample, b: &EnergySample) -> bool {
    a.sampled_at == b.sampled_at
        && a.power_w == b.power_w
        && a.soc == b.soc
        && a.range_km == b.range_km
        && a.inside_temp == b.inside_temp
        && a.outside_temp == b.outside_temp
}

fn energy_samples_changed(before: &[EnergySample], after: &[EnergySample]) -> bool {
    if before.len() != after.len() {
        return true;
    }
    after
        .iter()
        .zip(before.iter())
        .any(|(new, old)| !same_energy_sample(old, new))
}

/// Whether the database itself refuses, so that the next order would fail as well. Otherwise it is
/// about this one: it does not fit, or a value in its session is not what it should be.
fn database_failed(err: &StoreError) -> bool {
    match err {
        StoreError::Io(_) => true,
        StoreError::Sqlite(err) => err
            .sqlite_error_code()
            .is_some_and(|code| code != ErrorCode::ConstraintViolation),
        StoreError::Invalid(_) => false,
    }
}

fn load_session_by_id(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
    id: &str,
) -> Result<Option<EnergySessionRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SESSION_COLUMNS} FROM energy_sessions
         WHERE id = ?1 AND profile = ?2 AND vehicle_id = ?3"
    ))?;
    Ok(stmt
        .query_row(params![id, profile, vehicle_id], row_to_session)
        .optional()?)
}

fn load_provisional_swaps(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
) -> Result<Vec<EnergySessionRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SESSION_COLUMNS} FROM energy_sessions
         WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'swap'
           AND source = 'positions' AND order_no IS NULL"
    ))?;
    let rows = stmt.query_map(params![profile, vehicle_id], row_to_session)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn load_positions_range(
    conn: &Connection,
    profile: &str,
    vehicle_id: &str,
    start: i64,
    end: i64,
) -> Result<Vec<VehicleLogPosition>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {POSITION_COLUMNS} FROM positions
         WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at >= ?3 AND sampled_at <= ?4
         ORDER BY sampled_at ASC"
    ))?;
    let rows = stmt.query_map(params![profile, vehicle_id, start, end], |row| {
        row_to_position(row, profile, vehicle_id)
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The first sample after the order can still be in the queue. A later charge can only tell
/// us the level it started at, never what was gained while plugged in.
fn sampled_swap(
    conn: &Connection,
    row: &mut EnergySessionRecord,
    capacity: &Capacity,
) -> Result<()> {
    let valid = |soc: &f64| (0.0..=100.0).contains(soc);
    let start = row.start_soc.filter(valid);
    let end = row.end_soc.filter(valid);
    let at = row.start_at;
    let lower = at - SWAP_SOC_BRACKET_MS;
    let upper = row.end_at.unwrap_or(at + SWAP_DEFAULT_WINDOW_MS) + SWAP_SOC_BRACKET_MS;
    let (profile, vehicle) = (&row.profile, &row.vehicle_id);
    // Stop at the next charge or swap, even when the original sync saw its higher SOC.
    let next: Option<i64> = conn.query_row(
        "SELECT MIN(start_at) FROM energy_sessions
         WHERE profile = ?1 AND vehicle_id = ?2 AND start_at > ?3 AND start_at < ?4",
        params![profile, vehicle, at, upper],
        |row| row.get(0),
    )?;
    if next.is_none()
        && start
            .zip(end)
            .is_some_and(|(before, after)| after - before >= MIN_GAIN)
        && row.energy_kwh.is_some_and(|kwh| kwh > 0.0)
    {
        return Ok(());
    }

    let upper = next.unwrap_or(upper);
    let positions = load_positions_range(conn, profile, vehicle, lower, upper)?;
    let until = positions
        .iter()
        .find(|pos| pos.ts > at && state_of_position(pos) == "charging")
        .map_or(upper, |pos| pos.ts);
    let saved = load_samples(conn, profile, vehicle, &row.id)?;
    let latest: Vec<_> = positions.iter().map(sample_from_position).collect();
    let samples = merge_energy_samples(&saved, &latest);
    let mut levels = samples.iter().filter_map(|sample| {
        let soc = sample.soc.filter(valid)?;
        (lower..=until)
            .contains(&sample.sampled_at)
            .then_some((sample.sampled_at, soc))
    });
    let before = levels
        .clone()
        .rfind(|(ts, _)| *ts <= at)
        .map(|(_, soc)| soc)
        .or(start);
    let done = row.end_at.unwrap_or(at);
    let after = before.and_then(|before| {
        levels.find_map(|(ts, soc)| {
            (ts > at && ts >= done && soc - before >= MIN_GAIN).then_some(soc)
        })
    });
    row.start_soc = before;
    row.end_soc = after;
    row.energy_kwh = before
        .zip(after)
        .map(|(before, after)| round2((after - before) / 100.0 * capacity.at(at)));
    row.energy_source = if row.energy_kwh.is_some() {
        EnergySource::SocDelta
    } else {
        EnergySource::None
    };
    Ok(())
}

struct SwapApplyOutcome {
    merged_provisional: Option<String>,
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
            tariffs: normalized.tariffs,
            free: normalized.free,
            parking: normalized.parking,
            notify: normalized.notify,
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
        save_geofence_rules(&self.conn, &record)?;
        self.recompute_energy_costs(profile, vehicle_id, now)?;
        Ok(record)
    }

    /// Applies the given fields to one geofence and reprices the sessions. `None` when it does not
    /// exist in this scope.
    pub fn update_geofence(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
        patch: &serde_json::Map<String, Value>,
        now: i64,
    ) -> Result<Option<GeofenceRecord>> {
        let Some(mut record) = load_geofences(&self.conn, profile, vehicle_id)?
            .into_iter()
            .find(|fence| fence.id == id)
        else {
            return Ok(None);
        };
        let mut merged = serde_json::to_value(&record).map_err(|_| invalid_geofence())?;
        for (key, value) in patch {
            merged[key] = value.clone();
        }
        let input: GeofenceInput =
            serde_json::from_value(merged).map_err(|_| invalid_geofence())?;
        let next = normalize_geofence_input(&input)?;
        record.name = next.name;
        record.lat = next.lat;
        record.lng = next.lng;
        record.radius_m = next.radius_m;
        record.cost_per_kwh = next.cost_per_kwh;
        record.cost_per_minute = next.cost_per_minute;
        record.session_fee = next.session_fee;
        record.tariffs = next.tariffs;
        record.free = next.free;
        record.parking = next.parking;
        record.notify = next.notify;
        record.notes = next.notes;
        record.updated_at = now;
        self.conn.execute(
            "UPDATE geofences SET name = ?1, lat = ?2, lng = ?3, radius_m = ?4, cost_per_kwh = ?5,
                cost_per_minute = ?6, session_fee = ?7, notes = ?8, updated_at = ?9
             WHERE id = ?10 AND profile = ?11 AND vehicle_id = ?12",
            params![
                &record.name,
                record.lat,
                record.lng,
                record.radius_m,
                record.cost_per_kwh,
                record.cost_per_minute,
                record.session_fee,
                &record.notes,
                now,
                id,
                profile,
                vehicle_id,
            ],
        )?;
        save_geofence_rules(&self.conn, &record)?;
        self.recompute_energy_costs(profile, vehicle_id, now)?;
        Ok(Some(record))
    }

    pub fn delete_geofence(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
        now: i64,
    ) -> Result<bool> {
        let deleted = self.conn.execute(
            "DELETE FROM geofences WHERE id = ?1 AND profile = ?2 AND vehicle_id = ?3",
            params![id, profile, vehicle_id],
        )?;
        if deleted > 0 {
            self.conn.execute(
                "DELETE FROM geofence_rules WHERE geofence_id = ?1",
                params![id],
            )?;
            self.recompute_energy_costs(profile, vehicle_id, now)?;
        }
        Ok(deleted > 0)
    }

    pub fn list_geofences(&self, profile: &str, vehicle_id: &str) -> Result<Vec<GeofenceRecord>> {
        load_geofences(&self.conn, profile, vehicle_id)
    }

    pub fn recompute_energy_costs(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<()> {
        let tx = crate::write_tx(&self.conn)?;
        let fences = load_geofences(&tx, profile, vehicle_id)?;
        let rows: Vec<SessionCostRow> = {
            let mut stmt = tx.prepare(
                "SELECT id, lat, lng, manual_cost, order_cost, energy_kwh, duration_min,
                    start_at, end_at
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
                    row.get(7)?,
                    row.get(8)?,
                ))
            })?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        {
            let mut update = tx.prepare(
                "UPDATE energy_sessions
                 SET geofence_id = ?1, geofence_name = ?2, geofence_cost = ?3, cost = ?4,
                     cost_source = ?5, updated_at = ?6
                 WHERE id = ?7 AND profile = ?8 AND vehicle_id = ?9",
            )?;
            for row in rows {
                let (id, lat, lng, manual_cost, order_cost, energy_kwh, duration_min, start, end) =
                    row;
                let fence = match_geofence(&fences, lat, lng);
                let samples = match fence {
                    Some(fence) if !fence.tariffs.is_empty() => {
                        load_samples(&tx, profile, vehicle_id, &id)?
                    }
                    _ => Vec::new(),
                };
                let geofence_cost = fence.and_then(|fence| {
                    session_geofence_cost(fence, energy_kwh, duration_min, start, end, &samples)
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
        let capacity = self.read_capacity(profile, vehicle_id)?;
        let positions = match from {
            Some(from) => load_positions_from(&self.conn, profile, vehicle_id, from)?,
            None => load_all_positions(&self.conn, profile, vehicle_id)?,
        };
        let mut order_backed = load_order_backed_swaps(&self.conn, profile, vehicle_id)?;
        let swaps: Vec<(i64, i64)> = order_backed
            .iter()
            .map(|row| {
                let done = row.end_at.unwrap_or(row.start_at + SWAP_DEFAULT_WINDOW_MS);
                (row.start_at, done)
            })
            .collect();
        let segments = build_segments_around_swaps(&positions, capacity, &swaps);
        let emit: Vec<BuiltEnergySegment> = match from {
            Some(from) => segments
                .into_iter()
                .filter(|segment| segment.end_at >= from)
                .collect(),
            None => segments,
        };
        let fences = load_geofences(&self.conn, profile, vehicle_id)?;
        let tx = crate::write_tx(&self.conn)?;
        let mut charge = 0u32;
        let mut swap = 0u32;
        let mut samples_written = 0usize;
        // Earlier versions took a car reporting 3 while parking for one that charges.
        let mistaken = "FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2
               AND kind = 'charge' AND source = 'positions'
               AND manual_cost IS NULL AND notes IS NULL
               AND EXISTS (SELECT 1 FROM positions p WHERE p.profile = ?1 AND p.vehicle_id = ?2
                   AND p.sampled_at = CAST(substr(energy_sessions.id,
                       length('charge:' || ?1 || ':' || ?2 || ':') + 1) AS INTEGER)
                   AND p.charge_state <> 1
                   AND COALESCE(p.charging_power_w, 0) <= 0)";
        tx.execute(
            &format!("DELETE FROM energy_samples WHERE session_id IN (SELECT id {mistaken})"),
            params![profile, vehicle_id],
        )?;
        let removed = tx.execute(&format!("DELETE {mistaken}"), params![profile, vehicle_id])?;
        let mut wrote = removed > 0;
        {
            let mut prev_stmt = tx.prepare(
                "SELECT manual_cost, notes, created_at FROM energy_sessions
                 WHERE id = ?1 AND profile = ?2 AND vehicle_id = ?3",
            )?;
            let mut pieces_stmt = tx.prepare(
                "SELECT s.id, s.manual_cost, s.notes FROM positions p JOIN energy_sessions s
                    ON s.id = 'charge:' || ?1 || ':' || ?2 || ':' || p.sampled_at
                 WHERE p.profile = ?1 AND p.vehicle_id = ?2
                   AND p.sampled_at > ?3 AND p.sampled_at <= ?4
                 ORDER BY p.sampled_at",
            )?;
            let mut fill_order = tx.prepare(
                "UPDATE energy_sessions SET
                    lat = ?1, lng = ?2, start_soc = ?3, end_soc = ?4, start_range_km = ?5,
                    end_range_km = ?6, start_mileage = ?7, end_mileage = ?8, energy_kwh = ?9,
                    energy_source = ?10, confidence = ?11, updated_at = ?12
                 WHERE id = ?13 AND profile = ?14 AND vehicle_id = ?15",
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
                    geofence_cost = excluded.geofence_cost,
                    manual_cost = excluded.manual_cost,
                    notes = excluded.notes,
                    cost = excluded.cost,
                    cost_source = excluded.cost_source,
                    confidence = excluded.confidence,
                    updated_at = excluded.updated_at",
            )?;
            for segment in &emit {
                if segment.kind == EnergyKind::Swap {
                    if let Some(index) = find_overlapping_order_swap_index(
                        &order_backed,
                        segment.start_at,
                        segment.end_at,
                    ) {
                        let (changed, next) =
                            merge_order_swap_from_segment(&order_backed[index], segment);
                        if changed {
                            let row = &mut order_backed[index];
                            fill_order.execute(params![
                                next.lat,
                                next.lng,
                                next.start_soc,
                                next.end_soc,
                                next.start_range_km,
                                next.end_range_km,
                                next.start_mileage,
                                next.end_mileage,
                                next.energy_kwh,
                                next.energy_source.as_str(),
                                next.confidence.as_str(),
                                now,
                                &row.id,
                                profile,
                                vehicle_id,
                            ])?;
                            row.lat = next.lat;
                            row.lng = next.lng;
                            row.start_soc = next.start_soc;
                            row.end_soc = next.end_soc;
                            row.start_range_km = next.start_range_km;
                            row.end_range_km = next.end_range_km;
                            row.start_mileage = next.start_mileage;
                            row.end_mileage = next.end_mileage;
                            row.energy_kwh = next.energy_kwh;
                            row.energy_source = next.energy_source;
                            row.confidence = next.confidence;
                            wrote = true;
                        }
                        if !segment.samples.is_empty() {
                            let order_id = order_backed[index].id.clone();
                            let existing_samples =
                                load_samples(&tx, profile, vehicle_id, &order_id)?;
                            let merged_samples =
                                merge_energy_samples(&existing_samples, &segment.samples);
                            if energy_samples_changed(&existing_samples, &merged_samples) {
                                replace_samples(
                                    &tx,
                                    profile,
                                    vehicle_id,
                                    &order_id,
                                    &merged_samples,
                                )?;
                                samples_written += merged_samples.len();
                                wrote = true;
                            }
                        }
                        continue;
                    }
                }
                let session_id = match segment.kind {
                    EnergyKind::Charge => {
                        format!("charge:{profile}:{vehicle_id}:{}", segment.first_at)
                    }
                    EnergyKind::Swap => {
                        format!("swap:{profile}:{vehicle_id}:pos:{}", segment.first_at)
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
                let (mut existing_manual, mut existing_notes, created_at) = match prev {
                    Some((manual, notes, created_at)) => (manual, notes, created_at),
                    None => (None, None, now),
                };
                // Pieces an earlier version, or an earlier sample, made of the same charge.
                if segment.kind == EnergyKind::Charge {
                    let pieces = pieces_stmt
                        .query_map(
                            params![profile, vehicle_id, segment.first_at, segment.end_at],
                            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                        )?
                        .collect::<rusqlite::Result<Vec<(String, Option<f64>, Option<String>)>>>(
                        )?;
                    for (piece, manual, notes) in pieces {
                        if let Some(cost) = manual {
                            existing_manual = Some(round2(existing_manual.unwrap_or(0.0) + cost));
                        }
                        if let Some(notes) = notes {
                            existing_notes = Some(match existing_notes {
                                Some(own) => format!("{own}\n{notes}"),
                                None => notes,
                            });
                        }
                        replace_samples(&tx, profile, vehicle_id, &piece, &[])?;
                        tx.execute("DELETE FROM energy_sessions WHERE id = ?1", params![piece])?;
                    }
                }
                let fence = match_geofence(&fences, segment.lat, segment.lng);
                let geofence_cost = fence.and_then(|fence| {
                    session_geofence_cost(
                        fence,
                        segment.energy_kwh,
                        duration_min,
                        segment.start_at,
                        Some(segment.end_at),
                        &segment.samples,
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
            self.book_charge_orders(profile, vehicle_id, now)?;
            self.recompute_energy_costs(profile, vehicle_id, now)?;
        }
        Ok(EnergySyncResult {
            charge,
            swap,
            samples: samples_written as u32,
        })
    }

    /// Turns the battery swap orders of this account into sessions of the car each order names, next
    /// to the other records of that car. Orders without a car count for `vehicle_id`. When the
    /// records of that car are here, the orders of other accounts for it are booked as well.
    /// What was paid for charging goes to the recorded charges, see `charge_orders.rs`.
    pub fn sync_swap_orders_from_db(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<SwapSyncResult> {
        let mut owners: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        let mut charged = BTreeSet::from([vehicle_id.to_string()]);
        for order in self.load_profile_orders(profile)? {
            if order.get("orderType").and_then(Value::as_str) == Some("pe_shaman_change") {
                if let Some(owner) = order_vehicle(&order, vehicle_id).map(str::to_string) {
                    owners.entry(owner).or_default().push(order);
                }
            } else if order["orderType"] == charge_orders::ORDER_TYPE {
                charged.extend(order_vehicle(&order, "").map(str::to_string));
            }
        }
        if self.keeper(profile, vehicle_id)? == profile {
            let mut others = self.orders_elsewhere(profile, vehicle_id)?;
            others.retain(|order| order["orderType"] == "pe_shaman_change");
            if !others.is_empty() {
                owners
                    .entry(vehicle_id.to_string())
                    .or_default()
                    .extend(others);
            }
        }
        self.reassign_foreign_swaps(profile)?;
        let mut total = SwapSyncResult::default();
        for (owner, orders) in &owners {
            let keeper = self.keeper(profile, owner)?;
            let result = self.sync_swap_orders_tx(&keeper, owner, orders, now)?;
            if result.upserted > 0 {
                self.recompute_energy_costs(&keeper, owner, now)?;
            }
            total.upserted += result.upserted;
            total.merged += result.merged;
            total.ignored += result.ignored;
        }
        for car in &charged {
            let keeper = self.keeper(profile, car)?;
            if self.book_charge_orders(&keeper, car, now)? {
                self.recompute_energy_costs(&keeper, car, now)?;
            }
        }
        Ok(total)
    }

    /// Earlier versions booked every order of the account on the selected car, or on `default`
    /// before one was chosen. Moves such sessions to the car the order names, keeping costs and
    /// notes entered by hand. The battery readings came from the wrong car, so they are dropped.
    /// Returns how many sessions were wrong.
    fn reassign_foreign_swaps(&self, profile: &str) -> Result<usize> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.order_no, CASE WHEN json_valid(o.json)
                    THEN CAST(json_extract(o.json, '$.vehicleId') AS TEXT) END AS owner
             FROM energy_sessions s
             JOIN orders o ON o.profile = s.profile AND o.order_no = s.order_no
             WHERE s.profile = ?1
               AND COALESCE(owner, '') <> '' AND owner <> s.vehicle_id",
        )?;
        let wrong = stmt
            .query_map(params![profile], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
        if wrong.is_empty() {
            return Ok(0);
        }
        let tx = crate::write_tx(&self.conn)?;
        for (id, order_no, owner) in &wrong {
            let target = format!("swap:{profile}:{owner}:{order_no}");
            tx.execute(
                "DELETE FROM energy_samples WHERE session_id = ?1",
                params![id],
            )?;
            tx.execute(
                "UPDATE energy_sessions SET
                    manual_cost = COALESCE(manual_cost,
                        (SELECT manual_cost FROM energy_sessions WHERE id = ?1)),
                    notes = COALESCE(notes, (SELECT notes FROM energy_sessions WHERE id = ?1))
                 WHERE id = ?2",
                params![id, target],
            )?;
            tx.execute(
                "UPDATE OR IGNORE energy_sessions SET
                    id = ?2, vehicle_id = ?3, source = 'swap_order', start_soc = NULL,
                    end_soc = NULL, start_range_km = NULL, end_range_km = NULL,
                    start_mileage = NULL, end_mileage = NULL, energy_kwh = NULL,
                    energy_source = 'none', max_power_w = NULL, lat = NULL, lng = NULL,
                    geofence_id = NULL, geofence_name = NULL, geofence_cost = NULL
                 WHERE id = ?1",
                params![id, target, owner],
            )?;
            // Still there when the right car already had this order.
            tx.execute("DELETE FROM energy_sessions WHERE id = ?1", params![id])?;
        }
        tx.commit()?;
        Ok(wrong.len())
    }

    fn sync_swap_orders_tx(
        &self,
        profile: &str,
        vehicle_id: &str,
        orders: &[Value],
        now: i64,
    ) -> Result<SwapSyncResult> {
        let mut result = SwapSyncResult::default();
        if orders.is_empty() {
            return Ok(result);
        }
        let tx = crate::write_tx(&self.conn)?;
        let capacity = self.read_capacity(profile, vehicle_id)?;
        let payments = self.known_payments(profile)?;
        let fences = load_geofences(&tx, profile, vehicle_id)?;
        let provisional_rows = load_provisional_swaps(&tx, profile, vehicle_id)?;
        let mut deleted_provisional = BTreeSet::new();
        for raw in orders {
            if !raw.is_object() {
                result.ignored += 1;
                continue;
            }
            tx.execute_batch("SAVEPOINT energy_swap_order")?;
            match self.apply_swap_order(
                profile,
                vehicle_id,
                raw,
                now,
                &capacity,
                &payments,
                &fences,
                &provisional_rows,
                &deleted_provisional,
            ) {
                Ok(Some(written)) => {
                    result.upserted += 1;
                    if let Some(provisional_id) = written.merged_provisional {
                        deleted_provisional.insert(provisional_id);
                        result.merged += 1;
                    }
                }
                Ok(None) => result.ignored += 1,
                Err(err) if database_failed(&err) => return Err(err),
                // One order that does not fit, or whose session cannot be read, must not keep the
                // others out.
                Err(err) => {
                    eprintln!("[energy-log] 有一笔换电订单没有记下来: {err}");
                    tx.execute_batch("ROLLBACK TO SAVEPOINT energy_swap_order")?;
                    result.ignored += 1;
                }
            }
            tx.execute_batch("RELEASE SAVEPOINT energy_swap_order")?;
        }
        tx.commit()?;
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_swap_order(
        &self,
        profile: &str,
        vehicle_id: &str,
        raw: &Value,
        now: i64,
        capacity: &Capacity,
        payments: &SwapPayments,
        fences: &[GeofenceRecord],
        provisional_rows: &[EnergySessionRecord],
        deleted_provisional: &BTreeSet<String>,
    ) -> Result<Option<SwapApplyOutcome>> {
        let order_no = js_string(raw.get("orderNo"));
        let order_no = order_no.trim();
        if order_no.is_empty()
            || raw.get("orderType").and_then(Value::as_str) != Some("pe_shaman_change")
        {
            return Ok(None);
        }
        if !is_eligible_swap_order(raw) {
            return Ok(None);
        }
        let Some(create_at) = epoch_ms(raw.get("createTime")) else {
            return Ok(None);
        };
        let finish_at = epoch_ms(order_finish_raw(raw)).filter(|finish| *finish >= create_at);
        let raw_address = safe_order_location(raw);
        let address = if raw_address.is_empty() || raw_address == "—" {
            None
        } else {
            let trimmed = raw_address.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        };
        let station_name = address.as_deref().and_then(|value| {
            let name = short_station_name(value);
            if name.is_empty() {
                None
            } else {
                Some(name)
            }
        });
        let order_cost = swap_cost(raw, payments);
        let id = format!("swap:{profile}:{vehicle_id}:{order_no}");
        let existing = load_session_by_id(&self.conn, profile, vehicle_id, &id)?;
        let existing_samples = match &existing {
            Some(_) => load_samples(&self.conn, profile, vehicle_id, &id)?,
            None => Vec::new(),
        };
        let order_end = finish_at.unwrap_or(create_at + SWAP_DEFAULT_WINDOW_MS);
        let provisional =
            pick_provisional_swap(provisional_rows, deleted_provisional, create_at, order_end);
        let merged_provisional: Option<String>;
        let (
            end_at,
            start_soc,
            end_soc,
            start_range_km,
            end_range_km,
            start_mileage,
            end_mileage,
            energy_kwh,
            energy_source,
            max_power_w,
            lat,
            lng,
            manual_cost,
            notes,
            has_soc_bracket,
            samples_to_write,
        ) = if let Some(provisional) = provisional {
            let existing_ref = existing.as_ref();
            let end_at = finish_at
                .or(provisional.end_at)
                .or_else(|| existing_ref.and_then(|row| row.end_at));
            let start_range_km = existing_ref
                .and_then(|row| row.start_range_km)
                .or(provisional.start_range_km);
            let end_range_km = existing_ref
                .and_then(|row| row.end_range_km)
                .or(provisional.end_range_km);
            let start_mileage = existing_ref
                .and_then(|row| row.start_mileage)
                .or(provisional.start_mileage);
            let end_mileage = existing_ref
                .and_then(|row| row.end_mileage)
                .or(provisional.end_mileage);
            let max_power_w = existing_ref
                .and_then(|row| row.max_power_w)
                .or(provisional.max_power_w);
            let lat = existing_ref.and_then(|row| row.lat).or(provisional.lat);
            let lng = existing_ref.and_then(|row| row.lng).or(provisional.lng);
            let manual_cost = existing_ref
                .and_then(|row| row.manual_cost)
                .or(provisional.manual_cost);
            let notes = existing_ref
                .and_then(|row| row.notes.clone())
                .or_else(|| provisional.notes.clone());
            let provisional_samples =
                load_samples(&self.conn, profile, vehicle_id, &provisional.id)?;
            let provisional_coherent = provisional_samples.len() >= 2
                && is_coherent_swap_energy(
                    provisional.energy_kwh,
                    provisional.start_soc,
                    provisional.end_soc,
                );
            let (start_soc, end_soc, energy_kwh, energy_source, has_soc_bracket) = if existing_ref
                .is_some_and(|row| {
                    is_coherent_swap_energy(row.energy_kwh, row.start_soc, row.end_soc)
                }) {
                let row = existing_ref.expect("checked existing");
                (
                    row.start_soc,
                    row.end_soc,
                    row.energy_kwh,
                    row.energy_source,
                    true,
                )
            } else if provisional_coherent {
                (
                    provisional.start_soc,
                    provisional.end_soc,
                    provisional.energy_kwh,
                    provisional.energy_source,
                    true,
                )
            } else {
                let use_provisional_soc = provisional.start_soc.is_some()
                    || provisional.end_soc.is_some()
                    || existing_ref.is_none();
                let (start_soc, end_soc) = if use_provisional_soc {
                    (provisional.start_soc, provisional.end_soc)
                } else {
                    let row = existing_ref.expect("checked existing");
                    (row.start_soc, row.end_soc)
                };
                (start_soc, end_soc, None, EnergySource::None, false)
            };
            let merged_samples = merge_energy_samples(&existing_samples, &provisional_samples);
            let samples_to_write = if energy_samples_changed(&existing_samples, &merged_samples) {
                Some(merged_samples)
            } else {
                None
            };
            merged_provisional = Some(provisional.id.clone());
            (
                end_at,
                start_soc,
                end_soc,
                start_range_km,
                end_range_km,
                start_mileage,
                end_mileage,
                energy_kwh,
                energy_source,
                max_power_w,
                lat,
                lng,
                manual_cost,
                notes,
                has_soc_bracket,
                samples_to_write,
            )
        } else {
            let existing_ref = existing.as_ref();
            let default_window_end = create_at + SWAP_DEFAULT_WINDOW_MS;
            let end_at = finish_at.or_else(|| existing_ref.and_then(|row| row.end_at));
            let lower = create_at - SWAP_SOC_BRACKET_MS;
            let upper = end_at.unwrap_or(default_window_end) + SWAP_SOC_BRACKET_MS;
            let bracket = load_positions_range(&self.conn, profile, vehicle_id, lower, upper)?;
            let before = bracket.iter().rev().find(|pos| pos.ts <= create_at);
            let after_start = end_at.unwrap_or(create_at);
            let after = bracket.iter().find(|pos| pos.ts >= after_start);
            let before_soc = before.and_then(|pos| finite_or_null(pos.soc));
            let after_soc = after.and_then(|pos| finite_or_null(pos.soc));
            let (bracket_start_soc, bracket_end_soc, bracket_energy) = match (before_soc, after_soc)
            {
                (Some(before), Some(after)) if after > before => (
                    Some(before),
                    Some(after),
                    Some(round2(((after - before) / 100.0) * capacity.at(create_at))),
                ),
                _ => (None, None, None),
            };
            let window_end = end_at.unwrap_or(default_window_end);
            let picked = pick_swap_location(&bracket, create_at, window_end);
            let start_range_km = existing_ref.and_then(|row| row.start_range_km);
            let end_range_km = existing_ref.and_then(|row| row.end_range_km);
            let start_mileage = existing_ref.and_then(|row| row.start_mileage);
            let end_mileage = existing_ref.and_then(|row| row.end_mileage);
            let max_power_w = existing_ref.and_then(|row| row.max_power_w);
            let lat = picked
                .map(|(lat, _)| lat)
                .or_else(|| existing_ref.and_then(|row| row.lat));
            let lng = picked
                .map(|(_, lng)| lng)
                .or_else(|| existing_ref.and_then(|row| row.lng));
            let manual_cost = existing_ref.and_then(|row| row.manual_cost);
            let notes = existing_ref.and_then(|row| row.notes.clone());
            let (start_soc, end_soc, energy_kwh, energy_source, has_soc_bracket) =
                if let Some(energy) = bracket_energy {
                    (
                        bracket_start_soc,
                        bracket_end_soc,
                        Some(energy),
                        EnergySource::SocDelta,
                        true,
                    )
                } else if existing_ref.is_some_and(|row| {
                    is_coherent_swap_energy(row.energy_kwh, row.start_soc, row.end_soc)
                }) {
                    let row = existing_ref.expect("checked existing");
                    (
                        row.start_soc,
                        row.end_soc,
                        row.energy_kwh,
                        row.energy_source,
                        true,
                    )
                } else if before_soc.is_some() && after_soc.is_some() {
                    (before_soc, after_soc, None, EnergySource::None, false)
                } else {
                    (
                        existing_ref.and_then(|row| row.start_soc),
                        existing_ref.and_then(|row| row.end_soc),
                        None,
                        EnergySource::None,
                        false,
                    )
                };
            let sample_start = create_at - 5 * 60_000;
            let sample_end = end_at.unwrap_or(create_at + 20 * 60_000) + 5 * 60_000;
            let nearby_samples: Vec<EnergySample> = bracket
                .iter()
                .filter(|pos| pos.ts >= sample_start && pos.ts <= sample_end)
                .map(sample_from_position)
                .collect();
            let samples_to_write = if existing_ref.is_some()
                && !existing_samples.is_empty()
                && nearby_samples.is_empty()
            {
                None
            } else {
                Some(nearby_samples)
            };
            merged_provisional = None;
            (
                end_at,
                start_soc,
                end_soc,
                start_range_km,
                end_range_km,
                start_mileage,
                end_mileage,
                energy_kwh,
                energy_source,
                max_power_w,
                lat,
                lng,
                manual_cost,
                notes,
                has_soc_bracket,
                samples_to_write,
            )
        };

        let duration_min = duration_min_of(create_at, end_at);
        let confidence = swap_confidence(finish_at.is_some(), has_soc_bracket);
        let fence = match_geofence(fences, lat, lng);
        let geofence_cost = fence.and_then(|fence| {
            session_geofence_cost(fence, energy_kwh, duration_min, create_at, end_at, &[])
        });
        let (cost, cost_source) = effective_cost(manual_cost, order_cost, geofence_cost);
        let created_at = existing.as_ref().map(|row| row.created_at).unwrap_or(now);
        self.conn.execute(
            ORDER_SESSION_UPSERT,
            params![
                &id,
                profile,
                vehicle_id,
                EnergyKind::Swap.as_str(),
                SessionSource::SwapOrder.as_str(),
                create_at,
                end_at,
                duration_min,
                start_soc,
                end_soc,
                start_range_km,
                end_range_km,
                start_mileage,
                end_mileage,
                energy_kwh,
                energy_source.as_str(),
                max_power_w,
                station_name.as_deref(),
                address.as_deref(),
                lat,
                lng,
                fence.map(|fence| fence.id.as_str()),
                fence.map(|fence| fence.name.as_str()),
                order_no,
                order_cost,
                geofence_cost,
                manual_cost,
                cost,
                cost_source.as_str(),
                "CNY",
                notes.as_deref(),
                confidence.as_str(),
                created_at,
                now,
            ],
        )?;
        if let Some(samples) = &samples_to_write {
            replace_samples(&self.conn, profile, vehicle_id, &id, samples)?;
        }
        if let Some(provisional_id) = &merged_provisional {
            self.conn.execute(
                "DELETE FROM energy_samples WHERE session_id = ?1 AND profile = ?2 AND vehicle_id = ?3",
                params![provisional_id, profile, vehicle_id],
            )?;
            self.conn.execute(
                "DELETE FROM energy_sessions WHERE id = ?1 AND profile = ?2 AND vehicle_id = ?3",
                params![provisional_id, profile, vehicle_id],
            )?;
        }
        Ok(Some(SwapApplyOutcome { merged_provisional }))
    }

    pub fn override_energy_cost(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
        cost: Option<f64>,
        notes: Option<Option<String>>,
        now: i64,
    ) -> Result<Option<EnergySessionRecord>> {
        if let Some(value) = cost {
            if !value.is_finite() || value < 0.0 || value > 1e9 {
                return Err(StoreError::Invalid("费用必须是非负数字".to_string()));
            }
        }
        let notes_value = match notes {
            None => None,
            Some(None) => Some(None),
            Some(Some(raw)) => {
                let trimmed = raw.trim();
                if js_len(trimmed) > 500 {
                    return Err(StoreError::Invalid("备注过长".to_string()));
                }
                Some(if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                })
            }
        };
        let Some(existing) = load_session_by_id(&self.conn, profile, vehicle_id, id)? else {
            return self.enter_charge_cost(profile, vehicle_id, id, cost, notes_value, now);
        };
        let next_notes = match notes_value {
            Some(value) => value,
            None => existing.notes.clone(),
        };
        let fences = load_geofences(&self.conn, profile, vehicle_id)?;
        let fence = match_geofence(&fences, existing.lat, existing.lng);
        let samples = load_samples(&self.conn, profile, vehicle_id, id)?;
        let geofence_cost = fence.and_then(|fence| {
            session_geofence_cost(
                fence,
                existing.energy_kwh,
                existing.duration_min,
                existing.start_at,
                existing.end_at,
                &samples,
            )
        });
        let (cost_value, cost_source) = effective_cost(cost, existing.order_cost, geofence_cost);
        self.conn.execute(
            "UPDATE energy_sessions
             SET manual_cost = ?1, notes = ?2, geofence_id = ?3, geofence_name = ?4,
                 geofence_cost = ?5, cost = ?6, cost_source = ?7, updated_at = ?8
             WHERE id = ?9 AND profile = ?10 AND vehicle_id = ?11",
            params![
                cost,
                next_notes,
                fence.map(|fence| fence.id.as_str()),
                fence.map(|fence| fence.name.as_str()),
                geofence_cost,
                cost_value,
                cost_source.as_str(),
                now,
                id,
                profile,
                vehicle_id,
            ],
        )?;
        let mut session = load_session_by_id(&self.conn, profile, vehicle_id, id)?;
        self.fill_swap_readings(profile, vehicle_id, session.as_mut_slice(), None)?;
        Ok(session)
    }

    pub fn read_energy_backfill_state(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Option<BackfillState>> {
        let mut stmt = self.conn.prepare(
            "SELECT profile, vehicle_id, positions_count, positions_max_at, orders_count,
                    orders_max_updated, checked_at
             FROM energy_backfill_state WHERE profile = ?1 AND vehicle_id = ?2",
        )?;
        Ok(stmt
            .query_row(params![profile, vehicle_id], |row| {
                Ok(BackfillState {
                    profile: row.get(0)?,
                    vehicle_id: row.get(1)?,
                    positions_count: row.get(2)?,
                    positions_max_at: row.get(3)?,
                    orders_count: row.get(4)?,
                    orders_max_updated: row.get(5)?,
                    checked_at: row.get(6)?,
                })
            })
            .optional()?)
    }

    fn read_backfill_snapshot(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<(BackfillFingerprint, Option<BackfillFingerprint>)> {
        let (positions_count, positions_max_at): (i64, Option<i64>) = self.conn.query_row(
            "SELECT COUNT(*), MAX(sampled_at) FROM positions
             WHERE profile = ?1 AND vehicle_id = ?2",
            params![profile, vehicle_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let (orders_count, orders_max_updated): (i64, Option<i64>) = self.conn.query_row(
            "SELECT COUNT(*), MAX(updated_at) FROM orders WHERE profile = ?1",
            params![profile],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let marker = self
            .conn
            .query_row(
                "SELECT positions_count, positions_max_at, orders_count, orders_max_updated
                 FROM energy_backfill_state WHERE profile = ?1 AND vehicle_id = ?2",
                params![profile, vehicle_id],
                |row| {
                    Ok(BackfillFingerprint {
                        positions_count: row.get(0)?,
                        positions_max_at: row.get(1)?,
                        orders_count: row.get(2)?,
                        orders_max_updated: row.get(3)?,
                    })
                },
            )
            .optional()?;
        Ok((
            BackfillFingerprint {
                positions_count,
                positions_max_at,
                orders_count,
                orders_max_updated,
            },
            marker,
        ))
    }

    /// `ensureEnergyBackfilled`: only when the scope has no sessions, sync positions
    /// and swap orders once and record a fingerprint marker to short-circuit repeats.
    pub fn ensure_energy_backfilled(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<()> {
        if self.reassign_foreign_swaps(profile)? > 0 {
            self.sync_swap_orders_from_db(profile, vehicle_id, now)?;
        }
        let session_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2",
            params![profile, vehicle_id],
            |row| row.get(0),
        )?;
        if session_count > 0 {
            return Ok(());
        }
        let (fingerprint, marker) = self.read_backfill_snapshot(profile, vehicle_id)?;
        if marker == Some(fingerprint) {
            return Ok(());
        }
        if fingerprint.positions_count > 0 {
            self.sync_energy_from_positions(profile, vehicle_id, None, now)?;
        }
        if fingerprint.orders_count > 0 {
            self.sync_swap_orders_from_db(profile, vehicle_id, now)?;
        }
        self.conn.execute(
            "INSERT INTO energy_backfill_state
                (profile, vehicle_id, positions_count, positions_max_at, orders_count,
                 orders_max_updated, checked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(profile, vehicle_id) DO UPDATE SET
                positions_count = excluded.positions_count,
                positions_max_at = excluded.positions_max_at,
                orders_count = excluded.orders_count,
                orders_max_updated = excluded.orders_max_updated,
                checked_at = excluded.checked_at",
            params![
                profile,
                vehicle_id,
                fingerprint.positions_count,
                fingerprint.positions_max_at,
                fingerprint.orders_count,
                fingerprint.orders_max_updated,
                now,
            ],
        )?;
        self.recompute_energy_costs(profile, vehicle_id, now)?;
        Ok(())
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

    /// The recorded sessions together with the charges worked out from NIO's trips.
    pub fn list_energy_history(
        &self,
        profile: &str,
        vehicle_id: &str,
        query: &EnergyListQuery,
        limit: usize,
        offset: usize,
    ) -> Result<EnergySessionList> {
        let filter = EnergySummaryQuery {
            kind: query.kind,
            from: query.from,
            to: query.to,
        };
        self.energy_history(profile, vehicle_id, &filter, Some((offset, limit)))
    }

    fn energy_history(
        &self,
        profile: &str,
        vehicle_id: &str,
        query: &EnergySummaryQuery,
        page: Option<(usize, usize)>,
    ) -> Result<EnergySessionList> {
        let kind = query.kind;
        let from = query.from.filter(|value| value.is_finite());
        let to = query.to.filter(|value| value.is_finite());
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} FROM energy_sessions
             WHERE profile = ?1 AND vehicle_id = ?2 AND (?3 IS NULL OR kind = ?3)
               AND (?4 IS NULL OR start_at >= ?4) AND (?5 IS NULL OR start_at < ?5)"
        ))?;
        let rows = stmt.query_map(
            params![profile, vehicle_id, kind.map(EnergyKind::as_str), from, to],
            row_to_session,
        )?;
        let mut sessions = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut local = None;
        if kind != Some(EnergyKind::Swap) {
            let trips = self.trips_and_refills(profile, vehicle_id, false)?;
            let charges = self.charges_between(profile, vehicle_id, &trips)?;
            sessions.extend(charges.into_iter().filter(|charge| {
                let at = charge.start_at as f64;
                from.is_none_or(|from| at >= from) && to.is_none_or(|to| at < to)
            }));
            local = Some(trips.swaps);
        }
        let total = sessions.len() as i64;
        if let Some((offset, limit)) = page {
            sessions.sort_by(|a, b| b.start_at.cmp(&a.start_at).then_with(|| a.id.cmp(&b.id)));
            sessions = sessions.into_iter().skip(offset).take(limit).collect();
        }
        self.fill_swap_readings(profile, vehicle_id, &mut sessions, local)?;
        Ok(EnergySessionList { sessions, total })
    }

    /// Only the history shown to the owner is enriched. Recorded sessions still drive pricing
    /// and MQTT, even when NIO supplies the trips much later.
    fn fill_swap_readings(
        &self,
        profile: &str,
        vehicle_id: &str,
        sessions: &mut [EnergySessionRecord],
        local: Option<BTreeMap<i64, SwapReading>>,
    ) -> Result<()> {
        let mut starts = sessions
            .iter()
            .filter(|row| row.kind == EnergyKind::Swap)
            .map(|row| row.start_at)
            .peekable();
        if starts.peek().is_none() {
            return Ok(());
        }
        let readings = self.swap_batteries(profile, vehicle_id, starts, local)?;
        let capacity = self.read_capacity(profile, vehicle_id)?;
        let payments = self.known_payments(profile)?;
        for row in sessions
            .iter_mut()
            .filter(|row| row.kind == EnergyKind::Swap)
        {
            self.fill_swap_reading(row, readings.get(&row.start_at), &payments, &capacity)?;
        }
        Ok(())
    }

    /// Both energy history and the archive show the order's added kWh. The two actual
    /// battery levels still come from the trips or, failing that, the car's samples.
    pub(crate) fn fill_swap_reading(
        &self,
        row: &mut EnergySessionRecord,
        reading: Option<&SwapReading>,
        payments: &SwapPayments,
        capacity: &Capacity,
    ) -> Result<()> {
        let has_finish = order_row_has_finish(row);
        if let Some(reading) = reading {
            row.start_soc = Some(reading.before.soc);
            row.end_soc = Some(reading.after.soc);
            row.energy_kwh = Some(reading.gained_kwh());
            row.energy_source = EnergySource::Trips;
        } else {
            sampled_swap(&self.conn, row, capacity)?;
        }
        if let Some(kwh) = order_energy(payments, row.order_no.as_deref()) {
            row.energy_kwh = Some(kwh);
            row.energy_source = EnergySource::Order;
        }
        if row.order_no.is_some() {
            row.confidence = swap_confidence(has_finish, row.energy_kwh.is_some());
        }
        Ok(())
    }

    /// Oldest first, with the order list entry describing any discount.
    pub(crate) fn archived_swaps(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Vec<(EnergySessionRecord, Option<String>)>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS},
                (SELECT json FROM orders WHERE profile = s.profile AND order_no = s.order_no) AS order_json
             FROM energy_sessions s
             WHERE s.profile = ?1 AND s.vehicle_id = ?2 AND s.kind = 'swap' ORDER BY s.start_at"
        ))?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            Ok((row_to_session(row)?, row.get("order_json")?))
        })?;
        let mut swaps: Vec<(EnergySessionRecord, Option<String>)> =
            rows.collect::<rusqlite::Result<_>>()?;
        let mut accounts = None;
        for (swap, order) in swaps.iter_mut().filter(|(_, order)| order.is_none()) {
            let Some(number) = &swap.order_no else {
                continue;
            };
            let accounts = match &accounts {
                Some(accounts) => accounts,
                None => accounts.insert(self.order_accounts(profile)?),
            };
            *order = self.order_of(accounts, number)?;
        }
        Ok(swaps)
    }

    pub fn get_energy_session(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
    ) -> Result<Option<EnergySessionDetail>> {
        let Some(mut session) = load_session_by_id(&self.conn, profile, vehicle_id, id)? else {
            let mut estimated = self.earlier_charges(profile, vehicle_id)?.into_iter();
            let found = estimated.find(|charge| charge.id == id);
            return Ok(found.map(|session| EnergySessionDetail {
                session,
                samples: Vec::new(),
            }));
        };
        self.fill_swap_readings(
            profile,
            vehicle_id,
            std::slice::from_mut(&mut session),
            None,
        )?;
        let samples = load_samples(&self.conn, profile, vehicle_id, id)?;
        let mut stmt = self.conn.prepare(
            "SELECT json_extract(details, '$.voltage'), json_extract(details, '$.current')
             FROM positions WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at = ?3
               AND json_valid(details)",
        )?;
        let samples = samples.into_iter().map(|sample| {
            let key = params![profile, vehicle_id, sample.sampled_at];
            let found = stmt.query_row(key, |row| Ok((row.get(0)?, row.get(1)?)));
            let (voltage, current) = found.optional()?.unwrap_or_default();
            Ok(SampleDetail {
                sample,
                voltage,
                current,
            })
        });
        let samples = samples.collect::<Result<Vec<_>>>()?;
        Ok(Some(EnergySessionDetail { session, samples }))
    }

    pub fn summarize_energy(
        &self,
        profile: &str,
        vehicle_id: &str,
        query: Option<&EnergySummaryQuery>,
    ) -> Result<EnergySummary> {
        let query = query.cloned().unwrap_or_default();
        let sessions = self
            .energy_history(profile, vehicle_id, &query, None)?
            .sessions;
        let priced = sessions
            .iter()
            .filter_map(|row| Some((row.cost?, row.energy_kwh.filter(|kwh| *kwh > 0.0)?)));
        let (priced_cost, priced_kwh) =
            priced.fold((0.0, 0.0), |(cost, kwh), row| (cost + row.0, kwh + row.1));
        let mut total = EnergySummaryBucket::default();
        let mut monthly: BTreeMap<String, EnergySummaryBucket> = BTreeMap::new();
        for session in &sessions {
            let month = month_key(session.start_at);
            add_to_bucket(&mut total, session);
            add_to_bucket(monthly.entry(month).or_default(), session);
        }
        let bucket = round_bucket(&total);
        // A free swap contributes its full gain and zero cost. Both figures must be known.
        let avg_cost_per_kwh = if priced_kwh > 0.0 {
            Some(round2(priced_cost / priced_kwh))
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
