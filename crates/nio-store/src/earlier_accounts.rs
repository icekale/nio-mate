//! Accounts that are not listed any more: what is still kept about them, and deleting it.

use std::collections::BTreeSet;
use std::path::Path;

use nio_core::scope::LEGACY_VEHICLE_DIR;
use nio_core::DEFAULT_VEHICLE;
use rusqlite::{params, Connection};
use serde_json::json;

use crate::companions::Kept;
use crate::trip_answers::{self, TripAnswers};
use crate::{battery_rent, swap_payments, Result, Store};

/// The database of the first versions stays beside the present one, which began as its copy.
const FIRST_DATABASE: &str = "nio-dash.db";

/// A car whose records nobody sees at the moment.
#[derive(Debug, Clone, PartialEq)]
pub struct EarlierCar {
    pub id: String,
    /// These are `None` for a car from the time before they were kept.
    pub name: Option<String>,
    pub model: Option<String>,
    pub brand: Option<String>,
    pub image: Option<String>,
    /// The account did not list it any more when it was read last.
    pub left: bool,
    /// Another account lists it now and has records of its own. These are from before the records of
    /// a car stayed in one place.
    pub elsewhere: bool,
    pub trips: usize,
    pub first_at: i64,
    pub last_at: i64,
}

/// What is kept about one person whose accounts are not listed, or not all of them.
#[derive(Debug, Clone, PartialEq)]
pub struct EarlierAccount {
    pub profile: String,
    /// The one that was there last first.
    pub cars: Vec<EarlierCar>,
    pub checkins: i64,
    pub orders: i64,
    /// Another account of the same person is listed: what does not belong to a car stays with it.
    pub shared: bool,
    /// The cars that belong to an account in the list now. What is kept here about them is still
    /// needed there: it is not deleted with this account.
    pub in_use: BTreeSet<String>,
}

impl EarlierAccount {
    /// As far as they are known.
    pub fn brands(&self) -> BTreeSet<&str> {
        self.cars
            .iter()
            .filter_map(|car| car.brand.as_deref())
            .collect()
    }
}

/// Every table that says whose rows it has, and whether it also says of which car.
fn owned_tables(conn: &Connection) -> Result<Vec<(String, bool)>> {
    let has = |column: &str| {
        format!("EXISTS (SELECT 1 FROM pragma_table_info(t.name) WHERE name = '{column}')")
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT t.name, {} FROM sqlite_master AS t WHERE t.type = 'table' AND {}",
        has("vehicle_id"),
        has("profile"),
    ))?;
    let tables = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(tables.collect::<rusqlite::Result<_>>()?)
}

/// What to delete of a person.
struct Doomed<'a> {
    profile: &'a str,
    /// `None` is everything.
    cars: Option<&'a [String]>,
    /// The records of these cars stay.
    kept: &'a BTreeSet<String>,
    /// The orders for these cars stay, and with them what was paid.
    in_use: &'a BTreeSet<String>,
}

/// Deletes these rows. The pages they were on are overwritten, so that nothing of it can be found in
/// the file.
fn delete_rows(conn: &Connection, doomed: &Doomed) -> Result<()> {
    let list = |cars: &BTreeSet<String>| json!(cars).to_string();
    let (kept, in_use) = (list(doomed.kept), list(doomed.in_use));
    let bills = json!([
        battery_rent::NIO,
        battery_rent::ONVO,
        battery_rent::FIREFLY,
        swap_payments::DOCUMENT
    ])
    .to_string();
    conn.query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))?;
    let tx = crate::write_tx(conn)?;
    for (table, by_car) in owned_tables(&tx)? {
        let (car, kept) = match table.as_str() {
            "orders" => ("COALESCE(TRIM(json ->> '$.vehicleId'), '')", &in_use),
            _ if by_car => ("vehicle_id", &kept),
            _ if doomed.cars.is_some() => continue,
            _ => ("''", &kept),
        };
        let mut sql = format!(
            "DELETE FROM {table} WHERE profile = ?1
               AND {car} NOT IN (SELECT value FROM json_each(?2))"
        );
        if let Some(cars) = doomed.cars {
            sql.push_str(&format!(" AND {car} IN (SELECT value FROM json_each(?3))"));
            tx.execute(&sql, params![doomed.profile, kept, json!(cars).to_string()])?;
        } else if table == "vehicle_documents" && !doomed.in_use.is_empty() {
            // The bills are kept for the whole account and name its cars.
            sql.push_str(
                " AND NOT (vehicle_id = ?3 AND name IN (SELECT value FROM json_each(?4)))",
            );
            tx.execute(&sql, params![doomed.profile, kept, DEFAULT_VEHICLE, bills])?;
        } else {
            tx.execute(&sql, params![doomed.profile, kept])?;
        }
    }
    tx.commit()?;
    // Best effort: somebody may be reading. The rows are gone anyway.
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    Ok(())
}

