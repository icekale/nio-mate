//! Things about a car that come up slowly and are easily forgotten: it has not been driven for days,
//! its 12 V battery is low, its insurance is about to end. Unlike the alerts in `vehicle_alerts`
//! they do not follow from one sample, so they are looked at with the trips, every ten minutes.

use std::collections::BTreeMap;
use std::path::Path;

use nio_auth::Level;
use nio_core::DAY_MS;
use nio_store::dispatch::{CarStanding, DispatchSettings};
use nio_store::fixed_costs::Ending;
use nio_store::Store;
use serde::{Deserialize, Serialize};

use crate::alert_rules::AlertRules;
use crate::fetch::last_success;
use crate::vehicle_alerts::{dispatch, DispatchOptions};

const STATE_FILE: &str = "care-alerts.json";
/// A reading this old says nothing about the battery any more.
const FRESH_MS: i64 = 2 * DAY_MS;
/// The charge goes up and down a little; it is well again only when it is this much above the limit.
const RECOVERED: f64 = 5.0;
const LOW_AGAIN_MS: i64 = 7 * DAY_MS;
/// Days before the insurance ends: enough to compare offers, and a last call.
const INSURANCE_DAYS: [i64; 2] = [30, 7];

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct State {
    /// When the stop began that was told, and how many times the limit it had lasted.
    parked: Option<(i64, i64)>,
    low_voltage_at: Option<i64>,
    /// The last day and name of an insurance, and the fewest days before it that were told.
    insurance: BTreeMap<String, i64>,
}

struct Reminder {
    title: &'static str,
    body: String,
    level: Level,
}

/// Kinds that are switched off are left out of `state`: switched on again, what is true then is told.
fn collect(
    state: &mut State,
    rules: &AlertRules,
    standing: &CarStanding,
    settings: &DispatchSettings,
    endings: &[Ending],
    now: i64,
) -> Vec<Reminder> {
    let mut out = Vec::new();

    let limit_ms = (settings.long_park_days * DAY_MS as f64) as i64;
    let parked_since = standing.parked_since.filter(|_| rules.wants("parked"));
    if let Some(since) = parked_since {
        let times = (now - since) / limit_ms.max(1);
        let told = state.parked.filter(|(start, _)| *start == since);
        if times > told.map_or(0, |(_, times)| times) {
            state.parked = Some((since, times));
            let days = (now - since) / DAY_MS;
            let more = if standing.at_least { "至少" } else { "" };
            let lost = match standing.idle_soc.round() {
                lost if lost >= 1.0 => format!("，停放期间掉电 {lost}%"),
                _ => String::new(),
            };
            out.push(Reminder {
                title: "车停了很久",
                body: format!("已经{more} {days} 天没有开{lost}，建议开一开"),
                level: Level::All,
            });
        }
    }

    let usable = |at: i64| now - at < FRESH_MS && rules.wants("low_voltage");
    if let Some(reading) = standing.low_voltage.as_ref().filter(|r| usable(r.at)) {
        let sides = [("前", reading.front), ("后", reading.rear)];
        let known = || sides.iter().filter_map(|(name, soc)| Some((name, (*soc)?)));
        let lowest = known().map(|(_, soc)| soc).fold(f64::INFINITY, f64::min);
        let limit = settings.low_voltage_soc;
        let due = state
            .low_voltage_at
            .is_none_or(|at| now - at >= LOW_AGAIN_MS);
        if lowest >= limit + RECOVERED {
            state.low_voltage_at = None;
        } else if lowest < limit && due {
            state.low_voltage_at = Some(now);
            let low = known().filter(|(_, soc)| *soc < limit);
            let low: Vec<_> = low.map(|(name, soc)| format!("{name} {soc}%")).collect();
            out.push(Reminder {
                title: "低压电瓶偏低",
                body: format!(
                    "{}，低于 {limit}%。开一段路或充一会儿电，还是低就联系服务中心检查",
                    low.join("，")
                ),
                level: Level::All,
            });
        }
    }

    if !rules.wants("insurance") {
        return out;
    }
    let id = |ending: &Ending| format!("{} {}", ending.day, ending.name.trim());
    state
        .insurance
        .retain(|known, _| endings.iter().any(|ending| id(ending) == *known));
    for ending in endings {
        let step = INSURANCE_DAYS.iter().filter(|days| ending.days <= **days);
        let Some(step) = step.min().filter(|_| ending.days >= 0) else {
            continue;
        };
        if state
            .insurance
            .get(&id(ending))
            .is_some_and(|told| told <= step)
        {
            continue;
        }
        state.insurance.insert(id(ending), *step);
        let name = match ending.name.trim() {
            "" => "保险",
            name => name,
        };
        let left = match ending.days {
            0 => "今天到期".to_string(),
            days => format!("还有 {days} 天到期（{}）", ending.day),
        };
        out.push(Reminder {
            title: "保险快到期",
            body: format!("{name}{left}。续保后记得在「统计总览」的固定支出里更新"),
            level: Level::All,
        });
    }
    out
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
    if options.rules.quiet_ms(now) > 0 {
        return;
    }
    let read = || -> nio_store::Result<_> {
        Ok((
            store.car_standing(profile, car)?,
            store.dispatch_settings()?,
            store.insurance_endings(profile, car, now)?,
        ))
    };
    let Ok((mut standing, settings, endings)) = read() else {
        return;
    };
    // A car that could not be read may have been driven since.
    let read_at = last_success(data_dir, "last-fetch.json");
    if read_at.is_none_or(|at| now - at >= DAY_MS) {
        standing.parked_since = None;
    }
    let file = data_dir.join(STATE_FILE);
    let before: State = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut state = before.clone();
    let due = collect(
        &mut state,
        &options.rules,
        &standing,
        &settings,
        &endings,
        now,
    );
    if state != before {
        // Without that on disk the same would be sent again in ten minutes.
        let bytes = serde_json::to_vec(&state).unwrap_or_default();
        if let Err(err) = nio_auth::write_private_atomic(&file, &bytes) {
            eprintln!("[care-alerts] 写入提醒状态失败: {err}");
            return;
        }
    }
    for reminder in due {
        let about = (reminder.title, reminder.body.as_str(), reminder.level);
        dispatch(data_dir, about, now, options);
    }
}

