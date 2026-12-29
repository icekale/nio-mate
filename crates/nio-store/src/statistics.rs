//! Long-term statistics for one vehicle, grouped by Shanghai calendar month.

use nio_core::energy::round2;
use rusqlite::params;
use serde::Serialize;
use std::collections::BTreeMap;

use crate::fixed_costs::FixedCosts;
use crate::fuel_prices::FuelPrice;
use crate::maintenance::MaintenanceRecord;
use crate::{Result, Store};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthStatistics {
    pub month: String,
    pub charge_count: i64,
    pub charge_energy_kwh: f64,
    pub charge_cost: f64,
    pub swap_count: i64,
    pub swap_cost: f64,
    pub parking_cost: f64,
    pub drive_count: i64,
    pub drive_distance_km: f64,
    pub drive_minutes: i64,
    pub drive_energy_kwh: f64,
    pub longest_drive_km: f64,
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
}

/// Only days with a drive, a charge or a swap are listed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayStatistics {
    pub day: String,
    pub charge_count: i64,
    pub charge_energy_kwh: f64,
    pub swap_count: i64,
    pub energy_cost: f64,
    pub drive_count: i64,
    pub drive_distance_km: f64,
    pub drive_minutes: i64,
    pub drive_energy_kwh: f64,
    pub longest_drive_km: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VehicleStatistics {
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
}

fn month_sql(column: &str) -> String {
    format!("strftime('%Y-%m', {column} / 1000 + 28800, 'unixepoch')")
}

fn day_sql(column: &str) -> String {
    format!("strftime('%Y-%m-%d', {column} / 1000 + 28800, 'unixepoch')")
}

impl Store {
    /// Cars of this account with any records. The `default` scope is not a real car, so it only
    /// counts when there is no other.
    pub fn recorded_vehicles(&self, profile: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT vehicle_id FROM energy_sessions WHERE profile = ?1
             UNION SELECT vehicle_id FROM positions WHERE profile = ?1",
        )?;
        let mut vehicles = stmt
            .query_map(params![profile], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        if vehicles.len() > 1 {
            vehicles.retain(|id| id != nio_core::DEFAULT_VEHICLE);
        }
        Ok(vehicles)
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

        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, COUNT(*), SUM(distance_km), SUM(duration_min),
                    COALESCE(SUM(energy_kwh), 0.0), MAX(distance_km)
             FROM drives WHERE profile = ?1 AND vehicle_id = ?2 GROUP BY 1",
            month_sql("start_at")
        ))?;
        let mut rows = stmt.query(scope)?;
        while let Some(row) = rows.next()? {
            let entry = months.entry(row.get(0)?).or_default();
            entry.drive_count = row.get(1)?;
            entry.drive_distance_km = round2(row.get(2)?);
            entry.drive_minutes = row.get(3)?;
            entry.drive_energy_kwh = round2(row.get(4)?);
            entry.longest_drive_km = round2(row.get(5)?);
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
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {}, COUNT(*), SUM(distance_km), SUM(duration_min),
                    COALESCE(SUM(energy_kwh), 0.0), MAX(distance_km)
             FROM drives WHERE profile = ?1 AND vehicle_id = ?2 GROUP BY 1",
            day_sql("start_at")
        ))?;
        let mut rows = stmt.query(scope)?;
        while let Some(row) = rows.next()? {
            let entry = days.entry(row.get(0)?).or_default();
            entry.drive_count = row.get(1)?;
            entry.drive_distance_km = round2(row.get(2)?);
            entry.drive_minutes = row.get(3)?;
            entry.drive_energy_kwh = round2(row.get(4)?);
            entry.longest_drive_km = round2(row.get(5)?);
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
            })
        })?;
        let bills = rows.collect::<rusqlite::Result<Vec<_>>>()?;

        for (month, cost) in self.parking_summary(profile, vehicle_id, now)?.months {
            months.entry(month).or_default().parking_cost = cost;
        }

        let mut maintenance = self.maintenance(profile, vehicle_id)?;
        maintenance.retain(|record| record.finished);

        let months = months
            .into_iter()
            .map(|(month, entry)| MonthStatistics { month, ..entry })
            .collect();
        let days = days
            .into_iter()
            .map(|(day, entry)| DayStatistics { day, ..entry })
            .collect();
        let fixed_costs = self.fixed_costs(profile, vehicle_id)?;
        let chosen = fixed_costs.fuel.as_ref();
        let chosen = chosen.and_then(|fuel| fuel.province.as_deref());
        let fuel_price = self.fuel_price(profile, vehicle_id, chosen)?;
        Ok(VehicleStatistics {
            months,
            days,
            bills,
            maintenance,
            fixed_costs,
            fuel_price,
        })
    }
}
