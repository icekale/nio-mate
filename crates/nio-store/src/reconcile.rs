//! The numbers on the pages next to those of NIO's own monthly report and orders, and why they
//! differ. Nothing is corrected by it: NIO's report leaves out a charge now and then.

use std::collections::{BTreeMap, BTreeSet};

use nio_core::{local_day_key, round2, EnergySessionRecord, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::Serialize;

use crate::earlier_charges::{Trips, MAX_KW};
use crate::energy::{epoch_ms, is_eligible_swap_order, order_vehicle};
use crate::orders::order_no_text;
use crate::statistics::MonthStatistics;
use crate::{Result, Store};

/// NIO gives whole kilometres for each day. With a drive on every day that alone is more than 3 km
/// in one month out of 16, and hardly ever more than 5.
const KM: Near = Near {
    least: 5.0,
    share: 0.005,
};
/// What was charged is worked out from the battery before and after. The car goes on using energy
/// while it is plugged in, and its own estimate moves by a percent or two.
const KWH: Near = Near {
    least: 10.0,
    share: 0.15,
};
const EXACT: Near = Near {
    least: 0.0,
    share: 0.0,
};
/// Between two trips the odometer moves by less than this on its own.
const GAP_KM: f64 = 2.0;

#[derive(Clone, Copy)]
struct Near {
    least: f64,
    share: f64,
}

impl Near {
    fn to(&self, nio: f64) -> f64 {
        self.least.max(nio * self.share)
    }
}

/// The number on the pages and NIO's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Pair {
    pub here: f64,
    pub nio: f64,
}

impl Pair {
    fn off(&self) -> f64 {
        self.here - self.nio
    }
}

/// One month that is over. What cannot be compared is `None`: NIO does not say, or the number here
/// is NIO's.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthCheck {
    pub month: String,
    pub km: Option<Pair>,
    pub swaps: Option<Pair>,
    /// In kWh.
    pub charge: Option<Pair>,
    /// The kWh NIO counted where nothing is known here.
    pub charged: Option<f64>,
    /// How often NIO counted a charge.
    #[serde(skip)]
    pub charges: Option<i64>,
    pub differences: Vec<Difference>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Difference {
    /// `km`, `swaps` or `charge`, like the fields of the month.
    pub of: &'static str,
    /// Empty when nothing here explains it.
    pub why: Vec<Why>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Why {
    /// On a trip or a charge over the end of the month, each side counts it for another one.
    Across,
    /// The odometer went on between two trips, and NIO has no trip of that.
    Gap { from: i64, to: i64, km: f64 },
    /// The battery got fuller as fast as only a swap does, and no order says so.
    Unordered { at: i64, kwh: f64 },
    /// Swaps here that have no order.
    Alone { count: i64 },
    /// The battery shows more charges than NIO counts.
    Uncounted { here: i64, nio: i64 },
    /// The car stood for so many days around a charge. What it used meanwhile was charged as well.
    Parked { days: i64 },
    /// Charges are only known from this day on.
    Since { day: String },
}

/// The paid orders of the car for swaps and charging, all of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderCheck {
    pub orders: i64,
    /// What they cost in money.
    pub paid: f64,
    /// When those were made that no swap here belongs to.
    pub missing: Vec<i64>,
    /// Swaps whose cost the owner entered, and by how much that is more than the orders say.
    pub changed: i64,
    pub changed_by: f64,
    /// Orders for which NIO has not said what was paid: they count with the full price.
    pub unsettled: i64,
    /// Every charging order counts, whether the car shows the charge or not.
    pub charges: i64,
    pub charges_paid: f64,
}

/// A charge, or the stay in which it happened when this app did not see it.
pub(crate) struct Charged {
    from: i64,
    to: i64,
}

impl From<&EnergySessionRecord> for Charged {
    fn from(row: &EnergySessionRecord) -> Self {
        Self {
            from: row.start_at,
            to: row.end_at.unwrap_or(row.start_at),
        }
    }
}

fn month_of(at: i64) -> String {
    local_day_key(at, SHANGHAI_OFFSET_MS)[..7].to_string()
}

/// Why NIO counted another number of kWh, when it is not the end of the month. `since` is the day
/// from which charges are known.
fn why_charged(month: &str, pair: Pair, nio: i64, charged: &[Charged], since: &str) -> Option<Why> {
    let own = || charged.iter().filter(|row| month_of(row.from) == month);
    if pair.off() > 0.0 {
        let here = own().count() as i64;
        return (here > nio).then_some(Why::Uncounted { here, nio });
    }
    if since.starts_with(month) && !since.ends_with("-01") {
        let day = since.to_string();
        return Some(Why::Since { day });
    }
    let longest = own().map(|row| row.to - row.from).max();
    let days = longest.unwrap_or(0) / DAY_MS;
    (days > 0).then_some(Why::Parked { days })
}

