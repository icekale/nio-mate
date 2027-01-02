//! Tells the owner once when free swaps are left and the month or year they are for is about to end.
//! The numbers are those of the page 「我的权益」 in NIO's app, which also lists the swaps of a month.
//! `free_swaps` reads another page, where those have not been seen.

use std::path::Path;

use nio_auth::Level;
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_fetch::Transport;
use nio_store::swap_perk::{EndingPerk, EndingPerks};
use nio_store::Store;
use serde_json::Value;

use crate::nio_trips::{Reader, Stop};
use crate::vehicle_alerts::{dispatch, DispatchOptions};

const LIST_URL: &str =
    "https://gateway-front-external.nio.com/moat/2001257/n/a/equity/center/getCardEquityList";
const HOUR_MS: i64 = 60 * 60 * 1000;
/// Enough to fit in another swap.
const DAYS_BEFORE: i64 = 3;
/// The days change at midnight, and not everyone has set quiet hours.
const FROM_HOUR: i64 = 9;

/// What is left to be told now.
fn due(saved: &EndingPerks, now: i64) -> Vec<EndingPerk> {
    let hour = (now + SHANGHAI_OFFSET_MS).rem_euclid(DAY_MS) / HOUR_MS;
    let ends = |perk: &EndingPerk| {
        let days = perk.days_left(now);
        days.is_some_and(|days| (0..=DAYS_BEFORE).contains(&days))
    };
    let perks = saved.perks.iter().filter(|_| hour >= FROM_HOUR);
    let perks = perks.filter(|perk| ends(perk) && !saved.told.contains(&perk.id()));
    perks.cloned().collect()
}

/// Once a day, and when `remind` wants to know.
pub(crate) async fn read<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    car: &str,
    now: i64,
) {
    let Ok(mut saved) = store.ending_perks(profile, car) else {
        return;
    };
    if now - saved.asked_at < DAY_MS && !saved.again {
        return;
    }
    let address = format!("{LIST_URL}?vehicleId={car}&accountId={}", reader.user);
    match reader.ask(&address, None).await {
        Ok(answer) if answer["result_code"] == "success" => {
            saved.perks = ending(&answer["resultData"]);
            saved.at = now;
        }
        Ok(_) | Err(Stop::Refused) => {}
        Err(Stop::Later) => return,
    }
    saved.asked_at = now;
    saved.again = false;
    let _ = store.save_ending_perks(profile, car, &saved, now);
}

/// Free swaps anywhere, or swaps and charging away from home. Others are such as free power in kWh.
fn is_swap(card: &Value) -> bool {
    let code = card["equityCode"].as_str().unwrap_or_default();
    let name = card["equityName"].as_str().unwrap_or_default();
    matches!(code, "free_battery_exchange" | "outrange_charging") || name.contains("换电")
}

/// The free swaps among the benefits of a car. None when some are without a limit: then there is
/// nothing to lose.
fn ending(data: &Value) -> Vec<EndingPerk> {
    let cards = data["cardVoList"].as_array().into_iter().flatten();
    // The app shows 1 as 「权益不可用」.
    let usable = |card: &&Value| is_swap(card) && card["useAvailable"] != 1;
    let swaps: Vec<_> = cards.filter(usable).collect();
    // NIO writes -999.
    let endless = |card: &&Value| card["totalAmount"].as_f64().is_none_or(|n| n < 0.0);
    if swaps.iter().any(endless) {
        return Vec::new();
    }
    swaps.into_iter().filter_map(counted).collect()
}

fn counted(card: &Value) -> Option<EndingPerk> {
    // The app names the dates by this: 当前周期, or 有效期 for all the time a benefit is valid. Of
    // one with a number for every month, the latter is not the day its swaps are lost.
    let of_period = match card["cardStyle"]["timeDescribeType"].as_str()? {
        "current_cycle" | "current_month" | "current_year" | "year" => true,
        "period" => !card["describe"].as_str()?.contains('每'),
        _ => false,
    };
    let left = card["residualAmount"].as_f64()? as i64;
    if !of_period || left <= 0 || card["unitText"] != "次" {
        return None;
    }
    Some(EndingPerk {
        name: card["equityName"].as_str()?.trim().to_string(),
        left,
        last: local_day_key(card["equityEndTime"].as_i64()?, SHANGHAI_OFFSET_MS),
    })
}

