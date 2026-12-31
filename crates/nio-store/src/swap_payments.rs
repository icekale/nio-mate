//! What each swap really cost. The order list only carries the full price, and of the benefits it
//! marks the ones away from home; the page of an order shows what was paid and with which benefit.

use std::collections::BTreeMap;

use nio_core::DAY_MS;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::energy::{is_eligible_swap_order, order_vehicle, parse_order_cost};
use crate::{Result, Store};

const DOCUMENT: &str = "swap_payments";
/// An order that shows no payment is asked for again after this long.
const LOOK_AGAIN_MS: i64 = DAY_MS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwapPayment {
    pub price: f64,
    pub paid: f64,
    /// In NIO's words, such as `免费换电权益`; empty when no benefit was used.
    pub benefit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PaymentLookup {
    pub(crate) payment: Option<SwapPayment>,
    at: i64,
}

/// By order number.
pub(crate) type SwapPayments = BTreeMap<String, PaymentLookup>;

fn payment<'a>(payments: &'a SwapPayments, order: &Value) -> Option<&'a SwapPayment> {
    payments.get(order["orderNo"].as_str()?)?.payment.as_ref()
}

/// The list marks these itself: it names the full price, but NIO charged nothing.
fn marked_free(order: &Value) -> bool {
    order["isRight"] == true
}

/// `None` while unknown, which is not the same as 0.
pub(crate) fn swap_cost(order: &Value, payments: &SwapPayments) -> Option<f64> {
    match payment(payments, order) {
        Some(payment) => Some(payment.paid),
        None => parse_order_cost(order).map(|price| if marked_free(order) { 0.0 } else { price }),
    }
}

/// The full price of a swap that a benefit covered, and the name of the benefit when it is known.
pub(crate) fn swap_benefit(
    order: &Value,
    payments: &SwapPayments,
) -> Option<(f64, Option<String>)> {
    match payment(payments, order) {
        Some(payment) => Some((payment.price, Some(payment.benefit.clone()?))),
        None if marked_free(order) => Some((parse_order_cost(order)?, None)),
        None => None,
    }
}

impl Store {
    pub(crate) fn swap_payments(&self, profile: &str, vehicle_id: &str) -> Result<SwapPayments> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// Orders of finished swaps with a price, of which it is not known what was paid. Newest first.
    /// `nameless` adds the orders that name no car.
    pub fn unread_payments(
        &self,
        profile: &str,
        vehicle_id: &str,
        nameless: bool,
        now: i64,
    ) -> Result<Vec<String>> {
        let owner = if nameless {
            vehicle_id
        } else {
            nio_core::DEFAULT_VEHICLE
        };
        let saved = self.swap_payments(profile, vehicle_id)?;
        let mut orders = self.load_profile_orders(profile)?;
        orders.retain(|order| {
            is_eligible_swap_order(order)
                && order_vehicle(order, owner) == Some(vehicle_id)
                && !marked_free(order)
                && parse_order_cost(order).is_some_and(|price| price > 0.0)
        });
        let numbers = orders.iter().filter_map(|order| order["orderNo"].as_str());
        let due =
            |lookup: &PaymentLookup| lookup.payment.is_none() && now - lookup.at >= LOOK_AGAIN_MS;
        Ok(numbers
            .filter(|number| number.bytes().all(|b| b.is_ascii_digit()))
            .filter(|number| saved.get(*number).is_none_or(due))
            .map(str::to_string)
            .collect())
    }

    /// `None` when NIO shows no payment for the order. The costs follow with the next
    /// [`Store::sync_swap_orders_from_db`].
    pub fn save_payment(
        &self,
        profile: &str,
        vehicle_id: &str,
        order_no: &str,
        payment: Option<SwapPayment>,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.swap_payments(profile, vehicle_id)?;
        let lookup = PaymentLookup { payment, at: now };
        saved.insert(order_no.to_string(), lookup);
        let value = serde_json::to_value(&saved).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)
    }

    /// Adds to the orders of the list what was paid when that was less than the price.
    pub fn add_payments(
        &self,
        profile: &str,
        vehicle_id: &str,
        orders: &mut [Value],
    ) -> Result<()> {
        let mut known: BTreeMap<String, SwapPayments> = BTreeMap::new();
        for order in orders {
            let Some(car) = order_vehicle(order, vehicle_id).map(str::to_string) else {
                continue;
            };
            if !known.contains_key(&car) {
                known.insert(car.clone(), self.swap_payments(profile, &car)?);
            }
            let found = payment(&known[&car], order);
            if let Some(payment) = found.filter(|payment| payment.price > payment.paid) {
                order["payment"] = json!({"paid": payment.paid, "benefit": payment.benefit});
            }
        }
        Ok(())
    }
}
