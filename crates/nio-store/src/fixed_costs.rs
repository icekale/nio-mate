//! What a car costs whether it is driven or not: battery rent, insurance and the like. The rent is
//! read from NIO's bills, see `battery_rent.rs`; the rest is entered by the owner.

use nio_core::{day_bounds_from_key, local_day_key, shift_month, DAY_MS, SHANGHAI_OFFSET_MS};
use serde::{Deserialize, Serialize};

use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "fixed_costs";
/// Before the first NIO was sold; stops half-typed years such as 0202.
const EARLIEST: &str = "2014-01-01";
/// The next insurance may begin this long before the old one ends.
const RENEWED_DAYS: i64 = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CostKind {
    Battery,
    Insurance,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CostPer {
    Month,
    Year,
    /// Paid once: spread over the days up to `to`, or booked on `from` without one.
    Once,
}

/// Where a rent that was not entered comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BillKind {
    Billed,
    /// The bank takes the money, maybe another amount.
    Wallet,
    /// There is no bill for this period yet.
    Expected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixedCost {
    pub kind: CostKind,
    #[serde(default)]
    pub name: String,
    pub amount: f64,
    pub per: CostPer,
    /// First and last day, `YYYY-MM-DD`; without a last day it goes on.
    pub from: String,
    #[serde(default)]
    pub to: Option<String>,
    /// Set on a rent from NIO's bills; those are never saved with the entered costs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bill: Option<BillKind>,
}

/// The petrol car the owner compares with. What is left empty follows the model of the car and the
/// petrol prices of its province.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Fuel {
    pub liters_per_100_km: Option<f64>,
    pub price_per_liter: Option<f64>,
    /// Whose prices to use, when it is not the province found from the places.
    pub province: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixedCosts {
    /// The day the car was handed over.
    #[serde(default)]
    pub picked_up: Option<String>,
    pub costs: Vec<FixedCost>,
    #[serde(default)]
    pub fuel: Option<Fuel>,
}

/// The end of an insurance that nothing follows yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Ending {
    pub name: String,
    /// Its last day, `YYYY-MM-DD`, and how many days are left; 0 on the day itself.
    pub day: String,
    pub days: i64,
}

pub(crate) fn valid_day(day: &str) -> bool {
    day.len() == 10 && day >= EARLIEST && day_bounds_from_key(day, SHANGHAI_OFFSET_MS).is_some()
}

impl FixedCost {
    fn valid(&self) -> bool {
        self.amount > 0.0
            && self.amount <= 1_000_000.0
            && self.name.chars().count() <= 40
            && (self.kind != CostKind::Other || !self.name.trim().is_empty())
            && valid_day(&self.from)
            && self
                .to
                .as_ref()
                .is_none_or(|to| valid_day(to) && *to >= self.from)
    }
}

impl Fuel {
    fn valid(&self) -> bool {
        let sane = |value: Option<f64>| value.is_none_or(|value| value > 0.0 && value <= 50.0);
        let province = self.province.as_ref();
        sane(self.liters_per_100_km)
            && sane(self.price_per_liter)
            && province.is_none_or(|name| (2..=8).contains(&name.chars().count()))
    }
}

/// Days since 1970, for calendar sums only.
pub(crate) fn day_number(day: &str) -> Option<i64> {
    day_bounds_from_key(day, 0).map(|(start, _)| start / DAY_MS)
}

impl FixedCost {
    /// Where its period number `period` starts: rent by calendar month, a yearly amount on every
    /// anniversary of the first day.
    fn period_start(&self, period: i64) -> Option<i64> {
        if self.per == CostPer::Month {
            return day_number(&format!("{}-01", shift_month(self.from.get(..7)?, period)?));
        }
        let year = self.from.get(..4)?.parse::<i64>().ok()? + period;
        let same_day = format!("{year:04}{}", self.from.get(4..)?);
        // 29 February continues on 1 March.
        day_number(&same_day).or_else(|| day_number(&format!("{year:04}-03-01")))
    }

