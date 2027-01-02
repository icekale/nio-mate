//! Reads what each finished workshop visit cost. The order list leaves the amount out; the order
//! page in the app shows it, together with what the car's benefits covered. The page also says when a
//! visit is over, which the list can miss.

use nio_fetch::Transport;
use nio_store::maintenance::{is_finished, MaintenanceBill};
use nio_store::Store;
use serde_json::Value;

use crate::nio_trips::{Reader, Stop};

const BASE_URL: &str = "https://gateway-front-external.nio.com/moat/101684/v1/";
/// The same service for the same page in ONVO's app (offline package 10149).
const ONVO_BASE_URL: &str = "https://gateway-front-external.nio.com/moat/1100420/v1/";
/// And in Firefly's (offline package 10621).
const FIREFLY_BASE_URL: &str = "https://gateway-front-external.nio.com/moat/2000135/v1/";

/// Stops without a connection or a valid login; the rest follows the next time.
pub(crate) async fn read_bills<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    account: &str,
    car: &str,
    now: i64,
) {
    let base = match reader.brand {
        nio_auth::Brand::Nio => BASE_URL,
        nio_auth::Brand::Onvo => ONVO_BASE_URL,
        nio_auth::Brand::Firefly => FIREFLY_BASE_URL,
    };
    for order in store.unread_bills(profile, car, now).unwrap_or_default() {
        let number = &order.order_no;
        // From another account that had this car; NIO shows it to that one alone.
        if !store.has_order(account, number).unwrap_or(false) {
            continue;
        }
        let Ok(page) = reader.ask(&format!("{base}orders/{number}"), None).await else {
            return;
        };
        if !order.finished {
            let status = blocks(&page, "order_base").find_map(|base| base["status_name"].as_str());
            let status = status.unwrap_or_default();
            let _ = store.save_visit_status(profile, car, number, status, now);
            if !is_finished(status) {
                continue;
            }
        }
        let Ok(bill) = bill(reader, base, &page).await else {
            return;
        };
        let _ = store.save_bill(profile, car, number, bill, now);
    }
}

/// An order page is a list of blocks.
fn blocks<'a>(page: &'a Value, key: &'a str) -> impl Iterator<Item = &'a Value> {
    let all = page["data"].as_array().into_iter().flatten();
    all.filter(move |block| block["key"] == key)
        .map(|block| &block["value"])
}

/// An order can have several parts, each settled on its own. `None` when NIO shows no amount.
async fn bill<T: Transport>(
    reader: &mut Reader<'_, T>,
    base: &str,
    page: &Value,
) -> Result<Option<MaintenanceBill>, Stop> {
    let parts: Vec<_> = blocks(page, "report")
        .filter_map(|report| report["charge_datas"].as_array())
        .flatten()
        .collect();
    let paid: Option<Vec<f64>> = parts.iter().map(|part| amount(&part["total"])).collect();
    let Some(paid) = paid.filter(|paid| !paid.is_empty()) else {
        return Ok(None);
    };
    let mut deducted = 0.0;
    for part in parts {
        let Some(number) = part["sub_order"].as_str() else {
            continue;
        };
        let address = format!("{base}repair/maintenance-requirements-detail/{number}/new");
        let fees = &reader.ask(&address, None).await?["data"]["charge_detail"];
        deducted += ["derate_amount", "coupon_deduction_amount"]
            .iter()
            .filter_map(|name| amount(&fees[*name]))
            .sum::<f64>();
    }
    Ok(Some(MaintenanceBill {
        paid: paid.iter().sum(),
        deducted,
    }))
}

fn amount(value: &Value) -> Option<f64> {
    let amount = value.as_f64().or_else(|| value.as_str()?.parse().ok())?;
    (amount.is_finite() && amount >= 0.0).then_some(amount)
}

#[cfg(test)]
mod tests {
    use nio_auth::SavedLogin;
    use nio_core::DAY_MS;
    use nio_fetch::{HttpRequest, HttpResponse, Transport};
    use nio_store::Store;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Mutex;

