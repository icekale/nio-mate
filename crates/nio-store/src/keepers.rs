//! Where the records of a car are. An account only reads a car: the car can move to another one of
//! the family, or be read by several. Its records stay under one profile, its keeper, which is the
//! account that recorded it first. Orders, bills and check-ins belong to the account itself.

use std::collections::{BTreeMap, BTreeSet};

use nio_core::{DEFAULT_VEHICLE, LOCAL_PROFILE};
use rusqlite::{params, OptionalExtension};

use crate::{Result, Store};

/// Without a login the token in the settings reads under these names, which belong to no account.
const NO_ACCOUNT: [&str; 2] = ["default", LOCAL_PROFILE];

impl Store {
    fn settled_keeper(&self, vehicle_id: &str) -> Result<Option<String>> {
        let sql = "SELECT profile FROM record_keepers WHERE vehicle_id = ?1";
        let found = self.conn.query_row(sql, [vehicle_id], |row| row.get(0));
        Ok(found.optional()?)
    }

    /// The profile that has the records of this car, for the account of `profile` that reads it.
    pub fn keeper(&self, profile: &str, vehicle_id: &str) -> Result<String> {
        let settled = self.settled_keeper(vehicle_id)?;
        Ok(settled.unwrap_or_else(|| profile.to_string()))
    }

    /// The accounts with records of this car, the one that recorded last first.
    fn recorded_by(&self, vehicle_id: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT profile FROM (
                SELECT profile, MAX(sampled_at) AS last FROM positions
                    WHERE vehicle_id = ?1 GROUP BY profile
                UNION ALL SELECT profile, MAX(end_at) FROM trip_energy
                    WHERE vehicle_id = ?1 GROUP BY profile
                UNION ALL SELECT profile, MAX(start_at) FROM energy_sessions
                    WHERE vehicle_id = ?1 GROUP BY profile)
             GROUP BY profile ORDER BY MAX(last) DESC",
        )?;
        let found = stmt.query_map([vehicle_id], |row| row.get(0))?;
        let mut found = found.collect::<rusqlite::Result<Vec<String>>>()?;
        found.retain(|profile| !NO_ACCOUNT.contains(&profile.as_str()));
        Ok(found)
    }

    /// The keeper of every car in the lists of the accounts. `listed` are the profile and car of each,
    /// the account that was added first ahead; `readers` says by car which of them reads it, and
    /// `profiles` are all accounts, also those without a car. A keeper never changes. A car that is
    /// new here goes on with the records another account made of it, unless one that lists it has
    /// already begun its own.
    pub fn settle_keepers(
        &self,
        profiles: &BTreeSet<String>,
        listed: &[(String, String)],
        readers: &BTreeMap<String, String>,
        now: i64,
    ) -> Result<BTreeMap<String, String>> {
        let mut settled = self.settled()?;
        let mut keepers = BTreeMap::new();
        for (first, car) in listed {
            if keepers.contains_key(car) {
                continue;
            }
            let account = readers.get(car).unwrap_or(first);
            let keeper = match settled.remove(car) {
                Some((keeper, before)) => {
                    if before != *account {
                        self.hand_over(car, account, now)?;
                    }
                    keeper
                }
                None => {
                    // Until now the account added first kept the records, also after its login had
                    // ended, and another one could have a few swaps of the same car.
                    let known = self.recorded_by(car)?;
                    let mut accounts = listed.iter().filter(|(_, id)| id == car);
                    let own = accounts.find(|(profile, _)| known.contains(profile));
                    let own = own.map(|(profile, _)| profile);
                    let keeper = own.or(known.first()).unwrap_or(account).clone();
                    self.conn.execute(
                        "INSERT INTO record_keepers (vehicle_id, profile, account, updated_at)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![car, keeper, account, now],
                    )?;
                    keeper
                }
            };
            keepers.insert(car.clone(), keeper);
        }
        // The last account that had such a car was taken off the list. The car goes back to where its
        // records are, so that they can still be found.
        for (car, (keeper, account)) in settled {
            if account != keeper && !profiles.contains(&account) {
                self.hand_over(&car, &keeper, now)?;
                if profiles.contains(&keeper) {
                    self.mark_left(&keeper, &car, now)?;
                }
            }
        }
        Ok(keepers)
    }

    /// By car: its keeper, and the account it is in or was in last.
    fn settled(&self) -> Result<BTreeMap<String, (String, String)>> {
        let sql = "SELECT vehicle_id, profile, account FROM record_keepers";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn hand_over(&self, vehicle_id: &str, account: &str, now: i64) -> Result<()> {
        let sql = "UPDATE record_keepers SET account = ?2, updated_at = ?3 WHERE vehicle_id = ?1";
        self.conn.execute(sql, params![vehicle_id, account, now])?;
        Ok(())
    }

    /// The cars with records that belong to this account, each with its keeper first. One that has
    /// moved on belongs to the other account, also when its records are kept under this one.
    pub fn cars_of(&self, account: &str) -> Result<Vec<(String, String)>> {
        let settled = self.settled()?;
        let mut cars = Vec::new();
        for id in self.recorded_vehicles(account)? {
            if !settled.contains_key(&id) {
                cars.push((account.to_string(), id));
            }
        }
        for (id, (keeper, _)) in settled.into_iter().filter(|(_, (_, own))| own == account) {
            if self.recorded_vehicles(&keeper)?.contains(&id) {
                cars.push((keeper, id));
            }
        }
        if cars.len() > 1 {
            cars.retain(|(_, id)| id != DEFAULT_VEHICLE);
        }
        Ok(cars)
    }

    /// The cars that belong to another one of these accounts now. What `profile` has about them is
    /// part of their history.
    pub(crate) fn cars_elsewhere(
        &self,
        profile: &str,
        profiles: &BTreeSet<&str>,
    ) -> Result<BTreeSet<String>> {
        let settled = self.settled()?.into_iter();
        let elsewhere = settled
            .filter(|(_, (_, account))| account != profile && profiles.contains(account.as_str()));
        Ok(elsewhere.map(|(id, _)| id).collect())
    }
}
