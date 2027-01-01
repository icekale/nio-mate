//! Charges at public chargers that were paid through an order. The order says when, where and how
//! much, but not how many kWh; that comes from the car, when this app or NIO's trips saw it.

use std::collections::BTreeSet;

use rusqlite::params;
use serde_json::Value;

use crate::energy::{epoch_ms, js_string, parse_order_cost, safe_order_location};
use crate::orders::order_no_text;
use crate::swap_payments::marked_free;
use crate::{Result, Store};

pub(crate) const ORDER_TYPE: &str = "pe_shaman";
/// An order is made when the charge starts. This app may see the car charge only on a later reading.
const NEAR_MS: i64 = 2 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChargeOrder {
    pub number: String,
    pub at: i64,
    pub cost: Option<f64>,
    pub place: Option<String>,
}

/// Several orders for one charge: it was interrupted and started again.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Paid {
    pub numbers: Option<String>,
    pub cost: Option<f64>,
    pub place: Option<String>,
}

impl Paid {
    pub fn add(&mut self, order: ChargeOrder) {
        self.numbers = Some(match self.numbers.take() {
            Some(numbers) => format!("{numbers},{}", order.number),
            None => order.number,
        });
        self.cost = match (self.cost, order.cost) {
            (Some(one), Some(other)) => Some(nio_core::round2(one + other)),
            (one, other) => one.or(other),
        };
        self.place = self.place.take().or(order.place);
    }
}

/// `None` unless the order is a charge that was paid.
fn charge_order(order: &Value) -> Option<ChargeOrder> {
    if order["orderType"] != ORDER_TYPE {
        return None;
    }
    let status = js_string(order.get("orderStatusName"));
    let open = ["取消", "终止", "未支付", "待支付"];
    let paid = js_string(order.get("orderStatus")).trim() == "3" || status.contains("已支付");
    if !paid || open.iter().any(|word| status.contains(word)) {
        return None;
    }
    let free = marked_free(order);
    Some(ChargeOrder {
        number: order_no_text(&order["orderNo"])?.trim().to_string(),
        at: epoch_ms(order.get("createTime"))?,
        cost: parse_order_cost(order).map(|price| if free { 0.0 } else { price }),
        place: Some(safe_order_location(order)).filter(|place| place != "—"),
    })
}

/// How far `at` is from a charge that lasted from `start` to `end`.
fn gap(at: i64, start: i64, end: i64) -> i64 {
    (start - at).max(at - end).max(0)
}

impl Store {
    /// The paid charges this car was named for, oldest first, whichever account paid. This is asked
    /// for with every statistic, so the database picks them out of all orders.
    pub(crate) fn charge_orders(&self, vehicle: &str) -> Result<Vec<ChargeOrder>> {
        let orders = self.load_orders(
            "SELECT json FROM orders WHERE json_valid(json) AND json ->> '$.orderType' = ?1
               AND TRIM(json ->> '$.vehicleId') = ?2 ORDER BY created_at",
            &[&ORDER_TYPE, &vehicle],
        )?;
        let mut orders: Vec<_> = orders.iter().filter_map(charge_order).collect();
        orders.sort_by_key(|order| order.at);
        let mut known = BTreeSet::new();
        orders.retain(|order| known.insert(order.number.clone()));
        Ok(orders)
    }

    /// The `charge_orders` that no recorded charge has.
    pub(crate) fn unbooked_charge_orders(
        &self,
        profile: &str,
        vehicle: &str,
    ) -> Result<Vec<ChargeOrder>> {
        let mut orders = self.charge_orders(vehicle)?;
        if orders.is_empty() {
            return Ok(orders);
        }
        let mut stmt = self.conn.prepare(
            "SELECT order_no FROM energy_sessions
             WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'charge' AND order_no IS NOT NULL",
        )?;
        let booked = stmt
            .query_map(params![profile, vehicle], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let booked: Vec<_> = booked
            .iter()
            .flat_map(|numbers| numbers.split(','))
            .collect();
        orders.retain(|order| !booked.contains(&order.number.as_str()));
        Ok(orders)
    }

    /// Gives each recorded charge what was paid for it: the orders made while the car stood there, at
    /// most two hours off. Returns whether a cost may have changed.
    pub(crate) fn book_charge_orders(
        &self,
        profile: &str,
        vehicle: &str,
        now: i64,
    ) -> Result<bool> {
        let orders = self.charge_orders(vehicle)?;
        let scope = params![profile, vehicle];
        let mut stmt = self.conn.prepare(
            "SELECT id, start_at, COALESCE(end_at, start_at), order_no, order_cost, station_name
             FROM energy_sessions WHERE profile = ?1 AND vehicle_id = ?2 AND kind = 'charge'",
        )?;
        let charges = stmt
            .query_map(scope, |row| {
                let had = Paid {
                    numbers: row.get(3)?,
                    cost: row.get(4)?,
                    place: row.get(5)?,
                };
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, had))
            })?
            .collect::<rusqlite::Result<Vec<(String, i64, i64, Paid)>>>()?;
        if orders.is_empty() && charges.iter().all(|(.., had)| had.numbers.is_none()) {
            return Ok(false);
        }
        let mut stmt = self.conn.prepare(
            "SELECT start_at FROM drives WHERE profile = ?1 AND vehicle_id = ?2
             UNION SELECT start_at FROM trip_energy WHERE profile = ?1 AND vehicle_id = ?2
             ORDER BY 1",
        )?;
        let departures = stmt
            .query_map(scope, |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        // Between the same two departures the car stood in one place.
        let stay = |at: i64| departures.partition_point(|left| *left <= at);

        let mut paid: Vec<Paid> = charges.iter().map(|_| Paid::default()).collect();
        for order in orders {
            let near = charges.iter().enumerate().filter_map(|(index, row)| {
                let off = gap(order.at, row.1, row.2);
                let same = stay(order.at) == stay(row.1) || stay(order.at) == stay(row.2);
                (off <= NEAR_MS && same).then_some((off, (order.at - row.1).abs(), index))
            });
            if let Some((.., index)) = near.min() {
                paid[index].add(order);
            }
        }
        let changed: Vec<_> = charges
            .iter()
            .zip(&paid)
            // A charge without an order may have a name from elsewhere.
            .filter(|((.., had), paid)| {
                had != *paid && (had.numbers.is_some() || paid.numbers.is_some())
            })
            .collect();
        let tx = crate::write_tx(&self.conn)?;
        // No two charges may have the same order, not even while it moves from one to the other.
        for ((id, ..), _) in &changed {
            tx.execute(
                "UPDATE energy_sessions SET order_no = NULL WHERE id = ?1",
                [id],
            )?;
        }
        for ((id, ..), paid) in &changed {
            tx.execute(
                "UPDATE energy_sessions SET order_no = ?2, order_cost = ?3, station_name = ?4,
                    updated_at = ?5 WHERE id = ?1",
                params![id, paid.numbers, paid.cost, paid.place, now],
            )?;
        }
        tx.commit()?;
        Ok(!changed.is_empty())
    }
}
