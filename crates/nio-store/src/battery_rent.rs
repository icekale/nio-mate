//! What NIO charged for a rented battery. The bills belong to the account and name the car by its
//! VIN, so they are kept together; the orders tell which car that is, also for one sold since.

use std::collections::{BTreeMap, BTreeSet};

use nio_core::energy::round2;
use nio_core::{day_bounds_from_key, local_day_key, shift_month, DAY_MS, DEFAULT_VEHICLE};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fixed_costs::{day_number, BillKind, CostKind, CostPer, FixedCost};
use crate::{Result, Store, StoreError};

/// One person has the same profile with every brand, but each brand has bills of its own.
/// ONVO's come first: for a day they were kept together with NIO's.
const DOCUMENTS: [(&str, &str); 3] = [("onvo", ONVO), ("firefly", FIREFLY), ("nio", NIO)];
pub(crate) const ONVO: &str = "battery_rent_onvo";
pub(crate) const FIREFLY: &str = "battery_rent_firefly";
pub(crate) const NIO: &str = "battery_rent";
/// A bill appears a few days before its period ends; without one this long after, the rent is over.
const LATE_DAYS: i64 = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RentBill {
    pub vin: String,
    /// First and last day of the period, `YYYY-MM-DD`.
    pub from: String,
    pub to: String,
    /// After discounts.
    pub amount: f64,
    /// Settled through the bank loan NIO calls 省钱包, which can take another amount.
    pub wallet: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RentBills {
    /// When NIO was last asked, and when it last answered.
    pub asked_at: i64,
    pub checked_at: i64,
    /// By bill number; empty for one that was cancelled or can not be read.
    pub bills: BTreeMap<String, Option<RentBill>>,
}

/// The last day of a whole period from `from` on: the 2nd up to the 1st of the next month.
fn period_end(from: &str) -> Option<i64> {
    let month = shift_month(from.get(..7)?, 1)?;
    let day: i64 = from.get(8..)?.parse().ok()?;
    let same = |day: i64| day_number(&format!("{month}-{day:02}"));
    Some((day - 3..=day).rev().find_map(same)? - 1)
}

fn document(brand: &str) -> Result<&'static str> {
    let own = DOCUMENTS.iter().find(|(name, _)| *name == brand);
    own.map(|(_, document)| *document)
        .ok_or_else(|| StoreError::Invalid(format!("{brand} 没有租电账单")))
}

fn day_key(number: i64) -> String {
    local_day_key(number * DAY_MS, 0)
}

impl RentBill {
    fn days(&self) -> Option<(i64, i64)> {
        Some((day_number(&self.from)?, day_number(&self.to)?))
    }

    /// The part on the days without a rent entered by the owner.
    fn costs(&self, kind: BillKind, entered: &[(i64, i64)]) -> Vec<FixedCost> {
        let Some((first, last)) = self.days().filter(|(first, last)| first <= last) else {
            return Vec::new();
        };
        let mut open = vec![(first, last)];
        for (from, to) in entered {
            open = open
                .into_iter()
                .flat_map(|(first, last)| [(first, last.min(from - 1)), (first.max(to + 1), last)])
                .filter(|(first, last)| first <= last)
                .collect();
            open.dedup();
        }
        let whole = (last - first + 1) as f64;
        let part = |(from, to): (i64, i64)| FixedCost {
            kind: CostKind::Battery,
            name: String::new(),
            amount: round2(self.amount * (to - from + 1) as f64 / whole),
            per: CostPer::Once,
            from: day_key(from),
            to: Some(day_key(to)),
            bill: Some(kind),
        };
        open.into_iter().map(part).collect()
    }
}

impl Store {
    pub fn rent_bills(&self, profile: &str, brand: &str) -> Result<RentBills> {
        let saved = self.read_document(profile, DEFAULT_VEHICLE, document(brand)?)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    pub fn save_rent_bills(
        &self,
        profile: &str,
        brand: &str,
        bills: &RentBills,
        now: i64,
    ) -> Result<()> {
        let value = serde_json::to_value(bills).unwrap_or_default();
        let document = document(brand)?;
        self.write_document(profile, DEFAULT_VEHICLE, document, Some(&value), now)
    }

    /// The bills of one car as costs spread over their periods, oldest first. What the owner entered
    /// for the same days counts instead.
    pub(crate) fn billed_rent(
        &self,
        profile: &str,
        vehicle_id: &str,
        entered: &[FixedCost],
    ) -> Result<Vec<FixedCost>> {
        // The bills of a brand from every account: the car may have been in another one before.
        let mut saved = Vec::new();
        for (_, document) in DOCUMENTS {
            saved.push(self.account_documents::<RentBills>(profile, document)?);
        }
        let billed = |saved: &RentBills| saved.bills.values().any(Option::is_some);
        if !saved.iter().flatten().any(billed) {
            return Ok(Vec::new());
        }
        let text = |order: &Value, field: &str| order[field].as_str().map(str::to_string);
        let orders = self.orders_for_car(profile, vehicle_id)?;
        let vins: Vec<_> = orders
            .iter()
            .filter(|order| order["vehicleId"] == vehicle_id)
            .filter_map(|order| text(order, "vinCode"))
            .collect();
        let entered: Vec<_> = entered
            .iter()
            .filter(|cost| cost.kind == CostKind::Battery)
            .filter(|cost| cost.per != CostPer::Once || cost.to.is_some())
            .filter_map(|cost| {
                let to = cost.to.as_deref().map_or(Some(i64::MAX - 1), day_number)?;
                Some((day_number(&cost.from)?, to))
            })
            .collect();
        let mut costs = Vec::new();
        let mut seen = BTreeSet::new();
        for accounts in &saved {
            let bills = accounts.iter().flat_map(|saved| {
                let bills = saved.bills.iter();
                bills.map(|(number, bill)| (number, bill, saved.checked_at))
            });
            let bills = bills.filter(|(number, ..)| seen.insert(*number));
            let bills = bills.filter_map(|(_, bill, at)| Some((bill.as_ref()?, at)));
            let mut bills: Vec<_> = bills.filter(|(bill, _)| vins.contains(&bill.vin)).collect();
            bills.sort_by(|(a, _), (b, _)| a.from.cmp(&b.from));
            for (bill, _) in &bills {
                let kind = match bill.wallet {
                    true => BillKind::Wallet,
                    false => BillKind::Billed,
                };
                costs.extend(bill.costs(kind, &entered));
            }
            if let Some(next) = bills
                .last()
                .and_then(|(last, checked_at)| next_bill(last, *checked_at))
            {
                costs.extend(next.costs(BillKind::Expected, &entered));
            }
        }
        Ok(costs)
    }
}

/// The period that has begun without a bill yet, at the price of the last one. A last period that
/// was cut short means that the rent has ended.
fn next_bill(last: &RentBill, checked_at: i64) -> Option<RentBill> {
    let (_, end) = last.days()?;
    if end < period_end(&last.from)? - 1 {
        return None;
    }
    let from = day_key(end + 1);
    let to = period_end(&from)?;
    let (_, over) = day_bounds_from_key(&day_key(to + LATE_DAYS), nio_core::SHANGHAI_OFFSET_MS)?;
    (checked_at < over).then(|| RentBill {
        from,
        to: day_key(to),
        ..last.clone()
    })
}
