//! Energy session derivation and geofence pricing: pure mirror of
//! `buildEnergySegments` / `matchGeofence` / `calculateGeofenceCost` / `effectiveCost`
//! in `scripts/energy-log.ts`. Keep rounding, tie-breaking and confidence rules
//! identical to the TypeScript oracle.

use serde::{Deserialize, Serialize};

use crate::date::{local_day_key, SHANGHAI_OFFSET_MS};
use crate::parking::ParkingRule;
use crate::tariff::{average_price, Tariff};
use crate::vehicle_log::{
    haversine_meters, is_valid_gps, js_round, state_of_position, Capacity, VehicleLogPosition,
};

pub const CHARGE_MAX_GAP_MS: i64 = 2 * 60 * 60 * 1000;
/// A charging car can stay silent for hours. If it did not move and its battery rose, it went on
/// charging for up to this long.
pub const CHARGE_UNSEEN_GAP_MS: i64 = 12 * 60 * 60 * 1000;
pub const SWAP_MAX_GAP_MS: i64 = 30 * 60 * 1000;
pub const SWAP_MATCH_GAP_MS: i64 = 10 * 60 * 1000;
pub const SWAP_SOC_BRACKET_MS: i64 = 60 * 60 * 1000;
pub const SWAP_DEFAULT_WINDOW_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnergyKind {
    Charge,
    Swap,
}

impl EnergyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EnergyKind::Charge => "charge",
            EnergyKind::Swap => "swap",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnergySource {
    SocDelta,
    /// The added kWh on the swap order, independent of the two SOC readings.
    Order,
    /// The difference in remaining kWh between both batteries. Only used when reading a swap.
    Trips,
    None,
}

