//! Reads how much a car was driven and parked with NIO's driving assistance, from the service behind
//! the page in NIO's app, and tells the owner in the evening when a streak of days with NOP+ is
//! about to end.

use std::path::Path;

use nio_auth::Level;
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_fetch::Transport;
use nio_store::assisted_driving::{
    month_end, AssistedDriving, AssistedMilestone, AssistedToday, AssistedUse, MilestoneLevel,
    ASK_AGAIN_MS,
};
use nio_store::Store;
use serde_json::Value;

use crate::nio_trips::{time_ms, Reader, Stop};
use crate::vehicle_alerts::{dispatch, DispatchOptions};

const BASE_URL: &str = "https://gateway-front-external.nio.com/moat/1100461/api/";
const USE: &str = "2/rvs/vehicle/smart_driving_mileage";
const MILESTONES: [&str; 5] = [
    "nop_distance",
    "nop_duration",
    "zero_nop_brake_trip_count",
    "zero_touch_trip_count",
    "sapa_count",
];
/// Longer than there are cars from NIO.
const ALL_DAYS: usize = 4000;
/// Late trips may still be added to these.
const LAST_DAYS: usize = 60;

const HOUR_MS: i64 = 60 * 60 * 1000;
/// Early enough for the way home.
const EVENING: std::ops::Range<i64> = 17..23;
const LOOK_AGAIN_MS: i64 = 2 * HOUR_MS;
/// One day is not a streak yet.
const MIN_STREAK: i64 = 2;

async fn ask<T: Transport>(reader: &mut Reader<'_, T>, address: &str) -> Result<Value, Stop> {
    let mut answer = reader.ask(&format!("{BASE_URL}{address}"), None).await?;
    match answer["result_code"].as_str() {
        Some("success") => Ok(answer["data"].take()),
        _ => Err(Stop::Refused),
    }
}

/// What was read before a break is kept, the rest follows the next time.
pub(crate) async fn read_use<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    car: &str,
    now: i64,
) {
    let Ok(mut saved) = store.assisted_driving(profile, car) else {
        return;
    };
    if now - saved.refused_at < ASK_AGAIN_MS {
        return;
    }
    if let Err(Stop::Refused) = read_all(reader, store, &mut saved, profile, car, now).await {
        saved.refused_at = now;
        let _ = store.save_assisted_driving(profile, car, &saved, now);
    }
}

async fn read_all<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    saved: &mut AssistedDriving,
    profile: &str,
    car: &str,
    now: i64,
) -> Result<(), Stop> {
    let later = |_| Stop::Later;
    if now - saved.checked_at >= ASK_AGAIN_MS {
        read_totals(reader, saved, car).await?;
        saved.checked_at = now;
        let kept = store.save_assisted_driving(profile, car, saved, now);
        kept.map_err(later)?;
    }
    let months = store.unread_assisted_months(profile, car, now);
    for month in months.map_err(later)? {
        // NIO does not take an end in the future.
        let end = month_end(&month).unwrap_or(now).min(now) - 1;
        let last = local_day_key(end.min(now - DAY_MS), SHANGHAI_OFFSET_MS);
        let address = format!("{USE}/query_statistic?vehicle_id={car}&start_time={month}-01 00:00:00&end_time={last} 23:59:59");
        let used = AssistedUse {
            read_at: Some(now),
            ..use_of(&ask(reader, &address).await?)
        };
        saved.months.insert(month, used);
        let kept = store.save_assisted_driving(profile, car, saved, now);
        kept.map_err(later)?;
    }
    look_at_today(reader, store, profile, car, saved.streak, now).await
}

async fn read_totals<T: Transport>(
    reader: &mut Reader<'_, T>,
    saved: &mut AssistedDriving,
    car: &str,
) -> Result<(), Stop> {
    let address = format!("1/vehicle/tele/achievement?vehicle_id={car}");
    let streaks = ask(reader, &address).await?;
    let mut milestones = Vec::new();
    for kind in MILESTONES {
        let address = format!("1/vehicle/tele/achievement/detail?vehicle_id={car}&type={kind}");
        let found = ask(reader, &address).await?;
        let rows = found["milestone"].as_array().cloned().unwrap_or_default();
        milestones.push(AssistedMilestone {
            kind: kind.to_string(),
            progress: rows.iter().find_map(|row| row["progress"].as_f64()),
            levels: rows.iter().filter_map(level_of).collect(),
        });
    }
    let address = format!("{USE}/query_statistic?vehicle_id={car}");
    let total = ask(reader, &address).await?;
    let count = match saved.checked_at {
        0 => ALL_DAYS,
        _ => LAST_DAYS,
    };
    let address = format!("{USE}/query_last_range?vehicle_id={car}&last_day_count={count}");
    let days = ask(reader, &address).await?;
    for row in days["data_list"].as_array().into_iter().flatten() {
        let Some(day) = row["time"].as_str().and_then(|time| time.get(..10)) else {
            continue;
        };
        let km = row["mileage"].as_f64().unwrap_or(0.0);
        let seconds = row["duration"].as_i64().unwrap_or(0);
        if km > 0.0 || seconds > 0 {
            saved.days.insert(day.to_string(), (km, seconds));
        }
    }
    let count = |name: &str| streaks[name].as_i64().unwrap_or(0);
    saved.streak = count("nop_consecutive_checkin_days");
    saved.best_streak = count("nop_max_consecutive_checkin_days");
    saved.milestones = milestones;
    saved.total = use_of(&total);
    Ok(())
}

