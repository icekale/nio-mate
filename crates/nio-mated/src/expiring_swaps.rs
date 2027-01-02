//! Tells the owner once when free swaps are left and the month or year they are for is about to end.
//! `free_swaps` reads the numbers.

use std::path::Path;

use nio_auth::Level;
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_store::swap_perk::{NioPerk, SwapPerks};
use nio_store::Store;

use crate::vehicle_alerts::{dispatch, DispatchOptions};

const HOUR_MS: i64 = 60 * 60 * 1000;
/// Enough to fit in another swap.
const DAYS_BEFORE: i64 = 3;
/// The days change at midnight, and not everyone has set quiet hours.
const FROM_HOUR: i64 = 9;

/// What is left to be told now. With swaps without a limit, nothing is lost.
fn due(saved: &SwapPerks, now: i64) -> Vec<NioPerk> {
    let hour = (now + SHANGHAI_OFFSET_MS).rem_euclid(DAY_MS) / HOUR_MS;
    if hour < FROM_HOUR || saved.perks.iter().any(|perk| perk.total.is_none()) {
        return Vec::new();
    }
    let ends = |perk: &NioPerk| {
        let days = perk.days_left(now);
        days.is_some_and(|days| (0..=DAYS_BEFORE).contains(&days))
    };
    let perks = saved.perks.iter().filter(|perk| perk.left() > Some(0));
    let perks = perks.filter(|perk| ends(perk) && !saved.told.contains(&perk.id()));
    perks.cloned().collect()
}

fn message(perk: &NioPerk, now: i64) -> (String, String) {
    let when = match perk.days_left(now) {
        Some(days) if days > 0 => format!("还有 {days} 天到期"),
        _ => "今天到期".to_string(),
    };
    (
        format!("免费换电还剩 {} 次", perk.left().unwrap_or_default()),
        format!(
            "「{}」{when}（{}）",
            perk.name,
            perk.last.as_deref().unwrap_or_default()
        ),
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
    let Ok(mut saved) = store.swap_perks(profile, car) else {
        return;
    };
    let due = due(&saved, now);
    if due.is_empty() {
        return;
    }
    // A swap or a charge may have used one since. The next round asks; while NIO refuses, nothing is
    // told, as a wrong number is worse than none.
    if now - saved.at >= HOUR_MS {
        let _ = store.want_swap_perks(profile, car, now, HOUR_MS);
        return;
    }
    let today = local_day_key(now, SHANGHAI_OFFSET_MS);
    saved.told.retain(|told| *told >= today);
    saved.told.extend(due.iter().map(NioPerk::id));
    // Without that on disk the same would be sent again in ten minutes.
    if store.save_swap_perks(profile, car, &saved, now).is_err() {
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
    use crate::free_swaps::tests::{monthly, with};
    use crate::free_swaps::LIST_URL;
    use nio_fetch::{HttpRequest, HttpResponse, Transport};
    use serde_json::{json, Value};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Mutex;

    const MINUTE_MS: i64 = 60_000;
    /// 2027-01-16 00:00 in Shanghai, three days before the last day of the month in `monthly`.
    const DAY: i64 = 1_800_028_800_000;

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

    #[tokio::test]
    async fn each_benefit_ends_on_its_own_day_and_unlimited_ones_have_none() {
        let away = with(
            &monthly(2),
            json!({"equityName": "异地加电", "equityCode": "outrange_charging",
            "equityEndTime": 1_800_374_399_000_i64 + DAY_MS}),
        );
        let (from, until) = (DAY + 9 * HOUR_MS, DAY + 33 * HOUR_MS + 30 * MINUTE_MS);
        let owner = Owner::new(vec![monthly(5), away.clone()]);
        let told = owner.told(from, until, &[]).await;
        let texts: Vec<_> = told.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "免费换电还剩 5 次：「免费换电」还有 3 天到期（2027-01-19）",
                "免费换电还剩 2 次：「异地加电」还有 3 天到期（2027-01-20）"
            ]
        );
        let for_life = json!({"equityName": "终身免费换电", "totalAmount": -999,
            "residualAmount": -999, "cardStyle": {}});
        let no_day = with(
            &monthly(5),
            json!({"cardStyle": {"timeDescribeType": "period"}}),
        );
        for cards in [vec![monthly(5), for_life], vec![no_day]] {
            let owner = Owner::new(cards);
            assert_eq!(owner.told(from, from + HOUR_MS, &[]).await, []);
        }
    }
}
