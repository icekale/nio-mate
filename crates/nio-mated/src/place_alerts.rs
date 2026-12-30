//! Tells the owner when the car arrives at or leaves a geofence, and when it passes another
//! 10,000 km.

use crate::vehicle_alerts::{dispatch, DispatchOptions};
use nio_auth::Level;
use nio_core::{haversine_meters, GeofenceRecord};
use nio_fetch::VehicleSnapshot;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// A car standing at the edge must not arrive and leave with every small error of its position.
const EDGE_METERS: f64 = 50.0;
const MILESTONE_KM: f64 = 10_000.0;
const MILESTONE_TITLE: &str = "里程碑";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Presence {
    /// Last reported to the owner.
    inside: bool,
    /// In the latest sample.
    seen: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct State {
    sampled_at: i64,
    fences: BTreeMap<String, Presence>,
    milestone: Option<i64>,
}

/// One sample is enough once the car stands still. While it moves, two in a row must agree, so
/// driving past a place does not count as a visit.
fn update(
    state: &mut State,
    fences: &[GeofenceRecord],
    sample: &VehicleSnapshot,
) -> Vec<(&'static str, String)> {
    if sample.ts <= state.sampled_at {
        return Vec::new();
    }
    state.sampled_at = sample.ts;
    let moving = nio_fetch::poll::is_driving_vehicle_state(sample.vehicle_state.map(|v| v as i64));
    let mut events = Vec::new();
    let known = std::mem::take(&mut state.fences);
    for fence in fences.iter().filter(|fence| fence.notify) {
        let before = known.get(&fence.id).copied();
        let reach = fence.radius_m
            + if before.is_some_and(|p| p.inside) {
                EDGE_METERS
            } else {
                0.0
            };
        let here = haversine_meters(sample.lat, sample.lng, fence.lat, fence.lng) <= reach;
        // A geofence seen for the first time only records where the car is.
        let mut presence = before.unwrap_or(Presence {
            inside: here,
            seen: here,
        });
        if here != presence.inside && (!moving || presence.seen == here) {
            presence.inside = here;
            events.push(if here {
                ("到达提醒", format!("车辆已到达“{}”", fence.name))
            } else {
                ("离开提醒", format!("车辆已离开“{}”", fence.name))
            });
        }
        presence.seen = here;
        state.fences.insert(fence.id.clone(), presence);
    }
    if sample.mileage > 0.0 {
        let passed = (sample.mileage / MILESTONE_KM) as i64;
        if state.milestone.is_some_and(|before| passed > before) {
            let km = passed * MILESTONE_KM as i64 / 10_000;
            events.push((MILESTONE_TITLE, format!("累计行驶已超过 {km} 万公里")));
        }
        state.milestone = Some(passed.max(state.milestone.unwrap_or(0)));
    }
    events
}

pub fn evaluate_and_dispatch(
    data_dir: &Path,
    fences: &[GeofenceRecord],
    sample: &VehicleSnapshot,
    now: i64,
    options: &DispatchOptions,
) {
    // The state stays as it was, so the first sample after the quiet hours reports what changed.
    if options.rules.quiet_ms(now) > 0 {
        return;
    }
    let file = data_dir.join("place-alerts.json");
    let mut state: State = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let events = update(&mut state, fences, sample);
    // Without saved progress the same event would be sent again with every sample.
    let saved = serde_json::to_vec(&state)
        .map_err(|err| err.to_string())
        .and_then(|bytes| {
            nio_auth::write_private_atomic(&file, &bytes).map_err(|err| err.to_string())
        });
    if let Err(err) = saved {
        eprintln!("[place-alerts] 写入提醒状态失败: {err}");
        return;
    }
    for (title, body) in events {
        let (kind, level) = if title == MILESTONE_TITLE {
            ("milestone", Level::Status)
        } else {
            ("place", Level::All)
        };
        if options.rules.wants(kind) {
            dispatch(data_dir, (title, &body, level), now, options);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVING: f64 = 1.0;
    const PARKED: f64 = 2.0;

    fn sample(minute: i64, lat: f64, state: f64, mileage: f64) -> VehicleSnapshot {
        serde_json::from_value(serde_json::json!({
            "ts": 1_800_000_000_000i64 + minute * 60_000, "soc": 50, "range": 200, "actualRange": 180, "mileage": mileage,
            "lat": lat, "lng": 121.5, "insideTemp": 20, "outsideTemp": 10, "vehicleState": state,
        }))
        .unwrap()
    }

    #[test]
    fn an_arrival_in_the_quiet_hours_is_reported_afterwards() {
        let dir = std::env::temp_dir().join(format!("nio-places-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let queue = dir.join("queue.json");
        let mut options = DispatchOptions::from_lookup(|key| {
            (key == "NIO_ALERT_QUIET").then(|| "23:00-07:00".to_string())
        });
        options.desktop_notify_file = Some(queue.clone());
        let fence: GeofenceRecord = serde_json::from_value(serde_json::json!({
            "id": "home", "profile": "p", "vehicleId": "v", "name": "家", "lat": 31.0, "lng": 121.5,
            "radiusM": 200, "costPerKwh": 0, "costPerMinute": 0, "sessionFee": 0,
            "notify": true, "notes": null, "createdAt": 0, "updatedAt": 0,
        }))
        .unwrap();
        let at = |hour: i64, lat: f64| {
            // Midnight of 2026-03-01 in Shanghai.
            let now = 1_772_294_400_000 + hour * 3_600_000;
            let mut sample = sample(0, lat, PARKED, 9_990.0);
            sample.ts = now;
            evaluate_and_dispatch(&dir, std::slice::from_ref(&fence), &sample, now, &options);
            std::fs::read_to_string(&queue).unwrap_or_default()
        };
        assert_eq!(at(22, 31.5), "");
        assert_eq!(at(26, 31.0), "", "nothing at two in the morning");
        assert!(at(31, 31.0).contains("车辆已到达“家”"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn arrivals_and_departures_are_reported_once() {
        let fence = |id: &str, notify: bool| -> GeofenceRecord {
            serde_json::from_value(serde_json::json!({
                "id": id, "profile": "p", "vehicleId": "v", "name": "家", "lat": 31.0, "lng": 121.5,
                "radiusM": 200, "costPerKwh": 0, "costPerMinute": 0, "sessionFee": 0,
                "notify": notify, "notes": null, "createdAt": 0, "updatedAt": 0,
            }))
            .unwrap()
        };
        let fences = [fence("home", true), fence("silent", false)];
        let mut state = State::default();
        // One degree of latitude is about 111 km.
        let mut at = |minute, lat, vehicle_state| {
            let events = update(
                &mut state,
                &fences,
                &sample(minute, lat, vehicle_state, 9_990.0),
            );
            events
                .into_iter()
                .map(|(_, body)| body)
                .collect::<Vec<_>>()
                .join("")
        };
        assert_eq!(
            at(0, 31.0, PARKED),
            "",
            "the first sample is the starting point"
        );
        assert_eq!(at(1, 31.0021, DRIVING), "", "still within the edge");
        assert_eq!(at(2, 31.01, DRIVING), "", "waits for a second sample");
        assert_eq!(at(3, 31.05, DRIVING), "车辆已离开“家”");
        assert_eq!(at(4, 31.0, DRIVING), "", "only driving past");
        assert_eq!(at(5, 30.95, DRIVING), "");
        assert_eq!(at(6, 31.001, PARKED), "车辆已到达“家”");
        assert_eq!(at(6, 31.5, PARKED), "", "the same sample again");
        assert_eq!(at(60, 31.0, PARKED), "");
    }

    #[test]
    fn every_ten_thousand_kilometres_is_a_milestone() {
        let mut state = State::default();
        let mut at =
            |minute, mileage| update(&mut state, &[], &sample(minute, 31.0, DRIVING, mileage));
        assert!(at(0, 29_990.0).is_empty());
        assert_eq!(at(1, 30_004.0)[0].1, "累计行驶已超过 3 万公里");
        assert!(at(2, 30_010.0).is_empty());
        assert!(at(3, 0.0).is_empty(), "a missing reading");
        assert!(at(4, 30_020.0).is_empty());
    }
}
