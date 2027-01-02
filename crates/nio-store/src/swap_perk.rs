//! How many swaps NIO does not charge for, from the benefits in NIO's app and from the benefit each
//! swap was paid with.

use nio_core::{local_day_key, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::fixed_costs::day_number;
use crate::swap_archive::Swap;
use crate::{Result, Store};

const NIO_DOCUMENT: &str = "nio_perk";
const REMINDER: &str = "swap_perk_reminder";
const LIST: &str = "swap_perks";

/// The same as NIO counts it. Charging takes from it as well.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NioPerk {
    /// In NIO's words, such as `全年异地加电`.
    pub name: String,
    /// `None` when there is no limit.
    pub total: Option<i64>,
    pub used: i64,
    /// First and last day of the period, when NIO names them.
    pub first: Option<String>,
    pub last: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NioPerkAnswer {
    /// When these numbers were read, and when NIO was last asked: it may have refused.
    pub at: i64,
    pub asked_at: i64,
    pub perk: Option<NioPerk>,
}

/// What is left of it in the current period.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerkUse {
    /// In NIO's words.
    pub name: String,
    /// `None` when there is no limit.
    pub count: Option<i64>,
    /// Not valid at the stations in the cities.
    pub highway_only: bool,
    /// First and last day of the period; without a limit there is none.
    pub first: Option<String>,
    pub last: Option<String>,
    pub used: i64,
    pub left: Option<i64>,
    /// Another benefit, without a number in the list, that pays for swaps now.
    pub other: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PerkReminder {
    /// Sent for the battery the car has now.
    pub told: bool,
    /// When the orders were asked for, to count the latest swap as well.
    pub asked_at: i64,
}

/// The free swaps among the benefits that NIO's app lists for a car.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SwapPerks {
    /// When these numbers were read, and when NIO was last asked: it may have refused.
    pub at: i64,
    pub asked_at: i64,
    /// Whether they are to be read again before the owner is told.
    pub again: bool,
    pub perks: Vec<NioPerk>,
    /// The [`NioPerk::id`] of those the owner was told about before they ended.
    pub told: Vec<String>,
}

impl NioPerk {
    pub fn left(&self) -> Option<i64> {
        self.total.map(|total| (total - self.used).max(0))
    }

    /// The same name comes back with the next period. Begins with the last day.
    pub fn id(&self) -> String {
        format!("{} {}", self.last.as_deref().unwrap_or_default(), self.name)
    }

    /// 0 on the last day, negative after it.
    pub fn days_left(&self, now: i64) -> Option<i64> {
        let today = day_number(&local_day_key(now, SHANGHAI_OFFSET_MS))?;
        Some(day_number(self.last.as_deref()?)? - today)
    }

    /// For swaps and charging away from home; the others are free swaps anywhere.
    fn is_away(&self) -> bool {
        self.name.contains("异地") || !self.name.contains("换电")
    }

    /// `by` is the benefit a swap was paid with. It is `None` for the ones away from home, which the
    /// order list marks without a name.
    fn pays(&self, by: Option<&str>) -> bool {
        match self.is_away() {
            true => by.is_none_or(|by| by.contains("异地")),
            false => by.is_some_and(|by| by.contains("免费换电")),
        }
    }
}

/// Whether the order list marks it as paid with the benefit away from home.
fn marked(swap: &Swap) -> bool {
    swap.benefit && swap.covered_by.is_none()
}

/// NIO does not tell where the free swaps are valid. Clear only when all of them were on motorways
/// while others elsewhere had to be paid.
fn highway_only(swaps: &[Swap]) -> bool {
    let highway = |swap: &&Swap| {
        let name = swap.station.as_deref().unwrap_or_default();
        name.contains("服务区") || name.contains("停车区")
    };
    let mut free = swaps.iter().filter(|swap| marked(swap)).peekable();
    let mut paid = swaps.iter().filter(|swap| {
        swap.station.is_some() && swap.saved.is_none() && swap.cost.is_some_and(|cost| cost > 0.0)
    });
    free.peek().is_some() && free.all(|swap| highway(&swap)) && paid.any(|swap| !highway(&swap))
}

