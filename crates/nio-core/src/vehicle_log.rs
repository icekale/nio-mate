//! Vehicle-log derivation: mirror of `buildDrives` / `buildStates` /
//! `buildSoftwareUpdates` / `stateOfPosition` / `haversineMeters` in
//! `scripts/vehicle-log.ts`. Keep rounding and tie behaviour identical to the TS oracle.

use serde::{Deserialize, Serialize};

use crate::scope::canonical_profile;

/// Matches `DEFAULT_USABLE_KWH` in `scripts/vehicle-log.ts`.
pub const DEFAULT_USABLE_KWH: f64 = 75.0;
/// Usable battery capacity over time: a swap station can hand out a pack of another size.
#[derive(Debug, Clone, PartialEq)]
pub struct Capacity {
    pub base: f64,
    /// Start of each later capacity, in ascending order.
    pub changes: Vec<(i64, f64)>,
}

impl Capacity {
    pub fn at(&self, ts: i64) -> f64 {
        let current = self.changes.iter().rev().find(|(from, _)| *from <= ts);
        current.map_or(self.base, |(_, kwh)| *kwh)
    }
}

impl From<f64> for Capacity {
    fn from(base: f64) -> Self {
        Self {
            base,
            changes: Vec::new(),
        }
    }
}

/// Two consecutive driving samples further apart than this start a new drive.
const EDGE_GAP_MS: i64 = 2 * 60 * 60 * 1000;
/// A resting car can stay silent for hours. If it moved no further than this since its last
/// sample, that was the beginning of the drive seen next, however long ago the sample is.
const UNSEEN_KM: f64 = 10.0;
/// A drive lasts until the first sample at rest, unless that one came later than this.
const END_GAP_MS: i64 = 15 * 60 * 1000;
/// Legs shorter than this are treated as GPS jitter once the drive has moved.
const MIN_MOVE_METERS: f64 = 80.0;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VehicleLogPosition {
    #[serde(default)]
    pub profile: Option<String>,
    pub vehicle_id: String,
    pub ts: i64,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub soc: Option<f64>,
    pub range_km: Option<f64>,
    pub actual_range_km: Option<f64>,
    pub mileage: Option<f64>,
    pub vehicle_state: Option<f64>,
    pub charge_state: Option<f64>,
    pub charging_power_w: Option<f64>,
    pub inside_temp: Option<f64>,
    pub outside_temp: Option<f64>,
    #[serde(default)]
    pub software_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveRecord {
    pub id: String,
    pub profile: String,
    pub vehicle_id: String,
    pub start_at: i64,
    pub end_at: i64,
    pub start_lat: Option<f64>,
    pub start_lng: Option<f64>,
    pub end_lat: Option<f64>,
    pub end_lng: Option<f64>,
    pub distance_km: f64,
    pub duration_min: i64,
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    pub start_range_km: Option<f64>,
    pub end_range_km: Option<f64>,
    pub start_mileage: Option<f64>,
    pub end_mileage: Option<f64>,
    pub avg_speed_kmh: Option<f64>,
    pub max_speed_kmh: Option<f64>,
    pub energy_kwh: Option<f64>,
    pub outside_temp_avg: Option<f64>,
    pub inside_temp_avg: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VehicleStateRecord {
    pub id: String,
    pub profile: String,
    pub vehicle_id: String,
    pub state: String,
    pub start_at: i64,
    pub end_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftwareUpdateRecord {
    pub id: String,
    pub profile: String,
    pub vehicle_id: String,
    pub version: String,
    pub start_at: i64,
    pub end_at: Option<i64>,
}

pub fn is_valid_gps(lat: Option<f64>, lng: Option<f64>) -> bool {
    match (lat, lng) {
        (Some(lat), Some(lng)) if lat.is_finite() && lng.is_finite() => {
            lat.abs() >= 0.01 || lng.abs() >= 0.01
        }
        _ => false,
    }
}

pub fn haversine_meters(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
    const EARTH_RADIUS_M: f64 = 6_371_000.0;
    let to_rad = |deg: f64| (deg * std::f64::consts::PI) / 180.0;
    let d_lat = to_rad(lat2 - lat1);
    let d_lng = to_rad(lng2 - lng1);
    let a = (d_lat / 2.0).sin().powi(2)
        + to_rad(lat1).cos() * to_rad(lat2).cos() * (d_lng / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * a.sqrt().asin()
}

/// Maps a NIO vehicle state to a log state (parked / driving / charging / swap).
pub fn state_of_position(pos: &VehicleLogPosition) -> &'static str {
    if pos.vehicle_state == Some(4.0) {
        return "swap";
    }
    // Cars also report 3 for a moment when they park, without charging and without any power.
    let powered = pos.charging_power_w.is_some_and(|watts| watts > 0.0);
    if pos.charge_state == Some(1.0)
        || pos.vehicle_state == Some(3.0) && (powered || pos.charge_state.is_none())
    {
        return "charging";
    }
    if pos.vehicle_state == Some(1.0) {
        return "driving";
    }
    "parked"
}

/// JS `Math.round`: halves round toward +∞; Rust's `f64::round` rounds away from zero.
pub(crate) fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn round_to(value: Option<f64>, digits: i32) -> Option<f64> {
    let value = value?;
    if !value.is_finite() {
        return None;
    }
    let factor = 10_f64.powi(digits);
    Some(js_round(value * factor) / factor)
}

fn avg(values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let mut sum = 0.0;
    let mut count = 0usize;
    for value in values.flatten() {
        if value.is_finite() {
            sum += value;
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    }
}

/// Kilometres on the odometer between two samples; a missing reading is stored as 0.
pub(crate) fn odometer_km(from: &VehicleLogPosition, to: &VehicleLogPosition) -> Option<f64> {
    let (from, to) = (from.mileage?, to.mileage?);
    (from > 0.0 && to >= from).then_some(to - from)
}

/// Whether nothing but the drive itself happened between two neighbouring samples.
fn adjoins(from: &VehicleLogPosition, to: &VehicleLogPosition) -> bool {
    to.ts - from.ts <= EDGE_GAP_MS || odometer_km(from, to).is_some_and(|km| km <= UNSEEN_KM)
}

/// A drive is a run of driving samples together with the samples at rest around it: the way to
/// the first driving sample and from the last one counts too.
pub fn build_drives(
    positions: &[VehicleLogPosition],
    capacity: impl Into<Capacity>,
) -> Vec<DriveRecord> {
    let capacity = &capacity.into();
    let mut sorted: Vec<&VehicleLogPosition> = positions.iter().collect();
    sorted.sort_by_key(|pos| pos.ts);
    let mut drives = Vec::new();
    let mut current: Vec<&VehicleLogPosition> = Vec::new();

    fn flush<'a>(
        current: &mut Vec<&'a VehicleLogPosition>,
        before: Option<&'a VehicleLogPosition>,
        after: Option<&'a VehicleLogPosition>,
        drives: &mut Vec<DriveRecord>,
        capacity: &Capacity,
    ) {
        if !current.is_empty() {
            let first = current[0];
            let last = current[current.len() - 1];
            // Without a kilometre in between, the battery loss until `first` belongs to the stay.
            let before = before.filter(|rest| {
                adjoins(rest, first) && odometer_km(rest, first).is_some_and(|km| km > 0.0)
            });
            let after = after.filter(|rest| adjoins(last, rest));
            let start = before.unwrap_or(first);
            let end = after.unwrap_or(last);
            let seen_end = after
                .filter(|rest| rest.ts - last.ts <= END_GAP_MS)
                .unwrap_or(last);
            // A battery fuller than next to the drive was charged or swapped, not driven.
            let full = if start.soc < first.soc { first } else { start };
            let empty = if end.soc > last.soc { last } else { end };
            let points: Vec<&VehicleLogPosition> = before
                .into_iter()
                .chain(current.iter().copied())
                .chain(after)
                .filter(|p| is_valid_gps(p.lat, p.lng))
                .collect();
            let mut meters: f64 = 0.0;
            let mut max_speed: f64 = 0.0;
            for pair in points.windows(2) {
                let a = pair[0];
                let b = pair[1];
                let dist = haversine_meters(
                    a.lat.unwrap_or_default(),
                    a.lng.unwrap_or_default(),
                    b.lat.unwrap_or_default(),
                    b.lng.unwrap_or_default(),
                );
                let dt = b.ts - a.ts;
                if dt > 0 {
                    max_speed = max_speed.max((dist / dt as f64) * 3600.0);
                }
                if meters == 0.0 || dist >= MIN_MOVE_METERS {
                    meters += dist;
                }
            }
            // Straight lines between samples cut the corners; the odometer only shows whole km.
            let distance_km = (meters / 1000.0).max(odometer_km(start, end).unwrap_or(0.0));
            let duration_ms = seen_end.ts - first.ts;
            let seen_twice = current.len() >= 2;
            if distance_km >= 0.08 || (seen_twice && duration_ms > 0) {
                // One driving sample does not tell for how long the car moved.
                let unseen_km = odometer_km(start, first).unwrap_or(0.0)
                    + odometer_km(seen_end, end).unwrap_or(0.0);
                let avg_speed = (seen_twice && duration_ms > 0)
                    .then_some((distance_km - unseen_km) / (duration_ms as f64 / 3_600_000.0));
                let max_speed = avg_speed.map(|avg| max_speed.max(avg));
                let duration_min = std::cmp::max(1, js_round(duration_ms as f64 / 60_000.0) as i64);
                let energy_kwh = match (full.soc, empty.soc) {
                    (Some(start), Some(end)) if start > end => {
                        Some(((start - end) / 100.0) * capacity.at(first.ts))
                    }
                    _ => None,
                };
                let profile = canonical_profile(first.profile.as_deref()).to_string();
                drives.push(DriveRecord {
                    id: format!("drive:{}:{}:{}", profile, first.vehicle_id, first.ts),
                    profile,
                    vehicle_id: first.vehicle_id.clone(),
                    start_at: first.ts,
                    end_at: seen_end.ts,
                    start_lat: start.lat,
                    start_lng: start.lng,
                    end_lat: end.lat,
                    end_lng: end.lng,
                    distance_km: round_to(Some(distance_km), 2).unwrap_or(0.0),
                    duration_min,
                    start_soc: full.soc,
                    end_soc: empty.soc,
                    start_range_km: full.range_km,
                    end_range_km: empty.range_km,
                    start_mileage: start.mileage,
                    end_mileage: end.mileage,
                    avg_speed_kmh: round_to(avg_speed, 2),
                    max_speed_kmh: round_to(max_speed.filter(|speed| *speed > 0.0), 1),
                    energy_kwh: round_to(energy_kwh, 2),
                    outside_temp_avg: round_to(avg(current.iter().map(|p| p.outside_temp)), 1),
                    inside_temp_avg: round_to(avg(current.iter().map(|p| p.inside_temp)), 1),
                });
            }
        }
        current.clear();
    }

    let mut before = None;
    for pos in sorted {
        if pos.vehicle_state == Some(1.0) {
            if let Some(prev) = current.last() {
                if pos.ts - prev.ts > EDGE_GAP_MS {
                    flush(&mut current, before.take(), None, &mut drives, capacity);
                }
            }
            current.push(pos);
        } else {
            flush(&mut current, before, Some(pos), &mut drives, capacity);
            before = Some(pos);
        }
    }
    flush(&mut current, before, None, &mut drives, capacity);
    drives
}

/// Joins each drive that starts at one of `joins` to the one before it. `drives` must be sorted
/// by time. The stop in between counts as part of the drive, its battery loss does not.
pub fn merge_drives(drives: Vec<DriveRecord>, joins: &[i64]) -> Vec<DriveRecord> {
    let mut out: Vec<DriveRecord> = Vec::new();
    for next in drives {
        let Some(drive) = out.last_mut().filter(|_| joins.contains(&next.start_at)) else {
            out.push(next);
            continue;
        };
        let weights = (drive.duration_min as f64, next.duration_min as f64);
        let mean = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => {
                let total = weights.0 + weights.1;
                round_to(Some((a * weights.0 + b * weights.1) / total), 1)
            }
            (a, b) => a.or(b),
        };
        drive.outside_temp_avg = mean(drive.outside_temp_avg, next.outside_temp_avg);
        drive.inside_temp_avg = mean(drive.inside_temp_avg, next.inside_temp_avg);
        drive.energy_kwh = match (drive.energy_kwh, next.energy_kwh) {
            (Some(a), Some(b)) => round_to(Some(a + b), 2),
            (a, b) => a.or(b),
        };
        drive.max_speed_kmh = match (drive.max_speed_kmh, next.max_speed_kmh) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let km = drive.distance_km + next.distance_km;
        let hours = (next.end_at - drive.start_at) as f64 / 3_600_000.0;
        drive.distance_km = round_to(Some(km), 2).unwrap_or(km);
        drive.avg_speed_kmh = round_to(Some(km / hours), 2);
        drive.duration_min = js_round(hours * 60.0) as i64;
        drive.end_at = next.end_at;
        drive.end_lat = next.end_lat;
        drive.end_lng = next.end_lng;
        drive.end_soc = next.end_soc;
        drive.end_range_km = next.end_range_km;
        drive.end_mileage = next.end_mileage;
    }
    out
}

pub fn build_states(positions: &[VehicleLogPosition]) -> Vec<VehicleStateRecord> {
    let mut sorted: Vec<&VehicleLogPosition> = positions.iter().collect();
    sorted.sort_by_key(|pos| pos.ts);
    let mut out: Vec<VehicleStateRecord> = Vec::new();
    for pos in sorted {
        let state = state_of_position(pos);
        if let Some(last) = out.last_mut() {
            last.end_at = Some(pos.ts);
            if last.state == state {
                continue;
            }
        }
        let profile = canonical_profile(pos.profile.as_deref()).to_string();
        out.push(VehicleStateRecord {
            id: format!("state:{}:{}:{}", profile, pos.vehicle_id, pos.ts),
            profile,
            vehicle_id: pos.vehicle_id.clone(),
            state: state.to_string(),
            start_at: pos.ts,
            end_at: None,
        });
    }
    out
}

/// The steps of an update before it is done: 6 is about to download, 7 downloading, 3 waiting to be
/// installed, 4 installing. 0 comes after; other values have not been seen.
pub const UPDATE_STEPS: [i64; 4] = [3, 4, 6, 7];

/// The version a car runs. NIO names the new one as current as soon as its download starts, which
/// can be a day before it is installed; until then the car still runs the last one.
pub fn running_version<'a>(
    step: Option<f64>,
    current: Option<&'a str>,
    last: Option<&'a str>,
) -> Option<&'a str> {
    let named = |version: Option<&'a str>| version.filter(|version| !version.trim().is_empty());
    if step.is_some_and(|step| UPDATE_STEPS.iter().any(|known| step == *known as f64)) {
        return named(last).or(named(current));
    }
    named(current)
}

