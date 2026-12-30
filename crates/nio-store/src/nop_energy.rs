//! Whether NOP+ takes more or less energy than driving by hand. It is mostly used where the car goes
//! fast anyway, so only the same stretch of road is compared, in the same direction and at about the
//! same speed. See ADR 0038.

use std::collections::{HashMap, HashSet};

use nio_core::haversine_meters;
use rusqlite::params;
use serde::Serialize;

use crate::trip_energy::MIN_KM;
use crate::trip_routes::{Pace, TripRoute};
use crate::{Result, Store};

/// Long enough that what braking gives back is counted with the run-up before it.
const PIECE_KM: f64 = 2.0;
/// Pieces this close together lie on the same road.
const NEAR_METRES: f64 = 1_000.0;
const TURN_DEGREES: f64 = 30.0;
const SPEED_APART: f64 = 5.0;
/// Below this the traffic decides, in km/h.
const MIN_SPEED: f64 = 40.0;
const MIN_COMPARED_KM: f64 = 100.0;
const MIN_TRIPS: usize = 10;
/// The result is worked out again without each tenth of the trips, to see how much it depends on a
/// few of them.
const GROUPS: usize = 10;
/// So many standard errors from zero. Among trips without NOP+, split at random, one in fifty to a
/// hundred gets there.
const CLEAR: f64 = 2.5;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NopEnergy {
    /// Driven with NOP+ where the car was also driven by hand.
    pub km: f64,
    pub trips: usize,
    /// In percent, below 0 when NOP+ takes less; `None` when it is within the uncertainty.
    pub change: Option<f64>,
    /// `change` is right to within so many points, two standard errors.
    pub margin: f64,
}

/// A stretch of a trip driven with NOP+ all the way, or without any assistance.
struct Piece {
    trip: usize,
    nop: bool,
    km: f64,
    kwh: f64,
    speed: f64,
    lat: f64,
    lng: f64,
    heading: f64,
}

impl Piece {
    fn cell(&self) -> (i64, i64) {
        // About 2 km, and never narrower than `NEAR_METRES` in China.
        let cell = |degrees: f64| (degrees * 111.32 / 2.0).floor() as i64;
        (cell(self.lat), cell(self.lng))
    }

    fn same_road(&self, other: &Piece) -> bool {
        let turned = ((self.heading - other.heading + 540.0) % 360.0 - 180.0).abs();
        self.trip != other.trip
            && (self.speed - other.speed).abs() <= SPEED_APART
            && turned < TURN_DEGREES
            && haversine_meters(self.lat, self.lng, other.lat, other.lng) <= NEAR_METRES
    }
}

/// `None` for the assistants in between, and where NIO does not say.
fn nop(pace: &Pace) -> Option<bool> {
    match pace.assist? {
        0 => Some(false),
        3 | 4 => Some(true),
        _ => None,
    }
}

/// The energy of each step between two points, and the hours it took; `None` across a gap.
fn step(from: (&(i64, f64, f64), &Pace), to: (&(i64, f64, f64), &Pace)) -> Option<(f64, f64)> {
    let seconds = (to.0 .0 - from.0 .0) as f64 / 1000.0;
    let hours = seconds / 3600.0;
    (seconds > 0.0 && seconds <= 60.0).then_some(((from.1.power + to.1.power) / 2.0 * hours, hours))
}

/// `kwh` is what the whole trip took: every ten seconds misses some of the power in between.
fn pieces_of(trip: usize, route: &TripRoute, kwh: f64) -> Vec<Piece> {
    let (points, pace) = (route.points(), route.pace());
    let way: Vec<_> = points.iter().zip(&pace).collect();
    let summed: f64 = way
        .windows(2)
        .filter_map(|two| Some(step(two[0], two[1])?.0))
        .sum();
    let factor = kwh / summed;
    if !(0.5..2.0).contains(&factor) {
        return Vec::new();
    }
    let mut out = Vec::new();
    // Where the piece began, and what it has so far.
    let mut open: Option<(usize, f64, f64, f64)> = None;
    for index in 1..way.len() {
        let (from, to) = (way[index - 1], way[index]);
        let kind = nop(from.1).filter(|kind| nop(to.1) == Some(*kind));
        let Some((nop, (used, hours))) = kind.zip(step(from, to)) else {
            open = None;
            continue;
        };
        let (start, km, energy, time) = open.unwrap_or((index - 1, 0.0, 0.0, 0.0));
        let km = km + (from.1.speed + to.1.speed) / 2.0 * hours;
        let (energy, time) = (energy + used, time + hours);
        if km < PIECE_KM {
            open = Some((start, km, energy, time));
            continue;
        }
        open = None;
        let ((_, lat, lng), (_, end_lat, end_lng)) = (way[start].0, to.0);
        let east = (end_lng - lng) * lat.to_radians().cos();
        out.push(Piece {
            trip,
            nop,
            km,
            kwh: energy * factor,
            speed: km / time,
            lat: (lat + end_lat) / 2.0,
            lng: (lng + end_lng) / 2.0,
            heading: (end_lat - lat).atan2(east).to_degrees(),
        });
    }
    out.retain(|piece| piece.speed >= MIN_SPEED);
    out
}