impl EnergySource {
    pub fn as_str(self) -> &'static str {
        match self {
            EnergySource::SocDelta => "soc_delta",
            EnergySource::Order => "order",
            EnergySource::Trips => "trips",
            EnergySource::None => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionSource {
    Positions,
    SwapOrder,
    Merged,
    /// Worked out from the trips before and after it; never in the table.
    Trips,
    /// A charge that only its order tells of; never in the table.
    ChargeOrder,
}

impl SessionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionSource::Positions => "positions",
            SessionSource::SwapOrder => "swap_order",
            SessionSource::Merged => "merged",
            SessionSource::Trips => "trips",
            SessionSource::ChargeOrder => "charge_order",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::High => "high",
            Confidence::Medium => "medium",
            Confidence::Low => "low",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CostSource {
    None,
    Order,
    Geofence,
    Manual,
}

impl CostSource {
    pub fn as_str(self) -> &'static str {
        match self {
            CostSource::None => "none",
            CostSource::Order => "order",
            CostSource::Geofence => "geofence",
            CostSource::Manual => "manual",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySample {
    pub sampled_at: i64,
    pub power_w: Option<f64>,
    pub soc: Option<f64>,
    pub range_km: Option<f64>,
    pub inside_temp: Option<f64>,
    pub outside_temp: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltEnergySegment {
    pub kind: EnergyKind,
    /// The first sample that shows the charge or swap; the id of the session is made of it.
    pub first_at: i64,
    pub start_at: i64,
    pub end_at: i64,
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    pub start_range_km: Option<f64>,
    pub end_range_km: Option<f64>,
    pub start_mileage: Option<f64>,
    pub end_mileage: Option<f64>,
    pub energy_kwh: Option<f64>,
    pub energy_source: EnergySource,
    pub max_power_w: Option<f64>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub confidence: Confidence,
    pub samples: Vec<EnergySample>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeofenceRecord {
    pub id: String,
    pub profile: String,
    pub vehicle_id: String,
    pub name: String,
    pub lat: f64,
    pub lng: f64,
    pub radius_m: f64,
    pub cost_per_kwh: f64,
    pub cost_per_minute: f64,
    pub session_fee: f64,
    /// Time-of-use prices; when empty `cost_per_kwh` always applies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tariffs: Vec<Tariff>,
    /// Charging costs nothing here. Without it and without any price the cost is not known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parking: Option<ParkingRule>,
    /// Tell the owner when the car arrives or leaves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
    pub notes: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergySessionRecord {
    pub id: String,
    pub profile: String,
    pub vehicle_id: String,
    pub kind: EnergyKind,
    pub source: SessionSource,
    pub start_at: i64,
    pub end_at: Option<i64>,
    pub duration_min: Option<i64>,
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    pub start_range_km: Option<f64>,
    pub end_range_km: Option<f64>,
    pub start_mileage: Option<f64>,
    pub end_mileage: Option<f64>,
    pub energy_kwh: Option<f64>,
    pub energy_source: EnergySource,
    pub max_power_w: Option<f64>,
    pub station_name: Option<String>,
    pub address: Option<String>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub geofence_id: Option<String>,
    pub geofence_name: Option<String>,
    pub order_no: Option<String>,
    pub order_cost: Option<f64>,
    pub geofence_cost: Option<f64>,
    pub manual_cost: Option<f64>,
    pub cost: Option<f64>,
    pub cost_source: CostSource,
    pub currency: String,
    pub notes: Option<String>,
    pub confidence: Confidence,
    pub created_at: i64,
    pub updated_at: i64,
}

fn finite_or_null(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite())
}

pub fn round2(value: f64) -> f64 {
    js_round(value * 100.0) / 100.0
}

fn first_finite(values: &[Option<f64>]) -> Option<f64> {
    values.iter().flatten().copied().find(|v| v.is_finite())
}

fn last_finite(values: &[Option<f64>]) -> Option<f64> {
    values
        .iter()
        .rev()
        .flatten()
        .copied()
        .find(|v| v.is_finite())
}

pub fn sample_from_position(pos: &VehicleLogPosition) -> EnergySample {
    EnergySample {
        sampled_at: pos.ts,
        power_w: finite_or_null(pos.charging_power_w),
        soc: finite_or_null(pos.soc),
        range_km: finite_or_null(pos.range_km),
        inside_temp: finite_or_null(pos.inside_temp),
        outside_temp: finite_or_null(pos.outside_temp),
    }
}

/// Battery percent gained between two samples of a car that did not move.
fn gained_standing(from: &VehicleLogPosition, to: &VehicleLogPosition) -> Option<f64> {
    let (before, after) = (finite_or_null(from.mileage)?, finite_or_null(to.mileage)?);
    let gain = finite_or_null(to.soc)? - finite_or_null(from.soc)?;
    (before > 0.0 && before == after && gain > 0.0).then_some(gain)
}

/// Whether two neighbouring charging samples belong to the same charge.
pub fn same_charge(from: &VehicleLogPosition, to: &VehicleLogPosition) -> bool {
    let gap = to.ts - from.ts;
    gap <= CHARGE_MAX_GAP_MS || gap <= CHARGE_UNSEEN_GAP_MS && gained_standing(from, to).is_some()
}

/// Whether the battery was swapped between two samples. The odometer shows whole kilometres: a car
/// that went to a station around the corner seems to have stood still.
fn swapped_between(
    swaps: &[(i64, i64)],
    from: &VehicleLogPosition,
    to: &VehicleLogPosition,
) -> bool {
    // Often nobody knows when it was done. A car that charges already has the new battery.
    let charging = state_of_position(from) == "charging";
    swaps.iter().any(|(ordered, done)| {
        let latest = if charging { ordered } else { done };
        *ordered <= to.ts && *latest >= from.ts
    })
}

/// What the battery gained between a charging sample and the resting one next to it was charged
/// too; the power tells for how long. Returns when that part of the charge began or ended.
fn charged_beside(
    rest: &VehicleLogPosition,
    seen: &VehicleLogPosition,
    usable_kwh: f64,
) -> Option<i64> {
    if state_of_position(rest) == "swap" {
        return None;
    }
    let starts = rest.ts < seen.ts;
    let gain = if starts {
        gained_standing(rest, seen)?
    } else {
        gained_standing(seen, rest)?
    };
    let gap = (rest.ts - seen.ts).abs();
    let watts = finite_or_null(seen.charging_power_w).filter(|watts| *watts > 0.0);
    let took = watts.map_or(gap, |watts| {
        (gain / 100.0 * usable_kwh * 3.6e9 / watts) as i64
    });
    let took = took.max(60_000).min(gap);
    Some(if starts {
        seen.ts - took
    } else {
        seen.ts + took
    })
}

fn build_segment(
    run: &[&VehicleLogPosition],
    before: Option<&VehicleLogPosition>,
    after: Option<&VehicleLogPosition>,
    kind: EnergyKind,
    usable_kwh: f64,
) -> BuiltEnergySegment {
    let first = run[0];
    let last = run[run.len() - 1];
    let edge = |rest: Option<_>, seen| {
        let rest = rest.filter(|_| kind == EnergyKind::Charge)?;
        Some((rest, charged_beside(rest, seen, usable_kwh)?))
    };
    let lead: Option<(&VehicleLogPosition, i64)> = edge(before, first);
    let tail: Option<(&VehicleLogPosition, i64)> = edge(after, last);
    let whole: Vec<&VehicleLogPosition> = lead
        .iter()
        .map(|(pos, _)| *pos)
        .chain(run.iter().copied())
        .chain(tail.iter().map(|(pos, _)| *pos))
        .collect();
    let socs: Vec<Option<f64>> = whole.iter().map(|p| finite_or_null(p.soc)).collect();
    let start_soc = first_finite(&socs);
    let end_soc = last_finite(&socs);
    let ranges: Vec<Option<f64>> = whole.iter().map(|p| finite_or_null(p.range_km)).collect();
    let mileages: Vec<Option<f64>> = run.iter().map(|p| finite_or_null(p.mileage)).collect();

    let has_soc_increase = matches!((start_soc, end_soc), (Some(start), Some(end)) if end > start);
    let (energy_kwh, energy_source) = if has_soc_increase {
        let start = start_soc.unwrap_or_default();
        let end = end_soc.unwrap_or_default();
        (
            Some(round2(((end - start) / 100.0) * usable_kwh)),
            EnergySource::SocDelta,
        )
    } else {
        (None, EnergySource::None)
    };

    let mut max_power_w: Option<f64> = None;
    if kind == EnergyKind::Charge {
        for pos in run {
            let power = finite_or_null(pos.charging_power_w);
            if let Some(power) = power {
                if power > 0.0 && max_power_w.is_none_or(|best| power > best) {
                    max_power_w = Some(power);
                }
            }
        }
    }

    let mut lat = None;
    let mut lng = None;
    for pos in run {
        if is_valid_gps(finite_or_null(pos.lat), finite_or_null(pos.lng)) {
            lat = pos.lat;
            lng = pos.lng;
            break;
        }
    }

    let confidence = if kind == EnergyKind::Charge {
        if run.len() <= 1 {
            Confidence::Low
        } else if run.len() == 2 {
            if has_soc_increase {
                Confidence::Medium
            } else {
                Confidence::Low
            }
        } else if has_soc_increase {
            Confidence::High
        } else {
            Confidence::Medium
        }
    } else if run.len() >= 2 {
        Confidence::Medium
    } else {
        Confidence::Low
    };

    BuiltEnergySegment {
        kind,
        first_at: first.ts,
        start_at: lead.map_or(first.ts, |(_, at)| at),
        end_at: tail.map_or(last.ts, |(_, at)| at),
        start_soc,
        end_soc,
        start_range_km: first_finite(&ranges),
        end_range_km: last_finite(&ranges),
        start_mileage: first_finite(&mileages),
        end_mileage: last_finite(&mileages),
        energy_kwh,
        energy_source,
        max_power_w,
        lat,
        lng,
        confidence,
        samples: whole
            .iter()
            .map(|pos| {
                let mut sample = sample_from_position(pos);
                for (rest, at) in lead.iter().chain(tail.iter()) {
                    if rest.ts == pos.ts {
                        sample.sampled_at = *at;
                    }
                }
                sample
            })
            .collect(),
    }
}

/// Splits sorted vehicle-log positions into charge / swap segments.
pub fn build_energy_segments(
    positions: &[VehicleLogPosition],
    capacity: impl Into<Capacity>,
) -> Vec<BuiltEnergySegment> {
    build_segments_around_swaps(positions, capacity, &[])
}

/// The same when it is known from orders when the battery was swapped, each from the order until it
/// was done: what the battery gained by that was not charged.
pub fn build_segments_around_swaps(
    positions: &[VehicleLogPosition],
    capacity: impl Into<Capacity>,
    swaps: &[(i64, i64)],
) -> Vec<BuiltEnergySegment> {
    let capacity = &capacity.into();
    let mut sorted: Vec<&VehicleLogPosition> = positions.iter().collect();
    sorted.sort_by_key(|pos| pos.ts);

    // Runs of neighbouring samples, as index ranges into `sorted`.
    let mut runs: Vec<(EnergyKind, usize, usize)> = Vec::new();
    for (index, pos) in sorted.iter().enumerate() {
        let kind = match state_of_position(pos) {
            "swap" => EnergyKind::Swap,
            "charging" => EnergyKind::Charge,
            _ => continue,
        };
        if let Some((last_kind, _, end)) = runs.last_mut() {
            if *last_kind == kind && *end == index {
                let prev = sorted[index - 1];
                let joined = match kind {
                    EnergyKind::Swap => pos.ts - prev.ts <= SWAP_MAX_GAP_MS,
                    EnergyKind::Charge => {
                        same_charge(prev, pos) && !swapped_between(swaps, prev, pos)
                    }
                };
                if joined {
                    *end = index + 1;
                    continue;
                }
            }
        }
        runs.push((kind, index, index + 1));
    }
    runs.iter()
        .map(|&(kind, start, end)| {
            let before = start.checked_sub(1).map(|index| sorted[index]);
            let before = before.filter(|pos| !swapped_between(swaps, pos, sorted[start]));
            // A charge that follows takes what was gained in between as its own.
            let after = sorted.get(end).copied();
            let after = after.filter(|pos| state_of_position(pos) != "charging");
            let after = after.filter(|pos| !swapped_between(swaps, sorted[end - 1], pos));
            let usable_kwh = capacity.at(sorted[start].ts);
            build_segment(&sorted[start..end], before, after, kind, usable_kwh)
        })
        .collect()
}

/// Finds the nearest geofence containing the coordinates; ties prefer the smaller
/// radius, then the lexicographically smaller id.
pub fn match_geofence(
    fences: &[GeofenceRecord],
    lat: Option<f64>,
    lng: Option<f64>,
) -> Option<&GeofenceRecord> {
    let (Some(lat), Some(lng)) = (lat, lng) else {
        return None;
    };
    if !lat.is_finite() || !lng.is_finite() {
        return None;
    }
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
        return None;
    }
    let mut best: Option<&GeofenceRecord> = None;
    let mut best_dist = f64::INFINITY;
    for fence in fences {
        if !fence.lat.is_finite() || !fence.lng.is_finite() || !fence.radius_m.is_finite() {
            continue;
        }
        let dist = haversine_meters(lat, lng, fence.lat, fence.lng);
        if dist > fence.radius_m {
            continue;
        }
        let better = match best {
            None => true,
            Some(current) => {
                dist < best_dist
                    || (dist == best_dist && fence.radius_m < current.radius_m)
                    || (dist == best_dist
                        && fence.radius_m == current.radius_m
                        && fence.id < current.id)
            }
        };
        if better {
            best = Some(fence);
            best_dist = dist;
        }
    }
    best
}

pub fn calculate_geofence_cost(
    energy_kwh: Option<f64>,
    duration_min: Option<f64>,
    fence: &GeofenceRecord,
) -> f64 {
    let energy = finite_or_null(energy_kwh)
        .map(|value| value.max(0.0))
        .unwrap_or(0.0);
    let minutes = finite_or_null(duration_min)
        .map(|value| value.max(0.0))
        .unwrap_or(0.0);
    let kwh_rate = if fence.cost_per_kwh.is_finite() {
        fence.cost_per_kwh
    } else {
        0.0
    };
    let minute_rate = if fence.cost_per_minute.is_finite() {
        fence.cost_per_minute
    } else {
        0.0
    };
    let fee = if fence.session_fee.is_finite() {
        fence.session_fee
    } else {
        0.0
    };
    round2(energy * kwh_rate + minutes * minute_rate + fee)
}

impl GeofenceRecord {
    /// Whether the owner said what charging costs here at that time.
    fn has_price(&self, at: i64) -> bool {
        let day = local_day_key(at, SHANGHAI_OFFSET_MS);
        let started = |from: &String| *from <= day;
        self.free
            || [self.cost_per_kwh, self.cost_per_minute, self.session_fee]
                .iter()
                .any(|price| *price > 0.0)
            || self
                .tariffs
                .iter()
                .any(|tariff| tariff.from.as_ref().is_none_or(started))
    }
}

/// Like [`calculate_geofence_cost`], with the fence's time-of-use prices applied to the session.
/// `None` when no price was entered, which is not the same as free.
pub fn session_geofence_cost(
    fence: &GeofenceRecord,
    energy_kwh: Option<f64>,
    duration_min: Option<i64>,
    start_at: i64,
    end_at: Option<i64>,
    samples: &[EnergySample],
) -> Option<f64> {
    if !fence.has_price(start_at) {
        return None;
    }
    let duration = duration_min.map(|value| value as f64);
    if fence.tariffs.is_empty() || energy_kwh.is_none() {
        return Some(calculate_geofence_cost(energy_kwh, duration, fence));
    }
    let cost_per_kwh = average_price(
        &fence.tariffs,
        fence.cost_per_kwh,
        start_at,
        end_at,
        samples,
    );
    let priced = GeofenceRecord {
        cost_per_kwh,
        ..fence.clone()
    };
    Some(calculate_geofence_cost(energy_kwh, duration, &priced))
}

/// Cost precedence: manual > order > geofence > none.
pub fn effective_cost(
    manual_cost: Option<f64>,
    order_cost: Option<f64>,
    geofence_cost: Option<f64>,
) -> (Option<f64>, CostSource) {
    if let Some(cost) = manual_cost {
        return (Some(cost), CostSource::Manual);
    }
    if let Some(cost) = order_cost {
        return (Some(cost), CostSource::Order);
    }
    if let Some(cost) = geofence_cost {
        return (Some(cost), CostSource::Geofence);
    }
    (None, CostSource::None)
}

/// Rounded-up whole minutes, minimum 1; `None` when the range is not positive.
pub fn duration_min_of(start_at: i64, end_at: Option<i64>) -> Option<i64> {
    let end_at = end_at?;
    if end_at <= start_at {
        return None;
    }
    let minutes = ((end_at - start_at) as f64 / 60_000.0).ceil() as i64;
    Some(minutes.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vehicle_log::DEFAULT_USABLE_KWH;

    const MIN: i64 = 60 * 1000;
    const HOUR: i64 = 60 * MIN;

    fn pos(ts: i64, vehicle_state: f64) -> VehicleLogPosition {
        VehicleLogPosition {
            profile: Some("p1".into()),
            vehicle_id: "v1".into(),
            ts,
            lat: Some(31.2),
            lng: Some(121.4),
            soc: Some(80.0),
            range_km: Some(400.0),
            actual_range_km: Some(360.0),
            mileage: Some(1000.0),
            vehicle_state: Some(vehicle_state),
            charge_state: Some(0.0),
            charging_power_w: Some(0.0),
            inside_temp: Some(22.0),
            outside_temp: Some(15.0),
            software_version: Some("2.0.0".into()),
        }
    }

    fn charging(ts: i64, soc: f64, power: f64) -> VehicleLogPosition {
        let mut p = pos(ts, 3.0);
        p.charge_state = Some(1.0);
        p.soc = Some(soc);
        p.charging_power_w = Some(power);
        p
    }

    fn swapping(ts: i64, soc: f64) -> VehicleLogPosition {
        let mut p = pos(ts, 4.0);
        p.soc = Some(soc);
        p
    }

    fn fence(id: &str, lat: f64, lng: f64, radius_m: f64) -> GeofenceRecord {
        GeofenceRecord {
            id: id.into(),
            profile: "p".into(),
            vehicle_id: "v".into(),
            name: id.into(),
            lat,
            lng,
            radius_m,
            cost_per_kwh: 0.0,
            cost_per_minute: 0.0,
            session_fee: 0.0,
            tariffs: Vec::new(),
            free: false,
            parking: None,
            notify: false,
            notes: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn builds_charge_energy_power_and_confidence() {
        let base = 1_780_000_000_000;
        let mut first = charging(base, 20.0, 0.0);
        first.lat = None;
        first.lng = None;
        let middle = charging(base + MIN, 30.0, 3500.0);
        let positions = vec![charging(base + 25 * MIN, 70.0, 7500.0), middle, first];
        let segments = build_energy_segments(&positions, DEFAULT_USABLE_KWH);
        assert_eq!(segments.len(), 1);
        let seg = &segments[0];
        assert_eq!(seg.kind, EnergyKind::Charge);
        assert_eq!(seg.start_at, base);
        assert_eq!(seg.end_at, base + 25 * MIN);
        assert_eq!(seg.start_soc, Some(20.0));
        assert_eq!(seg.end_soc, Some(70.0));
        assert_eq!(seg.energy_kwh, Some(37.5));
        assert_eq!(seg.energy_source, EnergySource::SocDelta);
        assert_eq!(seg.max_power_w, Some(7500.0));
        assert_eq!(seg.lat, Some(31.2));
        assert_eq!(seg.lng, Some(121.4));
        assert_eq!(seg.confidence, Confidence::High);
        assert_eq!(seg.samples.len(), 3);
        assert_eq!(seg.samples[0].power_w, Some(0.0));
        assert_eq!(seg.samples[1].power_w, Some(3500.0));
        assert_eq!(seg.samples[2].power_w, Some(7500.0));

        let custom = build_energy_segments(
            &[
                charging(base, 20.0, 7000.0),
                charging(base + 10 * MIN, 70.0, 7000.0),
            ],
            100.0,
        );
        assert_eq!(custom[0].energy_kwh, Some(50.0));
        assert_eq!(custom[0].confidence, Confidence::Medium);

        let flat = build_energy_segments(
            &[
                charging(base, 50.0, 7000.0),
                charging(base + 10 * MIN, 50.0, 7000.0),
            ],
            DEFAULT_USABLE_KWH,
        );
        assert_eq!(flat[0].energy_kwh, None);
        assert_eq!(flat[0].energy_source, EnergySource::None);
        assert_eq!(flat[0].confidence, Confidence::Low);
    }

    #[test]
    fn retains_single_sample_and_splits_on_gaps_and_non_energy_rows() {
        let base = 1_780_100_000_000;
        let single = build_energy_segments(&[charging(base, 40.0, 3000.0)], DEFAULT_USABLE_KWH);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].start_at, base);
        assert_eq!(single[0].end_at, base);
        assert_eq!(single[0].energy_kwh, None);
        assert_eq!(single[0].max_power_w, Some(3000.0));
        assert_eq!(single[0].confidence, Confidence::Low);
        assert_eq!(single[0].samples.len(), 1);

        // Without a gain exactly 2h does not split; anything longer does.
        let gaps = build_energy_segments(
            &[
                charging(base, 20.0, 7000.0),
                charging(base + 2 * HOUR, 40.0, 7000.0),
                charging(base + 4 * HOUR + MIN, 40.0, 7000.0),
            ],
            DEFAULT_USABLE_KWH,
        );
        assert_eq!(gaps.len(), 2);
        assert_eq!(gaps[0].end_at, base + 2 * HOUR);
        assert_eq!(gaps[1].start_at, base + 4 * HOUR + MIN);

        let mut rest = pos(base + 5 * MIN, 2.0);
        rest.soc = Some(20.0);
        let interrupted = build_energy_segments(
            &[
                charging(base, 20.0, 7000.0),
                rest,
                charging(base + 10 * MIN, 40.0, 7000.0),
            ],
            DEFAULT_USABLE_KWH,
        );
        // What was gained after the sample at rest belongs to the second charge.
        let energy: Vec<_> = interrupted.iter().map(|seg| seg.energy_kwh).collect();
        assert_eq!(energy, [None, Some(15.0)]);
    }

    /// A sleeping Mac or a silent car leaves holes of hours in a night of charging.
    #[test]
    fn a_charge_counts_everything_the_battery_gained_while_the_car_stood() {
        let base = 1_780_300_000_000;
        let rest = |minute: i64, soc: f64| {
            let mut p = pos(base + minute * MIN, 2.0);
            p.soc = Some(soc);
            p
        };
        let segments = build_energy_segments(
            &[
                rest(-60, 50.0),
                charging(base, 51.0, 7500.0),
                charging(base + 25 * MIN, 55.0, 7500.0),
                charging(base + 4 * HOUR, 90.0, 5000.0),
                rest(6 * 60, 100.0),
            ],
            75.0,
        );
        assert_eq!(segments.len(), 1);
        let charge = &segments[0];
        assert_eq!(
            (charge.start_soc, charge.end_soc),
            (Some(50.0), Some(100.0))
        );
        assert_eq!(charge.energy_kwh, Some(37.5));
        // 0.75 kWh at 7.5 kW take six minutes, 7.5 kWh at 5 kW an hour and a half.
        assert_eq!(charge.first_at, base);
        assert_eq!(charge.start_at, base - 6 * MIN);
        assert_eq!(charge.end_at, base + 5 * HOUR + 30 * MIN);

        // The car was driven in between: two charges, and nothing is made up.
        let mut later = charging(base + 4 * HOUR, 90.0, 5000.0);
        later.mileage = Some(1_050.0);
        let apart = build_energy_segments(&[charging(base, 51.0, 7500.0), later], 75.0);
        let energy: Vec<_> = apart.iter().map(|charge| charge.energy_kwh).collect();
        assert_eq!(energy, [None, None]);
    }

    #[test]
    fn swap_state_wins_over_charge_state_and_uses_thirty_minute_gap() {
        let base = 1_780_200_000_000;
        let mut swap_with_charge = swapping(base, 10.0);
        swap_with_charge.charge_state = Some(1.0);
        let mut swap_with_charge2 = swapping(base + 5 * MIN, 30.0);
        swap_with_charge2.charge_state = Some(1.0);
        let segments = build_energy_segments(
            &[
                swap_with_charge,
                swap_with_charge2,
                swapping(base + 40 * MIN, 50.0),
            ],
            DEFAULT_USABLE_KWH,
        );
        assert_eq!(segments.len(), 2);
        assert!(segments.iter().all(|seg| seg.kind == EnergyKind::Swap));
        assert_eq!(segments[0].energy_kwh, Some(15.0));
        assert_eq!(segments[0].max_power_w, None);
        assert_eq!(segments[0].confidence, Confidence::Medium);
        assert_eq!(segments[1].confidence, Confidence::Low);
        assert_eq!(segments[1].energy_kwh, None);
    }

    #[test]
    fn a_geofence_without_a_price_does_not_know_the_cost() {
        let base = 1_780_000_000_000; // 2026-05-29 in Shanghai
        let cost = |fence: &GeofenceRecord| {
            session_geofence_cost(fence, Some(10.0), Some(30), base, Some(base + MIN), &[])
        };
        let mut home = fence("a", 31.2, 121.4, 500.0);
        assert_eq!(cost(&home), None);
        home.free = true;
        assert_eq!(cost(&home), Some(0.0));
        home.free = false;
        home.session_fee = 2.0;
        assert_eq!(cost(&home), Some(2.0));

        // Nobody said what it cost before the first price began.
        home.session_fee = 0.0;
        let tariff = |from: Option<&str>| crate::tariff::Tariff {
            from: from.map(str::to_string),
            cost_per_kwh: 0.5,
            periods: Vec::new(),
        };
        home.tariffs = vec![tariff(Some("2026-06-01"))];
        assert_eq!(cost(&home), None);
        home.tariffs = vec![tariff(Some("2026-05-01"))];
        assert_eq!(cost(&home), Some(5.0));
        home.tariffs = vec![tariff(None)];
        assert_eq!(cost(&home), Some(5.0));
    }

    #[test]
    fn geofence_pricing_matches_additive_rules_and_tie_breaks() {
        let mut priced = fence("a", 31.2, 121.4, 500.0);
        priced.cost_per_kwh = 1.2;
        priced.cost_per_minute = 0.5;
        priced.session_fee = 2.0;
        assert_eq!(
            calculate_geofence_cost(Some(10.0), Some(30.0), &priced),
            29.0
        );

        let mut base_fee = fence("b", 31.2, 121.4, 500.0);
        base_fee.cost_per_kwh = 1.0;
        base_fee.cost_per_minute = 1.0;
        base_fee.session_fee = 3.0;
        assert_eq!(calculate_geofence_cost(None, None, &base_fee), 3.0);

        let far = haversine_meters(31.21, 121.4, 31.2, 121.4);
        let fences = vec![
            fence("a", 31.2, 121.4, far - 0.5),
            fence("b", 31.2, 121.4, far + 0.5),
        ];
        assert_eq!(
            match_geofence(&fences, Some(31.21), Some(121.4)).map(|f| f.id.as_str()),
            Some("b")
        );
        assert!(match_geofence(&fences, Some(31.3), Some(121.4)).is_none());
        assert!(match_geofence(&fences, None, Some(121.4)).is_none());
        assert!(match_geofence(&fences, Some(f64::NAN), Some(121.4)).is_none());

        let closer = vec![
            fence("wide", 31.2, 121.4, 1000.0),
            fence("small", 31.2, 121.4, 200.0),
            fence("small2", 31.2, 121.4, 200.0),
        ];
        assert_eq!(
            match_geofence(&closer, Some(31.2), Some(121.4)).map(|f| f.id.as_str()),
            Some("small")
        );
    }

    #[test]
    fn effective_cost_precedence_and_duration_boundaries() {
        assert_eq!(
            effective_cost(Some(20.5), Some(30.0), Some(32.0)),
            (Some(20.5), CostSource::Manual)
        );
        assert_eq!(
            effective_cost(None, Some(30.0), Some(32.0)),
            (Some(30.0), CostSource::Order)
        );
        assert_eq!(
            effective_cost(None, None, Some(32.0)),
            (Some(32.0), CostSource::Geofence)
        );
        assert_eq!(effective_cost(None, None, None), (None, CostSource::None));
        assert_eq!(duration_min_of(1000, None), None);
        assert_eq!(duration_min_of(1000, Some(1000)), None);
        assert_eq!(duration_min_of(1000, Some(1001)), Some(1));
        assert_eq!(duration_min_of(0, Some(60_000)), Some(1));
        assert_eq!(duration_min_of(0, Some(60_001)), Some(2));
    }
}
