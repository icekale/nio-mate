//! What each swap really cost. The order list only carries the full price, and of the benefits it
//! marks the ones away from home; the page of an order shows what was paid and with which benefit.

use std::collections::BTreeMap;

use nio_core::{EnergyKind, EnergySessionRecord, DAY_MS, DEFAULT_VEHICLE};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::energy::{is_eligible_swap_order, order_vehicle, parse_order_cost};
use crate::{Result, Store};

pub(crate) const DOCUMENT: &str = "swap_payments";
/// An order that shows no payment is asked for again after this long, this many times.
const LOOK_AGAIN_MS: i64 = DAY_MS;
const MAX_TRIES: u32 = 5;
/// The same after an error page, which may be an outage.
const AFTER_ERROR_MS: i64 = DAY_MS / 24;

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

/// Of a swap that cost less than its full price.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapDiscount {
    /// The full price.
    pub price: f64,
    /// What covered the rest, in NIO's words. The order list does not name the benefit it marks.
    pub covered_by: Option<String>,
    /// Whether that was a benefit of the owner.
    pub benefit: bool,
}

/// A session for the pages. Its costs are what was paid; the full price is only there to be shown.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PricedSession {
    #[serde(flatten)]
    pub session: EnergySessionRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount: Option<SwapDiscount>,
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

    /// The orders that are worth asking about: finished swaps with a price that the list does not
    /// mark. Newest first.
    fn priced_swaps(&self, profile: &str) -> Result<Vec<String>> {
        let orders = self.load_profile_orders(profile)?;
        let numbers = orders.iter().filter_map(|order| {
            let priced = parse_order_cost(order).is_some_and(|price| price > 0.0);
            let asked = priced && is_eligible_swap_order(order) && !marked_free(order);
            order["orderNo"].as_str().filter(|_| asked)
        });
        Ok(numbers
            .filter(|number| number.bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_string)
            .collect())
    }

    /// Those of which it is not known what was paid, unless they were asked about lately.
    pub fn unread_payments(&self, profile: &str, now: i64) -> Result<Vec<String>> {
        let saved = self.swap_payments(profile)?;
        let mut orders = self.priced_swaps(profile)?;
        orders.retain(|number| {
            saved.get(number).is_none_or(|lookup| {
                let pause = match lookup.tries {
                    0 => AFTER_ERROR_MS,
                    _ => LOOK_AGAIN_MS,
                };
                let again = lookup.tries < MAX_TRIES && now - lookup.at >= pause;
                lookup.payment.is_none() && again
            })
        });
        Ok(orders)
    }

    /// Whether NIO has not answered about some yet, for an account where it is asked.
    pub fn payments_missing(&self, profile: &str) -> Result<bool> {
        let saved = self.swap_payments(profile)?;
        let unanswered = |number: &String| saved.get(number).is_none_or(|lookup| lookup.tries == 0);
        Ok(!saved.is_empty() && self.priced_swaps(profile)?.iter().any(unanswered))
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
        let saved = self.swap_payments(profile)?;
        let tries = saved.get(order_no).map_or(0, |lookup| lookup.tries) + 1;
        self.save_lookup(profile, order_no, (payment, tries), now)
    }

    /// There was only an error page: that is no answer.
    pub fn save_payment_failed(&self, profile: &str, order_no: &str, now: i64) -> Result<()> {
        let saved = self.swap_payments(profile)?;
        let tries = saved.get(order_no).map_or(0, |lookup| lookup.tries);
        self.save_lookup(profile, order_no, (None, tries), now)
    }

    fn save_lookup(
        &self,
        profile: &str,
        order_no: &str,
        (payment, tries): (Option<SwapPayment>, u32),
        now: i64,
    ) -> Result<()> {
        let mut saved = self.swap_payments(profile)?;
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

    /// Adds the full price to the swaps of which a benefit or a coupon covered some.
    pub fn with_prices(
        &self,
        profile: &str,
        sessions: Vec<EnergySessionRecord>,
    ) -> Result<Vec<PricedSession>> {
        let payments = self.swap_payments(profile)?;
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM orders WHERE profile = ?1 AND order_no = ?2")?;
        let mut discount = |session: &EnergySessionRecord| -> Result<Option<SwapDiscount>> {
            let swap = session.kind == EnergyKind::Swap;
            let Some(number) = session.order_no.as_ref().filter(|_| swap) else {
                return Ok(None);
            };
            let order: Option<String> = stmt
                .query_row(params![profile, number], |row| row.get(0))
                .optional()?;
            let order = order.and_then(|order| serde_json::from_str(&order).ok());
            let covered = order.and_then(|order| swap_cover(&order, &payments));
            Ok(covered.map(|(price, covered_by, benefit)| SwapDiscount {
                price,
                covered_by,
                benefit,
            }))
        };
        let priced = sessions.into_iter().map(|session| {
            let discount = discount(&session)?;
            Ok(PricedSession { session, discount })
        });
        priced.collect()
    }

    /// The benefit that pays for the swaps of a car now, apart from the one the list marks. A swap
    /// that was paid in full ends it; one with the marked benefit or a coupon says nothing about it.
    pub(crate) fn latest_benefit(&self, profile: &str, vehicle_id: &str) -> Result<Option<String>> {
        let payments = self.swap_payments(profile)?;
        let orders = self.load_profile_orders(profile)?;
        let mut telling = orders
            .iter()
            .filter(|order| order_vehicle(order, vehicle_id) == Some(vehicle_id))
            .filter_map(|order| payment(&payments, order))
            .filter(|payment| payment.benefit || payment.covered_by.is_none());
        Ok(telling
            .next()
            .and_then(|payment| payment.covered_by.clone()))
    }
}