impl Store {
    /// Everybody with anything in the database.
    fn recorded_profiles(&self) -> Result<BTreeSet<String>> {
        let mut profiles = BTreeSet::new();
        for (table, _) in owned_tables(&self.conn)? {
            let sql = format!("SELECT DISTINCT profile FROM {table}");
            let mut stmt = self.conn.prepare(&sql)?;
            for profile in stmt.query_map([], |row| row.get(0))? {
                profiles.insert(profile?);
            }
        }
        Ok(profiles)
    }

    fn earlier_car(
        &self,
        profile: &str,
        id: String,
        kept: Kept,
        elsewhere: bool,
    ) -> Result<EarlierCar> {
        let drives = "SELECT COUNT(*) FROM drives WHERE profile = ?1 AND vehicle_id = ?2";
        let drives: i64 = self
            .conn
            .query_row(drives, params![profile, id], |row| row.get(0))?;
        let (first_at, last_at) = self.record_span(profile, &id)?.unwrap_or_default();
        Ok(EarlierCar {
            name: kept.given_name.or(kept.name),
            model: kept.model,
            brand: kept.brand,
            image: kept.image,
            left: kept.left_at.is_some(),
            elsewhere,
            trips: drives as usize + self.earlier_ids(profile, &id)?.len(),
            first_at,
            last_at,
            id,
        })
    }

