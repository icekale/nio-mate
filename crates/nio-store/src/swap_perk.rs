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
const ENDING: &str = "swap_perks_ending";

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
    /// When NIO was asked.
    pub at: i64,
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

/// Free swaps that are left in the current period and are lost when it ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndingPerk {
    /// In NIO's words, such as `免费换电`.
    pub name: String,
    pub left: i64,
    /// Last day of the period, `YYYY-MM-DD`.
    pub last: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EndingPerks {
    /// When these numbers were read, and when NIO was last asked: it may have refused.
    pub at: i64,
    pub asked_at: i64,
    /// Whether they are to be read again before the owner is told.
    pub again: bool,
    pub perks: Vec<EndingPerk>,
    /// The [`EndingPerk::id`] of those the owner was told about.
    pub told: Vec<String>,
}

impl EndingPerk {
    /// The same name comes back with the next period. Begins with the last day.
    pub fn id(&self) -> String {
        format!("{} {}", self.last, self.name)
    }

    /// 0 on the last day, negative after it.
    pub fn days_left(&self, now: i64) -> Option<i64> {
        let today = day_number(&local_day_key(now, SHANGHAI_OFFSET_MS))?;
        Some(day_number(&self.last)? - today)
    }
}

/// Whether the benefit with a number was used. Those are the ones that the order list marks; for the
/// others, the name of the benefit has been read.
fn counted(swap: &Swap) -> bool {
    swap.benefit && swap.covered_by.is_none()
}

/// NIO does not tell where the free swaps are valid. Clear only when all of them were on motorways
/// while others elsewhere had to be paid.
fn highway_only(swaps: &[Swap]) -> bool {
    let highway = |swap: &&Swap| {
        let name = swap.station.as_deref().unwrap_or_default();
        name.contains("服务区") || name.contains("停车区")
    };
    let mut free = swaps.iter().filter(|swap| counted(swap)).peekable();
    let mut paid = swaps.iter().filter(|swap| {
        swap.station.is_some() && swap.saved.is_none() && swap.cost.is_some_and(|cost| cost > 0.0)
    });
    free.peek().is_some() && free.all(|swap| highway(&swap)) && paid.any(|swap| !highway(&swap))
}

impl NioPerkAnswer {
    fn in_use(&self, today: &str) -> Option<&NioPerk> {
        let perk = self.perk.as_ref()?;
        // Until the new period has been read, the old numbers mean nothing.
        let over = perk.last.as_deref().is_some_and(|last| last < today);
        (!over).then_some(perk)
    }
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
        let answer = self.nio_perk(profile, vehicle_id)?;
        let listed = answer.in_use(&local_day_key(now, SHANGHAI_OFFSET_MS));
        let swaps = self.swap_archive(profile, vehicle_id)?.swaps;
        let latest = self.latest_benefit(profile, vehicle_id)?;
        let for_life = latest.as_ref().filter(|name| name.contains("终身"));
        let endless = listed.filter(|perk| perk.total.is_none());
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
        let since = |swap: &&Swap| counted(swap) && swap.start_at > answer.at;
        Ok(listed.map(|perk| {
            let used = perk.used + swaps.iter().filter(since).count() as i64;
            PerkUse {
                name: perk.name.clone(),
                count: perk.total,
                highway_only: latest.is_none() && highway_only(&swaps),
                first: perk.first.clone(),
                last: perk.last.clone(),
                used,
                left: perk.total.map(|total| (total - used).max(0)),
                other: latest,
            }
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

    pub fn ending_perks(&self, profile: &str, vehicle_id: &str) -> Result<EndingPerks> {
        let saved = self.read_document(profile, vehicle_id, ENDING)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    pub fn save_ending_perks(
        &self,
        profile: &str,
        vehicle_id: &str,
        perks: &EndingPerks,
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(perks).unwrap_or_default();
        self.write_document(profile, vehicle_id, ENDING, Some(&value), now)
    }

    /// When the orders of the account were last read.
    pub fn orders_read_at(&self, profile: &str) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MAX(updated_at) FROM orders WHERE profile = ?1",
            params![profile],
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
