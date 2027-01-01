//! Reads what NIO charges for rented batteries, from the bills in NIO's app. The bills are of the
//! account: they also tell about a car that was sold.

use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_fetch::Transport;
use nio_store::battery_rent::{RentBill, RentBills};
use nio_store::Store;
use serde_json::{json, Value};

use crate::nio_trips::{time_ms, Reader, Stop};

const BASE_URL: &str = "https://gateway-front-external.nio.com/moat/2000158/v1/app/bill/";
const BILL_TYPE: &str = "BaasBill";
const PAGE_SIZE: usize = 20;
/// More than thirty years of rent; stops when NIO keeps repeating a page.
const MAX_PAGES: i64 = 20;
const CANCELLED: i64 = 5;

/// Once a day. What was read before a break is kept.
pub(crate) async fn read_rent<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    brand: &str,
    now: i64,
) {
    let Ok(mut saved) = store.rent_bills(profile, brand) else {
        return;
    };
    if now - saved.asked_at < DAY_MS {
        return;
    }
    match read(reader, &mut saved).await {
        Ok(()) => (saved.asked_at, saved.checked_at) = (now, now),
        Err(Stop::Refused) => saved.asked_at = now,
        Err(Stop::Later) => {}
    }
    let _ = store.save_rent_bills(profile, brand, &saved, now);
}

async fn ask<T: Transport>(
    reader: &mut Reader<'_, T>,
    what: &str,
    question: Value,
) -> Result<Value, Stop> {
    let address = format!("{BASE_URL}{what}");
    let mut answer = reader.ask_with(&address, &question).await?;
    match answer["result_code"].as_str() {
        Some("success") => Ok(answer["data"].take()),
        _ => Err(Stop::Refused),
    }
}

async fn read<T: Transport>(reader: &mut Reader<'_, T>, saved: &mut RentBills) -> Result<(), Stop> {
    for page in 1..=MAX_PAGES {
        let question = json!({"page_num": page, "page_size": PAGE_SIZE, "bill_type": BILL_TYPE});
        let list = &ask(reader, "list", question).await?["my_monthly_bills"];
        for row in list["list"].as_array().into_iter().flatten() {
            let Some(number) = row["staging_bill_no"].as_str() else {
                continue;
            };
            if row["bill_type"] != BILL_TYPE {
                continue;
            }
            let status = row["bill_pay_status_desc"].as_str().unwrap_or_default();
            let wallet = status.contains("省钱包");
            let bill = match saved.bills.remove(number).flatten() {
                _ if row["bill_pay_status"] == CANCELLED => None,
                Some(known) if row["bill_amount"].as_f64() == Some(known.amount) => {
                    Some(RentBill { wallet, ..known })
                }
                _ => {
                    let question = json!({"staging_bill_no": number, "bill_type": BILL_TYPE});
                    let detail = ask(reader, "detail", question).await?;
                    bill(&detail).map(|bill| RentBill { wallet, ..bill })
                }
            };
            saved.bills.insert(number.to_string(), bill);
        }
        if page >= list["total_page_num"].as_i64().unwrap_or(0) {
            break;
        }
    }
    Ok(())
}

/// Leaves out the names and numbers that also stand on a bill.
fn bill(detail: &Value) -> Option<RentBill> {
    let blocks = detail["blocks"].as_array()?;
    let basic = blocks
        .iter()
        .find(|block| block["name"] == "billBasicInfo")?;
    let basic = &basic["block"];
    let day = |field: &str| {
        let at = time_ms(&basic["duration_info"][field])?;
        Some(local_day_key(at, SHANGHAI_OFFSET_MS))
    };
    let amount = basic["bill_amount"].as_f64()?;
    let bill = RentBill {
        vin: detail["app_fields"]["vin"].as_str()?.to_string(),
        from: day("begin_date")?,
        to: day("end_date")?,
        amount,
        wallet: false,
    };
    (amount.is_finite() && amount >= 0.0 && bill.from <= bill.to).then_some(bill)
}

#[cfg(test)]
mod tests {
    use nio_auth::SavedLogin;
    use nio_fetch::{HttpRequest, HttpResponse};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Mutex;

    use super::*;

    /// 2026-10-02 in Shanghai.
    const FROM: i64 = 1_790_870_400_000;
    const NOW: i64 = FROM + 61 * DAY_MS;

