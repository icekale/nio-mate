//! Reads how many free swaps NIO's app shows for a car, and on a long drive tells the owner how many
//! are left while there is still time to choose where to swap: many of them are only valid at the
//! stations along the motorways.

use crate::fetch::last_success;
use crate::nio_trips::{Reader, Stop};
use crate::vehicle_alerts::{dispatch, DispatchOptions};
use nio_auth::Level;
use nio_core::DAY_MS;
use nio_fetch::{Transport, VehicleSnapshot};
use nio_store::swap_perk::{NioPerk, NioPerkAnswer, PerkUse};
use nio_store::Store;
use serde_json::{json, Value};
use std::path::Path;

/// What the page 「服务和权益」 of NIO's app shows.
const PERK_URL: &str = "https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/consumer/order/service/v3/init";

const HOUR_MS: i64 = 60 * 60 * 1000;
/// Far enough from empty to pass a station by.
const LOW_SOC: f64 = 40.0;
/// Only a swap or a charge brings the battery back above this.
const REFILLED_SOC: f64 = 50.0;
/// So far within three hours, a car is not in a city.
const LONG_DRIVE_KM: f64 = 100.0;
const LONG_DRIVE_MS: i64 = 3 * HOUR_MS;
/// Orders are read once a day, but the last swap may have been two hours ago.
const ORDERS_FRESH_MS: i64 = HOUR_MS;

/// Once a day.
pub(crate) async fn read_perk<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    car: &str,
    now: i64,
) {
    let Ok(saved) = store.nio_perk(profile, car) else {
        return;
    };
    if now - saved.at < DAY_MS {
        return;
    }
    let question = json!({ "vehicleId": car });
    let perk = match reader.ask_form(PERK_URL, "bizData", &question).await {
        Ok(answer) if answer["result_code"] == "success" => perk(&answer["resultData"]),
        // What was read before stays until its last day.
        Ok(_) | Err(Stop::Refused) => saved.perk,
        Err(Stop::Later) => return,
    };
    let _ = store.save_nio_perk(profile, car, &NioPerkAnswer { at: now, perk });
}

/// The benefit that is counted in swaps, or has no limit. The others are such as a home charger. Free
/// swaps for life carry no numbers; NIO's app shows them next to the ones away from home.
fn perk(data: &Value) -> Option<NioPerk> {
    let benefits = data["getConsumerInfos"].as_array()?;
    let mut perks = benefits.iter().flat_map(|benefit| {
        let rows = benefit["useDetails"].as_array().into_iter().flatten();
        rows.filter_map(move |row| counted(benefit, row))
    });
    let for_life = |name: &Value| {
        let name = name.as_str().unwrap_or_default().trim();
        (name.contains("终身") && name.contains("换电")).then(|| name.to_string())
    };
    if let Some(name) = benefits.iter().find_map(|benefit| {
        let rows = benefit["useDetails"].as_array().into_iter().flatten();
        let mut names = rows.map(|row| &row["subGoodsName"]);
        for_life(&benefit["versionName"]).or_else(|| names.find_map(for_life))
    }) {
        return Some(NioPerk {
            name,
            total: None,
            used: 0,
            first: None,
            last: None,
        });
    }
    let first = perks.next()?;
    let left = |perk: &NioPerk| perk.total.is_none_or(|total| total > perk.used);
    match left(&first) {
        true => Some(first),
        false => perks.find(left).or(Some(first)),
    }
}

fn counted(benefit: &Value, row: &Value) -> Option<NioPerk> {
    let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_string();
    let name = Some(text(&row["subGoodsName"])).filter(|name| !name.is_empty());
    let name = name.unwrap_or_else(|| text(&benefit["versionName"]));
    let swaps = ["加电", "换电"].iter().any(|word| name.contains(word));
    let unlimited = row["isUnlimited"] == true;
    // Free power can also be counted in kWh.
    let times = text(&row["useDetailDescription"]).contains('次') || text(&row["suffix"]) == "次";
    if !swaps || !(unlimited || times) {
        return None;
    }
    let count = |field: &str| row[field].as_f64().filter(|n| (0.0..1000.0).contains(n));
    let total = count("total").map(|n| n as i64);
    if !unlimited && total.is_none_or(|total| total == 0) {
        return None;
    }
    let day = |field: &str| {
        let day = benefit[field].as_str()?.get(..10)?;
        nio_core::day_bounds_from_key(day, 0).map(|_| day.to_string())
    };
    Some(NioPerk {
        name,
        total: total.filter(|_| !unlimited),
        used: count("usedTotal").unwrap_or(0.0) as i64,
        first: day("stockBeginTime"),
        last: day("stockEndTime"),
    })
}

