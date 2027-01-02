//! Reads the added kWh and payment together from each swap's page in the app. NIO's and ONVO's use the
//! same page (offline package 10629), each with its own gateway.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use nio_auth::{SavedLogin, SessionMachine};
use nio_fetch::{swap_order_url, SessionClient, Transport};
use nio_store::swap_payments::SwapPayment;
use nio_store::Store;
use serde_json::Value;

use crate::fetch::NoRenewer;

const MAX_PER_ROUND: usize = 60;
/// Right after the list. The rest of a first import follows with the trips.
const MAX_NEW: usize = 3;
const MAX_REFUSED: usize = 3;
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 500 });

/// The list of orders has just been read, and only names the full price. What was paid for the newest
/// swaps is read at once, not with the next round of the trips.
pub(crate) async fn read_new_details(db_dir: PathBuf, login: SavedLogin, cancel: Arc<AtomicBool>) {
    let read = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        rt.block_on(async {
            let transport = nio_fetch::ReqwestTransport::new().ok()?;
            let store = Store::open_data_dir(&db_dir).ok()?;
            let now = crate::fetch::now_ms();
            Some(read_some(&transport, &store, &login, &cancel, now, MAX_NEW).await)
        })
    });
    let _ = read.await;
}

/// `true` when there are more to read right away.
pub(crate) async fn read_swap_details(
    transport: &impl Transport,
    store: &Store,
    login: &SavedLogin,
    cancel: &AtomicBool,
    now: i64,
) -> bool {
    read_some(transport, store, login, cancel, now, MAX_PER_ROUND).await
}

/// The newest first, with a session of its own, so a refusal here does not keep the trips from being
/// read.
async fn read_some(
    transport: &impl Transport,
    store: &Store,
    login: &SavedLogin,
    cancel: &AtomicBool,
    now: i64,
    most: usize,
) -> bool {
    let profile = &login.profile;
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: now,
    };
    let orders = store.unread_swap_details(profile, now).unwrap_or_default();
    let mut more = orders.len() > most;
    let (mut new_payments, mut in_a_row) = (false, 0);
    for order in orders.iter().take(most) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        tokio::time::sleep(PAUSE).await;
        let number = &order.number;
        let (url, headers) = (swap_order_url(login.brand, number), BTreeMap::new());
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
        let saved = match body {
            Some(body) if body["result_code"] == "success" && body["data"].is_object() => {
                let data = &body["data"];
                // Marked benefits and zero-price orders already have a cost in the list.
                let paid = if order.read_payment {
                    payment(data)
                } else {
                    None
                };
                new_payments |= paid.is_some();
                in_a_row = 0;
                store.save_swap_detail(profile, number, paid, added_kwh(data), now)
            }
            refused => {
                in_a_row += 1;
                if refused.is_some() {
                    store.save_payment(profile, number, None, now)
                } else {
                    store.save_payment_failed(profile, number, now)
                }
            }
        };
        if let Err(err) = saved {
            eprintln!("[nio-mated] 换电订单详情保存失败: {err}");
            more = false;
            break;
        }
        // One order may be odd; this many mean that NIO shows none now.
        if in_a_row == MAX_REFUSED {
            more = false;
            break;
        }
    }
    if new_payments {
        // Books the orders of every car; the ones that name none belong to the car that is shown.
        let shown = login.vehicle_id.as_deref();
        let shown = shown.unwrap_or(nio_core::DEFAULT_VEHICLE);
        if let Err(err) = store.sync_swap_orders_from_db(profile, shown, now) {
            eprintln!("[nio-mated] 换电费用更新失败: {err}");
        }
    }
    more
}

