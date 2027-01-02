//! Charges that this app did not see: from before it was installed, or while it was off. The battery
//! held more when a trip began than when the one before it ended, and no swap explains it. When and
//! how often the car was plugged in between the two is unknown. It stood where the first trip ended;
//! inside a geofence with a price that says what the charge cost, unless there is an order for it.
//! An order without any sign of a charge counts as well: it was paid.
//!
//! The same readings show what the car used: on the trips, and while it was parked between them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use nio_core::energy::round2;
use nio_core::energy::{effective_cost, session_geofence_cost};
use nio_core::{
    haversine_meters, local_day_key, match_geofence, Confidence, EnergyKind, EnergySessionRecord,
    EnergySource, SessionSource, DAY_MS, SHANGHAI_OFFSET_MS,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::charge_orders::{ChargeOrder, Paid};
use crate::joined_trips::Leg;
use crate::settings::double_option;
use crate::swap_readings::{swap_arrival_offset, Charge, DayUse, SwapReading, ARRIVAL_MS, NEAR_MS};
use crate::trip_energy::UNREAD;
use crate::trip_routes::{route_ends, RouteEnds};
use crate::{Result, Store};

const DOCUMENT: &str = "charge_costs";
/// While the car rests, its own estimate of the battery moves by a percent or two.
pub(crate) const MIN_GAIN: f64 = 3.0;
/// No charger is faster; a gain like that is a swap that NIO has no order of.
pub(crate) const MAX_KW: f64 = 500.0;
/// In a shorter stay the battery loses less than its estimate moves by itself.
const MIN_STAY_MS: i64 = 6 * 60 * 60 * 1000;
/// The position takes a while to settle after the car wakes up.
const MOVED_METERS: f64 = 1000.0;
/// NIO does not always name the same spot alike.
const SAME_SPOT_METERS: f64 = 200.0;
/// An order can be a little earlier than the end of the trip to the charger.
const ORDER_EARLY_MS: i64 = 10 * 60_000;

/// What the owner entered for one of the `earlier_charges`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct EnteredCost {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
}

/// The longer stays that began in a month, and what the battery lost in them.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StandingMonth {
    pub month: String,
    pub stays: i64,
    pub hours: f64,
    /// In percentage points. The energy left is no use here: it recovers a little after a drive.
    pub lost_soc: f64,
}

pub(crate) struct Trip {
    pub id: String,
    pub start_at: i64,
    pub end_at: i64,
    pub km: f64,
    /// What NIO says it took; `None` when the trip could not be opened.
    pub kwh: Option<f64>,
    /// How often the car sped up, slowed down and turned hard, when NIO says so.
    pub habits: Option<[i64; 3]>,
    unread: bool,
    /// Both unknown until the trip has been opened.
    pub start: Option<Charge>,
    pub end: Option<Charge>,
    pub odometer: Option<f64>,
    /// Only when it was asked for.
    route: Option<RouteEnds>,
    /// Oldest first, only of a trip the owner joined in NIO's app.
    pub legs: Vec<Leg>,
}

pub(crate) struct Trips {
    /// Oldest first, including trips whose readings are missing.
    pub trips: Vec<Trip>,
    /// Whether a charge or a swap is known to have followed each trip.
    pub explained: Vec<bool>,
    /// What the two trips around each swap say about the batteries, by order time.
    pub swaps: BTreeMap<i64, SwapReading>,
}

/// What is needed of every `TripReading` at once.
#[derive(Default, Deserialize)]
#[serde(default)]
struct TripUse {
    kwh: Option<f64>,
    odometer: Option<f64>,
    accelerations: Option<i64>,
    brakings: Option<i64>,
    turns: Option<i64>,
    /// `None` when it is missing, see `UNREAD`.
    #[serde(deserialize_with = "double_option")]
    start: Option<Option<Charge>>,
    end: Option<Charge>,
    legs: Vec<Leg>,
}