impl Store {
    pub(crate) fn recorded_charges(&self, profile: &str, vehicle_id: &str) -> Result<Vec<Charged>> {
        let mut stmt = self.conn.prepare(
            "SELECT start_at, COALESCE(end_at, start_at) FROM energy_sessions
             WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'charge'",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            Ok(Charged {
                from: row.get(0)?,
                to: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Where the odometer went on between two of NIO's trips, and this app did not see it either.
    fn odometer_gaps(&self, profile: &str, vehicle_id: &str, history: &Trips) -> Result<Vec<Why>> {
        let mut stmt = self.conn.prepare(
            "SELECT start_at FROM drives WHERE profile = ?1 AND vehicle_id = ?2 ORDER BY start_at",
        )?;
        let own = stmt
            .query_map(params![profile, vehicle_id], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        let mut gaps = Vec::new();
        // What the odometer showed last, and how far the trips went since then.
        let mut last: Option<(f64, f64, i64)> = None;
        for trip in &history.trips {
            if let (Some(odometer), Some((before, since, from))) = (trip.odometer, last) {
                let (km, to) = (odometer - before - since, trip.start_at);
                let seen = own.partition_point(|at| *at < from);
                if km >= GAP_KM && own.get(seen).is_none_or(|at| *at >= to) {
                    let km = round2(km);
                    gaps.push(Why::Gap { from, to, km });
                }
            }
            last = match (trip.odometer, last) {
                (Some(odometer), _) => Some((odometer, trip.km, trip.end_at)),
                (None, Some((before, since, _))) => Some((before, since + trip.km, trip.end_at)),
                (None, None) => None,
            };
        }
        Ok(gaps)
    }

    /// Oldest first; none before everything has been read for the first time. `known` are all
    /// charges, and the day from which they are complete.
    pub(crate) fn month_checks(
        &self,
        profile: &str,
        vehicle_id: &str,
        months: &[MonthStatistics],
        known: (&[Charged], Option<&str>),
        history: &Trips,
        now: i64,
    ) -> Result<Vec<MonthCheck>> {
        if !self.all_imported(profile, vehicle_id)? {
            return Ok(Vec::new());
        }
        let (charged, since) = known;
        let rows: BTreeMap<_, _> = months.iter().map(|row| (row.month.as_str(), row)).collect();
        let nothing = MonthStatistics::default();
        let now = month_of(now);
        let mut checks = Vec::new();
        for (month, report) in self.swap_readings(profile, vehicle_id)?.months {
            let counted = report.counted.unwrap_or_default();
            if month >= now || report.days.is_empty() {
                continue;
            }
            let row = rows.get(month.as_str()).copied().unwrap_or(&nothing);
            let nio = report.days.values().map(|day| day.km).sum::<f64>();
            let pair = |here: f64, nio: f64| Pair {
                here: round2(here),
                nio: round2(nio),
            };
            // In the oldest months the distance here is the one of the report.
            let own = row.drive_distance_km - row.drive_unlisted_km > 0.0;
            let charges_known = since.is_some_and(|since| since[..7] <= *month);
            checks.push(MonthCheck {
                km: (own || nio == 0.0).then(|| pair(row.drive_distance_km, nio)),
                swaps: counted
                    .swaps
                    .map(|nio| pair(row.swap_count as f64, nio as f64)),
                charge: counted
                    .charge_kwh
                    .filter(|_| charges_known)
                    .map(|nio| pair(row.charge_energy_kwh, nio)),
                charged: counted.charge_kwh.filter(|_| !charges_known).map(round2),
                charges: counted.charges,
                differences: Vec::new(),
                month,
            });
        }

        let gaps = self.odometer_gaps(profile, vehicle_id, history)?;
        let unordered = history.unordered_swaps();
        let alone = self.swaps_without_order(profile, vehicle_id)?;
        let within = |month: &str, at: i64| month_of(at) == month;
        for index in 0..checks.len() {
            let MonthCheck { month, km, .. } = &checks[index];
            let (swaps, charge) = (checks[index].swaps, checks[index].charge);
            // As much as is too much here is missing in the month next to it.
            let across = |near: Near, pick: fn(&MonthCheck) -> Option<Pair>, charge: bool| {
                let beside = [index.checked_sub(1), Some(index + 1)];
                beside.into_iter().flatten().any(|other| {
                    let beside = checks.get(other).and_then(pick);
                    let Some((own, next)) = pick(&checks[index]).zip(beside) else {
                        return false;
                    };
                    let near = near.to(own.nio).max(near.to(next.nio));
                    let evens_out =
                        own.off() * next.off() < 0.0 && (own.off() + next.off()).abs() <= near;
                    let ends = (
                        &checks[index.min(other)].month,
                        &checks[index.max(other)].month,
                    );
                    let over_the_end = |row: &Charged| {
                        month_of(row.from) == *ends.0 && month_of(row.to) == *ends.1
                    };
                    evens_out && (!charge || charged.iter().any(over_the_end))
                })
            };
            let mut differences = Vec::new();
            if let Some(pair) = km.filter(|pair| pair.off().abs() > KM.to(pair.nio)) {
                let why = if across(KM, |check| check.km, false) {
                    vec![Why::Across]
                } else if pair.off() < 0.0 {
                    let gaps = gaps.iter();
                    let here =
                        |gap: &&Why| matches!(gap, Why::Gap { from, .. } if within(month, *from));
                    gaps.filter(here).cloned().collect()
                } else {
                    Vec::new()
                };
                differences.push(Difference { of: "km", why });
            }
            if let Some(pair) = swaps.filter(|pair| pair.off() != 0.0) {
                let why = if across(EXACT, |check| check.swaps, false) {
                    vec![Why::Across]
                } else if pair.off() < 0.0 {
                    let found = unordered.iter().filter(|(at, _)| within(month, *at));
                    found
                        .map(|(at, kwh)| Why::Unordered { at: *at, kwh: *kwh })
                        .collect()
                } else {
                    let count = alone.iter().filter(|at| within(month, **at)).count() as i64;
                    let alone = (count > 0).then_some(Why::Alone { count });
                    alone.into_iter().collect()
                };
                differences.push(Difference { of: "swaps", why });
            }
            if let Some(pair) = charge.filter(|pair| pair.off().abs() > KWH.to(pair.nio)) {
                let why = if across(KWH, |check| check.charge, true) {
                    vec![Why::Across]
                } else {
                    let times = checks[index].charges.unwrap_or(i64::MAX);
                    let why = why_charged(month, pair, times, charged, since.unwrap_or_default());
                    why.into_iter().collect()
                };
                differences.push(Difference { of: "charge", why });
            }
            checks[index].differences = differences;
        }
        Ok(checks)
    }

    fn swaps_without_order(&self, profile: &str, vehicle_id: &str) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT start_at FROM energy_sessions
             WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'swap' AND order_no IS NULL",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `None` without any paid order of this car.
    pub(crate) fn order_check(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<Option<OrderCheck>> {
        let payments = self.known_payments(profile)?;
        let booked: BTreeMap<String, (Option<f64>, Option<f64>)> = {
            let mut stmt = self.conn.prepare(
                "SELECT order_no, order_cost, manual_cost FROM energy_sessions
                 WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'swap'
                   AND order_no IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![profile, vehicle_id], |row| {
                Ok((row.get(0)?, (row.get(1)?, row.get(2)?)))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut check = OrderCheck::default();
        let mut seen = BTreeSet::new();
        for order in self.orders_for_car(profile, vehicle_id)? {
            // An order that names no car counts for the one it was booked on.
            let number = order_no_text(&order["orderNo"]).unwrap_or_default();
            let number = number.trim();
            let named = order_vehicle(&order, "").filter(|id| !id.is_empty());
            let own = named.map_or(booked.contains_key(number), |id| id == vehicle_id);
            if !own || !is_eligible_swap_order(&order) || !seen.insert(number.to_string()) {
                continue;
            }
            check.orders += 1;
            match booked.get(number) {
                Some((cost, entered)) => {
                    let cost = cost.unwrap_or(0.0);
                    check.paid += cost;
                    if let Some(entered) = entered.filter(|entered| *entered != cost) {
                        check.changed += 1;
                        check.changed_by += entered - cost;
                    }
                }
                None => check.missing.extend(epoch_ms(order.get("createTime"))),
            }
            check.unsettled += i64::from(crate::swap_payments::at_full_price(&order, &payments));
        }
        for order in self.charge_orders(profile, vehicle_id)? {
            check.charges += 1;
            check.charges_paid += order.cost.unwrap_or(0.0);
        }
        check.paid = round2(check.paid);
        check.changed_by = round2(check.changed_by);
        check.charges_paid = round2(check.charges_paid);
        Ok((check.orders + check.charges > 0).then_some(check))
    }
}

impl Trips {
    /// When the battery got fuller faster than any charger can, and no order explains it, with the
    /// kWh it gained.
    fn unordered_swaps(&self) -> Vec<(i64, f64)> {
        let pairs = self.trips.windows(2).zip(&self.explained);
        let swaps = pairs.filter_map(|(pair, explained)| {
            let (before, after) = (&pair[0], &pair[1]);
            let gained = after.start?.kwh - before.end?.kwh;
            let hours = (after.start_at - before.end_at) as f64 / 3_600_000.0;
            let fast = gained >= 3.0 && gained > MAX_KW * hours;
            (fast && !explained).then(|| (before.end_at, round2(gained)))
        });
        swaps.collect()
    }
}
