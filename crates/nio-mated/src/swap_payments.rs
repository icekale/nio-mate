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
    let orders = store.unread_payments(profile, now).unwrap_or_default();
    let mut more = orders.len() > MAX_PER_ROUND;
    let (mut found, mut in_a_row, mut broken) = (false, 0, Vec::new());
    for order in orders.iter().take(MAX_PER_ROUND) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        tokio::time::sleep(PAUSE).await;
        let (url, headers) = (format!("{ORDER_URL}{order}"), BTreeMap::new());
        let mut renewer = NoRenewer;
        let answer = client
            .fetch(&url, "GET", &headers, None, &mut renewer)
            .await;
        // Without a connection or a valid login the rest follows the next time.
        let Ok((response, body)) = answer else {
            more = false;
            break;
        };
        let body = body.filter(|body| response.status == 200 && body["result_code"].is_string());
        let payment = body.as_ref().and_then(|body| payment(&body["data"]));
        if payment.is_some() {
            (found, in_a_row) = (true, 0);
            // The service works, so the error pages were up to these orders.
            for order in broken.drain(..) {
                let _ = store.save_payment(profile, order, None, now);
            }
        } else {
            in_a_row += 1;
        }
        if body.is_some() || matches!(response.status, 400 | 404) {
            let _ = store.save_payment(profile, order, payment, now);
        } else {
            broken.push(order);
        }
        // One order may be odd; this many mean that NIO shows none now.
        if in_a_row == MAX_REFUSED {
            more = false;
            break;
        }
    }
    if found {
        // Books the orders of every car; the ones that name none belong to the car that is shown.
        let shown = login.vehicle_id.as_deref();
        let shown = shown.unwrap_or(nio_core::DEFAULT_VEHICLE);
        if let Err(err) = store.sync_swap_orders_from_db(profile, shown, now) {
            eprintln!("[nio-mated] 换电费用更新失败: {err}");
        }
    }
    more
}

/// `None` when NIO shows no payment, or it is not settled yet.
fn payment(order: &Value) -> Option<SwapPayment> {
    let paid = order["actual_price"].as_f64()?;
    if order["is_paid"] != true || !paid.is_finite() || paid < 0.0 {
        return None;
    }
    let name = |value: &Value| {
        let name = value.as_str().map(str::trim).unwrap_or_default();
        (!name.is_empty()).then(|| name.to_string())
    };
    let benefit = order["is_used_right"] == true;
    // The app names a benefit or a coupon in the same line, and the subsidy in one of its own.
    let named = name(&order["bind_pay_type"]["desc"]).or_else(|| {
        let kind = benefit.then(|| name(&order["rights_type"]));
        kind.map(|kind| kind.unwrap_or_else(|| "车主权益".to_string()))
    });
    let subsidy = name(&order["power_bonus_paid"]).map(|_| "加电补贴".to_string());
    let covered_by: Vec<_> = [named, subsidy].into_iter().flatten().collect();
    Some(SwapPayment {
        paid,
        covered_by: (!covered_by.is_empty()).then(|| covered_by.join("、")),
        benefit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_fetch::{HttpRequest, HttpResponse};
    use serde_json::json;
    use std::sync::atomic::AtomicBool;
    use std::sync::Mutex;

    /// Order 2 was covered by free swaps for life, order 3 partly by a coupon and the subsidy, the
    /// others are refused. Order 5, and while `down` every order, gets an error page.
    struct Nio {
        asked: Mutex<Vec<String>>,
        down: AtomicBool,
    }

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            assert_eq!(request.method, "GET");
            let path = request.url.path();
            let order = path.strip_prefix("/app/api/pe/v1/swap/order/").unwrap();
            self.asked.lock().unwrap().push(order.to_string());
            if order == "5" || self.down.load(Ordering::Relaxed) {
                let body = b"<html>502 Bad Gateway</html>".to_vec();
                return Ok(HttpResponse { status: 502, body });
            }
            let page = |used: bool, paid: f64, kind: &str, subsidy: Option<&str>| {
                json!({"result_code": "success", "data": {"is_paid": true, "is_used_right": used,
                    "actual_price": paid, "bind_pay_type": {"desc": kind},
                    "power_bonus_paid": subsidy}})
            };
            let body = match order {
                "2" => page(true, 0.0, "终身免费换电权益", None),
                "3" => page(false, 27.89, "5元优惠券", Some("95.00")),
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
        // Order 2 is of a car that was sold.
        let order = |number: i64| {
            let car = if number == 2 { "sold" } else { "a" };
            json!({
                "orderType": "pe_shaman_change", "orderNo": number.to_string(), "vehicleId": car,
                "priceCash": "127.89", "createTime": 1_760_000_000 + number * 86_400,
                "orderStatus": "100", "orderStatusName": "已完成", "isRight": false,
                "resourceAddress": "示例换电站",
            })
        };
        let now = 1_761_000_000_000;
        store
            .record_orders_to_db(
                "p",
                &[order(1), order(2), order(3), order(4), order(5)],
                now,
            )
            .unwrap();
        store.sync_swap_orders_from_db("p", "a", now).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
            "vehicleId": "a",
        }))
        .unwrap();
        let nio = Nio {
            asked: Default::default(),
            down: AtomicBool::new(true),
        };
        let cancel = AtomicBool::new(false);
        read_payments(&nio, &store, &login, &cancel, now).await;
        nio.down.store(false, Ordering::Relaxed);
        // The odd orders do not keep the others from being read, and wait until the next day.
        for round in [now + 1, now + 2] {
            read_payments(&nio, &store, &login, &cancel, round).await;
        }
        assert_eq!(
            *nio.asked.lock().unwrap(),
            ["5", "4", "3", "5", "4", "3", "2", "1"]
        );
        let swaps = |car: &str| store.swap_archive("p", car).unwrap().swaps;
        let costs: Vec<_> = swaps("a")
            .iter()
            .map(|swap| (swap.cost, swap.saved))
            .collect();
        let full = (Some(127.89), None);
        assert_eq!(costs, [full, (Some(27.89), Some(100.0)), full, full]);
        let partly = &swaps("a")[1];
        assert_eq!(partly.covered_by.as_deref(), Some("5元优惠券、加电补贴"));
        let free = &swaps("sold")[0];
        assert_eq!((free.cost, free.saved), (Some(0.0), Some(127.89)));
        assert_eq!(free.covered_by.as_deref(), Some("终身免费换电权益"));
        assert!(free.benefit && !partly.benefit);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
