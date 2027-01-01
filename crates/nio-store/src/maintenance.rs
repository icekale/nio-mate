//! Workshop visits from the service orders. The order list does not carry the amount; it is read from
//! each order once it is finished. What the owner entered counts before it. The list can also keep a
//! visit that is over as it was at first (an ONVO owner saw that), so the order itself is asked then.

use std::collections::BTreeMap;

use nio_core::energy::round2;
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::energy::{epoch_ms, order_vehicle, parse_order_cost};
use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "maintenance_costs";
const BILLS_DOCUMENT: &str = "maintenance_bills";
const ORDER_TYPE: &str = "nsom_so_maintenance";
/// An order without an amount is asked for once a day, this many times.
const MAX_TRIES: u32 = 14;

/// What NIO charged for a visit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MaintenanceBill {
    pub paid: f64,
    /// Covered by the benefits and coupons that came with the car.
    pub deducted: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct BillLookup {
    bill: Option<MaintenanceBill>,
    tries: u32,
    at: i64,
    /// How the visit ended by its own page, such as `服务已完成`, when the list did not say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended: Option<String>,
}

pub fn is_finished(status: &str) -> bool {
    status.contains("完成")
}

/// Finished, cancelled or otherwise closed: nothing more will happen to it.
fn is_over(status: &str) -> bool {
    let ends = ["取消", "终止", "关闭", "结束"];
    is_finished(status) || ends.iter().any(|end| status.contains(end))
}

fn listed_status(order: &Value) -> String {
    text(order.get("orderStatusName")).unwrap_or_default()
}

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
    pub bill: Option<MaintenanceBill>,
}

fn text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Only when the list does not know that it is over.
fn ended(order: &Value, lookup: Option<&BillLookup>) -> Option<String> {
    let ended = lookup?.ended.as_ref()?;
    (!is_over(&listed_status(order))).then(|| ended.clone())
}

impl Store {
    /// Newest first, without cancelled orders.
    pub fn maintenance(&self, profile: &str, vehicle_id: &str) -> Result<Vec<MaintenanceRecord>> {
        let entered = self.maintenance_costs(profile, vehicle_id)?;
        let bills = self.maintenance_bills(profile, vehicle_id)?;
        let mut records = Vec::new();
        for order in self.orders_for_car(profile, vehicle_id)? {
            if order["orderType"] != ORDER_TYPE
                || order_vehicle(&order, vehicle_id) != Some(vehicle_id)
            {
                continue;
            }
            let created = epoch_ms(order.get("createTime"));
            let (Some(order_no), Some(created)) = (text(order.get("orderNo")), created) else {
                continue;
            };
            let status =
                ended(&order, bills.get(&order_no)).unwrap_or_else(|| listed_status(&order));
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
            let bill = bills.get(&order_no).and_then(|lookup| lookup.bill);
            records.push(MaintenanceRecord {
                day: local_day_key(done_at.or(due_at).unwrap_or(created), SHANGHAI_OFFSET_MS),
                items,
                shop: text(more.pointer("/dealer_info/dealer_name")),
                finished: is_finished(&status),
                status,
                cost: entered
                    .get(&order_no)
                    .copied()
                    .or(bill.map(|bill| bill.paid))
                    .or_else(|| parse_order_cost(&order).filter(|cost| *cost > 0.0)),
                bill,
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

    fn maintenance_bills(
        &self,
        profile: &str,
        vehicle_id: &str,
    ) -> Result<BTreeMap<String, BillLookup>> {
        let saved = self.read_document(profile, vehicle_id, BILLS_DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// Finished orders whose amount is unknown, and those that are not over by the list, unless they
    /// were asked for lately. Newest first.
    pub fn unread_bills(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<MaintenanceRecord>> {
        let saved = self.maintenance_bills(profile, vehicle_id)?;
        let mut orders = self.maintenance(profile, vehicle_id)?;
        orders.retain(|order| {
            let due = |lookup: &BillLookup| {
                let rested = now - lookup.at >= DAY_MS;
                let again = lookup.tries == 0 || lookup.tries < MAX_TRIES && rested;
                match order.finished {
                    true => lookup.bill.is_none() && again,
                    false => rested,
                }
            };
            let open = !is_over(&order.status);
            (order.finished || open) && saved.get(&order.order_no).is_none_or(due)
        });
        Ok(orders)
    }

    /// What the page of an order that is not over by the list says; empty when it says nothing.
    pub fn save_visit_status(
        &self,
        profile: &str,
        vehicle_id: &str,
        order_no: &str,
        status: &str,
        now: i64,
    ) -> Result<()> {
        self.save_bill_lookup(profile, vehicle_id, order_no, now, |lookup| {
            lookup.ended = is_over(status).then(|| status.trim().to_string());
        })
    }

    /// Shows in the order list how a visit ended when the list itself does not know.
    pub fn add_visit_ends(&self, orders: &mut [Value]) -> Result<()> {
        let sql = "SELECT json FROM vehicle_documents WHERE name = ?1";
        let mut stmt = self.conn.prepare(sql)?;
        let found = stmt.query_map([BILLS_DOCUMENT], |row| row.get::<_, String>(0))?;
        let mut lookups = BTreeMap::new();
        for text in found {
            let saved = serde_json::from_str::<BTreeMap<String, BillLookup>>(&text?);
            lookups.extend(saved.unwrap_or_default());
        }
        for order in orders {
            let number = text(order.get("orderNo"));
            let lookup = number.and_then(|number| lookups.get(&number));
            if let Some(ended) = ended(order, lookup) {
                order["orderStatusName"] = ended.into();
            }
        }
        Ok(())
    }

    /// `None` when NIO shows no amount for the order.
    pub fn save_bill(
        &self,
        profile: &str,
        vehicle_id: &str,
        order_no: &str,
        bill: Option<MaintenanceBill>,
        now: i64,
    ) -> Result<()> {
        self.save_bill_lookup(profile, vehicle_id, order_no, now, |lookup| {
            lookup.bill = bill;
            lookup.tries += 1;
        })
    }

    fn save_bill_lookup(
        &self,
        profile: &str,
        vehicle_id: &str,
        order_no: &str,
        now: i64,
        change: impl FnOnce(&mut BillLookup),
    ) -> Result<()> {
        let mut saved = self.maintenance_bills(profile, vehicle_id)?;
        let lookup = saved.entry(order_no.to_string()).or_default();
        lookup.at = now;
        change(lookup);
        let value = serde_json::to_value(&saved).unwrap_or_default();
        self.write_document(profile, vehicle_id, BILLS_DOCUMENT, Some(&value), now)
    }

    /// `None` clears the entered cost; NIO's amount counts again.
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
