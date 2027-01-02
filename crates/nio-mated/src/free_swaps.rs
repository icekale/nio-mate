//! Reads how many free swaps NIO's app shows for a car, and on a long drive tells the owner how many
//! are left while there is still time to choose where to swap: many of them are only valid at the
//! stations along the motorways.

use crate::fetch::orders_read_at;
use crate::nio_trips::{Reader, Stop};
use crate::vehicle_alerts::{dispatch, DispatchOptions};
use nio_auth::Level;
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_fetch::{Transport, VehicleSnapshot};
use nio_store::swap_perk::{NioPerk, PerkUse};
use nio_store::Store;
use serde_json::{json, Value};
use std::path::Path;

/// What the page 「我的权益」 of NIO's app shows.
pub(crate) const LIST_URL: &str =
    "https://gateway-front-external.nio.com/moat/2001257/n/a/equity/center/getCardEquityList";
/// What its page 「服务和权益」 shows.
const PERK_URL: &str = "https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/consumer/order/service/v3/init";

const HOUR_MS: i64 = 60 * 60 * 1000;
/// Far enough from empty to pass a station by.
const LOW_SOC: f64 = 40.0;
/// So much earlier NIO is asked how many are left.
const AHEAD_SOC: f64 = 5.0;
/// Only a swap or a charge brings the battery back above this.
const REFILLED_SOC: f64 = 50.0;
/// So far within three hours, a car is not in a city.
const LONG_DRIVE_KM: f64 = 100.0;
const LONG_DRIVE_MS: i64 = 3 * HOUR_MS;
/// The numbers are read once a day, but the last swap may have been two hours ago.
const FRESH_MS: i64 = HOUR_MS;

/// Once a day, and when a reminder wants to know.
pub(crate) async fn read_perks<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    car: &str,
    now: i64,
) {
    let Ok(mut saved) = store.swap_perks(profile, car) else {
        return;
    };
    if saved.again || now - saved.asked_at >= DAY_MS {
        let address = format!("{LIST_URL}?vehicleId={car}&accountId={}", reader.user);
        match reader.ask(&address, None).await {
            Ok(answer) if answer["result_code"] == "success" => {
                if let Some(cards) = answer["resultData"]["cardVoList"].as_array() {
                    saved.perks = cards.iter().filter_map(listed).collect();
                    saved.at = now;
                }
            }
            Ok(_) | Err(Stop::Refused) => {}
            Err(Stop::Later) => return,
        }
        saved.asked_at = now;
        saved.again = false;
        let _ = store.save_swap_perks(profile, car, &saved, now);
    }
    if now - saved.at >= DAY_MS {
        read_perk(reader, store, profile, car, now).await;
    }
}

/// Free swaps anywhere, or swaps and charging away from home. Others are such as free power in kWh.
fn listed(card: &Value) -> Option<NioPerk> {
    let name = card["equityName"].as_str()?.trim();
    let code = card["equityCode"].as_str().unwrap_or_default();
    let swaps = matches!(code, "free_battery_exchange" | "outrange_charging");
    // The app shows 1 as 「权益不可用」.
    if !(swaps || name.contains("换电")) || card["useAvailable"] == 1 {
        return None;
    }
    // NIO writes -999 when there is no limit.
    let total = card["totalAmount"].as_f64().filter(|total| *total >= 0.0);
    let total = total.map(|total| total as i64);
    let left = card["residualAmount"].as_f64().map(|left| left as i64);
    if total == Some(0) || total.is_some() && (left.is_none() || card["unitText"] != "次") {
        return None;
    }
    // The app names the dates by this: 当前周期, or 有效期 for all the time a benefit is valid. Of
    // one with a number for every month, the latter is not the day its swaps are lost.
    let of_period = match card["cardStyle"]["timeDescribeType"].as_str() {
        Some("current_cycle" | "current_month" | "current_year" | "year") => true,
        Some("period") => card["describe"]
            .as_str()
            .is_some_and(|text| !text.contains('每')),
        _ => false,
    };
    let day = |field: &str| {
        let at = card[field]
            .as_i64()
            .filter(|_| of_period && total.is_some())?;
        Some(local_day_key(at, SHANGHAI_OFFSET_MS))
    };
    Some(NioPerk {
        name: name.to_string(),
        total,
        used: total
            .zip(left)
            .map_or(0, |(total, left)| (total - left).max(0)),
        first: day("equityBeginTime"),
        last: day("equityEndTime"),
    })
}

