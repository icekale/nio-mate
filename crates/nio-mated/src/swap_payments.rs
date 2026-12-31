//! Reads what each battery swap cost from its page in NIO's app. The order list names the full price
//! even when a benefit such as free swaps for life covered it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nio_auth::{SavedLogin, SessionMachine};
use nio_fetch::{SessionClient, Transport};
use nio_store::swap_payments::SwapPayment;
use nio_store::Store;
use serde_json::Value;

use crate::fetch::NoRenewer;

const ORDER_URL: &str = "https://app.nio.com/app/api/pe/v1/swap/order/";
const MAX_PER_ROUND: usize = 60;
const MAX_REFUSED: usize = 3;
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 500 });

/// With a session of its own, so a refusal here does not keep the trips from being read. `true` when
/// there are more to read right away.
pub(crate) async fn read_payments(
    transport: &impl Transport,
    store: &Store,
    login: &SavedLogin,
    cars: &[String],
    cancel: &AtomicBool,
    now: i64,
) -> bool {
    let profile = &login.profile;
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: now,
    };
    // The orders that name no car were booked on this one.
    let shown = login.vehicle_id.as_deref();
    let shown = shown.unwrap_or(nio_core::DEFAULT_VEHICLE);
    let mut left = MAX_PER_ROUND;
    let mut in_a_row = 0;
    for car in cars {
        let orders = store.unread_payments(profile, car, car == shown, now);
        let (mut saved, mut end) = (false, None);
        for order in orders.unwrap_or_default() {
            if left == 0 || cancel.load(Ordering::Relaxed) {
                end = Some(true);
                break;
            }
            left -= 1;
            tokio::time::sleep(PAUSE).await;
            let (url, headers) = (format!("{ORDER_URL}{order}"), BTreeMap::new());
            let mut renewer = NoRenewer;
            let answer = client.fetch(&url, "GET", &headers, None, &mut renewer);
            // Without a connection or a valid login the rest follows the next time.
            let Ok((_, body)) = answer.await else {
                end = Some(false);
                break;
            };
            let payment = body.and_then(|body| payment(&body["data"]));
            in_a_row = if payment.is_some() { 0 } else { in_a_row + 1 };
            saved |= payment.is_some();
            let _ = store.save_payment(profile, car, &order, payment, now);
            // One order may be odd; this many mean that NIO shows none now.
            if in_a_row == MAX_REFUSED {
                end = Some(false);
                break;
            }
        }
        if saved {
            if let Err(err) = store.sync_swap_orders_from_db(profile, shown, now) {
                eprintln!("[nio-mated] 换电费用更新失败: {err}");
            }
        }
        if let Some(more) = end {
            return more;
        }
    }
    false
}

/// `None` when NIO shows no payment, or it is not settled yet.
fn payment(order: &Value) -> Option<SwapPayment> {
    let amount = |key: &str| {
        let amount = order[key].as_f64()?;
        (amount.is_finite() && amount >= 0.0).then_some(amount)
    };
    if order["is_paid"] != true {
        return None;
    }
    let (price, paid) = (amount("origin_price")?, amount("actual_price")?);
    let name = |value: &Value| {
        let name = value.as_str().map(str::trim).unwrap_or_default();
        (!name.is_empty()).then(|| name.to_string())
    };
    // A coupon is none: then only what was paid counts.
    let benefit = (order["is_used_right"] == true).then(|| {
        // The app shows the first of them.
        name(&order["bind_pay_type"]["desc"])
            .or_else(|| name(&order["rights_type"]))
            .unwrap_or_else(|| "车主权益".to_string())
    });
    Some(SwapPayment {
        price,
        paid,
        benefit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_fetch::{HttpRequest, HttpResponse};
    use serde_json::json;
    use std::sync::Mutex;

    /// Order 2 was covered by free swaps for life, order 3 was paid, order 4 is refused.
    struct Nio(Mutex<Vec<String>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            assert_eq!(request.method, "GET");
            let path = request.url.path();
            let order = path.strip_prefix("/app/api/pe/v1/swap/order/").unwrap();
            self.0.lock().unwrap().push(order.to_string());
            let page = |used: bool, paid: f64, kind: &str| {
                json!({"result_code": "success", "data": {"is_paid": true, "is_used_right": used,
                    "origin_price": 127.89, "actual_price": paid, "bind_pay_type": {"desc": kind}}})
            };
            let body = match order {
                "2" => page(true, 0.0, "终身免费换电权益"),
                "3" => page(false, 127.89, "单次结算"),
                _ => json!({"result_code": "api_not_accessible"}),
            };
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn a_swap_costs_what_was_paid_for_it() {
        let dir = std::env::temp_dir().join(format!("nio-payments-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let order = |number: i64| {
            let car = if number == 3 { "" } else { "a" };
            json!({
                "orderType": "pe_shaman_change", "orderNo": number.to_string(), "vehicleId": car,
                "priceCash": "127.89", "createTime": 1_760_000_000 + number * 86_400,
                "orderStatus": "100", "orderStatusName": "已完成", "isRight": false,
                "resourceAddress": "示例换电站",
            })
        };
        let now = 1_761_000_000_000;
        store
            .record_orders_to_db("p", &[order(1), order(2), order(3), order(4)], now)
            .unwrap();
        store.sync_swap_orders_from_db("p", "a", now).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
            "vehicleId": "a",
        }))
        .unwrap();
        let (nio, cancel) = (Nio(Default::default()), AtomicBool::new(false));
        let cars = ["b".to_string(), "a".to_string()];
        // The refused ones do not keep the others from being read, and wait until the next day.
        for round in [now, now + 1] {
            read_payments(&nio, &store, &login, &cars, &cancel, round).await;
        }
        assert_eq!(*nio.0.lock().unwrap(), ["4", "3", "2", "1"]);
        // Order 3 names no car: it stays with the one that is shown.
        assert!(store.swap_archive("p", "b").unwrap().swaps.is_empty());
        let swaps = store.swap_archive("p", "a").unwrap().swaps;
        let costs: Vec<_> = swaps.iter().map(|swap| (swap.cost, swap.saved)).collect();
        let full = (Some(127.89), None);
        assert_eq!(costs, [full, (Some(0.0), Some(127.89)), full, full]);
        assert_eq!(swaps[1].benefit.as_deref(), Some("终身免费换电权益"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
