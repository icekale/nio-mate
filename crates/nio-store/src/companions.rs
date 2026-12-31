//! Cars that have left the account: sold, or handed on. NIO shows nothing about them any more, so
//! what they were called and looked like is kept while the account still lists them.

use std::collections::BTreeSet;

use nio_core::{local_day_key, DEFAULT_VEHICLE, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::fixed_costs::{BillKind, CostPer, FixedCosts};
use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "companion";
/// What the pages call such a car as long as it has no name.
pub const NAMELESS: &str = "老伙伴";
const LONGEST_NAME: usize = 20;

/// A car as the account lists it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListedCar {
    pub id: String,
    pub name: String,
    pub model: Option<String>,
    pub image: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Kept {
    pub brand: Option<String>,
    pub name: Option<String>,
    pub model: Option<String>,
    pub image: Option<String>,
    /// Since when the account does not list it. Signing out leaves this empty: the car is still
    /// there, only nobody looks.
    pub left_at: Option<i64>,
    pub given_name: Option<String>,
    hidden: bool,
    /// Not part of the totals of all cars, as long as the account does not list it.
    pub left_out: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Companion {
    /// Where its records are.
    pub profile: String,
    /// The account it was in last.
    pub account: String,
    pub id: String,
    /// The name its owner gave it here, or else the one from NIO. `None` for a car that had left
    /// before this app was there.
    pub name: Option<String>,
    pub model: Option<String>,
    pub image: Option<String>,
    pub brand: Option<String>,
    /// Not offered for choosing. It still counts in the totals of all cars.
    pub hidden: bool,
    /// Its owner does not want it in those totals.
    pub left_out: bool,
    /// Its first and last record.
    pub first_at: i64,
    pub last_at: i64,
}

impl FixedCosts {
    /// Rent and insurance end with the last record of a car that is gone.
    pub fn end_at(&mut self, at: i64) {
        let last = local_day_key(at, SHANGHAI_OFFSET_MS);
        // What was paid once stays paid, but a rent without a bill yet was only a guess.
        self.costs.retain(|cost| {
            let guess = cost.bill == Some(BillKind::Expected);
            cost.from <= last || (cost.per == CostPer::Once && !guess)
        });
        for cost in &mut self.costs {
            let open = cost.to.as_ref().is_none_or(|to| *to > last);
            if cost.per != CostPer::Once && open {
                cost.to = Some(last.clone());
            }
        }
    }
}

impl Store {
    pub(crate) fn kept_car(&self, profile: &str, vehicle_id: &str) -> Result<Option<Kept>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved.and_then(|value| serde_json::from_value(value).ok()))
    }

    fn keep_car(&self, profile: &str, vehicle_id: &str, car: &Kept, now: i64) -> Result<()> {
        let value = serde_json::to_value(car).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)
    }

    /// The backup of a car may be from when it still was in the account.
    pub(crate) fn mark_left(&self, profile: &str, vehicle_id: &str, at: i64) -> Result<()> {
        let kept = self.kept_car(profile, vehicle_id)?;
        let Some(mut car) = kept.filter(|car| car.left_at.is_none()) else {
            return Ok(());
        };
        car.left_at = Some(at);
        self.keep_car(profile, vehicle_id, &car, at)
    }

    /// Keeps how the listed cars are called and look. `complete` says that NIO just gave this list
    /// for the account of `brand`, so a car it does not name has left.
    pub fn remember_cars(
        &self,
        account: &str,
        brand: &str,
        listed: &[ListedCar],
        complete: bool,
        now: i64,
    ) -> Result<()> {
        for car in listed {
            let profile = &self.keeper(account, &car.id)?;
            let before = self.kept_car(profile, &car.id)?;
            let old = before.clone().unwrap_or_default();
            let next = Kept {
                brand: Some(brand.to_string()),
                name: Some(car.name.clone()).filter(|name| !name.trim().is_empty()),
                model: car.model.clone(),
                // A list without the picture is no reason to forget it.
                image: car.image.clone().or(old.image),
                left_at: None,
                given_name: old.given_name,
                hidden: old.hidden,
                left_out: old.left_out,
            };
            if before.as_ref() != Some(&next) {
                self.keep_car(profile, &car.id, &next, now)?;
            }
        }
        if !complete {
            return Ok(());
        }
        let mut stmt = self.conn.prepare(
            "SELECT d.profile, d.vehicle_id FROM vehicle_documents AS d
             LEFT JOIN record_keepers AS k ON k.vehicle_id = d.vehicle_id
             WHERE COALESCE(k.account, d.profile) = ?1 AND d.profile = COALESCE(k.profile, d.profile)
               AND d.name = ?2",
        )?;
        let known = stmt
            .query_map(params![account, DOCUMENT], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        for (profile, id) in known {
            let Some(mut car) = self.kept_car(&profile, &id)? else {
                continue;
            };
            let gone = !listed.iter().any(|listed| listed.id == id);
            if gone && car.left_at.is_none() && car.brand.as_deref() == Some(brand) {
                car.left_at = Some(now);
                self.keep_car(&profile, &id, &car, now)?;
            }
        }
        Ok(())
    }

    /// The first and the last thing known about a car.
    pub fn record_span(&self, profile: &str, vehicle_id: &str) -> Result<Option<(i64, i64)>> {
        let span: (Option<i64>, Option<i64>) = self.conn.query_row(
            "SELECT MIN(first), MAX(last) FROM (
                SELECT MIN(sampled_at) AS first, MAX(sampled_at) AS last FROM positions
                    WHERE profile = ?1 AND vehicle_id = ?2
                UNION ALL SELECT MIN(start_at), MAX(COALESCE(end_at, start_at)) FROM energy_sessions
                    WHERE profile = ?1 AND vehicle_id = ?2
                UNION ALL SELECT MIN(start_at), MAX(end_at) FROM trip_energy
                    WHERE profile = ?1 AND vehicle_id = ?2
                UNION ALL SELECT MIN(at), MAX(at) FROM (
                    -- NIO counts the time of an order in seconds.
                    SELECT CASE WHEN created_at < 100000000000 THEN created_at * 1000
                        ELSE created_at END AS at FROM orders
                    WHERE profile = ?1 AND json ->> '$.vehicleId' = ?2))",
            params![profile, vehicle_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(span.0.zip(span.1))
    }

    /// The cars of this account with records that are not among `current`, the one that was there
    /// last first.
    pub fn companions(&self, account: &str, current: &BTreeSet<String>) -> Result<Vec<Companion>> {
        let mut found = Vec::new();
        for (keeper, id) in self.cars_of(account)? {
            if id == DEFAULT_VEHICLE || current.contains(&id) {
                continue;
            }
            let kept = self.kept_car(&keeper, &id)?;
            // Its account was signed out here; the car has not left it.
            if kept.as_ref().is_some_and(|car| car.left_at.is_none()) {
                continue;
            }
            let Some((first_at, last_at)) = self.record_span(&keeper, &id)? else {
                continue;
            };
            let kept = kept.unwrap_or_default();
            found.push(Companion {
                profile: keeper,
                account: account.to_string(),
                id,
                name: kept.given_name.or(kept.name),
                model: kept.model,
                image: kept.image,
                brand: kept.brand,
                hidden: kept.hidden,
                left_out: kept.left_out,
                first_at,
                last_at,
            });
        }
        found.sort_by_key(|car| std::cmp::Reverse(car.last_at));
        Ok(found)
    }

    /// Name and model of a car the account does not list, as far as they are known.
    pub fn name_of_car(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<(Option<String>, Option<String>)> {
        let kept = self.kept_car(profile, vehicle_id)?.unwrap_or_default();
        Ok((kept.given_name.or(kept.name), kept.model))
    }

    /// Changes what is given. An empty name brings back the one from NIO.
    pub fn save_companion(
        &self,
        profile: &str,
        vehicle_id: &str,
        name: Option<&str>,
        hidden: Option<bool>,
        left_out: Option<bool>,
        now: i64,
    ) -> Result<()> {
        // One that was never listed has left as well.
        let mut car = self.kept_car(profile, vehicle_id)?.unwrap_or(Kept {
            left_at: Some(now),
            ..Default::default()
        });
        if let Some(name) = name.map(str::trim) {
            if name.chars().count() > LONGEST_NAME {
                return Err(StoreError::Invalid(format!("名字最多 {LONGEST_NAME} 个字")));
            }
            car.given_name = (!name.is_empty()).then(|| name.to_string());
        }
        car.hidden = hidden.unwrap_or(car.hidden);
        car.left_out = left_out.unwrap_or(car.left_out);
        self.keep_car(profile, vehicle_id, &car, now)
    }
}
