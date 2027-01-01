//! Long-term statistics for one vehicle, grouped by Shanghai calendar month.

use nio_core::energy::round2;
use nio_core::{local_day_key, SessionSource, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::assisted_driving::AssistedDriving;
use crate::fixed_costs::FixedCosts;
use crate::fuel_prices::FuelPrice;
use crate::maintenance::MaintenanceRecord;
use crate::reconcile::{Charged, MonthCheck, OrderCheck};
use crate::trip_energy::trip_minutes;
use crate::{Result, Store};

/// NIO gives the distance of a day in whole kilometres.
const ROUNDED_KM: f64 = 1.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthStatistics {
    pub month: String,
    pub charge_count: i64,
    /// The part of `charge_count` that was worked out from NIO's trips.
    pub charge_estimated_count: i64,
    pub charge_energy_kwh: f64,
    pub charge_cost: f64,
    pub swap_count: i64,
    pub swap_cost: f64,
    /// What benefits, coupons and subsidies covered of the price of the swaps.
    pub swap_saved: f64,
    pub parking_cost: f64,
    /// Also the trips NIO recorded before this app did.
    pub drive_count: i64,
    pub drive_distance_km: f64,
    /// The part of the distance without single trips: of the oldest months only each day is known.
    pub drive_unlisted_km: f64,
    pub drive_minutes: i64,
    pub drive_energy_kwh: f64,
    /// The part of the distance that `drive_energy_kwh` is about.
    pub drive_measured_km: f64,
    pub longest_drive_km: f64,
    /// Everything the car used, also while parked, and how far it went: from the battery before and
    /// after each trip, or as NIO counts them where the single trips have not been read.
    pub used_kwh: f64,
    pub used_km: f64,
    /// How the car was driven, as NIO counts it, and the distance of the trips that say so.
    pub accelerations: i64,
    pub brakings: i64,
    pub turns: i64,
    pub habit_km: f64,
    /// Lowest and highest odometer reading sampled in the month.
    pub odometer_start_km: Option<f64>,
    pub odometer_end_km: Option<f64>,
}

/// One charge or battery swap. `cost` is empty when no price is known, which is not the same as 0.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergyBill {
    pub day: String,
    pub kind: String,
    pub place: Option<String>,
    pub cost: Option<f64>,
    /// Worked out from NIO's trips, with the price of the geofence.
    pub estimated: bool,
}

/// Only days with a drive, a charge or a swap are listed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayStatistics {
    pub day: String,
    pub charge_count: i64,
    /// The part of `charge_count` that was worked out from NIO's trips.
    pub charge_estimated_count: i64,
    pub charge_energy_kwh: f64,
    pub swap_count: i64,
    /// As in `MonthStatistics`.
    pub swap_saved: f64,
    pub energy_cost: f64,
    pub drive_count: i64,
    pub drive_distance_km: f64,
    /// The part of the distance without single trips: of the oldest months only each day is known.
    pub drive_unlisted_km: f64,
    pub drive_minutes: i64,
    pub drive_energy_kwh: f64,
    /// The part of the distance that `drive_energy_kwh` is about.
    pub drive_measured_km: f64,
    pub longest_drive_km: f64,
    /// As in `MonthStatistics`, without what is paid by the month.
    pub parking_cost: f64,
    pub used_kwh: f64,
    pub used_km: f64,
    pub accelerations: i64,
    pub brakings: i64,
    pub turns: i64,
    pub habit_km: f64,
    /// Of every single drive that day, for the typical length of one.
    pub drive_distances_km: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VehicleStatistics {
    /// First day with a reading of the car.
    pub recorded_since: Option<String>,
    /// First day from which every charge is known, recorded or worked out from NIO's trips.
    pub charges_since: Option<String>,
    pub months: Vec<MonthStatistics>,
    pub days: Vec<DayStatistics>,
    /// Every charge and swap, oldest first.
    pub bills: Vec<EnergyBill>,
    /// Finished workshop visits, newest first.
    pub maintenance: Vec<MaintenanceRecord>,
    /// As entered; the page spreads them over the days.
    pub fixed_costs: FixedCosts,
    /// What petrol cost where the car drives.
    pub fuel_price: FuelPrice,
    /// Empty until NIO has told.
    pub assisted_driving: Option<AssistedDriving>,
    /// These numbers next to NIO's, for each month that is over.
    pub checks: Vec<MonthCheck>,
    /// The swap orders next to what the swaps cost here; `None` without any.
    pub order_check: Option<OrderCheck>,
}

/// Drives added up.
#[derive(Default)]
struct Driven {
    count: i64,
    km: f64,
    unlisted_km: f64,
    minutes: i64,
    kwh: f64,
    measured_km: f64,
    longest: f64,
    distances: Vec<f64>,
}