/// Another page of NIO's app, for when the list cannot be read. Swaps of a month have not been seen
/// there. Once a day.
async fn read_perk<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    car: &str,
    now: i64,
) {
    let Ok(mut saved) = store.nio_perk(profile, car) else {
        return;
    };
    if now - saved.at.max(saved.asked_at) < DAY_MS {
        return;
    }
    let question = json!({ "vehicleId": car });
    match reader.ask_form(PERK_URL, "bizData", &question).await {
        Ok(answer) if answer["result_code"] == "success" => {
            saved.perk = perk(&answer["resultData"]);
            saved.at = now;
        }
        // What was read before stays until its last day, and so does the time: the swaps since then
        // still have to be added.
        Ok(_) | Err(Stop::Refused) => {}
        Err(Stop::Later) => return,
    }
    saved.asked_at = now;
    let _ = store.save_nio_perk(profile, car, &saved);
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
    (account, orders_dir): (&str, &Path),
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
    if reminder.told || !wanted || sample.soc <= 0.0 || sample.soc > LOW_SOC + AHEAD_SOC {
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
    // A swap or a charge may have used one since. The next round asks, which takes some minutes.
    let list = store.swap_perks(profile, car).unwrap_or_default();
    let fresh = now - list.at < FRESH_MS;
    if !fresh && now - list.asked_at >= FRESH_MS {
        let _ = store.want_swap_perks(profile, car, now, FRESH_MS);
        return false;
    }
    if sample.soc > LOW_SOC {
        return false;
    }
    if !fresh {
        // Refused: the orders show the swaps since then.
        let read_at = orders_read_at(store, account, orders_dir);
        if read_at.is_none_or(|at| now - at > FRESH_MS) {
            // Refused or offline: a wrong number is worse than none.
            if now - reminder.asked_at < FRESH_MS {
                return false;
            }
            reminder.asked_at = now;
            return store
                .save_perk_reminder(profile, car, &reminder, now)
                .is_ok();
        }
        // What paid for the latest one is read after the list of orders.
        if store.payments_missing(account).unwrap_or(true) {
            return false;
        }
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
pub(crate) mod tests {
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
        // NIO has just refused to show the list.
        let refused = nio_store::swap_perk::SwapPerks {
            asked_at: START + 60 * MINUTE_MS,
            ..Default::default()
        };
        store.save_swap_perks("p", "a", &refused, day).unwrap();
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
            if remind(&store, ("p", "a"), ("p", &dir), &dir, &now, &options, at) {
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
        let saved = store.nio_perk("p", "a").unwrap();
        assert_eq!((saved.at, saved.asked_at), (START, later));
        let kept = store.swap_perk("p", "a", later).unwrap().unwrap();
        assert_eq!((kept.used, kept.left), (3, Some(9)));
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

    /// As in the app of an owner with six swaps a month, until 2027-01-19.
    pub(crate) fn monthly(left: i64) -> Value {
        json!({"equityName": "免费换电", "equityCode": "free_battery_exchange",
            "describe": "每月共6次 已用${usedAmount}次", "unitText": "次", "totalAmount": 6,
            "usedAmount": 6 - left, "residualAmount": left, "useAvailable": 2,
            "equityBeginTime": 1_797_696_000_000_i64, "equityEndTime": 1_800_374_399_000_i64,
            "cardStyle": {"haveResidualDisc": true, "timeDescribeType": "current_cycle"}})
    }

    pub(crate) fn with(card: &Value, changes: Value) -> Value {
        let mut card = card.clone();
        for (key, value) in changes.as_object().unwrap() {
            card[key] = value.clone();
        }
        card
    }

    fn shown(card: &Value) -> String {
        listed(card).map_or_else(String::new, |perk| {
            let (left, last) = (perk.left(), perk.last.as_deref().unwrap_or("?"));
            let left = left.map_or("不限".to_string(), |left| left.to_string());
            format!("{} {left} {last}", perk.name)
        })
    }

    #[test]
    fn the_list_shows_swaps_with_a_number_and_the_day_they_are_lost() {
        let month = monthly(5);
        // Read with a real login on 2027-01-02, and the card of issue #201.
        let away = json!({"equityName": "异地加电", "equityCode": "outrange_charging",
            "describe": "每年共12次 已用${usedAmount}次", "unitText": "次", "totalAmount": 12,
            "usedAmount": 10, "residualAmount": 2, "useAvailable": 2,
            "equityBeginTime": 1_782_790_456_000_i64, "equityEndTime": 1_814_284_799_000_i64,
            "cardStyle": {"haveResidualDisc": true, "timeDescribeType": "current_cycle"}});
        let flow = json!({"equityName": "6年免费车联网", "describe": "首任车主每月可享8GB互联网车联流量",
            "unitText": "GB", "totalAmount": -999, "usedAmount": 0, "residualAmount": -999,
            "equityEndTime": 1_969_718_399_000_i64, "cardStyle": {"timeDescribeType": "period"}});
        let power = json!({"equityName": "企业优享免费充电", "describe": "共2000度 已用853.18度",
            "unitText": "度", "totalAmount": 2000, "residualAmount": 1146.82, "cardStyle": {}});
        let valet = json!({"equityName": "一键加电", "unitText": "次", "totalAmount": -999,
            "residualAmount": -999, "cardStyle": {}});
        let for_life = json!({"equityName": "终身免费换电", "totalAmount": -999,
            "residualAmount": -999, "cardStyle": {}});
        assert_eq!(shown(&month), "免费换电 5 2027-01-19");
        assert_eq!(shown(&away), "异地加电 2 2027-06-29");
        let first = listed(&month).unwrap().first;
        assert_eq!(first.as_deref(), Some("2026-12-20"));
        assert_eq!(shown(&for_life), "终身免费换电 不限 ?");
        for other in [flow, power, valet, json!(null)] {
            assert_eq!(shown(&other), "");
        }
        // NIO's pages also call six swaps a month 「终身免费换电权益(每月6次)」.
        let named = with(&month, json!({"equityName": "终身免费换电"}));
        assert_eq!(shown(&named), "终身免费换电 5 2027-01-19");

        let whole = json!({"timeDescribeType": "period"});
        let once = json!({"describe": "共6次 已用1次", "cardStyle": whole});
        for (change, expected) in [
            (once, "免费换电 5 2027-01-19"),
            (json!({"residualAmount": 0}), "免费换电 0 2027-01-19"),
            (json!({"equityEndTime": null}), "免费换电 5 ?"),
            // The end of the benefit is not the end of the month.
            (json!({"cardStyle": whole}), "免费换电 5 ?"),
            (json!({"cardStyle": {}}), "免费换电 5 ?"),
            (json!({"unitText": "度"}), ""),
            (json!({"residualAmount": null}), ""),
            (json!({"useAvailable": 1}), ""),
        ] {
            assert_eq!(shown(&with(&month, change.clone())), expected, "{change}");
        }
    }

    /// On a long drive the list is read again first: here a charge took one since the morning.
    #[test]
    fn the_swaps_of_a_month_are_told_on_a_long_drive_from_a_list_that_was_just_read() {
        let dir = std::env::temp_dir().join(format!("nio-month-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let queue = dir.join("queue.json");
        let mut options = DispatchOptions::from_lookup(|_| None);
        options.desktop_notify_file = Some(queue.clone());
        let list = |at: i64, left: i64| {
            let card = with(&monthly(left), json!({"equityEndTime": START + 9 * DAY_MS}));
            let mut list = store.swap_perks("p", "a").unwrap();
            (list.at, list.asked_at, list.again) = (at, at, false);
            list.perks = vec![listed(&card).unwrap()];
            store.save_swap_perks("p", "a", &list, at).unwrap();
        };
        list(START - 5 * HOUR_MS, 4);
        let position = json!({"profile": "p", "vehicleId": "a", "ts": START - HOUR_MS, "lat": 30.0,
            "lng": 120.0, "soc": 90.0, "mileage": 5000.0, "vehicleState": 1});
        let position = serde_json::from_value(position).unwrap();
        store.record_vehicle_log(&position).unwrap();
        let drive = |at: i64, soc: f64| {
            let now = sample(at, soc, 5150.0);
            let asked = remind(&store, ("p", "a"), ("p", &dir), &dir, &now, &options, at);
            assert!(!asked, "the orders are not needed");
            std::fs::read_to_string(&queue).unwrap_or_default()
        };
        let asks = || store.swap_perks("p", "a").unwrap().again;
        assert_eq!((drive(START - 1, 46.0), asks()), (String::new(), false));
        assert_eq!((drive(START, 44.0), asks()), (String::new(), true));
        list(START + 5 * MINUTE_MS, 3);
        assert_eq!(drive(START + 6 * MINUTE_MS, 42.0), "");
        let text = drive(START + 12 * MINUTE_MS, 40.0);
        assert!(text.contains("免费换电还剩 3 次"), "{text}");
        assert!(text.contains("这次可以用车主权益"), "{text}");
        let again = drive(START + 13 * MINUTE_MS, 39.0);
        assert_eq!(again.matches("还剩").count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The swap since the last answer used to be forgotten then.
    #[tokio::test]
    async fn a_refusal_does_not_give_a_swap_back() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        let dir = std::env::temp_dir().join(format!("nio-refused-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: nio_auth::SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let cars = ["a".to_string()];
        let left = |now: i64| store.swap_perk("p", "a", now).unwrap().unwrap().left;
        for (broken, now) in [(false, START), (true, START + 25 * HOUR_MS)] {
            let nio = Nio(Default::default(), broken);
            let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
            let login = login.clone();
            crate::nio_trips::read_trips(&nio, &store, login, &cars, None, &slow, &cancel, now)
                .await;
            let order = json!({
                "orderType": "pe_shaman_change", "orderNo": "2", "vehicleId": "a",
                "priceCash": "100", "createTime": START / 1000 + 7200, "orderStatus": "100",
                "orderStatusName": "已完成", "resourceAddress": "示例高速西山停车区", "isRight": true,
            });
            store.record_orders_to_db("p", &[order], now).unwrap();
            store.sync_swap_orders_from_db("p", "a", now).unwrap();
            assert_eq!(left(now + HOUR_MS), Some(8), "refused: {broken}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
