//! On a long drive, tells the owner about the free swaps that are left while there is still time to
//! choose where to swap: many of them are only valid at the stations along the motorways.

use crate::fetch::last_success;
use crate::vehicle_alerts::{dispatch, DispatchOptions};
use nio_auth::Level;
use nio_fetch::VehicleSnapshot;
use nio_store::swap_perk::PerkUse;
use nio_store::Store;
use std::path::Path;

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

fn message(perk: &PerkUse, soc: f64) -> (String, String) {
    let title = match perk.left {
        Some(left) => format!("免费换电还剩 {left} 次"),
        None => "可以免费换电".to_string(),
    };
    let mut body = format!("电量 {}%。", soc.round());
    body.push_str(if perk.perk.highway_only {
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
    // The first also covers the other cars of the account, the second an account without orders.
    let read_at = store.orders_read_at(profile).ok().flatten();
    let read_at = read_at.max(last_success(data_dir, "last-fetch-change.json"));
    if perk.left.is_some() && read_at.is_none_or(|at| now - at > ORDERS_FRESH_MS) {
        // Refused or offline: a wrong number is worse than none.
        if now - reminder.asked_at < ORDERS_FRESH_MS {
            return false;
        }
        reminder.asked_at = now;
        return store
            .save_perk_reminder(profile, car, &reminder, now)
            .is_ok();
    }
    if perk.left == Some(0) {
        return false;
    }
    reminder.told = true;
    // Without that on disk it would be sent again with every sample.
    if store
        .save_perk_reminder(profile, car, &reminder, now)
        .is_ok()
    {
        let (title, body) = message(&perk, sample.soc);
        dispatch(data_dir, (&title, &body, Level::All), now, options);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_store::swap_perk::{PerkPer, SwapPerk};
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
        let orders = [order];
        let day = START - 24 * HOUR_MS;
        store.record_orders_to_db("p", &orders, day).unwrap();
        store.sync_swap_orders_from_db("p", "a", day).unwrap();
        let perk = SwapPerk {
            count,
            per: PerkPer::Year,
            from: Some("2026-05-20".to_string()),
            highway_only: true,
        };
        store.save_swap_perk("p", "a", Some(&perk), day).unwrap();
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
        assert!(sent(None, 200.0, "").contains("可以免费换电"));
        assert_eq!(sent(Some(1), 200.0, ""), "", "used up");
        assert_eq!(sent(Some(12), 60.0, ""), "", "in the city");
        assert_eq!(sent(Some(12), 200.0, "free_swap"), "", "switched off");
    }
}