fn message(perk: &EndingPerk, now: i64) -> (String, String) {
    let when = match perk.days_left(now) {
        Some(days) if days > 0 => format!("还有 {days} 天到期"),
        _ => "今天到期".to_string(),
    };
    (
        format!("免费换电还剩 {} 次", perk.left),
        format!("「{}」{when}（{}）", perk.name, perk.last),
    )
}

pub(crate) fn remind(
    store: &Store,
    profile: &str,
    car: &str,
    data_dir: &Path,
    options: &DispatchOptions,
    now: i64,
) {
    // Whatever is still true after the quiet hours is told then.
    if !options.rules.wants("free_swap") || options.rules.quiet_ms(now) > 0 {
        return;
    }
    let Ok(mut saved) = store.ending_perks(profile, car) else {
        return;
    };
    let due = due(&saved, now);
    if due.is_empty() {
        return;
    }
    // A swap or a charge may have used one since. The next round asks; while NIO refuses, nothing is
    // told, as a wrong number is worse than none.
    if now - saved.at >= HOUR_MS {
        if now - saved.asked_at >= HOUR_MS && !saved.again {
            saved.again = true;
            let _ = store.save_ending_perks(profile, car, &saved, now);
        }
        return;
    }
    let today = local_day_key(now, SHANGHAI_OFFSET_MS);
    saved.told.retain(|told| *told >= today);
    saved.told.extend(due.iter().map(EndingPerk::id));
    // Without that on disk the same would be sent again in ten minutes.
    if store.save_ending_perks(profile, car, &saved, now).is_err() {
        return;
    }
    for perk in due {
        let (title, body) = message(&perk, now);
        dispatch(data_dir, (&title, &body, Level::All), now, options);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_fetch::{HttpRequest, HttpResponse};
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Mutex;

    const MINUTE_MS: i64 = 60_000;
    /// 2027-01-16 00:00 in Shanghai, three days before the last day of the month in `monthly`.
    const DAY: i64 = 1_800_028_800_000;

    /// As in the app of an owner with six swaps a month.
    fn monthly(left: i64) -> Value {
        json!({"equityName": "免费换电", "equityCode": "free_battery_exchange",
            "describe": "每月共6次 已用${usedAmount}次", "unitText": "次", "totalAmount": 6,
            "usedAmount": 6 - left, "residualAmount": left, "useAvailable": 2,
            "equityBeginTime": 1_797_696_000_000_i64, "equityEndTime": 1_800_374_399_000_i64,
            "cardStyle": {"haveResidualDisc": true, "timeDescribeType": "current_cycle"}})
    }

    fn with(card: &Value, changes: Value) -> Value {
        let mut card = card.clone();
        for (key, value) in changes.as_object().unwrap() {
            card[key] = value.clone();
        }
        card
    }

    /// The page of the benefits; `None` while NIO refuses.
    struct Nio {
        cards: Mutex<Option<Vec<Value>>>,
        asked: Mutex<usize>,
    }

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let body = match &*self.cards.lock().unwrap() {
                _ if !request.url.as_str().starts_with(LIST_URL) => {
                    json!({"result_code": "internal_error"})
                }
                cards => {
                    *self.asked.lock().unwrap() += 1;
                    let asked: std::collections::BTreeMap<_, _> =
                        request.url.query_pairs().collect();
                    assert_eq!((&*asked["vehicleId"], &*asked["accountId"]), ("a", "u"));
                    match cards {
                        Some(cards) => json!({"resultCode": "0000", "resultDesc": "Success",
                            "resultData": {"title": "用车权益", "cardVoList": cards}}),
                        None => json!({"resultCode": "9999", "resultDesc": "系统异常"}),
                    }
                }
            };
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    struct Owner {
        dir: PathBuf,
        store: Store,
        nio: Nio,
    }

    impl Owner {
        fn new(cards: Vec<Value>) -> Self {
            let dir =
                std::env::temp_dir().join(format!("nio-expiring-{}", nio_auth::random_uuid()));
            let nio = Nio {
                cards: Mutex::new(Some(cards)),
                asked: Mutex::new(0),
            };
            let store = Store::open_data_dir(&dir).unwrap();
            Self { dir, store, nio }
        }

        /// A round of the trips at this time and what was sent after it.
        async fn round(&self, now: i64, settings: &[(&str, &str)]) -> Vec<String> {
            let login = serde_json::from_value(json!({
                "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
            }));
            let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
            let (login, cars) = (login.unwrap(), ["a".to_string()]);
            crate::nio_trips::read_trips(
                &self.nio,
                &self.store,
                login,
                &cars,
                None,
                &slow,
                &cancel,
                now,
            )
            .await;
            let queue = self.dir.join("queue.json");
            let _ = std::fs::remove_file(&queue);
            let lookup = |key: &str| {
                let found = settings.iter().find(|(name, _)| *name == key);
                found.map(|(_, value)| value.to_string())
            };
            let mut options = DispatchOptions::from_lookup(lookup);
            options.desktop_notify_file = Some(queue.clone());
            remind(&self.store, "p", "a", &self.dir, &options, now);
            let sent = std::fs::read(&queue).unwrap_or_else(|_| b"[]".to_vec());
            let sent: Vec<Value> = serde_json::from_slice(&sent).unwrap();
            let text = |item: &Value| {
                let text = |key: &str| item[key].as_str().unwrap().to_string();
                format!("{}：{}", text("title"), text("body"))
            };
            sent.iter().map(text).collect()
        }

        /// What is sent from `from` until `until`, with a round every ten minutes.
        async fn told(
            &self,
            from: i64,
            until: i64,
            settings: &[(&str, &str)],
        ) -> Vec<(i64, String)> {
            let mut all = Vec::new();
            for now in (from..until).step_by(10 * MINUTE_MS as usize) {
                let sent = self.round(now, settings).await;
                all.extend(sent.into_iter().map(|text| ((now - DAY) / MINUTE_MS, text)));
            }
            all
        }
    }

    impl Drop for Owner {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[tokio::test]
    async fn swaps_that_are_left_are_told_once_three_days_before_the_month_ends() {
        let mut owner = Owner::new(vec![monthly(5)]);
        assert_eq!(
            owner.told(DAY - 6 * HOUR_MS, DAY + 9 * HOUR_MS, &[]).await,
            []
        );
        assert_eq!(*owner.nio.asked.lock().unwrap(), 1, "once a day until then");
        // One was used since the numbers were read.
        *owner.nio.cards.lock().unwrap() = Some(vec![monthly(4)]);
        let text = "免费换电还剩 4 次：「免费换电」还有 3 天到期（2027-01-19）";
        let told = owner.told(DAY + 9 * HOUR_MS, DAY + 10 * HOUR_MS, &[]).await;
        assert_eq!(told, [(9 * 60 + 10, text.to_string())]);
        // Also not again after a restart, or on the last day.
        owner.store = Store::open_data_dir(&owner.dir).unwrap();
        for hours in [10, 24 + 9, 3 * 24 + 9, 4 * 24 + 9] {
            let from = DAY + hours * HOUR_MS;
            assert_eq!(owner.told(from, from + HOUR_MS, &[]).await, []);
        }
        // The next month is told again.
        let (month, next) = (31 * DAY_MS, monthly(6));
        let end = next["equityEndTime"].as_i64().unwrap() + month;
        *owner.nio.cards.lock().unwrap() = Some(vec![with(&next, json!({"equityEndTime": end}))]);
        let from = DAY + month + 9 * HOUR_MS;
        let told = owner.told(from, from + HOUR_MS, &[]).await;
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].1.ends_with("还有 3 天到期（2027-02-19）"));
    }

    #[tokio::test]
    async fn what_was_missed_is_told_later_with_the_days_that_are_left_then() {
        let quiet = [("NIO_ALERT_QUIET", "22:00-11:30")];
        let owner = Owner::new(vec![monthly(1)]);
        let told = owner
            .told(DAY + 8 * HOUR_MS, DAY + 12 * HOUR_MS, &quiet)
            .await;
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].0, 11 * 60 + 40, "when the quiet hours are over");

        // Switched off, NIO is not asked more often either. On again, the last day is not too late.
        let owner = Owner::new(vec![monthly(1)]);
        let off = [("NIO_ALERT_OFF", "free_swap")];
        let last_day = DAY + 3 * DAY_MS;
        assert_eq!(
            owner
                .told(DAY + 9 * HOUR_MS, DAY + 21 * HOUR_MS, &off)
                .await,
            []
        );
        assert_eq!(*owner.nio.asked.lock().unwrap(), 1);
        let told = owner
            .told(last_day + 20 * HOUR_MS, last_day + 21 * HOUR_MS, &[])
            .await;
        assert_eq!(told.len(), 1);
        assert!(told[0].1.ends_with("「免费换电」今天到期（2027-01-19）"));

        // The day after, they are gone.
        let owner = Owner::new(vec![monthly(1)]);
        let from = last_day + DAY_MS + 9 * HOUR_MS;
        assert_eq!(owner.told(from, from + HOUR_MS, &[]).await, []);
    }

    #[tokio::test]
    async fn a_number_that_cannot_be_read_again_is_not_told() {
        let owner = Owner::new(vec![monthly(5)]);
        owner.round(DAY, &[]).await;
        *owner.nio.cards.lock().unwrap() = None;
        let told = owner.told(DAY + 9 * HOUR_MS, DAY + 12 * HOUR_MS, &[]).await;
        assert_eq!(told, []);
        assert_eq!(*owner.nio.asked.lock().unwrap(), 1 + 3, "once an hour");
        *owner.nio.cards.lock().unwrap() = Some(vec![monthly(0)]);
        let told = owner
            .told(DAY + 12 * HOUR_MS, DAY + 14 * HOUR_MS, &[])
            .await;
        assert_eq!(told, [], "used up in the meantime");
    }

    #[test]
    fn only_swaps_with_a_number_that_are_lost_on_the_day_the_app_shows() {
        let month = monthly(5);
        let found = |cards: Value| {
            let perks = ending(&json!({"title": "用车权益", "cardVoList": cards}));
            let perk = |perk: EndingPerk| format!("{} {} {}", perk.name, perk.left, perk.last);
            perks.into_iter().map(perk).collect::<Vec<_>>()
        };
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
        let both = ["免费换电 5 2027-01-19", "异地加电 2 2027-06-29"];
        assert_eq!(found(json!([month, power, flow, valet, away])), both);
        assert_eq!(found(json!([away, for_life])), [""; 0], "nothing is lost");

        // NIO's pages also call six swaps a month 「终身免费换电权益(每月6次)」.
        let named = with(&month, json!({"equityName": "终身免费换电"}));
        assert_eq!(found(json!([named])), ["终身免费换电 5 2027-01-19"]);

        let whole = json!({"timeDescribeType": "period"});
        let coupon = json!({"describe": "共6次 已用1次", "cardStyle": whole});
        assert_eq!(found(json!([with(&month, coupon)])).len(), 1);
        for (why, change) in [
            ("used up", json!({"residualAmount": 0})),
            ("counted in kWh", json!({"unitText": "度"})),
            ("cannot be used", json!({"useAvailable": 1})),
            ("without a day", json!({"equityEndTime": null})),
            ("not the end of the month", json!({"cardStyle": whole})),
            ("nobody knows what ends then", json!({"cardStyle": {}})),
        ] {
            assert_eq!(found(json!([with(&month, change)])), [""; 0], "{why}");
        }
        assert!(ending(&Value::Null).is_empty());
    }
}
