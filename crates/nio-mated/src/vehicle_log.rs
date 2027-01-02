//! What the log says about a reading of the vehicle status.

use crate::fetch_log::append;
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_fetch::VehicleSnapshot;
use serde_json::{json, Value};
use std::path::Path;

fn clock(ts: i64, offset_ms: i64) -> String {
    let sec = (ts + offset_ms).rem_euclid(DAY_MS) / 1000;
    format!("{:02}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
}

/// 12345.6 as 12,345.6
fn with_commas(km: f64) -> String {
    fn grouped(whole: u64) -> String {
        match whole {
            0..=999 => whole.to_string(),
            _ => format!("{},{:03}", grouped(whole / 1000), whole % 1000),
        }
    }
    let text = km.to_string();
    let (whole, rest) = text.split_at(text.find('.').unwrap_or(text.len()));
    whole
        .parse()
        .map_or(text.clone(), |whole| grouped(whole) + rest)
}

pub fn started(dir: &Path) {
    append(dir, "vehicle", "info", "车辆 · 开始拉取…", None);
}

pub fn succeeded(dir: &Path, report: &VehicleSnapshot, answer: &Value, url: &str) {
    let day = local_day_key(report.ts, SHANGHAI_OFFSET_MS);
    let message = format!(
        "采样 {day} {} · 电量 {}% · 标准续航 {}km · 实际 {}km · 里程 {}km",
        clock(report.ts, SHANGHAI_OFFSET_MS),
        report.soc,
        report.range,
        report.actual_range,
        with_commas(report.mileage),
    );
    let said = |path: &str| answer.pointer(path).filter(|value| !value.is_null());
    let code = said("/result_code").or_else(|| said("/resultCode"));
    let detail = json!({
        "kind": "vehicle",
        "result": "success",
        "resultCode": code.cloned().unwrap_or_else(|| "success".into()),
        "sampleTime": format!("{}T{}Z", local_day_key(report.ts, 0), clock(report.ts, 0)),
        "socPercent": report.soc,
        "rangeKm": {"standard": report.range, "actual": report.actual_range},
        "mileageKm": report.mileage,
        "location": {
            "lat": report.lat,
            "lng": report.lng,
            "address": said("/data/status/position_status/address"),
        },
        "temperature": {"insideC": report.inside_temp, "outsideC": report.outside_temp},
        "vehicleState": report.vehicle_state,
        "chargeState": said("/data/status/soc_status/charge_state"),
        "apiRequest": {"method": "GET", "url": url},
        "rawResponse": answer,
    });
    append(dir, "vehicle", "success", &message, Some(&detail));
}

pub fn failed(dir: &Path, reason: &str) {
    let detail = json!({
        "kind": "vehicle",
        "result": "error",
        "reason": reason,
        "hint": hint(reason),
    });
    let message = format!("拉取失败：{reason}");
    append(dir, "vehicle", "error", &message, Some(&detail));
}

/// What the owner can do about it, if anything.
fn hint(reason: &str) -> Option<&'static str> {
    const LOGIN: [&str; 8] = [
        "sign",
        "签名",
        "401",
        "403",
        "unauthorized",
        "token",
        "登录",
        "鉴权",
    ];
    const SERVER: [&str; 7] = ["html", "502", "503", "504", "gateway", "timeout", "network"];
    let lower = reason.to_lowercase();
    let about = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    // First, as it names a server and the words below could be part of a name.
    if nio_fetch::is_unreached(reason) {
        Some("连不上蔚来，稍后会自动再试。一直这样的话，请检查网络")
    } else if reason.contains("车况未获授权") {
        Some("车辆列表已读取，请在蔚来 App 确认当前账号对这辆车的车况查看权限。")
    } else if about(&LOGIN) {
        Some("登录可能失效了，请重新登录；手动填写接口地址的，请在「设置 → 同步与设置 → 高级」里换成新的")
    } else if about(&SERVER) {
        Some("蔚来的服务器没有正常回答，稍后会自动再试")
    } else {
        None
    }
}
