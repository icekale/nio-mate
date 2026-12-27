//! Workshop visits from the service orders, with the cost the owner entered: NIO's order list does
//! not carry the amount.

use std::collections::BTreeMap;

use nio_core::energy::round2;
use nio_core::{local_day_key, SHANGHAI_OFFSET_MS};
use serde::Serialize;
use serde_json::Value;

use crate::energy::{epoch_ms, order_vehicle, parse_order_cost};
use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "maintenance_costs";
const ORDER_TYPE: &str = "nsom_so_maintenance";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceRecord {
    pub order_no: String,
    pub day: String,
    /// What was asked for, such as a service or new tyres.
    pub items: Vec<String>,
    pub shop: Option<String>,
    pub status: String,
    pub finished: bool,
    /// `None` while unknown, which is not the same as 0.
    pub cost: Option<f64>,
}

fn text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

impl Store {
    /// Newest first, without cancelled orders.
    pub fn maintenance(&self, profile: &str, vehicle_id: &str) -> Result<Vec<MaintenanceRecord>> {
        let entered = self.maintenance_costs(profile, vehicle_id)?;
        let mut records = Vec::new();
        for order in self.load_profile_orders(profile)? {
            if order["orderType"] != ORDER_TYPE
                || order_vehicle(&order, vehicle_id) != Some(vehicle_id)
            {
                continue;
            }
            let status = text(order.get("orderStatusName")).unwrap_or_default();
            let created = epoch_ms(order.get("createTime"));
            let (Some(order_no), Some(created)) = (text(order.get("orderNo")), created) else {
                continue;
            };
            if status.contains("取消") {
                continue;
            }
            let more = &order["extendInfo"];
            let done_at = epoch_ms(more.pointer("/order_finish_info/finish_time"));
            let due_at = epoch_ms(more.get("expected_serve_time"));
            let items = more
                .pointer("/maintenance_requirement/polymerization_maintenance_requirements")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|item| text(item.get("description")))
                        .collect()
                })
                .unwrap_or_default();
            records.push(MaintenanceRecord {
                day: local_day_key(done_at.or(due_at).unwrap_or(created), SHANGHAI_OFFSET_MS),
                items,
                shop: text(more.pointer("/dealer_info/dealer_name")),
                finished: status.contains("完成"),
                status,
                cost: entered
                    .get(&order_no)
                    .copied()
                    .or_else(|| parse_order_cost(&order).filter(|cost| *cost > 0.0)),
                order_no,
            });
        }
        records.sort_by(|a, b| b.day.cmp(&a.day));
        Ok(records)
    }

    fn maintenance_costs(&self, profile: &str, vehicle_id: &str) -> Result<BTreeMap<String, f64>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// `None` clears the entered cost.
    pub fn save_maintenance_cost(
        &self,
        profile: &str,
        vehicle_id: &str,
        order_no: &str,
        cost: Option<f64>,
        now: i64,
    ) -> Result<Vec<MaintenanceRecord>> {
        let known = self.maintenance(profile, vehicle_id)?;
        let valid = cost.is_none_or(|cost| (0.0..=1_000_000.0).contains(&cost));
        if !valid || !known.iter().any(|record| record.order_no == order_no) {
            return Err(StoreError::Invalid("维保费用无效".to_string()));
        }
        let mut costs = self.maintenance_costs(profile, vehicle_id)?;
        match cost {
            Some(cost) => costs.insert(order_no.to_string(), round2(cost)),
            None => costs.remove(order_no),
        };
        let value = serde_json::to_value(&costs).unwrap_or_default();
        let value = (!costs.is_empty()).then_some(&value);
        self.write_document(profile, vehicle_id, DOCUMENT, value, now)?;
        self.maintenance(profile, vehicle_id)
    }
}