    /// The gateway of the brand, and what it was asked.
    struct Nio(&'static str, Mutex<Vec<String>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let path = request.url.path().trim_start_matches(self.0);
            let questions = ["/v1/app/bill/list", "/order/service/v3/init"];
            let read =
                request.method == "GET" || questions.iter().any(|asked| path.ends_with(asked));
            assert!(read, "{path}");
            self.1.lock().unwrap().push(path.to_string());
            let report = |parts| json!([{"key": "order_base"}, {"key": "report", "value": {"charge_datas": parts}}]);
            let data = match path {
                "orders/1" => report(json!([{"total": 404, "sub_order": "MAI1"}])),
                "orders/2" => report(json!([])),
                "orders/5" => json!([
                    {"key": "order_base", "value": {"status_name": "服务已完成"}},
                    {"key": "report", "value": {"charge_datas": [{"total": 404, "sub_order": "MAI1"}]}},
                ]),
                "repair/maintenance-requirements-detail/MAI1/new" => json!({"charge_detail": {
                    "total_hour_fee": 562.5, "total_part_fee": 478, "derate_amount": 636.5, "total": 404,
                }}),
                _ => json!(null),
            };
            let code = match data.is_null() {
                true => "internal_error",
                false => "success",
            };
            Ok(HttpResponse {
                status: 200,
                body: json!({"result_code": code, "data": data})
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn a_finished_visit_shows_what_was_paid_and_what_the_benefits_covered() {
        let dir = std::env::temp_dir().join(format!("nio-bills-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let order = |number: &str, status: &str| {
            json!({
                "orderType": "nsom_so_maintenance", "orderNo": number, "vehicleId": "a",
                "createTime": 1_760_000_000, "orderStatusName": status,
            })
        };
        let orders = [
            order("3", "服务已完成"),
            order("2", "服务已完成"),
            order("1", "服务已完成"),
            order("4", "服务进行中"),
        ];
        store.record_orders_to_db("p", &orders, 1).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let nio = Nio("/moat/101684/v1/", Default::default());
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let now = 1_760_000_000_000 + DAY_MS;
        for now in [now, now + 1] {
            let cars = ["a".to_string()];
            crate::nio_trips::read_trips(
                &nio,
                &store,
                login.clone(),
                &cars,
                None,
                &slow,
                &cancel,
                now,
            )
            .await;
        }

        let records = store.maintenance("p", "a").unwrap();
        let of = |number: &str| records.iter().find(|r| r.order_no == number).unwrap();
        let bill = of("1").bill.unwrap();
        assert_eq!((bill.paid, bill.deducted), (404.0, 636.5));
        assert_eq!(of("1").cost, Some(404.0));
        // No amount yet, an order NIO does not show, and one that NIO says nothing more about.
        assert!(["2", "3", "4"]
            .iter()
            .all(|number| of(number).cost.is_none()));
        let mut asked = nio.1.lock().unwrap().clone();
        asked.retain(|path| {
            !["vehicle", "/bill/", "/order/service/", "/equity/"]
                .iter()
                .any(|other| path.contains(other))
        });
        asked.sort();
        let detail = "repair/maintenance-requirements-detail/MAI1/new";
        assert_eq!(
            asked,
            ["orders/1", "orders/2", "orders/3", "orders/4", detail]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn an_onvo_or_firefly_visit_that_is_over_is_not_shown_as_waiting() {
        visit_that_is_over("onvo", "/moat/1100420/v1/").await;
        visit_that_is_over("firefly", "/moat/2000135/v1/").await;
    }

    async fn visit_that_is_over(brand: &str, gateway: &'static str) {
        let dir = std::env::temp_dir().join(format!("{brand}-bills-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let order = json!({
            "orderType": "nsom_so_maintenance", "orderNo": "5", "vehicleId": "a",
            "createTime": 1_760_000_000, "orderStatusName": "待接单",
        });
        store.record_orders_to_db("p", &[order], 1).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
            "brand": brand,
        }))
        .unwrap();
        let asked = Nio(gateway, Default::default());
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let (cars, now) = (["a".to_string()], 1_760_000_000_000 + DAY_MS);
        crate::nio_trips::read_trips(&asked, &store, login, &cars, None, &slow, &cancel, now).await;
        let visit = store.maintenance("p", "a").unwrap().remove(0);
        assert_eq!((&visit.status[..], visit.finished), ("服务已完成", true));
        assert_eq!(visit.cost, Some(404.0));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