/// An older trip without an odometer can still rule out an inferred charge. Prefer a measured
/// gain in kWh over a rise in SOC, which can also happen when the pack size changes.
fn swap_after(trips: &[Trip], at: i64) -> Option<(usize, Option<SwapReading>)> {
    let arrived = at + ARRIVAL_MS;
    let first = trips.partition_point(|trip| trip.end_at < arrived - NEAR_MS);
    let last = trips.partition_point(|trip| trip.end_at <= arrived + NEAR_MS);
    let candidates = (first..last).filter_map(|index| {
        let (before, after) = (&trips[index], trips.get(index + 1)?);
        let off = swap_arrival_offset(at, before.end_at, after.start_at)?;
        let reading = SwapReading {
            before: before.end?,
            after: after.start?,
            odometer_km: after.odometer.unwrap_or_default(),
            arrival: DayUse {
                km: before.km,
                kwh: before.kwh.unwrap_or_default(),
            },
        };
        let rose = reading.after.soc - reading.before.soc >= MIN_GAIN;
        let reading = reading.plausible().then_some(reading);
        (rose || reading.is_some()).then_some((index, reading, off))
    });
    candidates
        .min_by_key(|(_, reading, off)| (reading.is_none(), *off))
        .map(|(index, reading, _)| (index, reading))
}

/// Where the car stood from one trip to the next.
pub(crate) struct EarlierStay {
    pub id: String,
    pub from: i64,
    pub to: i64,
    pub lat: f64,
    pub lng: f64,
    pub address: Option<String>,
    /// What the battery held when it began and ended, in percent.
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    /// In percentage points; `None` around a charge or a swap, and in a short stay.
    pub lost_soc: Option<f64>,
}

/// From a time and a battery level to another.
pub(crate) type Level = ((i64, f64), (i64, f64));

/// What the battery lost between two trips, see `EarlierStay`.
fn lost_between(before: &Trip, after: &Trip, explained: bool) -> Option<f64> {
    let (from, to) = (before.end?.soc, after.start?.soc);
    let long = after.start_at - before.end_at >= MIN_STAY_MS;
    (long && !explained && to - from < MIN_GAIN).then_some(from - to)
}

/// Where the car stood between two trips; `None` when it was driven in between, and NIO has no trip
/// of that.
fn stood_at(before: Option<&RouteEnds>, after: Option<&RouteEnds>) -> Option<(f64, f64)> {
    let (lat, lng) = before?.end;
    let next = after.map(|route| route.start);
    let moved = next.is_some_and(|(to, east)| haversine_meters(lat, lng, to, east) > MOVED_METERS);
    (!moved).then_some((lat, lng))
}

