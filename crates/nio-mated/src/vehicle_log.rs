//! Fetch-log entries for vehicle polls, mirroring `scripts/fetch-vehicle.ts` and
//! `vehicleSuccessDetail` / `vehicleErrorDetail` in `scripts/fetch-log-detail.ts`.

use nio_core::{local_day_key, SHANGHAI_OFFSET_MS};
use nio_fetch::VehicleSnapshot;
use serde_json::{json, Value};
use std::path::Path;

fn clock(ts: i64, offset_ms: i64) -> String {
    let secs = (ts + offset_ms).rem_euclid(nio_core::DAY_MS) / 1000;
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

fn group_thousands(value: f64) -> String {
    let text = format!("{value}");
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && ch.is_ascii_digit() && (int.len() - i) % 3 == 0 && !out.ends_with('-') {
            out.push(',');
        }
        out.push(ch);
    }
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    out
}

pub fn started(dir: &Path) {
    crate::fetch_log::append(dir, "vehicle", "info", "车辆 · 开始拉取…", None);
}

pub fn succeeded(dir: &Path, snap: &VehicleSnapshot, payload: &Value, url: &str) {
    let status = payload.pointer("/data/status");
    let field = |path: &str| status.and_then(|s| s.pointer(path)).cloned();
    let message = format!(
        "采样 {} {} · 电量 {}% · 标准续航 {}km · 实际 {}km · 里程 {}km",
        local_day_key(snap.ts, SHANGHAI_OFFSET_MS),
        clock(snap.ts, SHANGHAI_OFFSET_MS),
        snap.soc,
        snap.range,
        snap.actual_range,
        group_thousands(snap.mileage),
    );
    let detail = json!({
        "kind": "vehicle",
        "result": "success",
        "resultCode": payload.get("result_code").or_else(|| payload.get("resultCode")).cloned()
            .unwrap_or_else(|| json!("success")),
        "serverTime": payload.pointer("/data/server_time"),
        "sampleTime": format!("{}T{}Z", local_day_key(snap.ts, 0), clock(snap.ts, 0)),
        "socPercent": snap.soc,
        "rangeKm": {"standard": snap.range, "actual": snap.actual_range},
        "mileageKm": snap.mileage,
        "location": {
            "lat": snap.lat,
            "lng": snap.lng,
            "address": field("/position_status/address"),
        },
        "temperature": {"insideC": snap.inside_temp, "outsideC": snap.outside_temp},
        "vehicleState": snap.vehicle_state,
        "lockState": field("/door_status/vehicle_lock_status"),
        "chargeState": field("/soc_status/charge_state"),
        "apiRequest": {"method": "GET", "url": url},
        "rawResponse": payload,
    });
    crate::fetch_log::append(dir, "vehicle", "success", &message, Some(&detail));
}

pub fn failed(dir: &Path, message: &str) {
    let detail = json!({
        "kind": "vehicle",
        "result": "error",
        "reason": message,
        "hint": failure_hint(message),
    });
    crate::fetch_log::append(
        dir,
        "vehicle",
        "error",
        &format!("拉取失败：{message}"),
        Some(&detail),
    );
}

/// The vehicle branches of Node `inferFetchFailureHint`.
fn failure_hint(message: &str) -> Option<&'static str> {
    let lower = message.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    // First, as it names a server and the words below could be part of a name.
    if nio_fetch::is_unreached(message) {
        Some("网络或服务端异常，请稍后重试或检查网络连接")
    } else if message.contains("车况未获授权") {
        Some("车辆列表已读取，请在蔚来 App 确认当前账号对这辆车的车况查看权限。")
    } else if has(&[
        "sign",
        "签名",
        "403",
        "401",
        "unauthorized",
        "token",
        "登录",
        "鉴权",
    ]) {
        Some("可能是 Token 或 sign 过期/无效，请在「数据同步」里更新 API 配置后重试")
    } else if has(&["html", "502", "503", "504", "gateway", "timeout", "network"]) {
        Some("网络或服务端异常，请稍后重试或检查网络连接")
    } else {
        None
    }
}