pub fn build_software_updates(positions: &[VehicleLogPosition]) -> Vec<SoftwareUpdateRecord> {
    let mut sorted: Vec<&VehicleLogPosition> = positions.iter().collect();
    sorted.sort_by_key(|pos| pos.ts);
    let mut out: Vec<SoftwareUpdateRecord> = Vec::new();
    let mut last_version: Option<String> = None;
    for pos in sorted {
        let version = pos
            .software_version
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let Some(version) = version else { continue };
        if last_version.as_deref() == Some(version) {
            continue;
        }
        if let Some(last) = out.last_mut() {
            last.end_at = Some(pos.ts);
        }
        let profile = canonical_profile(pos.profile.as_deref()).to_string();
        out.push(SoftwareUpdateRecord {
            id: format!(
                "update:{}:{}:{}:{}",
                profile, pos.vehicle_id, version, pos.ts
            ),
            profile,
            vehicle_id: pos.vehicle_id.clone(),
            version: version.to_string(),
            start_at: pos.ts,
            end_at: None,
        });
        last_version = Some(version.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(
        ts: i64,
        vehicle_state: f64,
        extra: impl FnOnce(&mut VehicleLogPosition),
    ) -> VehicleLogPosition {
        let mut p = VehicleLogPosition {
            profile: Some("p".into()),
            vehicle_id: "v".into(),
            ts,
            lat: Some(31.2),
            lng: Some(121.4),
            soc: Some(80.0),
            range_km: Some(400.0),
            actual_range_km: Some(380.0),
            mileage: Some(1000.0),
            vehicle_state: Some(vehicle_state),
            charge_state: Some(0.0),
            charging_power_w: Some(0.0),
            inside_temp: Some(22.0),
            outside_temp: Some(16.0),
            software_version: Some("2.1.0".into()),
        };
        extra(&mut p);
        p
    }

    #[test]
    fn empty_and_single_sample_build_nothing() {
        assert!(build_drives(&[], DEFAULT_USABLE_KWH).is_empty());
        assert!(build_states(&[]).is_empty());
        assert!(build_software_updates(&[]).is_empty());
        let one = [pos(1_000, 1.0, |_| {})];
        assert!(build_drives(&one, DEFAULT_USABLE_KWH).is_empty());
        assert_eq!(build_states(&one).len(), 1);
    }

    #[test]
    fn state_priority_matches_ts() {
        assert_eq!(
            state_of_position(&pos(0, 4.0, |p| p.charge_state = Some(1.0))),
            "swap"
        );
        assert_eq!(state_of_position(&pos(0, 3.0, |_| {})), "parked");
        assert_eq!(
            state_of_position(&pos(0, 3.0, |p| p.charge_state = None)),
            "charging"
        );
        assert_eq!(
            state_of_position(&pos(0, 0.0, |p| p.charge_state = Some(1.0))),
            "charging"
        );
        assert_eq!(state_of_position(&pos(0, 1.0, |_| {})), "driving");
        assert_eq!(state_of_position(&pos(0, 2.0, |_| {})), "parked");
    }

    #[test]
    fn driving_split_at_two_hour_gap() {
        let rows = [
            pos(0, 1.0, |p| p.lat = Some(31.20)),
            pos(60_000, 1.0, |p| p.lat = Some(31.21)),
            pos(60_000 + EDGE_GAP_MS, 1.0, |p| p.lat = Some(31.22)),
            pos(60_000 + EDGE_GAP_MS + 60_000, 1.0, |p| p.lat = Some(31.23)),
        ];
        // Gap == EDGE_GAP_MS does not split; one more millisecond does.
        assert_eq!(build_drives(&rows, DEFAULT_USABLE_KWH).len(), 1);
        let split = [
            rows[0].clone(),
            rows[1].clone(),
            pos(60_001 + EDGE_GAP_MS, 1.0, |p| p.lat = Some(31.22)),
            pos(120_001 + EDGE_GAP_MS, 1.0, |p| p.lat = Some(31.23)),
        ];
        assert_eq!(build_drives(&split, DEFAULT_USABLE_KWH).len(), 2);
    }

    #[test]
    fn a_car_runs_the_old_version_until_the_new_one_is_installed() {
        let on = |step| running_version(step, Some("4.0.0"), Some("3.5.5"));
        for step in [6.0, 7.0, 3.0, 4.0] {
            assert_eq!(on(Some(step)), Some("3.5.5"), "step {step}");
        }
        assert_eq!(on(Some(0.0)), Some("4.0.0"));
        assert_eq!(on(None), Some("4.0.0"));
        // Nothing is known about other steps, and a car may not say what it ran before.
        assert_eq!(on(Some(9.0)), Some("4.0.0"));
        assert_eq!(
            running_version(Some(7.0), Some("4.0.0"), Some(" ")),
            Some("4.0.0")
        );
        assert_eq!(running_version(Some(0.0), Some(""), Some("3.5.5")), None);
    }

    #[test]
    fn js_round_half_cases_and_software_version_trim() {
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(-2.6), -3.0);
        let rows = [
            pos(0, 2.0, |p| p.software_version = Some(" 2.1.0 ".into())),
            pos(10, 2.0, |p| p.software_version = Some("2.1.0".into())),
            pos(20, 2.0, |p| p.software_version = Some("  ".into())),
            pos(30, 2.0, |p| p.software_version = Some("2.2.0".into())),
        ];
        let updates = build_software_updates(&rows);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].version, "2.1.0");
        assert_eq!(updates[0].end_at, Some(30));
        assert_eq!(updates[1].version, "2.2.0");
        assert_eq!(updates[1].end_at, None);
    }

    #[test]
    fn invalid_gps_is_excluded_from_distance_but_kept_as_endpoints() {
        let rows = [
            pos(0, 1.0, |p| {
                p.lat = Some(0.0);
                p.lng = Some(0.0);
            }),
            pos(300_000, 1.0, |p| p.lat = Some(31.21)),
            pos(600_000, 1.0, |p| {
                p.lat = None;
                p.lng = None;
            }),
        ];
        let drives = build_drives(&rows, DEFAULT_USABLE_KWH);
        assert_eq!(drives.len(), 1);
        assert_eq!(drives[0].start_lat, Some(0.0));
        assert_eq!(drives[0].end_lat, None);
        // Only one valid point remains, so no distance can be accumulated.
        assert_eq!(drives[0].distance_km, 0.0);
    }

    /// Five minutes between samples, hours of silence before setting off, and a short hop with a
    /// single driving sample.
    #[test]
    fn sparse_samples_still_add_up_to_the_odometer() {
        let row = |minute: i64, state: f64, km: f64, soc: f64| {
            pos(minute * 60_000, state, |p| {
                p.lat = Some(31.2 + km * 0.006);
                p.mileage = Some(10_000.0 + km);
                p.soc = Some(soc);
            })
        };
        let rows = [
            row(0, 2.0, 0.0, 100.0),
            row(200, 1.0, 1.0, 99.5),
            row(205, 1.0, 5.0, 98.0),
            row(220, 1.0, 16.0, 95.0),
            row(225, 2.0, 17.0, 94.5),
            row(230, 1.0, 18.0, 94.0),
            row(234, 2.0, 19.0, 94.0),
            row(300, 2.0, 19.0, 93.0),
        ];
        let drives = build_drives(&rows, 75.0);
        let seen: Vec<_> = drives
            .iter()
            .map(|d| (d.distance_km, d.duration_min, d.start_soc, d.end_soc))
            .collect();
        assert_eq!(
            seen,
            [
                (17.0, 25, Some(100.0), Some(94.5)),
                (2.0, 4, Some(94.5), Some(94.0)),
            ]
        );
        assert_eq!(drives[1].avg_speed_kmh, None);
    }

    #[test]
    fn a_charge_next_to_a_drive_does_not_count_as_driving() {
        let row = |minute: i64, state: f64, km: f64, soc: f64| {
            pos(minute * 60_000, state, |p| {
                p.mileage = Some(1_000.0 + km);
                p.soc = Some(soc);
            })
        };
        let rows = [
            row(0, 2.0, 0.0, 40.0),
            row(60, 1.0, 5.0, 80.0),
            row(70, 1.0, 15.0, 78.0),
            row(90, 2.0, 18.0, 90.0),
        ];
        let drives = build_drives(&rows, 100.0);
        assert_eq!(drives.len(), 1);
        assert_eq!(
            (drives[0].distance_km, drives[0].energy_kwh),
            (18.0, Some(2.0))
        );
    }
}
