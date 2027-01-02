//! The added kWh and actual payment are on the same order page. The list only carries the full
//! price, and of the benefits it marks the ones away from home.

use std::collections::BTreeMap;

use nio_core::{EnergyKind, EnergySessionRecord, DAY_MS, DEFAULT_VEHICLE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::energy::{epoch_ms, is_eligible_swap_order, order_vehicle, parse_order_cost};
use crate::orders::order_no_text;
use crate::{Result, Store, StoreError};

pub(crate) const DOCUMENT: &str = "swap_payments";
/// An order that shows no payment is asked for again after this long, this many times.
const LOOK_AGAIN_MS: i64 = DAY_MS;
const MAX_TRIES: u32 = 5;
/// Right after a swap the payment may not be settled yet: the first tries follow each other sooner.
const QUICK_TRIES: u32 = 2;
/// The same after an error page, which may be an outage, and while the swap is fresh.
const SOON_MS: i64 = DAY_MS / 24;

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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
enum OrderEnergy {
    /// Earlier versions read only the payment, even if they exhausted their retries.
    #[default]
    Unread,
    /// NIO refused the request or returned an error page. Observe the usual retry delay.
    Retry,
    /// A readable order can omit the figure, or report zero or a net loss.
    Read(Option<f64>),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct PaymentLookup {
    payment: Option<SwapPayment>,
    #[serde(default)]
    energy: OrderEnergy,
    tries: u32,
    at: i64,
}

pub struct WantedSwap {
    pub number: String,
    /// Only ask for a payment when the list does not already settle it.
    pub read_payment: bool,
    ordered_at: i64,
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
    payments
        .get(&order_no_text(&order["orderNo"])?)?
        .payment
        .as_ref()
}

pub(crate) fn order_energy(payments: &SwapPayments, number: Option<&str>) -> Option<f64> {
    match payments.get(number?)?.energy {
        OrderEnergy::Read(kwh) => kwh,
        _ => None,
    }
}

/// The list marks these itself: it names the full price, but NIO charged nothing.
pub(crate) fn marked_free(order: &Value) -> bool {
    order["isRight"] == true
}

/// Whether the order counts with its full price because NIO has not said what was paid.
pub(crate) fn at_full_price(order: &Value, payments: &SwapPayments) -> bool {
    payment(payments, order).is_none()
        && !marked_free(order)
        && parse_order_cost(order).is_some_and(|price| price > 0.0)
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

    /// Of every account, because the car may have been in another one when a swap was paid. The numbers
    /// of the orders do not repeat.
    pub(crate) fn known_payments(&self, profile: &str) -> Result<SwapPayments> {
        let mut all = SwapPayments::new();
        for payments in self.account_documents::<SwapPayments>(profile, DOCUMENT)? {
            for (number, lookup) in payments {
                all.entry(number).or_insert(lookup);
            }
        }
        Ok(all)
    }

    /// All finished swaps, including free swaps and those of former cars. Newest first.
    fn swap_orders(&self, profile: &str) -> Result<Vec<WantedSwap>> {
        let orders = self.load_profile_orders(profile)?;
        let swaps = orders.iter().filter_map(|order| {
            let number = order_no_text(&order["orderNo"])?;
            if !is_eligible_swap_order(order)
                || number.is_empty()
                || !number.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            let read_payment =
                !marked_free(order) && parse_order_cost(order).is_some_and(|price| price > 0.0);
            Some(WantedSwap {
                number,
                read_payment,
                ordered_at: epoch_ms(order.get("createTime")).unwrap_or(0),
            })
        });
        Ok(swaps.collect())
    }

    /// A successful lookup settles the kWh even when the payment still needs another try.
    pub fn unread_swap_details(&self, profile: &str, now: i64) -> Result<Vec<WantedSwap>> {
        let saved = self.swap_payments(profile)?;
        let mut orders = self.swap_orders(profile)?;
        orders.retain_mut(|order| {
            let Some(lookup) = saved.get(&order.number) else {
                return true;
            };
            order.read_payment &= lookup.payment.is_none();
            if lookup.energy == OrderEnergy::Unread {
                return true;
            }
            let fresh = now - order.ordered_at < DAY_MS && lookup.tries <= QUICK_TRIES;
            let pause = if fresh || lookup.tries == 0 {
                SOON_MS
            } else {
                LOOK_AGAIN_MS
            };
            (order.read_payment || lookup.energy == OrderEnergy::Retry)
                && lookup.tries < MAX_TRIES
                && now - lookup.at >= pause
        });
        Ok(orders)
    }

    /// Whether NIO has not answered about some yet, for an account where it is asked.
    pub fn payments_missing(&self, profile: &str) -> Result<bool> {
        let saved = self.swap_payments(profile)?;
        let unanswered = |order: &WantedSwap| {
            order.read_payment
                && saved
                    .get(&order.number)
                    .is_none_or(|lookup| lookup.payment.is_none() && lookup.tries == 0)
        };
        Ok(!saved.is_empty() && self.swap_orders(profile)?.iter().any(unanswered))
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
        let energy = if payment.is_some() {
            OrderEnergy::Unread
        } else {
            OrderEnergy::Retry
        };
        self.save_lookup(profile, order_no, payment, energy, true, now)
    }

    /// NIO returned the order. The payment and the kWh can each be absent independently.
    pub fn save_swap_detail(
        &self,
        profile: &str,
        order_no: &str,
        payment: Option<SwapPayment>,
        energy_kwh: Option<f64>,
        now: i64,
    ) -> Result<()> {
        self.save_lookup(
            profile,
            order_no,
            payment,
            OrderEnergy::Read(energy_kwh),
            true,
            now,
        )
    }

    /// There was only an error page: that is no answer.
    pub fn save_payment_failed(&self, profile: &str, order_no: &str, now: i64) -> Result<()> {
        self.save_lookup(profile, order_no, None, OrderEnergy::Retry, false, now)
    }

    fn save_lookup(
        &self,
        profile: &str,
        order_no: &str,
        payment: Option<SwapPayment>,
        energy: OrderEnergy,
        answered: bool,
        now: i64,
    ) -> Result<()> {
        let tx = crate::write_tx(&self.conn)?;
        let mut saved = self.swap_payments(profile)?;
        let lookup = saved.entry(order_no.to_string()).or_default();
        // A failed backfill needs its own retry window. A successful one doesn't restart
        // payment retries for an old order that had already used them all.
        if lookup.energy == OrderEnergy::Unread && energy == OrderEnergy::Retry {
            lookup.tries = 0;
        }
        lookup.tries = lookup.tries.saturating_add(u32::from(answered));
        lookup.at = now;
        if payment.is_some() {
            lookup.payment = payment;
        }
        if !matches!(lookup.energy, OrderEnergy::Read(_))
            || matches!(energy, OrderEnergy::Read(Some(_)))
        {
            lookup.energy = energy;
        }
        let value =
            serde_json::to_value(&saved).map_err(|err| StoreError::Invalid(err.to_string()))?;
        self.write_document(profile, DEFAULT_VEHICLE, DOCUMENT, Some(&value), now)?;
        tx.commit()?;
        Ok(())
    }

    /// Adds to the orders of the list what was paid when that was less than the price.
    pub fn add_payments(&self, profile: &str, orders: &mut [Value]) -> Result<()> {
        let payments = self.known_payments(profile)?;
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
        let payments = self.known_payments(profile)?;
        let accounts = self.order_accounts(profile)?;
        let discount = |session: &EnergySessionRecord| -> Result<Option<SwapDiscount>> {
            let swap = session.kind == EnergyKind::Swap;
            let Some(number) = session.order_no.as_ref().filter(|_| swap) else {
                return Ok(None);
            };
            let order = self.order_of(&accounts, number)?;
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
        let payments = self.known_payments(profile)?;
        let orders = self.orders_for_car(profile, vehicle_id)?;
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