    /// The last day it is paid for, as of `today`. Without an entered one a yearly amount runs until
    /// the day before the next anniversary.
    fn paid_until(&self, today: i64) -> Option<i64> {
        if let Some(to) = &self.to {
            return day_number(to);
        }
        if self.per != CostPer::Year {
            return None;
        }
        let ends = (1..).map_while(|period| self.period_start(period));
        ends.map(|next| next - 1).find(|last| *last >= today)
    }

    /// The part that falls on the days `first` to `last`, by the rules of `fixedCostBetween` in
    /// `src/lib/fixed-costs.ts`.
    pub fn between(&self, first: &str, last: &str) -> f64 {
        let days = (day_number(&self.from), day_number(first), day_number(last));
        let (Some(from), Some(first), Some(last)) = days else {
            return 0.0;
        };
        let to = self.to.as_deref().and_then(day_number);
        let share = |begin: i64, end: i64, low: i64, high: i64| {
            (end.min(high + 1) - begin.max(low)).max(0) as f64 / (end - begin) as f64
        };
        if self.per == CostPer::Once {
            return self.amount * share(from, to.unwrap_or(from) + 1, first, last);
        }
        let (low, high) = (from.max(first), to.map_or(last, |to| to.min(last)));
        let periods = (0..).map_while(|i| self.period_start(i).zip(self.period_start(i + 1)));
        periods
            .take_while(|(begin, _)| *begin <= high)
            .map(|(begin, end)| self.amount * share(begin, end, low, high))
            .sum()
    }
}

impl Store {
    /// As entered, and the battery rent from NIO's bills for the days without an entered one.
    pub fn fixed_costs(&self, profile: &str, vehicle_id: &str) -> Result<FixedCosts> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        let mut saved: FixedCosts = saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        let billed = self.billed_rent(profile, vehicle_id, &saved.costs)?;
        saved.costs.extend(billed);
        Ok(saved)
    }

    /// The insurances that run out from today on, the first one first. One that another entry takes
    /// over from at about that time was renewed; others may simply run next to it.
    pub fn insurance_endings(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<Ending>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        let saved: FixedCosts = saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        let today = local_day_key(now, SHANGHAI_OFFSET_MS);
        let today = day_number(&today).unwrap_or_default();
        let insurances = saved.costs.iter();
        let insurances = insurances.filter(|cost| cost.kind == CostKind::Insurance);
        let known: Vec<_> = insurances
            .filter_map(|cost| Some((cost, day_number(&cost.from)?, cost.paid_until(today)?)))
            .collect();
        let mut endings: Vec<_> = known
            .iter()
            .filter(|(cost, _, last)| {
                let same = |other: &FixedCost| other.name.trim() == cost.name.trim();
                let renewed = known.iter().any(|(other, start, until)| {
                    same(other) && *start > *last - RENEWED_DAYS && *until > *last
                });
                *last >= today && !renewed
            })
            .map(|(cost, _, last)| Ending {
                name: cost.name.clone(),
                day: local_day_key(last * DAY_MS, 0),
                days: last - today,
            })
            .collect();
        endings.sort_by_key(|ending| ending.days);
        endings.dedup();
        Ok(endings)
    }

    /// Everything entered is replaced; nothing is saved when an entry is invalid.
    pub fn save_fixed_costs(
        &self,
        profile: &str,
        vehicle_id: &str,
        mut costs: FixedCosts,
        now: i64,
    ) -> Result<FixedCosts> {
        costs.costs.retain(|cost| cost.bill.is_none());
        let valid = costs.costs.len() <= 200
            && costs.costs.iter().all(FixedCost::valid)
            && costs.picked_up.as_deref().is_none_or(valid_day)
            && costs.fuel.as_ref().is_none_or(Fuel::valid);
        if !valid {
            return Err(StoreError::Invalid("固定支出信息无效".to_string()));
        }
        let value = serde_json::to_value(&costs).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)?;
        self.fixed_costs(profile, vehicle_id)
    }
}