fn level_of(row: &Value) -> Option<MilestoneLevel> {
    let reached = time_ms(&row["achieve_times"]).filter(|_| row["status"] == 1);
    Some(MilestoneLevel {
        value: row["value"].as_f64()?,
        reached: reached.map(|at| local_day_key(at, SHANGHAI_OFFSET_MS)),
        percent: row["percent"].as_f64(),
    })
}

fn use_of(data: &Value) -> AssistedUse {
    let rows = data["data_list"].as_array();
    let with = |name: &str| {
        let mut rows = rows.into_iter().flatten();
        let row = rows.find(|row| row["name"] == name);
        row.and_then(|row| row["mileage"].as_f64()).unwrap_or(0.0)
    };
    let count = |name: &str| data[name].as_i64().unwrap_or(0);
    AssistedUse {
        km: data["total_mileage"].as_f64().unwrap_or(0.0),
        highway_km: with("高速NOP+"),
        city_km: with("城区NOP+"),
        unsplit_km: with("NOP+"),
        driven_km: data["all_mileage"].as_f64().unwrap_or(0.0),
        zero_touch: count("total_zero_touch_trip_count"),
        zero_brake: count("total_zero_nop_brake_trip_count"),
        parkings: count("total_sapa_finish_count"),
        one_go: count("total_sapa_oneshift_count"),
        read_at: None,
    }
}

/// The numbers above come a day late, the single trips do not.
async fn look_at_today<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    car: &str,
    streak: i64,
    now: i64,
) -> Result<(), Stop> {
    let day = local_day_key(now, SHANGHAI_OFFSET_MS);
    let hour = (now + SHANGHAI_OFFSET_MS).rem_euclid(DAY_MS) / HOUR_MS;
    let last = store.assisted_today(profile, car).unwrap_or_default();
    let done = last.day == day && (last.used || last.told || now - last.at < LOOK_AGAIN_MS);
    if streak < MIN_STREAK || !EVENING.contains(&hour) || done {
        return Ok(());
    }
    let trips = reader.month_trips(car, &day[..7]).await?;
    let mut today = AssistedToday {
        day,
        at: now,
        ..Default::default()
    };
    for trip in trips {
        if local_day_key(trip.start_at, SHANGHAI_OFFSET_MS) != today.day {
            continue;
        }
        let Some(trip) = reader.open(car, &trip.id).await? else {
            continue;
        };
        today.used |= trip["nop_duration"].as_f64().unwrap_or(0.0) > 0.0;
        today.missed = !today.used;
        if today.used {
            break;
        }
    }
    let _ = store.save_assisted_today(profile, car, &today, now);
    Ok(())
}