/// The order's 新增电量 is signed. A replacement can have less energy than the old battery.
fn added_kwh(order: &Value) -> Option<f64> {
    let kwh = number(&order["energy"])?;
    (-200.0..=200.0).contains(&kwh).then_some(kwh)
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

/// `None` when NIO shows no payment, or it is not settled yet.
fn payment(order: &Value) -> Option<SwapPayment> {
    let paid = number(&order["actual_price"])?;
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

    /// Orders 2 and 3 have payments, 6 through 10 are used to backfill kWh alone, the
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
                    "power_bonus_paid": subsidy, "energy": 51.2}})
            };
            let body = match order {
                "2" => page(true, 0.0, "终身免费换电权益", None),
                "3" => page(false, 27.89, "5元优惠券", Some("95.00")),
                "6" => json!({"result_code": "success", "data": {"energy": "60.5"}}),
                "7" => json!({"result_code": "success", "data": {"energy": 40,
                    "is_paid": true, "actual_price": 0, "is_used_right": true}}),
                "8" => json!({"result_code": "success", "data": {"energy": 0}}),
                "9" => json!({"result_code": "success", "data": {"energy": -1.3}}),
                "10" => json!({"result_code": "success", "data": {"energy": 20, "is_paid": false}}),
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
        read_swap_details(&nio, &store, &login, &cancel, now).await;
        nio.down.store(false, Ordering::Relaxed);
        // The ones that got an error page wait for an hour, and do not hold up the others.
        assert!(store.payments_missing("p").unwrap());
        let hour = nio_core::DAY_MS / 24;
        for round in [now + 1, now + 2, now + hour, now + hour + 1] {
            read_swap_details(&nio, &store, &login, &cancel, round).await;
        }
        assert_eq!(
            *nio.asked.lock().unwrap(),
            ["5", "4", "3", "2", "1", "5", "4", "3"]
        );
        let swaps = |car: &str| store.swap_archive("p", car).unwrap().swaps;
        let costs: Vec<_> = swaps("a")
            .iter()
            .map(|swap| (swap.cost, swap.saved))
            .collect();
        let full = (Some(127.89), None);
        assert_eq!(costs, [full, (Some(27.89), Some(100.0)), full, full]);
        let partly = &swaps("a")[1];
        assert_eq!(partly.energy_kwh, Some(51.2));
        assert_eq!(partly.covered_by.as_deref(), Some("5元优惠券、加电补贴"));
        let free = &swaps("sold")[0];
        assert_eq!((free.cost, free.saved), (Some(0.0), Some(127.89)));
        assert_eq!(free.covered_by.as_deref(), Some("终身免费换电权益"));
        assert!(free.benefit && !partly.benefit);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_fresh_swap_is_asked_for_again_until_its_payment_is_settled() {
        let dir = std::env::temp_dir().join(format!("nio-fresh-swap-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let now = 1_761_000_000_000;
        // NIO does not show a payment for 10 yet. The others are older.
        let order = |number: i64, ago_min: i64| {
            json!({
                "orderType": "pe_shaman_change", "orderNo": number.to_string(), "vehicleId": "a",
                "priceCash": "57.68", "createTime": now / 1000 - ago_min * 60, "orderStatus": "100",
            })
        };
        let orders = [
            order(10, 20),
            order(7, 9000),
            order(2, 9100),
            order(6, 9200),
        ];
        store.record_orders_to_db("p", &orders, now).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
            "vehicleId": "a",
        }))
        .unwrap();
        let nio = Nio {
            asked: Default::default(),
            down: AtomicBool::new(false),
        };
        let cancel = AtomicBool::new(false);
        assert!(read_some(&nio, &store, &login, &cancel, now, MAX_NEW).await);
        assert_eq!(*nio.asked.lock().unwrap(), ["10", "7", "2"]);
        nio.asked.lock().unwrap().clear();
        store.save_payment("p", "6", None, now).unwrap();
        let (hour, minute) = (nio_core::DAY_MS / 24, 60_000);
        let mut rounds = Vec::new();
        for at in [minute, hour, hour + minute, 2 * hour, 3 * hour, 26 * hour] {
            read_swap_details(&nio, &store, &login, &cancel, now + at).await;
            let asked = std::mem::take(&mut *nio.asked.lock().unwrap());
            rounds.push(asked.contains(&"10".to_string()));
            assert!(at > 24 * hour || !asked.contains(&"6".to_string()));
        }
        assert_eq!(rounds, [false, true, false, true, false, true]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The gateway and app id of a brand: a swap that a coupon paid for altogether.
    struct Gateway(&'static str, &'static str);

    impl Transport for Gateway {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            // The rent bills, see `rent_bills.rs`.
            if request.url.path().ends_with("/v1/app/bill/list") {
                let body = br#"{"result_code": "success", "data": {}}"#.to_vec();
                return Ok(HttpResponse { status: 200, body });
            }
            let asked = (request.url.host_str().unwrap(), request.url.path());
            assert_eq!(asked, (self.0, "/app/api/pe/v1/swap/order/123"));
            let app = request.url.query_pairs().find(|(key, _)| key == "app_id");
            assert_eq!(app.unwrap().1, self.1);
            let body = json!({"result_code": "success", "data": {"is_paid": true,
                "is_used_right": false, "actual_price": "0.00", "energy": 48.6,
                "bind_pay_type": {"title": "优惠券", "desc": "换电券"}}});
            let body = body.to_string().into_bytes();
            Ok(HttpResponse { status: 200, body })
        }
    }

    #[tokio::test]
    async fn an_onvo_or_firefly_swap_that_a_coupon_paid_for_costs_nothing() {
        let onvo = Gateway("app-alps.nio.com", nio_fetch::ONVO_APP_ID);
        coupon_swap("onvo", onvo).await;
        let firefly = Gateway("app.firefly.com.cn", nio_fetch::FIREFLY_APP_ID);
        coupon_swap("firefly", firefly).await;
    }

    async fn coupon_swap(brand: &str, gateway: Gateway) {
        let dir =
            std::env::temp_dir().join(format!("{brand}-payments-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let now = 1_761_000_000_000;
        let order = json!({
            "orderType": "pe_shaman_change", "orderNo": "123", "vehicleId": "a",
            "priceCash": "88.60", "createTime": 1_760_000_000, "orderStatusName": "已完成",
        });
        let orders = std::slice::from_ref(&order);
        store.record_orders_to_db("p", orders, now).unwrap();
        store.sync_swap_orders_from_db("p", "a", now).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
            "vehicleId": "a", "brand": brand,
        }))
        .unwrap();
        let (slow, cancel) = (
            std::sync::atomic::AtomicUsize::new(0),
            AtomicBool::new(false),
        );
        // No car to ask about, so that only the swaps are read.
        crate::nio_trips::read_trips(&gateway, &store, login, &[], None, &slow, &cancel, now).await;
        let swap = &store.swap_archive("p", "a").unwrap().swaps[0];
        assert_eq!((swap.cost, swap.saved), (Some(0.0), Some(88.6)));
        assert_eq!(swap.covered_by.as_deref(), Some("换电券"));
        let mut shown = [order];
        store.add_payments("p", &mut shown).unwrap();
        let payment = json!({"paid": 0.0, "coveredBy": "换电券"});
        assert_eq!(shown[0]["payment"], payment);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn backfill_includes_sold_cars_and_free_swaps_without_replacing_payments() {
        let dir = std::env::temp_dir().join(format!("nio-order-kwh-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let now = 1_761_000_000_000;
        let orders: Vec<_> = (6..=10)
            .map(|number: i64| {
                json!({
                    "orderType": "pe_shaman_change", "orderNo": number, "orderStatus": "100",
                    "vehicleId": if number == 6 { "sold" } else { "a" },
                    "priceCash": if matches!(number, 8 | 9) { 0 } else { 30 },
                    "createTime": 1_760_000_000 + number * 86_400, "isRight": number == 7,
                })
            })
            .collect();
        // Before kWh was kept, the payment for 6 was found and 10 used up all retries.
        let legacy = json!({
            "6": {"payment": {"paid": 10, "covered_by": "优惠券", "benefit": false}, "tries": 1, "at": now},
            "10": {"payment": null, "tries": 5, "at": now},
        });
        store
            .write_document(
                "p",
                nio_core::DEFAULT_VEHICLE,
                "swap_payments",
                Some(&legacy),
                now,
            )
            .unwrap();
        for profile in ["p", "another"] {
            store.record_orders_to_db(profile, &orders, now).unwrap();
            store.sync_swap_orders_from_db(profile, "a", now).unwrap();
        }
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [], "vehicleId": "a",
        })).unwrap();
        let nio = Nio {
            asked: Default::default(),
            down: AtomicBool::new(false),
        };
        let cancel = AtomicBool::new(false);
        read_swap_details(&nio, &store, &login, &cancel, now).await;
        // A late error cannot undo a successful lookup, even if it arrives after a restart.
        drop(store);
        let store = Store::open_data_dir(&dir).unwrap();
        store.save_payment_failed("p", "6", now + 1).unwrap();
        read_swap_details(&nio, &store, &login, &cancel, now + 2 * nio_core::DAY_MS).await;
        assert_eq!(*nio.asked.lock().unwrap(), ["10", "9", "8", "7", "6"]);
        let sold = &store.swap_archive("p", "sold").unwrap().swaps[0];
        assert_eq!(
            (sold.energy_kwh, sold.cost, sold.saved),
            (Some(60.5), Some(10.0), Some(20.0))
        );
        assert_eq!(sold.covered_by.as_deref(), Some("优惠券"));
        // The same order: whoever asked, it is known what the car got. NIO tells each account itself.
        let seen = store.swap_archive("another", "sold").unwrap();
        assert_eq!(seen.swaps[0].energy_kwh, Some(60.5));
        let unread = store.unread_swap_details("another", now).unwrap();
        assert_eq!(unread.len(), 5);
        let swaps = store.swap_archive("p", "a").unwrap().swaps;
        assert!(swaps[0].benefit && swaps[0].covered_by.is_none());
        let gains: Vec<_> = swaps.iter().map(|s| s.energy_kwh).collect();
        assert_eq!(gains, [Some(40.0), Some(0.0), Some(-1.3), Some(20.0)]);
        let summary = store.summarize_energy("p", "a", None).unwrap();
        assert_eq!(summary.bucket.swap_count, 4);
        assert_eq!(summary.bucket.swap_energy_kwh, 60.0);
        assert_eq!(summary.avg_cost_per_kwh, Some(0.5));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