#[cfg(test)]
mod tests {
    use nio_store::dispatch::LowVoltage;
    use nio_store::fixed_costs::{CostKind, CostPer, FixedCost, FixedCosts};

    use super::*;

    /// 2026-12-01 09:00 in Shanghai.
    const NOW: i64 = 1_796_086_800_000;

    fn standing(days: f64, front: f64, at: i64) -> CarStanding {
        CarStanding {
            id: "v".into(),
            parked_since: Some(NOW - (days * DAY_MS as f64) as i64),
            at_least: false,
            place: None,
            idle_soc: 2.4,
            low_voltage: Some(LowVoltage {
                front: Some(front),
                rear: Some(90.0),
                at,
            }),
        }
    }

    #[test]
    fn a_long_stop_and_a_low_battery_are_told_once_and_again_after_a_while() {
        let settings = DispatchSettings::default();
        let mut state = State::default();
        let since = NOW - 6 * DAY_MS;
        let mut told = |day: i64, front: f64, read: i64| {
            let now = NOW + day * DAY_MS;
            let mut car = standing(0.0, front, NOW + read * DAY_MS);
            car.parked_since = Some(since);
            let due = collect(
                &mut state,
                &AlertRules::default(),
                &car,
                &settings,
                &[],
                now,
            );
            due.into_iter().map(|due| due.body).collect::<Vec<_>>()
        };
        assert!(told(0, 80.0, 0).is_empty());
        assert_eq!(
            told(1, 80.0, 1),
            ["已经 7 天没有开，停放期间掉电 2%，建议开一开"]
        );
        let low = told(2, 58.0, 2);
        assert!(low[0].starts_with("前 58%，低于 60%。"), "{low:?}");
        // A little above the limit is not well again, and an old reading says nothing.
        for (day, front, read) in [(3, 61.0, 3), (4, 59.0, 4), (8, 50.0, 2)] {
            assert!(told(day, front, read)
                .iter()
                .all(|body| body.starts_with("已经 14 天")));
        }
        assert_eq!(told(9, 57.0, 9).len(), 1, "still low after a week");
        assert!(told(10, 90.0, 10).is_empty());
        assert_eq!(told(11, 57.0, 11).len(), 1, "low once more");
    }

    #[test]
    fn an_insurance_is_told_a_month_and_a_week_before_unless_it_was_renewed() {
        let dir = std::env::temp_dir().join(format!("nio-care-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let insurance = |from: &str, to: Option<&str>| FixedCost {
            kind: CostKind::Insurance,
            name: String::new(),
            amount: 5000.0,
            per: CostPer::Year,
            from: from.into(),
            to: to.map(str::to_string),
            bill: None,
        };
        let enter = |costs: Vec<FixedCost>| {
            let costs = FixedCosts {
                costs,
                ..Default::default()
            };
            store.save_fixed_costs("p", "v", costs, 1).unwrap();
        };
        let queue = dir.join("queue.json");
        let remind_on = |day: i64, off: &str| {
            let _ = std::fs::remove_file(&queue);
            let lookup = |key: &str| (key == "NIO_ALERT_OFF").then(|| off.to_string());
            let mut options = DispatchOptions::from_lookup(lookup);
            options.desktop_notify_file = Some(queue.clone());
            remind(&store, "p", "v", &dir, &options, NOW + day * DAY_MS);
            let sent = std::fs::read_to_string(&queue).unwrap_or_default();
            let days = sent.split("还有 ").nth(1).and_then(|s| s.split(' ').next());
            days.map(str::to_string)
        };
        // Only the first day was entered: it ends a day before the anniversary, on 2027-01-04.
        enter(vec![insurance("2025-01-05", None)]);
        assert_eq!(remind_on(0, ""), None, "34 days left");
        assert_eq!(remind_on(4, "").as_deref(), Some("30"));
        assert_eq!(remind_on(5, ""), None);
        assert_eq!(remind_on(28, "insurance"), None, "switched off");
        assert_eq!(remind_on(29, "").as_deref(), Some("5"), "on again");

        enter(vec![insurance("2025-01-02", Some("2027-01-01"))]);
        assert_eq!(remind_on(25, "").as_deref(), Some("6"));
        enter(vec![
            insurance("2025-01-03", Some("2027-01-02")),
            insurance("2027-01-03", Some("2028-01-02")),
        ]);
        assert_eq!(remind_on(26, ""), None, "renewed");
        // Another one next to it is no renewal.
        enter(vec![
            insurance("2026-01-04", None),
            insurance("2026-06-01", None),
        ]);
        assert_eq!(remind_on(27, "").as_deref(), Some("6"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
