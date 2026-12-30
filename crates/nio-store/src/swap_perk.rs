//! How many swaps NIO does not charge for. It is read from the benefits in NIO's app; for a car
//! whose benefits NIO does not count there, the owner can enter it.

use nio_core::{day_bounds_from_key, local_day_key, shift_month, DAY_MS, SHANGHAI_OFFSET_MS};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::fixed_costs::valid_day;
use crate::swap_archive::Swap;
use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "swap_perk";
const NIO_DOCUMENT: &str = "nio_perk";
const REMINDER: &str = "swap_perk_reminder";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PerkPer {
    Year,
    Month,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapPerk {
    /// Free swaps in one period; `None` when there is no limit.
    pub count: Option<i64>,
    /// A month is a calendar month.
    pub per: PerkPer,
    /// The day a year of it starts on, `YYYY-MM-DD`; only its month and day matter.
    #[serde(default)]
    pub from: Option<String>,
    /// Not valid at the stations in the cities.
    pub highway_only: bool,
}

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
    #[serde(flatten)]
    pub perk: SwapPerk,
    /// NIO's name for it; empty when the owner entered it.
    pub name: Option<String>,
    /// First and last day of the period; without a limit there is none.
    pub first: Option<String>,
    pub last: Option<String>,
    pub used: i64,
    pub left: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PerkReminder {
    /// Sent for the battery the car has now.
    pub told: bool,
    /// When the orders were asked for, to count the latest swap as well.
    pub asked_at: i64,
}

impl SwapPerk {
    fn valid(&self) -> bool {
        let Some(count) = self.count else {
            return true;
        };
        let dated = self.per == PerkPer::Month || self.from.as_deref().is_some_and(valid_day);
        (1..=999).contains(&count) && dated
    }

    /// The start of the period `day` is in, and of the one after it.
    fn period(&self, day: &str) -> Option<(i64, i64)> {
        let start = |day: String| Some(day_bounds_from_key(&day, SHANGHAI_OFFSET_MS)?.0);
        if self.per == PerkPer::Month {
            let month = day.get(..7)?;
            let next = shift_month(month, 1)?;
            return Some((start(format!("{month}-01"))?, start(format!("{next}-01"))?));
        }
        let from = self.from.as_deref()?;
        let year = day.get(..4)?.parse::<i64>().ok()?;
        // 29 February continues on 1 March.
        let begin = |year: i64| {
            start(format!("{year:04}{}", from.get(4..)?))
                .or_else(|| start(format!("{year:04}-03-01")))
        };
        let first = match begin(year)? {
            first if first > start(day.to_string())? => year - 1,
            _ => year,
        };
        Some((begin(first)?, begin(first + 1)?))
    }
}

/// NIO does not tell where the free swaps are valid. Clear only when all of them were on motorways
/// while others elsewhere had to be paid.
fn highway_only(swaps: &[Swap]) -> bool {
    let highway = |swap: &&Swap| {
        let name = swap.station.as_deref().unwrap_or_default();
        name.contains("服务区") || name.contains("停车区")
    };
    let mut free = swaps.iter().filter(|swap| swap.saved.is_some()).peekable();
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

    pub fn swap_perk(&self, profile: &str, vehicle_id: &str, now: i64) -> Result<Option<PerkUse>> {
        let day = |at: i64| local_day_key(at, SHANGHAI_OFFSET_MS);
        let answer = self.nio_perk(profile, vehicle_id)?;
        if let Some(perk) = answer.in_use(&day(now)) {
            let swaps = self.swap_archive(profile, vehicle_id)?.swaps;
            let since = |swap: &&Swap| swap.saved.is_some() && swap.start_at > answer.at;
            let used = perk.used + swaps.iter().filter(since).count() as i64;
            return Ok(Some(PerkUse {
                perk: SwapPerk {
                    count: perk.total,
                    per: PerkPer::Year,
                    from: None,
                    highway_only: highway_only(&swaps),
                },
                name: Some(perk.name.clone()),
                first: perk.first.clone(),
                last: perk.last.clone(),
                used,
                left: perk.total.map(|total| (total - used).max(0)),
            }));
        }
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        let perk = saved.and_then(|value| serde_json::from_value::<SwapPerk>(value).ok());
        let Some(perk) = perk else {
            return Ok(None);
        };
        let period = perk.count.and_then(|_| perk.period(&day(now)));
        let swaps = self.swap_archive(profile, vehicle_id)?.swaps;
        let used = swaps
            .iter()
            .filter(|swap| swap.saved.is_some())
            .filter(|swap| {
                period.is_none_or(|(first, next)| (first..next).contains(&swap.start_at))
            })
            .count() as i64;
        Ok(Some(PerkUse {
            name: None,
            first: period.map(|(first, _)| day(first)),
            last: period.map(|(_, next)| day(next - DAY_MS)),
            used,
            left: perk.count.map(|count| (count - used).max(0)),
            perk,
        }))
    }

    /// `None` when the car has no free swaps.
    pub fn save_swap_perk(
        &self,
        profile: &str,
        vehicle_id: &str,
        perk: Option<&SwapPerk>,
        now: i64,
    ) -> Result<()> {
        if perk.is_some_and(|perk| !perk.valid()) {
            return Err(StoreError::Invalid("免费次数或日期不正确".to_string()));
        }
        let value = perk.and_then(|perk| serde_json::to_value(perk).ok());
        self.write_document(profile, vehicle_id, DOCUMENT, value.as_ref(), now)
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