pub(crate) fn remind(
    store: &Store,
    profile: &str,
    car: &str,
    data_dir: &Path,
    options: &DispatchOptions,
    now: i64,
) {
    let Ok(mut today) = store.assisted_today(profile, car) else {
        return;
    };
    let current = today.day == local_day_key(now, SHANGHAI_OFFSET_MS);
    let wanted = options.rules.wants("streak") && options.rules.quiet_ms(now) == 0;
    if !current || !today.missed || today.told || !wanted {
        return;
    }
    today.told = true;
    // Without that on disk it would be sent again in ten minutes.
    if store
        .save_assisted_today(profile, car, &today, now)
        .is_err()
    {
        return;
    }
    let streak = store
        .assisted_driving(profile, car)
        .map_or(0, |saved| saved.streak);
    let body = format!("今天的行程里还没有用 NOP+。已经连续 {streak} 天，今天不用就会中断");
    dispatch(data_dir, ("NOP+ 打卡", &body, Level::All), now, options);
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
    use std::sync::Mutex;

    use nio_auth::SavedLogin;
    use nio_fetch::{HttpRequest, HttpResponse};
    use serde_json::json;

    use super::*;

    /// 2026-12-10 18:00 in Shanghai.
    const EVENING_AT: i64 = 1_796_896_800_000;

    #[derive(Default)]
    struct Nio {
        asked: Mutex<Vec<String>>,
        /// Seconds with NOP+ on the only trip of the day.
        nop: AtomicI64,
    }

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            let query = |name: &str| {
                let mut pairs = request.url.query_pairs();
                let found = pairs.find(|(key, _)| key == name);
                found.map_or(String::new(), |(_, value)| value.into_owned())
            };
            let month = query("month");
            let data = match what.as_str() {
                "achievement" => {
                    json!({"nop_consecutive_checkin_days": 3, "nop_max_consecutive_checkin_days": 5})
                }
                "detail" if query("type") == "nop_distance" => json!({"milestone": [
                    {"level": 1, "status": 1, "value": 5000, "percent": 30, "achieve_times": 1_792_080_000},
                    {"level": 2, "status": 0, "value": 30000, "percent": 2, "progress": 6178},
                ]}),
                "query_statistic" => {
                    let (from, to) = (query("start_time"), query("end_time"));
                    self.asked.lock().unwrap().push(format!("{from} {to}"));
                    json!({
                        "all_mileage": 746, "total_mileage": 29, "total_sapa_finish_count": 4,
                        "total_sapa_oneshift_count": 2, "total_zero_touch_trip_count": 1,
                        "data_list": [{"name": "高速NOP+", "mileage": 25}, {"name": "城区NOP+", "mileage": 3}],
                    })
                }
                "query_last_range" => json!({"data_list": [
                    {"time": "2026-11-29 00:00:00", "mileage": 0, "duration": 0},
                    {"time": "2026-11-30 00:00:00", "mileage": 12, "duration": 600},
                    {"time": "2026-12-09 00:00:00"},
                ]}),
                "month_journeys" if month == "2026-12" => {
                    let start = EVENING_AT / 1000 - 9 * 3600;
                    json!({"detail": [
                        {"journey_id": "today", "start_time": start, "end_time": start + 900, "trip_odometer": 8.0},
                    ]})
                }
                "today" => {
                    json!({"trip_eng": 1.2, "nop_duration": self.nop.load(Ordering::Relaxed)})
                }
                _ => json!({}),
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    async fn read(nio: &Nio, store: &Store, now: i64) {
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let cars = ["a".to_string()];
        crate::nio_trips::read_trips(nio, store, login, &cars, None, &slow, &cancel, now).await;
    }

    #[tokio::test]
    async fn totals_months_and_milestones_are_read_and_a_past_month_only_once() {
        let dir = std::env::temp_dir().join(format!("nio-assist-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let nio = Nio::default();
        read(&nio, &store, EVENING_AT).await;
        let found = store.vehicle_statistics("p", "a", EVENING_AT).unwrap();
        let found = found.assisted_driving.unwrap();
        assert_eq!((found.streak, found.best_streak), (3, 5));
        assert_eq!((found.total.km, found.total.parkings), (29.0, 4));
        assert_eq!(found.days, [("2026-11-30".to_string(), (12.0, 600))].into());
        let november = &found.months["2026-11"];
        assert_eq!((november.highway_km, november.city_km), (25.0, 3.0));
        let distance = &found.milestones[0];
        assert_eq!(distance.progress, Some(6178.0));
        assert_eq!(distance.levels[0].reached.as_deref(), Some("2026-10-16"));
        assert_eq!(distance.levels[1].reached, None);
        // NIO refuses a day that does not exist and one that is not over.
        let december = "2026-12-01 00:00:00 2026-12-09 23:59:59";
        let first = [" ", december, "2026-11-01 00:00:00 2026-11-30 23:59:59"];
        assert_eq!(*nio.asked.lock().unwrap(), first);

        nio.asked.lock().unwrap().clear();
        read(&nio, &store, EVENING_AT + HOUR_MS).await;
        assert!(nio.asked.lock().unwrap().is_empty());
        read(&nio, &store, EVENING_AT + ASK_AGAIN_MS).await;
        assert_eq!(nio.asked.lock().unwrap().len(), 2, "all, and December");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_day_driven_without_nop_is_told_once_before_the_streak_ends() {
        let told = |nop: i64, off: &'static str| async move {
            let dir = std::env::temp_dir().join(format!("nio-streak-{}", nio_auth::random_uuid()));
            let store = Store::open_data_dir(&dir).unwrap();
            let nio = Nio {
                nop: nop.into(),
                ..Default::default()
            };
            let queue = dir.join("queue.json");
            let lookup = |key: &str| (key == "NIO_ALERT_OFF").then(|| off.to_string());
            let mut options = DispatchOptions::from_lookup(lookup);
            options.desktop_notify_file = Some(queue.clone());
            // In the morning the day is not lost yet.
            for hours in [-8, 0, 3] {
                let now = EVENING_AT + hours * HOUR_MS;
                read(&nio, &store, now).await;
                remind(&store, "p", "a", &dir, &options, now);
                let sent = std::fs::read_to_string(&queue).unwrap_or_default();
                assert!(hours == 0 || hours == 3 || sent.is_empty());
            }
            let sent = std::fs::read_to_string(&queue).unwrap_or_default();
            std::fs::remove_dir_all(dir).unwrap();
            sent.matches("已经连续 3 天").count()
        };
        assert_eq!(told(0, "").await, 1);
        assert_eq!(told(120, "").await, 0, "used today");
        assert_eq!(told(0, "streak").await, 0, "switched off");
    }
}
