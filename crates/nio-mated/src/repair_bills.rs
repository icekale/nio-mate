//! Reads what each finished workshop visit cost. The order list leaves the amount out; the order
//! page in NIO's app shows it, together with what the car's benefits covered.

use nio_fetch::Transport;
use nio_store::maintenance::MaintenanceBill;
use nio_store::Store;
use serde_json::Value;

use crate::nio_trips::{Reader, Stop};

const BASE_URL: &str = "https://gateway-front-external.nio.com/moat/101684/v1/";

/// Stops without a connection or a valid login; the rest follows the next time.
pub(crate) async fn read_bills<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    account: &str,
    car: &str,
    now: i64,
) {
    for order in store.unread_bills(profile, car, now).unwrap_or_default() {
        // From another account that had this car; NIO shows it to that one alone.
        if !store.has_order(account, &order).unwrap_or(false) {
            continue;
        }
        let Ok(bill) = bill(reader, &order).await else {
            return;
        };
        let _ = store.save_bill(profile, car, &order, bill, now);
    }
}

/// An order can have several parts, each settled on its own. `None` when NIO shows no amount.
async fn bill<T: Transport>(
    reader: &mut Reader<'_, T>,
    order: &str,
) -> Result<Option<MaintenanceBill>, Stop> {
    let answer = reader
        .ask(&format!("{BASE_URL}orders/{order}"), None)
        .await?;
    let blocks = answer["data"].as_array().into_iter().flatten();
    let parts: Vec<_> = blocks
        .filter(|block| block["key"] == "report")
        .filter_map(|block| block["value"]["charge_datas"].as_array())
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
        let address = format!("{BASE_URL}repair/maintenance-requirements-detail/{number}/new");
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

    struct Nio(Mutex<Vec<String>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let path = request.url.path().trim_start_matches("/moat/101684/v1/");
            let questions = ["/v1/app/bill/list", "/order/service/v3/init"];
            let read =
                request.method == "GET" || questions.iter().any(|asked| path.ends_with(asked));
            assert!(read, "{path}");
            self.0.lock().unwrap().push(path.to_string());
            let report = |parts| json!([{"key": "order_base"}, {"key": "report", "value": {"charge_datas": parts}}]);
            let data = match path {
                "orders/1" => report(json!([{"total": 404, "sub_order": "MAI1"}])),
                "orders/2" => report(json!([])),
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
        let nio = Nio(Default::default());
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
        // No amount yet, an order NIO does not show, and one that is not finished.
        assert!(["2", "3", "4"]
            .iter()
            .all(|number| of(number).cost.is_none()));
        let mut asked = nio.0.lock().unwrap().clone();
        asked.retain(|path| {
            !["vehicle", "/bill/", "/order/service/"]
                .iter()
                .any(|other| path.contains(other))
        });
        asked.sort();
        let detail = "repair/maintenance-requirements-detail/MAI1/new";
        assert_eq!(asked, ["orders/1", "orders/2", "orders/3", detail]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