impl Driven {
    fn add(&mut self, km: f64, minutes: i64, kwh: Option<f64>) {
        self.count += 1;
        self.km += km;
        self.minutes += minutes;
        self.longest = self.longest.max(km);
        self.distances.push((km * 10.0).round() / 10.0);
        if let Some(kwh) = kwh {
            self.kwh += kwh;
            self.measured_km += km;
        }
    }
}

pub(crate) fn month_sql(column: &str) -> String {
    format!("strftime('%Y-%m', {column} / 1000 + 28800, 'unixepoch')")
}

fn day_sql(column: &str) -> String {
    format!("strftime('%Y-%m-%d', {column} / 1000 + 28800, 'unixepoch')")
}

impl Store {
    /// Whether anything about any car or account is kept here.
    pub fn has_records(&self) -> Result<bool> {
        let tables = [
            "positions",
            "vehicle_snapshots",
            "vehicle_documents",
            "energy_sessions",
            "trip_energy",
            "orders",
            "checkin_records",
            "geofences",
        ];
        let any = tables.map(|table| format!("EXISTS (SELECT 1 FROM {table})"));
        let sql = format!("SELECT {}", any.join(" OR "));
        Ok(self.conn.query_row(&sql, [], |row| row.get(0))?)
    }

    /// Cars of this account with any records. The `default` scope is not a real car, so it only
    /// counts when there is no other.
    pub fn recorded_vehicles(&self, profile: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT vehicle_id FROM energy_sessions WHERE profile = ?1
             UNION SELECT vehicle_id FROM positions WHERE profile = ?1
             UNION SELECT vehicle_id FROM trip_energy WHERE profile = ?1",
        )?;
        let mut vehicles = stmt
            .query_map(params![profile], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        if vehicles.len() > 1 {
            vehicles.retain(|id| id != nio_core::DEFAULT_VEHICLE);
        }
        Ok(vehicles)
    }

    fn recorded_since(&self, profile: &str, vehicle_id: &str) -> Result<Option<String>> {
        let first: Option<i64> = self.conn.query_row(
            "SELECT MIN(sampled_at) FROM positions WHERE profile = ?1 AND vehicle_id = ?2",
            params![profile, vehicle_id],
            |row| row.get(0),
        )?;
        Ok(first.map(|at| local_day_key(at, SHANGHAI_OFFSET_MS)))
    }

    pub fn vehicle_statistics(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<VehicleStatistics> {
        let mut months: BTreeMap<String, MonthStatistics> = BTreeMap::new();
        let scope = params![profile, vehicle_id];

        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, SUM(kind = 'charge'),
                    COALESCE(SUM(CASE WHEN kind = 'charge' THEN energy_kwh END), 0.0),
                    COALESCE(SUM(CASE WHEN kind = 'charge' THEN cost END), 0.0),
                    SUM(kind = 'swap'),
                    COALESCE(SUM(CASE WHEN kind = 'swap' THEN cost END), 0.0)
             FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2 GROUP BY 1",
            month_sql("start_at")
        ))?;
        let mut rows = stmt.query(scope)?;
        while let Some(row) = rows.next()? {
            let entry = months.entry(row.get(0)?).or_default();
            entry.charge_count = row.get(1)?;
            entry.charge_energy_kwh = round2(row.get(2)?);
            entry.charge_cost = round2(row.get(3)?);
            entry.swap_count = row.get(4)?;
            entry.swap_cost = round2(row.get(5)?);
        }

