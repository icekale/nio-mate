//! What each swap really cost. The order list only carries the full price, and of the benefits it
//! marks the ones away from home; the page of an order shows what was paid and with which benefit.

use std::collections::BTreeMap;

use nio_core::{DAY_MS, DEFAULT_VEHICLE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::energy::{is_eligible_swap_order, order_vehicle, parse_order_cost};
use crate::{Result, Store};

const DOCUMENT: &str = "swap_payments";
/// An order that shows no payment is asked for again after this long, this many times.
const LOOK_AGAIN_MS: i64 = DAY_MS;
const MAX_TRIES: u32 = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwapPayment {
    /// In money.
    pub paid: f64,
    /// What covered the rest, in NIO's words: a benefit of the owner such as `免费换电权益`, a coupon
    /// or `加电补贴`.
    pub covered_by: Option<String>,
    /// Whether that was a benefit of the owner.
    pub benefit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PaymentLookup {
    pub(crate) payment: Option<SwapPayment>,
    tries: u32,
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

/// The full price of a swap that cost less, what covered the rest when it is known, and whether that
/// was a benefit of the owner.
pub(crate) fn swap_cover(
    order: &Value,
    payments: &SwapPayments,
) -> Option<(f64, Option<String>, bool)> {
    let price = parse_order_cost(order)?;
    match payment(payments, order) {
        Some(payment) => {
            (price > payment.paid).then(|| (price, payment.covered_by.clone(), payment.benefit))
        }
        None => marked_free(order).then_some((price, None, true)),
    }
}

impl Store {
    /// Of the whole account, like the orders: a sold car has some, too.
    pub(crate) fn swap_payments(&self, profile: &str) -> Result<SwapPayments> {
        let saved = self.read_document(profile, DEFAULT_VEHICLE, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// Orders of finished swaps with a price, of which it is not known what was paid. Newest first.
    pub fn unread_payments(&self, profile: &str, now: i64) -> Result<Vec<String>> {
        let saved = self.swap_payments(profile)?;
        let due = |number: &str| match saved.get(number) {
            None => true,
            Some(lookup) => {
                let again = lookup.tries < MAX_TRIES && now - lookup.at >= LOOK_AGAIN_MS;
                lookup.payment.is_none() && again
            }
        };
        let mut unread = Vec::new();
        for order in self.load_profile_orders(profile)? {
            let priced = parse_order_cost(&order).is_some_and(|price| price > 0.0);
            let Some(number) = order["orderNo"].as_str() else {
                continue;
            };
            let plain = number.bytes().all(|b| b.is_ascii_digit());
            if is_eligible_swap_order(&order)
                && priced
                && !marked_free(&order)
                && plain
                && due(number)
            {
                unread.push(number.to_string());
            }
        }
        Ok(unread)
    }

    /// Whether some are still to be read, for an account where they can be.
    pub fn payments_missing(&self, profile: &str, now: i64) -> Result<bool> {
        Ok(!self.swap_payments(profile)?.is_empty()
            && !self.unread_payments(profile, now)?.is_empty())
    }

    /// `None` when NIO shows no payment for the order. The costs follow with the next
    /// [`Store::sync_swap_orders_from_db`].
    pub fn save_payment(
        &self,
        profile: &str,
        order_no: &str,
        payment: Option<SwapPayment>,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.swap_payments(profile)?;
        let tries = saved.get(order_no).map_or(0, |lookup| lookup.tries) + 1;
        let lookup = PaymentLookup {
            payment,
            tries,
            at: now,
        };
        saved.insert(order_no.to_string(), lookup);
        let value = serde_json::to_value(&saved).unwrap_or_default();
        self.write_document(profile, DEFAULT_VEHICLE, DOCUMENT, Some(&value), now)
    }

    /// Adds to the orders of the list what was paid when that was less than the price.
    pub fn add_payments(&self, profile: &str, orders: &mut [Value]) -> Result<()> {
        let payments = self.swap_payments(profile)?;
        for order in orders {
            let price = parse_order_cost(order).unwrap_or(0.0);
            let found = payment(&payments, order);
            if let Some(payment) = found.filter(|payment| price > payment.paid) {
                order["payment"] = json!({"paid": payment.paid, "coveredBy": payment.covered_by});
            }
        }
        Ok(())
    }

    /// The benefit the latest swap of a car was paid with; `None` for the one the list marks.
    pub(crate) fn latest_benefit(&self, profile: &str, vehicle_id: &str) -> Result<Option<String>> {
        let payments = self.swap_payments(profile)?;
        let orders = self.load_profile_orders(profile)?;
        let mut known = orders
            .iter()
            .filter(|order| order_vehicle(order, vehicle_id) == Some(vehicle_id))
            .filter(|order| is_eligible_swap_order(order))
            .map(|order| (marked_free(order), payment(&payments, order)))
            .filter(|(marked, payment)| *marked || payment.is_some());
        let latest = known.next().and_then(|(_, payment)| payment);
        Ok(latest
            .filter(|payment| payment.benefit)
            .and_then(|payment| payment.covered_by.clone()))
    }
}
