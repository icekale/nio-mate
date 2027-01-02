use nio_core::date::SHANGHAI_OFFSET_MS;

/// However short an interval is set, NIO is asked at most this often.
const SHORTEST_SEC: u64 = 15;
/// While the car installs new software, which takes well under an hour.
const UPDATING_SEC: u64 = 120;
/// Drive tracking: how often to sample a moving car, and to look for a parked one setting off.
pub const TRACK_DRIVING_SEC: u64 = 60;
pub const TRACK_PARKED_SEC: u64 = 300;

/// `NIO_DRIVE_TRACKING` is on unless set to `0`.
pub fn drive_tracking_enabled(env: &std::collections::BTreeMap<String, String>) -> bool {
    env.get("NIO_DRIVE_TRACKING").map(|value| value.trim()) != Some("0")
}

/// `NIO_PAUSED_CARS` lists the cars that are not read on their own, separated by commas.
pub fn car_paused(env: &std::collections::BTreeMap<String, String>, vehicle_id: &str) -> bool {
    env.get("NIO_PAUSED_CARS")
        .is_some_and(|cars| cars.split(',').any(|id| id.trim() == vehicle_id))
}

/// An interval from the settings; `default` when it is missing or no number above zero.
pub fn parse_poll_sec(text: Option<&str>, default: u64) -> u64 {
    match text.and_then(|text| text.trim().parse::<f64>().ok()) {
        Some(sec) if sec > 0.0 && sec.is_finite() => (sec as u64).max(SHORTEST_SEC),
        _ => default,
    }
}

pub fn is_driving_vehicle_state(vehicle_state: Option<i64>) -> bool {
    vehicle_state == Some(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehiclePollInfo {
    pub interval_sec: u64,
    /// `fota`, `driving`, `day` or `night`, which the pages put into words.
    pub reason: &'static str,
}

/// How long to wait before the car is read again.
pub fn vehicle_poll_info(
    env: &std::collections::BTreeMap<String, String>,
    vehicle_state: Option<i64>,
    fota_status: Option<i64>,
    now_ms: i64,
    offset_ms: i64,
) -> VehiclePollInfo {
    if !matches!(fota_status, None | Some(0)) {
        return VehiclePollInfo {
            interval_sec: UPDATING_SEC,
            reason: "fota",
        };
    }
    let minute = (now_ms + offset_ms).rem_euclid(86_400_000) / 60_000;
    let (reason, setting, default, tracked) = if is_driving_vehicle_state(vehicle_state) {
        let setting = "NIO_VEHICLE_POLL_DRIVING_SEC";
        ("driving", setting, 900, TRACK_DRIVING_SEC)
    } else if (9 * 60..=17 * 60).contains(&minute) {
        ("day", "NIO_VEHICLE_POLL_DAY_SEC", 1800, TRACK_PARKED_SEC)
    } else {
        (
            "night",
            "NIO_VEHICLE_POLL_NIGHT_SEC",
            3600,
            TRACK_PARKED_SEC,
        )
    };
    let set = parse_poll_sec(env.get(setting).map(String::as_str), default);
    let interval_sec = match drive_tracking_enabled(env) {
        true => set.min(tracked),
        false => set,
    };
    VehiclePollInfo {
        interval_sec,
        reason,
    }
}

/// Orders change rarely: once a day unless set otherwise. `NIO_POLL_INTERVAL` is the older name.
pub fn change_poll_interval_sec(env: &std::collections::BTreeMap<String, String>) -> u64 {
    let set = |name: &str| env.get(name).filter(|text| !text.is_empty());
    let text = set("NIO_CHANGE_POLL_INTERVAL").or_else(|| set("NIO_POLL_INTERVAL"));
    parse_poll_sec(text.map(String::as_str), 86_400)
}

pub fn shanghai_offset() -> i64 {
    SHANGHAI_OFFSET_MS
}
