use nio_core::date::SHANGHAI_OFFSET_MS;

pub const DEFAULT_DRIVING_SEC: u64 = 900;
pub const DEFAULT_DAY_SEC: u64 = 1800;
pub const DEFAULT_NIGHT_SEC: u64 = 3600;
pub const DEFAULT_CHANGE_SEC: u64 = 86400;
pub const FOTA_POLL_SEC: u64 = 120;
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

pub fn parse_poll_sec(value: Option<&str>, fallback: u64) -> u64 {
    let Some(raw) = value else {
        return fallback;
    };
    let Ok(n) = raw.trim().parse::<f64>() else {
        return fallback;
    };
    if !n.is_finite() || n <= 0.0 {
        return fallback;
    }
    (n.floor() as u64).max(15)
}

/// Daytime is 09:00–17:00 inclusive in the configured local offset.
pub fn is_daytime(now_ms: i64, offset_ms: i64) -> bool {
    let local = now_ms + offset_ms;
    let minutes = local.rem_euclid(86_400_000) / 60_000;
    (9 * 60..=17 * 60).contains(&minutes)
}

pub fn is_driving_vehicle_state(vehicle_state: Option<i64>) -> bool {
    vehicle_state == Some(1)
}

pub fn vehicle_poll_reason(
    vehicle_state: Option<i64>,
    now_ms: i64,
    offset_ms: i64,
) -> &'static str {
    if is_driving_vehicle_state(vehicle_state) {
        "driving"
    } else if is_daytime(now_ms, offset_ms) {
        "day"
    } else {
        "night"
    }
}

pub fn is_fota_updating(fota_status: Option<i64>) -> bool {
    fota_status.is_some_and(|status| status != 0)
}

pub fn vehicle_poll_label(reason: &str) -> &'static str {
    match reason {
        "driving" => "行驶中",
        "day" => "白天",
        "night" => "夜间",
        "fota" => "系统更新",
        _ => "",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehiclePollInfo {
    pub interval_sec: u64,
    pub reason: &'static str,
}

pub fn vehicle_poll_info(
    env: &std::collections::BTreeMap<String, String>,
    vehicle_state: Option<i64>,
    fota_status: Option<i64>,
    now_ms: i64,
    offset_ms: i64,
) -> VehiclePollInfo {
    if is_fota_updating(fota_status) {
        return VehiclePollInfo {
            interval_sec: FOTA_POLL_SEC,
            reason: "fota",
        };
    }
    let driving = parse_poll_sec(
        env.get("NIO_VEHICLE_POLL_DRIVING_SEC").map(String::as_str),
        DEFAULT_DRIVING_SEC,
    );
    let day = parse_poll_sec(
        env.get("NIO_VEHICLE_POLL_DAY_SEC").map(String::as_str),
        DEFAULT_DAY_SEC,
    );
    let night = parse_poll_sec(
        env.get("NIO_VEHICLE_POLL_NIGHT_SEC").map(String::as_str),
        DEFAULT_NIGHT_SEC,
    );
    let reason = vehicle_poll_reason(vehicle_state, now_ms, offset_ms);
    let (configured, tracked) = match reason {
        "driving" => (driving, TRACK_DRIVING_SEC),
        "day" => (day, TRACK_PARKED_SEC),
        _ => (night, TRACK_PARKED_SEC),
    };
    let interval_sec = if drive_tracking_enabled(env) {
        configured.min(tracked)
    } else {
        configured
    };
    VehiclePollInfo {
        interval_sec,
        reason,
    }
}

pub fn change_poll_interval_sec(env: &std::collections::BTreeMap<String, String>) -> u64 {
    if let Some(value) = env
        .get("NIO_CHANGE_POLL_INTERVAL")
        .filter(|v| !v.is_empty())
    {
        return parse_poll_sec(Some(value), DEFAULT_CHANGE_SEC);
    }
    parse_poll_sec(
        env.get("NIO_POLL_INTERVAL").map(String::as_str),
        DEFAULT_CHANGE_SEC,
    )
}

pub fn min_vehicle_poll_sec(env: &std::collections::BTreeMap<String, String>) -> u64 {
    [
        parse_poll_sec(
            env.get("NIO_VEHICLE_POLL_DRIVING_SEC").map(String::as_str),
            DEFAULT_DRIVING_SEC,
        ),
        parse_poll_sec(
            env.get("NIO_VEHICLE_POLL_DAY_SEC").map(String::as_str),
            DEFAULT_DAY_SEC,
        ),
        parse_poll_sec(
            env.get("NIO_VEHICLE_POLL_NIGHT_SEC").map(String::as_str),
            DEFAULT_NIGHT_SEC,
        ),
    ]
    .into_iter()
    .min()
    .unwrap_or(DEFAULT_DRIVING_SEC)
}

/// Remaining seconds before the next poll when the last success is still inside one interval.
pub fn remaining_poll_sec(
    last_success_ms: Option<i64>,
    interval_sec: u64,
    now_ms: i64,
) -> Option<u64> {
    let last = last_success_ms?;
    let interval = interval_sec.max(15) as i64 * 1000;
    let left = (last + interval - now_ms + 999).div_euclid(1000);
    if left > 0 {
        Some((left as u64).max(15))
    } else {
        None
    }
}

pub fn shanghai_offset() -> i64 {
    SHANGHAI_OFFSET_MS
}