    /// Whether anything about this car is under this profile.
    fn keeps(&self, profile: &str, id: &str) -> Result<bool> {
        let recorded = self.recorded_vehicles(profile)?.iter().any(|own| own == id);
        let sql = "SELECT EXISTS (SELECT 1 FROM orders WHERE profile = ?1
                     AND TRIM(json ->> '$.vehicleId') = ?2)
                   OR EXISTS (SELECT 1 FROM vehicle_documents WHERE profile = ?1 AND vehicle_id = ?2)
                   OR EXISTS (SELECT 1 FROM record_keepers WHERE profile = ?1 AND vehicle_id = ?2)";
        Ok(recorded || self.conn.query_row(sql, [profile, id], |row| row.get(0))?)
    }

    /// Whoever has records that no listed account shows. `listed` are the profile and brand of the
    /// accounts, `current` the cars in them.
    pub fn earlier_accounts(
        &self,
        listed: &[(String, String)],
        current: &BTreeSet<String>,
    ) -> Result<Vec<EarlierAccount>> {
        let mut found = Vec::new();
        let profiles: BTreeSet<_> = listed.iter().map(|(own, _)| own.as_str()).collect();
        for profile in self.recorded_profiles()? {
            let brands = listed.iter().filter(|(own, _)| *own == profile);
            let brands: BTreeSet<_> = brands.map(|(_, brand)| brand.as_str()).collect();
            let shared = !brands.is_empty();
            let mut in_use = self.cars_elsewhere(&profile, &profiles)?;
            if !shared {
                in_use.extend(current.iter().cloned());
            }
            let mut cars = Vec::new();
            for id in self.recorded_vehicles(&profile)? {
                if id == DEFAULT_VEHICLE || id == LEGACY_VEHICLE_DIR {
                    continue;
                }
                if in_use.contains(&id) && self.keeper(&profile, &id)? == profile {
                    continue;
                }
                let elsewhere = current.contains(&id);
                let kept = self.kept_car(&profile, &id)?.unwrap_or_default();
                // The cars of a listed account are there, and those that left it are former cars.
                let hidden = kept.left_at.is_none() && !elsewhere;
                let hidden = hidden && kept.brand.as_deref().is_some_and(|b| !brands.contains(b));
                if !shared || hidden {
                    cars.push(self.earlier_car(&profile, id, kept, elsewhere)?);
                }
            }
            if shared && cars.is_empty() {
                continue;
            }
            cars.sort_by_key(|car| std::cmp::Reverse(car.last_at));
            let sql = "SELECT COUNT(*) FROM checkin_records WHERE profile = ?1";
            let checkins = self.conn.query_row(sql, [&profile], |row| row.get(0))?;
            let sql = "SELECT COUNT(*) FROM orders WHERE profile = ?1
                AND COALESCE(TRIM(json ->> '$.vehicleId'), '') NOT IN (SELECT value FROM json_each(?2))";
            let spared = json!(in_use).to_string();
            let orders = self
                .conn
                .query_row(sql, [&profile, &spared], |row| row.get(0))?;
            // Only what belongs to the cars of others is left of it.
            let needed = in_use
                .iter()
                .any(|id| self.keeps(&profile, id).unwrap_or(true));
            if needed && cars.is_empty() && checkins + orders == 0 {
                continue;
            }
            found.push(EarlierAccount {
                checkins,
                orders,
                in_use,
                profile,
                cars,
                shared,
            });
        }
        found.sort_by_key(|account| {
            std::cmp::Reverse(account.cars.first().map_or(0, |car| car.last_at))
        });
        Ok(found)
    }

    /// What the bills of a brand say names its cars, but is kept for the whole account. It stays as
    /// long as a former car of that brand needs it.
    fn delete_brand_documents(&self, account: &EarlierAccount, ids: &[String]) -> Result<()> {
        let mut needed = Vec::new();
        for id in self.recorded_vehicles(&account.profile)? {
            if !ids.contains(&id) {
                let kept = self.kept_car(&account.profile, &id)?;
                needed.push(kept.and_then(|car| car.brand));
            }
        }
        for brand in account.brands() {
            let used = |other: &Option<String>| other.as_deref().is_none_or(|b| b == brand);
            if needed.iter().any(used) {
                continue;
            }
            let documents: &[&str] = match brand {
                "nio" => &[battery_rent::NIO, swap_payments::DOCUMENT],
                "onvo" => &[battery_rent::ONVO],
                "firefly" => &[battery_rent::FIREFLY],
                _ => &[],
            };
            for document in documents {
                self.write_document(&account.profile, DEFAULT_VEHICLE, document, None, 0)?;
            }
        }
        Ok(())
    }

    /// Deletes everything about such an account, here and in the databases beside this one.
    pub fn delete_account(&self, account: &EarlierAccount) -> Result<()> {
        let ids: Vec<_> = account.cars.iter().map(|car| car.id.clone()).collect();
        // An older copy of the records of such a car is listed and goes.
        let mut kept = account.in_use.clone();
        kept.retain(|id| !ids.contains(id));
        let doomed = Doomed {
            profile: &account.profile,
            cars: account.shared.then_some(ids.as_slice()),
            kept: &kept,
            in_use: &account.in_use,
        };
        let database = Path::new(self.conn.path().unwrap_or_default());
        if database.with_file_name(trip_answers::FILE).exists() {
            delete_rows(&TripAnswers::beside(self)?.conn, &doomed)?;
        }
        let first = database.with_file_name(FIRST_DATABASE);
        if first.exists() {
            delete_rows(&Connection::open(first)?, &doomed)?;
        }
        if account.shared {
            self.delete_brand_documents(account, &ids)?;
        }
        // Last, because it is what the list is made from: whatever fails can be tried again.
        delete_rows(&self.conn, &doomed)
    }
}