    struct Nio(Mutex<Vec<String>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            let question: Value =
                serde_json::from_str(request.body.as_deref().unwrap_or("{}")).unwrap();
            let number = question["staging_bill_no"].as_str().unwrap_or_default();
            let row = |number: &str, amount: f64, status: i64, text: &str| {
                json!({"staging_bill_no": number, "bill_type": "BaasBill",
                "bill_amount": amount, "bill_pay_status": status, "bill_pay_status_desc": text})
            };
            let data = match (what.as_str(), question["page_num"].as_i64()) {
                ("list", Some(1)) => json!({"my_monthly_bills": {"total_page_num": 2, "list": [
                    row("B3", 1068.0, 3, "省钱包存续期间\n以银行扣款结果为准"), row("B2", 1068.0, 5, "已取消"),
                ]}}),
                ("list", _) => {
                    json!({"my_monthly_bills": {"total_page_num": 2, "list": [row("B1", 1068.0, 3, "已付款")]}})
                }
                ("detail", _) => {
                    let from = FROM + if number == "B3" { 31 * DAY_MS } else { 0 };
                    json!({
                        "app_fields": {"vin": "VIN-a", "staging_bill_no": number},
                        "blocks": [
                            {"name": "billBasicInfo", "block": {"bill_amount": 1068, "duration_info": {
                                "begin_date": from, "end_date": from + 30 * DAY_MS - 1,
                            }}},
                            {"name": "invoiceInfo", "block": {"registration_company_name": "someone"}},
                        ],
                    })
                }
                _ => json!(null),
            };
            if request.method == "POST" {
                self.0.lock().unwrap().push(format!("{what} {number}"));
            }
            let code = if data.is_null() {
                "internal_error"
            } else {
                "success"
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
    async fn the_rent_comes_from_the_bills_and_each_is_opened_once() {
        let dir = std::env::temp_dir().join(format!("nio-rent-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let order = json!({"orderType": "nsom_so_maintenance", "orderNo": "1", "vehicleId": "a", "vinCode": "VIN-a", "createTime": 1_760_000_000});
        store.record_orders_to_db("p", &[order], 1).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let nio = Nio(Default::default());
        let (slow, cancel) = (AtomicUsize::new(0), AtomicBool::new(false));
        // Again within the day, and a day later.
        for now in [NOW, NOW + 1, NOW + DAY_MS] {
            crate::nio_trips::read_trips(
                &nio,
                &store,
                login.clone(),
                &[],
                None,
                &slow,
                &cancel,
                now,
            )
            .await;
        }

        let costs = store.fixed_costs("p", "a").unwrap().costs;
        let seen: Vec<_> = costs
            .iter()
            .map(|cost| json!([cost.from, cost.to, cost.amount, cost.bill]))
            .collect();
        let expected = [
            json!(["2026-10-02", "2026-10-31", 1068.0, "billed"]),
            json!(["2026-11-02", "2026-12-01", 1068.0, "wallet"]),
            json!(["2026-12-02", "2027-01-01", 1068.0, "expected"]),
        ];
        assert_eq!(seen, expected);
        let asked = nio.0.lock().unwrap().clone();
        assert_eq!(
            asked,
            ["list ", "detail B3", "list ", "detail B1", "list ", "list "]
        );
        let kept = store.rent_bills("p", "nio").unwrap();
        assert!(!serde_json::to_string(&kept).unwrap().contains("someone"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn each_brand_of_one_person_is_asked_for_its_own_bills() {
        let dir = std::env::temp_dir().join(format!("nio-rent-onvo-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let order = json!({"orderType": "nsom_so_maintenance", "orderNo": "1", "vehicleId": "a", "vinCode": "VIN-a", "createTime": 1_760_000_000});
        store.record_orders_to_db("p", &[order], 1).unwrap();
        let (slow, cancel) = (AtomicUsize::new(0), AtomicBool::new(false));
        // The one without bills comes first and must not use up the day of the other.
        store
            .save_rent_bills(
                "p",
                "nio",
                &RentBills {
                    asked_at: NOW,
                    ..Default::default()
                },
                NOW,
            )
            .unwrap();
        for (brand, expected) in [("nio", 0), ("onvo", 4), ("firefly", 4)] {
            let login: SavedLogin = serde_json::from_value(json!({
                "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
                "brand": brand,
            }))
            .unwrap();
            let nio = Nio(Default::default());
            crate::nio_trips::read_trips(&nio, &store, login, &[], None, &slow, &cancel, NOW + 1)
                .await;
            assert_eq!(nio.0.lock().unwrap().len(), expected, "{brand}");
        }
        let costs = store.fixed_costs("p", "a").unwrap().costs;
        assert_eq!(costs.len(), 3);
        assert_eq!(costs[0].amount, 1068.0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