impl Store {
    /// The day of the first sample, or of an older trip when all since then have been opened.
    pub(crate) fn charges_since(&self, profile: &str, vehicle_id: &str) -> Result<Option<String>> {
        let first: Option<i64> = self.conn.query_row(
            &format!(
                "WITH recorded AS (SELECT MIN(sampled_at) AS at FROM positions
                                   WHERE profile = ?1 AND vehicle_id = ?2),
                      trips AS (SELECT start_at, {UNREAD} AS unread FROM trip_energy, recorded
                                WHERE profile = ?1 AND vehicle_id = ?2
                                  AND (at IS NULL OR start_at < at))
                 SELECT COALESCE(
                   (SELECT MIN(start_at) FROM trips WHERE start_at >
                      (SELECT COALESCE(MAX(start_at), 0) FROM trips WHERE unread)),
                   (SELECT at FROM recorded))"
            ),
            params![profile, vehicle_id],
            |row| row.get(0),
        )?;
        Ok(first.map(|at| local_day_key(at, SHANGHAI_OFFSET_MS)))
    }

    /// The routes are most of what is read, so `routes` says whether they are needed.
    pub(crate) fn trips_and_refills(
        &self,
        profile: &str,
        vehicle_id: &str,
        routes: bool,
    ) -> Result<Trips> {
        let scope = params![profile, vehicle_id];
        let mut stmt = self.conn.prepare(&format!(
            "SELECT trip_id, start_at, end_at, distance_km, reading, read_at IS NULL, {}
             FROM trip_energy WHERE profile = ?1 AND vehicle_id = ?2 ORDER BY start_at",
            if routes { "route" } else { "NULL" }
        ))?;
        let trips = stmt
            .query_map(scope, |row| {
                let reading = row.get_ref(4)?.as_str_or_null()?;
                let found: TripUse = reading
                    .and_then(|text| serde_json::from_str(text).ok())
                    .unwrap_or_default();
                let often = |times: Option<i64>| times.unwrap_or(0);
                Ok(Trip {
                    id: row.get(0)?,
                    start_at: row.get(1)?,
                    end_at: row.get(2)?,
                    km: row.get(3)?,
                    kwh: found.kwh,
                    habits: found
                        .accelerations
                        .map(|times| [times, often(found.brakings), often(found.turns)]),
                    unread: row.get(5)? || (reading.is_some() && found.start.is_none()),
                    start: found.start.flatten(),
                    end: found.end,
                    odometer: found.odometer,
                    route: route_ends(row.get_ref(6)?)?,
                    legs: found.legs,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt = self.conn.prepare(
            "SELECT kind = 'swap', start_at, COALESCE(end_at, start_at) FROM energy_sessions
             WHERE profile = ?1 AND vehicle_id = ?2",
        )?;
        let known = stmt
            .query_map(scope, |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<Vec<(bool, i64, i64)>>>()?;

        let mut explained = vec![false; trips.len()];
        let mut swaps = BTreeMap::new();
        for (swap, from, to) in known {
            if swap {
                if let Some((index, reading)) = swap_after(&trips, from) {
                    if let Some(reading) = reading {
                        swaps.insert(from, reading);
                    }
                    explained[index] = true;
                    continue;
                }
            }
            // The trips that began before it was over; the last one of them can still have been running.
            let after = trips.partition_point(|trip| trip.start_at <= to);
            for index in (0..after).rev() {
                let left = trips.get(index + 1).map_or(i64::MAX, |next| next.start_at);
                if left < from {
                    break;
                }
                explained[index] |= to >= trips[index].end_at;
            }
            if swap {
                let off = |trip: &Trip| (trip.end_at - from - ARRIVAL_MS).abs();
                let around = after.saturating_sub(2)..(after + 1).min(trips.len());
                let nearest = around.min_by_key(|index| off(&trips[*index]));
                if let Some(index) = nearest.filter(|index| off(&trips[*index]) <= NEAR_MS) {
                    explained[index] = true;
                }
            }
        }

        Ok(Trips {
            trips,
            explained,
            swaps,
        })
    }

    /// Everything the car used on each day, also while parked. What it lost while it stood around a
    /// charge or a swap does not show. NIO's monthly report has these numbers as well, but on some
    /// days it is far more than the battery lost, mostly around a charge; so it only counts for the
    /// months whose trips have not all been read.
    pub(crate) fn days_used_on(
        &self,
        profile: &str,
        vehicle_id: &str,
        Trips {
            trips, explained, ..
        }: &Trips,
    ) -> Result<BTreeMap<String, DayUse>> {
        let day = |at: i64| local_day_key(at, SHANGHAI_OFFSET_MS);
        let mut used: BTreeMap<String, DayUse> = BTreeMap::new();
        for trip in trips {
            // The battery was charged or swapped on the way, so its levels say nothing.
            for leg in &trip.legs {
                if let Some(kwh) = leg.kwh {
                    let entry = used.entry(day(leg.start_at)).or_default();
                    (entry.km, entry.kwh) = (entry.km + leg.km, entry.kwh + kwh);
                }
            }
            if !trip.legs.is_empty() {
                continue;
            }
            let levels = trip.start.zip(trip.end).map(|(from, to)| from.kwh - to.kwh);
            if let Some(kwh) = levels.or(trip.kwh.filter(|kwh| *kwh > 0.0)) {
                let entry = used.entry(day(trip.start_at)).or_default();
                (entry.km, entry.kwh) = (entry.km + trip.km, entry.kwh + kwh);
            }
        }
        for (pair, explained) in trips.windows(2).zip(explained) {
            let (Some(from), Some(to)) = (pair[0].end, pair[1].start) else {
                continue;
            };
            if !explained && to.soc - from.soc < MIN_GAIN {
                used.entry(day(pair[0].end_at)).or_default().kwh += from.kwh - to.kwh;
            }
        }
        let month = |day: &str| day[..7].to_string();
        let unread = trips.iter().filter(|trip| trip.unread);
        let unread: BTreeSet<String> = unread.map(|trip| month(&day(trip.start_at))).collect();
        used.retain(|day, _| !unread.contains(&month(day)));
        let read: BTreeSet<String> = used.keys().map(|day| month(day)).collect();
        let report = self.swap_readings(profile, vehicle_id)?.months;
        let report = report.into_values().flat_map(|month| month.days);
        used.extend(report.filter(|(day, _)| !read.contains(&month(day))));
        Ok(used)
    }

    /// Oldest first. Stays with a charge or a swap do not count.
    pub(crate) fn standing_loss(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Vec<StandingMonth>> {
        let Trips {
            trips, explained, ..
        } = self.trips_and_refills(profile, vehicle_id, false)?;
        let mut months: BTreeMap<String, StandingMonth> = BTreeMap::new();
        for (pair, explained) in trips.windows(2).zip(explained) {
            let Some(lost) = lost_between(&pair[0], &pair[1], explained) else {
                continue;
            };
            let stood = pair[1].start_at - pair[0].end_at;
            let day = local_day_key(pair[0].end_at, SHANGHAI_OFFSET_MS);
            let entry = months.entry(day[..7].to_string()).or_default();
            entry.stays += 1;
            entry.hours += stood as f64 / 3_600_000.0;
            entry.lost_soc += lost;
        }
        Ok(months
            .into_iter()
            .map(|(month, sum)| StandingMonth {
                month,
                stays: sum.stays,
                hours: round2(sum.hours),
                lost_soc: round2(sum.lost_soc),
            })
            .collect())
    }

    /// Oldest first, up to the first one that was not over at `until`.
    pub(crate) fn earlier_stays(
        &self,
        profile: &str,
        vehicle_id: &str,
        until: i64,
    ) -> Result<Vec<EarlierStay>> {
        let Trips {
            trips, explained, ..
        } = self.trips_and_refills(profile, vehicle_id, true)?;
        let mut stays = Vec::new();
        for (index, before) in trips.iter().enumerate() {
            // The stops of a joined trip. NIO does not say what the battery held.
            for (stop, pair) in before.legs.windows(2).enumerate() {
                let (from, to) = (pair[0].end_at, pair[1].start_at);
                let ((lat, lng), next) = (pair[0].end, pair[1].start);
                let moved = haversine_meters(lat, lng, next.0, next.1) > MOVED_METERS;
                if to <= until && !moved {
                    stays.push(EarlierStay {
                        id: format!("nio-{}:{stop}", before.id),
                        from,
                        to,
                        lat,
                        lng,
                        address: pair[0].to.clone(),
                        start_soc: None,
                        end_soc: None,
                        lost_soc: None,
                    });
                }
            }
            let Some(after) = trips.get(index + 1).filter(|next| next.start_at <= until) else {
                break;
            };
            let explained = explained[index];
            let stood = stood_at(before.route.as_ref(), after.route.as_ref());
            let Some((lat, lng)) = stood else {
                continue;
            };
            stays.push(EarlierStay {
                id: format!("nio-{}", before.id),
                from: before.end_at,
                to: after.start_at.max(before.end_at),
                lat,
                lng,
                address: before.route.as_ref().and_then(|route| route.to.clone()),
                start_soc: before.end.map(|charge| charge.soc),
                end_soc: after.start.map(|charge| charge.soc),
                lost_soc: lost_between(before, after, explained),
            });
        }
        Ok(stays)
    }

    /// The battery level on the trips and between them, each as a straight line from one time and
    /// percentage to the next, oldest first. When it was charged in between, only the ends are known.
    pub(crate) fn earlier_levels(&self, profile: &str, vehicle_id: &str) -> Result<Vec<Level>> {
        let Trips {
            trips, explained, ..
        } = self.trips_and_refills(profile, vehicle_id, false)?;
        let mut levels = Vec::new();
        for (index, trip) in trips.iter().enumerate() {
            let level = trip.start.zip(trip.end);
            if let Some((from, to)) = level.filter(|_| trip.legs.is_empty()) {
                levels.push(((trip.start_at, from.soc), (trip.end_at, to.soc)));
            }
            let next = trips.get(index + 1).filter(|_| !explained[index]);
            let soc = trip.end.zip(next.and_then(|next| next.start));
            if let Some((next, (from, to))) = next.zip(soc) {
                if (to.soc - from.soc).abs() < MIN_GAIN && next.start_at > trip.end_at {
                    levels.push(((trip.end_at, from.soc), (next.start_at, to.soc)));
                }
            }
        }
        Ok(levels)
    }

    fn entered_costs(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<HashMap<String, EnteredCost>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// What one of the `earlier_charges` cost; `None` brings back the price of the geofence. Without
    /// `notes` they stay. `None` when there is no such charge.
    pub(crate) fn enter_charge_cost(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
        cost: Option<f64>,
        notes: Option<Option<String>>,
        now: i64,
    ) -> Result<Option<EnergySessionRecord>> {
        let find = || -> Result<Option<EnergySessionRecord>> {
            let mut charges = self.earlier_charges(profile, vehicle_id)?.into_iter();
            Ok(charges.find(|charge| charge.id == id))
        };
        let Some(charge) = find()? else {
            return Ok(None);
        };
        let mut saved = self.entered_costs(profile, vehicle_id)?;
        let entry = EnteredCost {
            cost,
            notes: notes.unwrap_or(charge.notes),
        };
        if entry == EnteredCost::default() {
            saved.remove(id);
        } else {
            saved.insert(id.to_string(), entry);
        }
        let saved = (!saved.is_empty()).then(|| serde_json::to_value(saved).unwrap_or_default());
        self.write_document(profile, vehicle_id, DOCUMENT, saved.as_ref(), now)?;
        find()
    }

    /// Oldest first.
    pub fn earlier_charges(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Vec<EnergySessionRecord>> {
        let trips = self.trips_and_refills(profile, vehicle_id, false)?;
        self.charges_between(profile, vehicle_id, &trips)
    }

    pub(crate) fn charges_between(
        &self,
        profile: &str,
        vehicle_id: &str,
        Trips {
            trips, explained, ..
        }: &Trips,
    ) -> Result<Vec<EnergySessionRecord>> {
        let fences = self.list_geofences(profile, vehicle_id)?;
        let mut entered = self.entered_costs(profile, vehicle_id)?;
        let mut orders = self.unbooked_charge_orders(profile, vehicle_id)?;
        let mut spots: Vec<(f64, f64, String)> = Vec::new();
        let mut charges = Vec::new();
        for (pair, explained) in trips.windows(2).zip(explained) {
            let (before, after) = (&pair[0], &pair[1]);
            let (Some(from), Some(to)) = (before.end, after.start) else {
                continue;
            };
            let kwh = round2(to.kwh - from.kwh);
            let hours = (after.start_at - before.end_at) as f64 / 3_600_000.0;
            let plausible = to.soc - from.soc >= MIN_GAIN && kwh > 0.0 && kwh <= MAX_KW * hours;
            if !plausible || *explained {
                continue;
            }
            let arrived = self.trip_ends(profile, vehicle_id, &before.id)?;
            let left = self.trip_ends(profile, vehicle_id, &after.id)?;
            let (lat, lng) = stood_at(arrived.as_ref(), left.as_ref()).unzip();
            let fence = match_geofence(&fences, lat, lng);
            let address = lat.zip(lng).and_then(|(lat, lng)| {
                let known = spots.iter().find(|(north, east, _)| {
                    haversine_meters(lat, lng, *north, *east) <= SAME_SPOT_METERS
                });
                if let Some((_, _, address)) = known {
                    return Some(address.clone());
                }
                let address = arrived.as_ref()?.to.clone()?;
                spots.push((lat, lng, address.clone()));
                Some(address)
            });
            // Nobody knows for how long it was plugged in. The price is that of the average hour.
            let priced = fence.filter(|fence| fence.cost_per_minute == 0.0);
            let geofence_cost = priced.and_then(|fence| {
                let until = after.start_at.min(before.end_at + DAY_MS);
                session_geofence_cost(fence, Some(kwh), None, before.end_at, Some(until), &[])
            });
            let id = format!("nio-{}", before.id);
            let EnteredCost {
                cost: manual_cost,
                notes,
            } = entered.remove(&id).unwrap_or_default();
            let stay = before.end_at - ORDER_EARLY_MS..=after.start_at;
            let (own, others) = orders
                .into_iter()
                .partition::<Vec<_>, _>(|order| stay.contains(&order.at));
            orders = others;
            // The order knows when it was; otherwise it was some time during the stay.
            let ordered_at = own.first().map(|order| order.at.max(before.end_at));
            let mut paid = Paid::default();
            own.into_iter().for_each(|order| paid.add(order));
            let (source, energy_source) = match ordered_at {
                Some(_) => (SessionSource::ChargeOrder, EnergySource::Trips),
                None => (SessionSource::Trips, EnergySource::SocDelta),
            };
            let (cost, cost_source) = effective_cost(manual_cost, paid.cost, geofence_cost);
            charges.push(EnergySessionRecord {
                id,
                profile: profile.to_string(),
                vehicle_id: vehicle_id.to_string(),
                kind: EnergyKind::Charge,
                source,
                start_at: ordered_at.unwrap_or(before.end_at),
                end_at: ordered_at.is_none().then_some(after.start_at),
                duration_min: None,
                start_soc: Some(from.soc),
                end_soc: Some(to.soc),
                start_range_km: None,
                end_range_km: None,
                start_mileage: None,
                end_mileage: None,
                energy_kwh: Some(kwh),
                energy_source,
                max_power_w: None,
                station_name: paid.place,
                address,
                lat,
                lng,
                geofence_id: fence.map(|fence| fence.id.clone()),
                geofence_name: fence.map(|fence| fence.name.clone()),
                order_no: paid.numbers,
                order_cost: paid.cost,
                geofence_cost,
                manual_cost,
                cost,
                cost_source,
                currency: "CNY".to_string(),
                notes,
                confidence: Confidence::Medium,
                created_at: before.end_at,
                updated_at: before.end_at,
            });
        }
        let unseen = orders.into_iter().map(|order| {
            let id = format!("nio-order-{}", order.number);
            let EnteredCost { cost, notes } = entered.remove(&id).unwrap_or_default();
            only_ordered((profile, vehicle_id, id), order, cost, notes)
        });
        charges.extend(unseen);
        charges.sort_by_key(|charge| charge.start_at);
        Ok(charges)
    }
}

/// A charge that the car shows no sign of. Somebody may have charged another car with this account,
/// or the trips around it are missing. All that is known is when, where and how much was paid.
fn only_ordered(
    (profile, vehicle_id, id): (&str, &str, String),
    order: ChargeOrder,
    manual_cost: Option<f64>,
    notes: Option<String>,
) -> EnergySessionRecord {
    let (cost, cost_source) = effective_cost(manual_cost, order.cost, None);
    EnergySessionRecord {
        id,
        profile: profile.to_string(),
        vehicle_id: vehicle_id.to_string(),
        kind: EnergyKind::Charge,
        source: SessionSource::ChargeOrder,
        start_at: order.at,
        end_at: None,
        duration_min: None,
        start_soc: None,
        end_soc: None,
        start_range_km: None,
        end_range_km: None,
        start_mileage: None,
        end_mileage: None,
        energy_kwh: None,
        energy_source: EnergySource::None,
        max_power_w: None,
        station_name: order.place,
        address: None,
        lat: None,
        lng: None,
        geofence_id: None,
        geofence_name: None,
        order_no: Some(order.number),
        order_cost: order.cost,
        geofence_cost: None,
        manual_cost,
        cost,
        cost_source,
        currency: "CNY".to_string(),
        notes,
        confidence: Confidence::Medium,
        created_at: order.at,
        updated_at: order.at,
    }
}