fn compare(pieces: &[Piece]) -> Option<NopEnergy> {
    let mut by_hand: HashMap<(i64, i64), Vec<&Piece>> = HashMap::new();
    for piece in pieces.iter().filter(|piece| !piece.nop) {
        by_hand.entry(piece.cell()).or_default().push(piece);
    }
    // With NOP+, and the same distance by hand; the last one has all of the trips.
    let mut used = [(0.0, 0.0); GROUPS + 1];
    let (mut km, mut trips, mut others) = (0.0, HashSet::new(), HashSet::new());
    for piece in pieces.iter().filter(|piece| piece.nop) {
        let (lat, lng) = piece.cell();
        let around =
            (lat - 1..=lat + 1).flat_map(|lat| (lng - 1..=lng + 1).map(move |lng| (lat, lng)));
        let near = around.filter_map(|cell| by_hand.get(&cell)).flatten();
        let mut found = [(0.0, 0.0); GROUPS];
        for other in near.filter(|other| piece.same_road(other)) {
            let group = &mut found[other.trip % GROUPS];
            *group = (group.0 + other.km, group.1 + other.kwh);
            others.insert(other.trip);
        }
        let all = found
            .iter()
            .fold((0.0, 0.0), |sum, part| (sum.0 + part.0, sum.1 + part.1));
        if all.0 <= 0.0 {
            continue;
        }
        km += piece.km;
        trips.insert(piece.trip);
        for (left_out, sum) in used.iter_mut().enumerate() {
            let part = found.get(left_out).copied().unwrap_or_default();
            let (hand_km, hand_kwh) = (all.0 - part.0, all.1 - part.1);
            if piece.trip % GROUPS != left_out && hand_km > 1e-9 {
                *sum = (sum.0 + piece.kwh, sum.1 + hand_kwh / hand_km * piece.km);
            }
        }
    }
    let enough = km >= MIN_COMPARED_KM && trips.len() >= MIN_TRIPS && others.len() >= MIN_TRIPS;
    if !enough || used.iter().any(|(_, hand)| *hand <= 0.0) {
        return None;
    }
    let ratios = used.map(|(nop, hand)| nop / hand * 100.0);
    let (without, whole) = (&ratios[..GROUPS], ratios[GROUPS]);
    let groups = GROUPS as f64;
    let mean = without.iter().sum::<f64>() / groups;
    let spread: f64 = without.iter().map(|ratio| (ratio - mean).powi(2)).sum();
    let error = ((groups - 1.0) / groups * spread).sqrt();
    let change = whole - 100.0;
    Some(NopEnergy {
        km,
        trips: trips.len(),
        change: (change.abs() >= CLEAR * error).then_some(change),
        margin: error * 2.0,
    })
}

impl Store {
    /// `None` until there are enough kilometres of the same road driven both ways.
    pub fn nop_energy(&self, profile: &str, vehicle_id: &str) -> Result<Option<NopEnergy>> {
        let mut stmt = self.conn.prepare(
            "SELECT reading ->> '$.kwh', route FROM trip_energy
             WHERE profile = ?1 AND vehicle_id = ?2 AND distance_km >= ?3
               AND reading ->> '$.kwh' > 0 AND COALESCE(route ->> '$.pace', '') <> ''
             ORDER BY start_at",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, MIN_KM], |row| {
            Ok((row.get::<_, f64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut pieces = Vec::new();
        for (trip, row) in rows.enumerate() {
            let (kwh, route) = row?;
            if let Ok(route) = serde_json::from_str(&route) {
                pieces.extend(pieces_of(trip, &route, kwh));
            }
        }
        Ok(compare(&pieces))
    }
}