        let mut days: BTreeMap<String, DayStatistics> = BTreeMap::new();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, SUM(kind = 'charge'), SUM(kind = 'swap'), COALESCE(SUM(cost), 0.0),
                    COALESCE(SUM(CASE WHEN kind = 'charge' THEN energy_kwh END), 0.0)
             FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2 GROUP BY 1",
            day_sql("start_at")
        ))?;
        let mut rows = stmt.query(scope)?;
        while let Some(row) = rows.next()? {
            let entry = days.entry(row.get(0)?).or_default();
            entry.charge_count = row.get(1)?;
            entry.swap_count = row.get(2)?;
            entry.energy_cost = round2(row.get(3)?);
            entry.charge_energy_kwh = round2(row.get(4)?);
        }
        for (day, saved) in self.saved_on_swaps(profile, vehicle_id)? {
            let month = months.entry(day[..7].to_string()).or_default();
            month.swap_saved = round2(month.swap_saved + saved);
            days.entry(day).or_default().swap_saved = round2(saved);
        }

        // Read once for the charges, the distances, the energy and the habits.
        let history = self.trips_and_refills(profile, vehicle_id, false)?;
        let mut earlier_bills = Vec::new();
        let mut charged = self.recorded_charges(profile, vehicle_id)?;
        for charge in self.charges_between(profile, vehicle_id, &history)? {
            if charge.energy_kwh.is_some() {
                charged.push(Charged::from(&charge));
            }
            let estimated = charge.source == SessionSource::Trips;
            let day = local_day_key(charge.start_at, SHANGHAI_OFFSET_MS);
            let kwh = charge.energy_kwh.unwrap_or(0.0);
            let cost = charge.cost.unwrap_or(0.0);
            earlier_bills.push(EnergyBill {
                day: day.clone(),
                kind: "charge".to_string(),
                place: charge
                    .station_name
                    .or(charge.geofence_name)
                    .or(charge.address),
                cost: charge.cost,
                estimated,
            });
            let month = months.entry(day[..7].to_string()).or_default();
            month.charge_count += 1;
            month.charge_estimated_count += i64::from(estimated);
            month.charge_energy_kwh = round2(month.charge_energy_kwh + kwh);
            month.charge_cost = round2(month.charge_cost + cost);
            let day = days.entry(day).or_default();
            day.charge_count += 1;
            day.charge_estimated_count += i64::from(estimated);
            day.charge_energy_kwh = round2(day.charge_energy_kwh + kwh);
            day.energy_cost = round2(day.energy_cost + cost);
        }

        let mut driven: BTreeMap<String, Driven> = BTreeMap::new();
        let mut add = |at: i64, km: f64, minutes: i64, kwh: Option<f64>| {
            let day = local_day_key(at, SHANGHAI_OFFSET_MS);
            let month = day[..7].to_string();
            for key in [day, month] {
                driven.entry(key).or_default().add(km, minutes, kwh);
            }
        };
        let mut stmt = self.conn.prepare(
            "SELECT start_at, distance_km, duration_min, energy_kwh
             FROM drives WHERE profile = ?1 AND vehicle_id = ?2",
        )?;
        let mut rows = stmt.query(scope)?;
        while let Some(row) = rows.next()? {
            // On a short drive the battery level does not change.
            let kwh: Option<f64> = row.get(3)?;
            let kwh = Some(kwh.unwrap_or(0.0));
            add(row.get(0)?, row.get(1)?, row.get(2)?, kwh);
        }
        let earlier = self.earlier_legs(profile, vehicle_id)?;
        for trip in history.trips.iter().rev() {
            let Some(starts) = earlier.get(&trip.id) else {
                continue;
            };
            for leg in trip.legs.iter().rev() {
                if starts.contains(&leg.start_at) {
                    let minutes = trip_minutes(leg.start_at, leg.end_at);
                    add(leg.start_at, leg.km, minutes, leg.kwh);
                }
            }
            if trip.legs.is_empty() {
                let minutes = trip_minutes(trip.start_at, trip.end_at);
                let kwh = trip.kwh.filter(|kwh| *kwh > 0.0);
                add(trip.start_at, trip.km, minutes, kwh);
            }
        }
        // NIO keeps single trips for three years, and the distance of each day for longer. The first
        // trip it has need not be the first one of its day.
        let first_trip = driven.keys().find(|key| key.len() > 7).cloned();
        let listed = first_trip.as_ref().map_or(0.0, |day| driven[day].km);
        let used = self.swap_readings(profile, vehicle_id)?.months;
        for (day, used) in used.into_values().flat_map(|month| month.days) {
            let km = match first_trip.as_ref().map(|first| day.cmp(first)) {
                None | Some(Ordering::Less) => used.km,
                Some(Ordering::Equal) if used.km - listed >= ROUNDED_KM => used.km - listed,
                _ => 0.0,
            };
            if km > 0.0 {
                let month = day[..7].to_string();
                for key in [day, month] {
                    let entry = driven.entry(key).or_default();
                    entry.km += km;
                    entry.unlisted_km += km;
                }
            }
        }
        for (key, driven) in driven {
            // Both kinds of rows have these fields.
            macro_rules! fill {
                ($entry:expr) => {{
                    let entry = $entry;
                    entry.drive_count = driven.count;
                    entry.drive_distance_km = round2(driven.km);
                    entry.drive_unlisted_km = round2(driven.unlisted_km);
                    entry.drive_minutes = driven.minutes;
                    entry.drive_energy_kwh = round2(driven.kwh);
                    entry.drive_measured_km = round2(driven.measured_km);
                    entry.longest_drive_km = round2(driven.longest);
                }};
            }
            match key.len() {
                7 => fill!(months.entry(key).or_default()),
                _ => {
                    let entry = days.entry(key).or_default();
                    entry.drive_distances_km = driven.distances;
                    fill!(entry)
                }
            }
        }
        for (day, used) in self.days_used_on(profile, vehicle_id, &history)? {
            let entry = months.entry(day[..7].to_string()).or_default();
            (entry.used_kwh, entry.used_km) = (entry.used_kwh + used.kwh, entry.used_km + used.km);
            let entry = days.entry(day).or_default();
            (entry.used_kwh, entry.used_km) = (round2(used.kwh), round2(used.km));
        }
        for month in months.values_mut() {
            (month.used_kwh, month.used_km) = (round2(month.used_kwh), round2(month.used_km));
        }

        let mut habits: BTreeMap<String, ([i64; 3], f64)> = BTreeMap::new();
        for (trip, often) in history
            .trips
            .iter()
            .filter_map(|trip| Some((trip, trip.habits?)))
        {
            // NIO only has the sum of a joined trip: every leg gets its share.
            let legs = trip.legs.iter().map(|leg| (leg.start_at, leg.km));
            let whole = trip.legs.is_empty().then_some((trip.start_at, trip.km));
            let (mut gone, mut given) = (0.0, [0; 3]);
            for (at, leg_km) in legs.chain(whole) {
                gone += leg_km;
                let share = if trip.km > 0.0 { gone / trip.km } else { 1.0 };
                let day = local_day_key(at, SHANGHAI_OFFSET_MS);
                let (sum, km) = habits.entry(day).or_default();
                for index in 0..3 {
                    let until = (often[index] as f64 * share).round() as i64;
                    sum[index] += until - given[index];
                    given[index] = until;
                }
                *km += leg_km;
            }
        }
        for (day, ([accelerations, brakings, turns], km)) in habits {
            let month = months.entry(day[..7].to_string()).or_default();
            // Both kinds of rows have these fields.
            macro_rules! add {
                ($entry:expr) => {{
                    let entry = $entry;
                    entry.accelerations += accelerations;
                    entry.brakings += brakings;
                    entry.turns += turns;
                    entry.habit_km = round2(entry.habit_km + km);
                }};
            }
            add!(month);
            add!(days.entry(day).or_default());
        }

        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, MIN(mileage), MAX(mileage) FROM positions
             WHERE profile = ?1 AND vehicle_id = ?2 AND mileage > 0 GROUP BY 1",
            month_sql("sampled_at")
        ))?;
        let mut rows = stmt.query(scope)?;
        while let Some(row) = rows.next()? {
            let entry = months.entry(row.get(0)?).or_default();
            entry.odometer_start_km = row.get(1)?;
            entry.odometer_end_km = row.get(2)?;
        }

        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, kind, COALESCE(NULLIF(station_name, ''), NULLIF(geofence_name, '')), cost
             FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2 ORDER BY start_at",
            day_sql("start_at")
        ))?;
        let rows = stmt.query_map(scope, |row| {
            Ok(EnergyBill {
                day: row.get(0)?,
                kind: row.get(1)?,
                place: row.get(2)?,
                cost: row.get::<_, Option<f64>>(3)?.map(round2),
                estimated: false,
            })
        })?;
        let mut bills = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        bills.append(&mut earlier_bills);
        bills.sort_by(|a, b| a.day.cmp(&b.day));

        let parking = self.parking_summary(profile, vehicle_id, now)?;
        for (month, cost) in parking.months {
            months.entry(month).or_default().parking_cost = cost;
        }
        let fees = parking.records.iter().filter(|stay| !stay.rented);
        for stay in fees.filter(|stay| stay.cost > 0.0) {
            let day = local_day_key(stay.start_at, SHANGHAI_OFFSET_MS);
            let entry = days.entry(day).or_default();
            entry.parking_cost = round2(entry.parking_cost + stay.cost);
        }

        let mut maintenance = self.maintenance(profile, vehicle_id)?;
        maintenance.retain(|record| record.finished);

        let months: Vec<_> = months
            .into_iter()
            .map(|(month, entry)| MonthStatistics { month, ..entry })
            .collect();
        let charges_since = self.charges_since(profile, vehicle_id)?;
        let known = (charged.as_slice(), charges_since.as_deref());
        let checks = self.month_checks(profile, vehicle_id, &months, known, &history, now)?;
        let days = days
            .into_iter()
            .map(|(day, entry)| DayStatistics { day, ..entry })
            .collect();
        let fixed_costs = self.fixed_costs(profile, vehicle_id)?;
        let chosen = fixed_costs.fuel.as_ref();
        let chosen = chosen.and_then(|fuel| fuel.province.as_deref());
        let fuel_price = self.fuel_price(profile, vehicle_id, chosen)?;
        let assisted = self.assisted_driving(profile, vehicle_id)?;
        Ok(VehicleStatistics {
            recorded_since: self.recorded_since(profile, vehicle_id)?,
            charges_since,
            months,
            days,
            bills,
            maintenance,
            fixed_costs,
            fuel_price,
            assisted_driving: Some(assisted).filter(|saved| saved.checked_at > 0),
            checks,
            order_check: self.order_check(profile, vehicle_id)?,
        })
    }
}