impl Store {
    pub fn nio_perk(&self, profile: &str, vehicle_id: &str) -> Result<NioPerkAnswer> {
        let saved = self.read_document(profile, vehicle_id, NIO_DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    pub fn save_nio_perk(
        &self,
        profile: &str,
        vehicle_id: &str,
        answer: &NioPerkAnswer,
    ) -> Result<()> {
        let value = serde_json::to_value(answer).unwrap_or_default();
        self.write_document(profile, vehicle_id, NIO_DOCUMENT, Some(&value), answer.at)
    }

    /// Free swaps for life come before a benefit with a number: they need none.
    pub fn swap_perk(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<Option<PerkUse>> {
        let (list, other) = (
            self.swap_perks(profile, vehicle_id)?,
            self.nio_perk(profile, vehicle_id)?,
        );
        // Until the new period has been read, the old numbers mean nothing.
        let current = |perk: &NioPerk| perk.days_left(now).is_none_or(|days| days >= 0);
        let (mut at, mut perks) = (list.at, list.perks);
        perks.retain(current);
        // The other page does not show all of them: only when there is nothing in the list.
        if perks.is_empty() && other.at > at {
            at = other.at;
            perks.extend(other.perk.filter(current));
        }
        let swaps = self.swap_archive(profile, vehicle_id)?.swaps;
        let latest = self.latest_benefit(profile, vehicle_id)?;
        // NIO also calls six swaps a month 「终身免费换电权益(每月6次)」.
        let numbered = |perk: &NioPerk| !perk.is_away() && perk.total.is_some();
        let for_life = latest.as_ref().filter(|name| name.contains("终身"));
        let for_life = for_life.filter(|_| !perks.iter().any(numbered));
        let endless = perks.iter().find(|perk| perk.total.is_none());
        if let Some(name) = for_life.or(endless.map(|perk| &perk.name)) {
            return Ok(Some(PerkUse {
                name: name.clone(),
                count: None,
                highway_only: false,
                first: None,
                last: None,
                used: swaps.iter().filter(|swap| swap.benefit).count() as i64,
                left: None,
                other: None,
            }));
        }
        let other = latest.as_deref();
        let other = other.filter(|name| !perks.iter().any(|perk| perk.pays(Some(name))));
        let other = other.map(str::to_string);
        for perk in &mut perks {
            let since = swaps
                .iter()
                .filter(|swap| swap.benefit && swap.start_at > at);
            let since = since.filter(|swap| perk.pays(swap.covered_by.as_deref()));
            perk.used += since.count() as i64;
        }
        // The one that pays for the next swap: free anywhere comes first, as long as some are left.
        let perk = perks
            .into_iter()
            .min_by_key(|perk| (perk.left() == Some(0), perk.is_away()));
        Ok(perk.map(|perk| PerkUse {
            highway_only: perk.is_away() && latest.is_none() && highway_only(&swaps),
            left: perk.left(),
            name: perk.name,
            count: perk.total,
            first: perk.first,
            last: perk.last,
            used: perk.used,
            other,
        }))
    }

    pub fn perk_reminder(&self, profile: &str, vehicle_id: &str) -> Result<PerkReminder> {
        let saved = self.read_document(profile, vehicle_id, REMINDER)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    pub fn save_perk_reminder(
        &self,
        profile: &str,
        vehicle_id: &str,
        reminder: &PerkReminder,
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(reminder).unwrap_or_default();
        self.write_document(profile, vehicle_id, REMINDER, Some(&value), now)
    }

    pub fn swap_perks(&self, profile: &str, vehicle_id: &str) -> Result<SwapPerks> {
        let saved = self.read_document(profile, vehicle_id, LIST)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    pub fn save_swap_perks(
        &self,
        profile: &str,
        vehicle_id: &str,
        perks: &SwapPerks,
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(perks).unwrap_or_default();
        self.write_document(profile, vehicle_id, LIST, Some(&value), now)
    }

    /// Has the numbers read again with the next round, at most once in `pause`. Another thread may be
    /// saving what it read.
    pub fn want_swap_perks(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
        pause: i64,
    ) -> Result<()> {
        let tx = crate::write_tx(&self.conn)?;
        let mut saved = self.swap_perks(profile, vehicle_id)?;
        if !saved.again && now - saved.asked_at >= pause {
            saved.again = true;
            self.save_swap_perks(profile, vehicle_id, &saved, now)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// When the orders of the account were last read.
    pub fn orders_read_at(&self, profile: &str) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MAX(updated_at) FROM orders WHERE profile = ?1",
            params![profile],
            |row| row.get(0),
        )?)
    }

    /// When the car last set off, as its own state or NIO's trips say, whichever is known first.
    pub fn last_set_off(&self, profile: &str, vehicle_id: &str) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MAX(at) FROM (
               SELECT MAX(start_at) AS at FROM trip_energy
               WHERE profile = ?1 AND vehicle_id = ?2
               UNION ALL
               SELECT MAX(start_at) FROM vehicle_states
               WHERE profile = ?1 AND vehicle_id = ?2 AND state = 'driving')",
            params![profile, vehicle_id],
            |row| row.get(0),
        )?)
    }

    /// Kilometres driven from `since` until `mileage`.
    pub fn driven_since(
        &self,
        profile: &str,
        vehicle_id: &str,
        since: i64,
        mileage: f64,
    ) -> Result<f64> {
        let first: Option<f64> = self.conn.query_row(
            "SELECT MIN(mileage) FROM positions
             WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at >= ?3 AND mileage > 0",
            params![profile, vehicle_id, since],
            |row| row.get(0),
        )?;
        Ok(first.map_or(0.0, |first| mileage - first))
    }
}
