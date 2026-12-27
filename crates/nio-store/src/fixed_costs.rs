//! What a car costs whether it is driven or not: battery rent, insurance and the like. NIO's
//! orders carry none of these amounts, so the owner enters them.

use nio_core::{day_bounds_from_key, SHANGHAI_OFFSET_MS};
use serde::{Deserialize, Serialize};

use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "fixed_costs";
/// Before the first NIO was sold; stops half-typed years such as 0202.
const EARLIEST: &str = "2014-01-01";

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
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixedCosts {
    /// The day the car was handed over.
    #[serde(default)]
    pub picked_up: Option<String>,
    pub costs: Vec<FixedCost>,
}

fn valid_day(day: &str) -> bool {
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

impl Store {
    pub fn fixed_costs(&self, profile: &str, vehicle_id: &str) -> Result<FixedCosts> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// Everything is replaced; nothing is saved when an entry is invalid.
    pub fn save_fixed_costs(
        &self,
        profile: &str,
        vehicle_id: &str,
        costs: FixedCosts,
        now: i64,
    ) -> Result<FixedCosts> {
        let valid = costs.costs.len() <= 200
            && costs.costs.iter().all(FixedCost::valid)
            && costs.picked_up.as_deref().is_none_or(valid_day);
        if !valid {
            return Err(StoreError::Invalid("固定支出信息无效".to_string()));
        }
        let value = serde_json::to_value(&costs).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)?;
        Ok(costs)
    }
}