fn message(perk: &PerkUse, left: i64, soc: f64) -> (String, String) {
    let title = format!("免费换电还剩 {left} 次");
    let mut body = format!("电量 {}%。", soc.round());
    body.push_str(if perk.highway_only {
        "免费的只能在高速服务区用，下高速去市区的站要付钱"
    } else {
        "这次可以用车主权益"
    });
    if let Some(last) = &perk.last {
        body.push_str(&format!("。这些次数 {} 到期", last.replace('-', "/")));
    }
    (title, body)
}

/// Returns whether the orders have to be read first, so the latest swap is counted.
pub(crate) fn remind(
    store: &Store,
    (profile, car): (&str, &str),
    data_dir: &Path,
    sample: &VehicleSnapshot,
    options: &DispatchOptions,
    now: i64,
) -> bool {
    let Ok(mut reminder) = store.perk_reminder(profile, car) else {
        return false;
    };
    if reminder.told && sample.soc > REFILLED_SOC {
        reminder.told = false;
        let _ = store.save_perk_reminder(profile, car, &reminder, now);
    }
    let wanted = options.rules.wants("free_swap") && options.rules.quiet_ms(now) == 0;
    if reminder.told || !wanted || sample.soc <= 0.0 || sample.soc > LOW_SOC {
        return false;
    }
    let driven = store.driven_since(profile, car, now - LONG_DRIVE_MS, sample.mileage);
    if driven.unwrap_or(0.0) < LONG_DRIVE_KM {
        return false;
    }
    let Ok(Some(perk)) = store.swap_perk(profile, car, now) else {
        return false;
    };
    // Without a limit, or with another benefit, there is nothing to save for later.
    let Some(left) = perk.left.filter(|_| perk.other.is_none()) else {
        return false;
    };
    // The first also covers the other cars of the account, the second an account without orders.
    let read_at = store.orders_read_at(profile).ok().flatten();
    let read_at = read_at.max(last_success(data_dir, "last-fetch-change.json"));
    if read_at.is_none_or(|at| now - at > ORDERS_FRESH_MS) {
        // Refused or offline: a wrong number is worse than none.
        if now - reminder.asked_at < ORDERS_FRESH_MS {
            return false;
        }
        reminder.asked_at = now;
        return store
            .save_perk_reminder(profile, car, &reminder, now)
            .is_ok();
    }
    if left == 0 {
        return false;
    }
    reminder.told = true;
    // Without that on disk it would be sent again with every sample.
    if store
        .save_perk_reminder(profile, car, &reminder, now)
        .is_ok()
    {
        let (title, body) = message(&perk, left, sample.soc);
        dispatch(data_dir, (&title, &body, Level::All), now, options);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MINUTE_MS: i64 = 60_000;
    /// 2026-10-16 10:00 in Shanghai.
    const START: i64 = 1_792_116_000_000;

    fn sample(at: i64, soc: f64, mileage: f64) -> VehicleSnapshot {
        serde_json::from_value(json!({
            "ts": at, "soc": soc, "range": 200, "actualRange": 180, "mileage": mileage,
            "lat": 30.0, "lng": 120.0, "insideTemp": 20, "outsideTemp": 10, "vehicleState": 1,
        }))
        .unwrap()
    }

    /// What is sent on a drive of `km` that ends at 38 %, when the car has `count` free swaps and
    /// used one of them.
    fn sent(count: Option<i64>, km: f64, off: &'static str) -> String {
        let dir = std::env::temp_dir().join(format!("nio-free-swap-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let order = json!({
            "orderType": "pe_shaman_change", "orderNo": "1", "vehicleId": "a", "priceCash": "100",
            "createTime": START / 1000 - 86_400, "orderStatus": "100", "orderStatusName": "已完成",
            "resourceAddress": "示例高速东山服务区", "isRight": true,
        });
        // Paid in the city, so the free ones are known to be for the motorways only.
        let mut city = order.clone();
        city["orderNo"] = json!("2");
        city["resourceAddress"] = json!("示例体育中心");
        city["isRight"] = json!(false);
        let orders = [order, city];
        let day = START - 24 * HOUR_MS;
        store.record_orders_to_db("p", &orders, day).unwrap();
        store.sync_swap_orders_from_db("p", "a", day).unwrap();
        let away = json!({"at": day, "perk": {"name": "全年异地加电", "total": count, "used": 1,
            "first": "2026-05-20", "last": "2027-05-19"}});
        let away = serde_json::from_value(away).unwrap();
        store.save_nio_perk("p", "a", &away).unwrap();
        let queue = dir.join("queue.json");
        let lookup = |key: &str| (key == "NIO_ALERT_OFF").then(|| off.to_string());
        let mut options = DispatchOptions::from_lookup(lookup);
        options.desktop_notify_file = Some(queue.clone());
        let mut asked = 0;
        for step in 0..=8 {
            let at = START + step * 10 * MINUTE_MS;
            let part = step as f64 / 6.0;
            let now = sample(at, 90.0 - 52.0 * part.min(1.0), 5000.0 + km * part);
            let position = json!({
                "profile": "p", "vehicleId": "a", "ts": at, "lat": now.lat, "lng": now.lng,
                "soc": now.soc, "mileage": now.mileage, "vehicleState": 1,
            });
            let position = serde_json::from_value(position).unwrap();
            store.record_vehicle_log(&position).unwrap();
            if remind(&store, ("p", "a"), &dir, &now, &options, at) {
                asked += 1;
                store.record_orders_to_db("p", &orders, at).unwrap();
            }
        }
        let text = std::fs::read_to_string(&queue).unwrap_or_default();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(
            asked,
            i64::from(count.is_some() && km > 100.0 && off.is_empty())
        );
        text
    }

    #[test]
    fn a_long_drive_is_told_once_how_many_free_swaps_are_left() {
        let text = sent(Some(12), 200.0, "");
        assert_eq!(text.matches("免费换电还剩 11 次").count(), 1, "{text}");
        assert!(text.contains("电量 38%。免费的只能在高速服务区用"));
        assert!(text.contains("2027/05/19 到期"));
        assert_eq!(sent(None, 200.0, ""), "", "no limit");
        assert_eq!(sent(Some(1), 200.0, ""), "", "used up");
        assert_eq!(sent(Some(12), 60.0, ""), "", "in the city");
        assert_eq!(sent(Some(12), 200.0, "free_swap"), "", "switched off");
    }

    /// Answers like the page of the benefits: a home charger, free power in kWh and free swaps.
    struct Nio(std::sync::Mutex<Vec<String>>, bool);

    impl Transport for Nio {
        async fn send(
            &self,
            request: nio_fetch::HttpRequest,
        ) -> Result<nio_fetch::HttpResponse, String> {
            let known = request.url.as_str().starts_with(PERK_URL);
            if !known {
                self.0.lock().unwrap().push(request.url.path().to_string());
            }
            let body = if known && self.1 {
                json!({"resultCode": "9999", "resultMsg": "系统异常"})
            } else if known && request.method == "POST" {
                let form = request.body.unwrap_or_default();
                self.0.lock().unwrap().push(form);
                json!({"resultCode": "0000", "resultData": {"getConsumerInfos": [
                    {"versionName": "家充桩权益", "uiType": 3, "useDetails": null},
                    {"versionName": "能量无忧", "useDetails": [{"subGoodsName": "免费加电", "total": 100.0,
                        "usedTotal": 20.5, "suffix": "度", "useDetailDescription": "已用20.5度"}]},
                    {"versionName": "异地加电权益", "stockBeginTime": "2026-05-20 11:34:16",
                        "stockEndTime": "2027-05-19 23:59:59", "useDetails": [{"subGoodsName": "全年异地加电",
                        "isUnlimited": false, "total": 12, "usedTotal": 3, "suffix": "",
                        "useDetailDescription": "每年不超过12次 已用3次"}]},
                ]}})
            } else {
                json!({"result_code": "internal_error"})
            };
            Ok(nio_fetch::HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[test]
    fn free_swaps_for_life_come_before_the_ones_away_from_home() {
        let away = json!({"versionName": "异地加电权益", "useDetails": [{"subGoodsName": "全年异地加电",
            "isUnlimited": false, "total": 12, "usedTotal": 0, "useDetailDescription": "已用0次"}]});
        let found = |benefits: Value| perk(&json!({"getConsumerInfos": benefits})).unwrap();
        let for_life = json!({"versionName": "终身免费换电", "useDetails": null});
        let both = found(json!([away, for_life]));
        assert_eq!((both.name.as_str(), both.total), ("终身免费换电", None));
        assert_eq!(found(json!([away])).total, Some(12));
    }

    #[tokio::test]
    async fn the_free_swaps_are_read_once_a_day_and_later_swaps_are_added() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        let dir = std::env::temp_dir().join(format!("nio-perk-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let order = |number: &str, at: i64, station: &str, free: bool| {
            json!({
                "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": "a",
                "priceCash": "100", "createTime": at / 1000, "orderStatus": "100",
                "orderStatusName": "已完成", "resourceAddress": station, "isRight": free,
            })
        };
        let save = |orders: &[Value]| {
            store.record_orders_to_db("p", orders, START).unwrap();
            store.sync_swap_orders_from_db("p", "a", START).unwrap();
        };
        save(&[order("1", START - DAY_MS, "示例高速东山服务区", true)]);
        let login: nio_auth::SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let nio = Nio(Default::default(), false);
        let cars = ["a".to_string()];
        for now in [START, START + HOUR_MS] {
            let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
            let login = login.clone();
            crate::nio_trips::read_trips(&nio, &store, login, &cars, None, &slow, &cancel, now)
                .await;
        }
        let mut asked = nio.0.lock().unwrap().clone();
        asked.retain(|question| question.starts_with("bizData"));
        assert_eq!(asked, ["bizData=%7B%22vehicleId%22%3A%22a%22%7D"]);

        // When that service fails, the trips are read all the same and the old numbers stay.
        let broken = Nio(Default::default(), true);
        let later = START + 25 * HOUR_MS;
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let again = login.clone();
        crate::nio_trips::read_trips(&broken, &store, again, &cars, None, &slow, &cancel, later)
            .await;
        let asked = broken.0.lock().unwrap().clone();
        assert!(
            asked.iter().any(|path| path.ends_with("/month_journeys")),
            "{asked:?}"
        );
        assert_eq!(store.nio_perk("p", "a").unwrap().at, later);
        let kept = store.swap_perk("p", "a", later).unwrap().unwrap();
        assert_eq!((kept.used, kept.left), (3, Some(9)));
        store
            .save_nio_perk(
                "p",
                "a",
                &NioPerkAnswer {
                    at: START,
                    ..store.nio_perk("p", "a").unwrap()
                },
            )
            .unwrap();
        let found = |now: i64| store.swap_perk("p", "a", now).unwrap();
        let perk = found(START).unwrap();
        assert_eq!(perk.name, "全年异地加电");
        assert_eq!((perk.used, perk.left), (3, Some(9)));
        assert_eq!(perk.last.as_deref(), Some("2027-05-19"));
        assert!(!perk.highway_only, "not clear yet");

        // Swaps after NIO was asked: a free one, and one in the city that was paid.
        save(&[
            order("2", START + 2 * HOUR_MS, "示例高速西山停车区", true),
            order("3", START + 5 * HOUR_MS, "示例体育中心", false),
        ]);
        let perk = found(START + 6 * HOUR_MS).unwrap();
        assert_eq!((perk.used, perk.left), (4, Some(8)));
        assert!(perk.highway_only);
        assert!(found(START + 300 * DAY_MS).is_none(), "the year is over");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
