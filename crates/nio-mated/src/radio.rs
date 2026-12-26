//! NIO Radio daily listen check-in and calendar reward claiming, ported from
//! `scripts/nio-radio.ts`.

use crate::checkin::{load_checkin_fetch_config, send_checkin_request, CheckinError, CheckinJob};
use nio_fetch::Transport;
use serde_json::{json, Value};

pub const GATEWAY: &str = "https://gateway-front-external.nio.com/moat/10086";
pub const RADIO_EVENT: &str = "listen";
pub const RADIO_MODULE_ID: &str = "114";

#[derive(Debug, Clone, PartialEq)]
pub struct RadioCheckinStatus {
    pub checked_in: bool,
    pub continuous_days: i64,
    pub credit: i64,
    pub tip: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadioReward {
    pub task_id: String,
    pub check_day: String,
    pub award_id: String,
    pub award_name: String,
    pub prize_type: String,
    pub award_type: String,
    pub claimable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadioSubmitResult {
    pub checked_in: bool,
    pub already_checked_in: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RadioRunResult {
    pub checked_in: bool,
    pub already_checked_in: bool,
    pub continuous_days: i64,
    pub claimed: Vec<String>,
    pub errors: Vec<String>,
}

fn record(value: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn array(value: Option<&Value>) -> Vec<&Value> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value {
        None => None,
        Some(Value::Null) => Some(0.0),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(Value::Number(n)) => n.as_f64().filter(|v| v.is_finite()),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else {
                trimmed.parse::<f64>().ok().filter(|v| v.is_finite())
            }
        }
        Some(_) => None,
    }
}

fn boolish(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() == Some(1.0),
        Some(Value::String(s)) => s == "1" || s == "true",
        _ => false,
    }
}

fn coalesce<'a>(values: &[Option<&'a Value>]) -> Option<&'a Value> {
    values
        .iter()
        .flatten()
        .copied()
        .find(|value| !value.is_null())
}

fn result_code(raw: &Value) -> String {
    let map = record(Some(raw));
    let value = map
        .and_then(|m| m.get("result_code"))
        .filter(|v| !v.is_null())
        .or_else(|| {
            map.and_then(|m| m.get("resultCode"))
                .filter(|v| !v.is_null())
        });
    text(value).to_lowercase()
}

fn result_message(raw: &Value, fallback: &str) -> String {
    let map = record(Some(raw));
    let value = map.and_then(|m| {
        coalesce(&[
            m.get("display_msg"),
            m.get("message"),
            m.get("debug_msg"),
            m.get("result_desc"),
        ])
    });
    let message = text(value);
    if message.is_empty() {
        fallback.to_string()
    } else {
        message
    }
}

pub fn parse_radio_checkin(raw: &Value) -> RadioCheckinStatus {
    let data = record(record(Some(raw)).and_then(|m| m.get("data")));
    let stats = record(data.and_then(|m| m.get("stats")));
    let tip = text(data.and_then(|m| m.get("tip")));
    RadioCheckinStatus {
        checked_in: boolish(data.and_then(|m| m.get("checked_in"))),
        continuous_days: number(stats.and_then(|m| m.get("continuous_days"))).unwrap_or(0.0) as i64,
        credit: number(data.and_then(|m| m.get("credit"))).unwrap_or(0.0) as i64,
        tip: (!tip.is_empty()).then_some(tip),
    }
}

pub fn parse_radio_rewards(raw: &Value) -> Vec<RadioReward> {
    let tasks =
        array(record(record(Some(raw)).and_then(|m| m.get("data"))).and_then(|m| m.get("tasks")));
    let mut rewards = Vec::new();
    for item in tasks {
        let detail = record(record(Some(item)).and_then(|m| m.get("task_detail")));
        let award = record(detail.and_then(|m| m.get("award")));
        let task_id = text(detail.and_then(|m| m.get("task_id")));
        let prize_type = text(award.and_then(|m| m.get("prize_type")));
        let check_day = text(award.and_then(|m| m.get("check_day")));
        let award_id = text(award.and_then(|m| m.get("award_id")));
        let award_name_value = coalesce(&[
            award.and_then(|m| m.get("award_name")),
            award.and_then(|m| m.get("name")),
            detail.and_then(|m| m.get("task_name")),
        ]);
        let award_name = {
            let name = text(award_name_value);
            if name.is_empty() {
                task_id.clone()
            } else {
                name
            }
        };
        let award_type = text(award.and_then(|m| m.get("award_type")));
        let claimable = !task_id.is_empty()
            && boolish(detail.and_then(|m| m.get("completed")))
            && !boolish(detail.and_then(|m| m.get("received")))
            && prize_type != "mall";
        if task_id.is_empty() {
            continue;
        }
        rewards.push(RadioReward {
            task_id,
            check_day,
            award_id,
            award_name,
            prize_type,
            award_type,
            claimable,
        });
    }
    rewards
}

async fn radio_request<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    path: &str,
    method: &str,
    body: Option<&str>,
    content_type: Option<&str>,
) -> Result<Value, CheckinError> {
    let config = load_checkin_fetch_config(&job.env, job.active_session())
        .map_err(CheckinError::generic)?
        .ok_or_else(|| CheckinError::generic("请先登录蔚来账号或配置签到 Token"))?;
    let mut headers = config.headers;
    headers.insert("Accept".to_string(), "application/json".to_string());
    if let Some(content_type) = content_type {
        headers.insert("Content-Type".to_string(), content_type.to_string());
    }
    let url = format!("{GATEWAY}{path}");
    let (status, payload, _text) =
        send_checkin_request(transport, job, &url, method, &headers, body).await?;
    if status >= 400 {
        return Err(CheckinError::generic(format!(
            "NIO Radio 接口 HTTP {status}"
        )));
    }
    match payload {
        Some(raw) if raw.is_object() => Ok(raw),
        _ => Err(CheckinError::generic("NIO Radio 接口返回格式异常")),
    }
}

pub async fn fetch_radio_checkin_status<T: Transport>(
    transport: &T,
    job: &CheckinJob,
) -> Result<RadioCheckinStatus, CheckinError> {
    let raw = radio_request(
        transport,
        job,
        &format!("/c/award_cn/checkin?event={RADIO_EVENT}"),
        "GET",
        None,
        None,
    )
    .await?;
    Ok(parse_radio_checkin(&raw))
}

pub async fn submit_radio_checkin<T: Transport>(
    transport: &T,
    job: &CheckinJob,
) -> Result<RadioSubmitResult, CheckinError> {
    let raw = radio_request(
        transport,
        job,
        "/c/award_cn/checkin",
        "POST",
        Some(&format!("event={RADIO_EVENT}")),
        Some("application/x-www-form-urlencoded"),
    )
    .await?;
    let code = result_code(&raw);
    if code == "already_checked_in" || code == "repeat_checkin" {
        return Ok(RadioSubmitResult {
            checked_in: true,
            already_checked_in: true,
        });
    }
    let status = parse_radio_checkin(&raw);
    if code == "success" || code == "0000" || status.checked_in {
        return Ok(RadioSubmitResult {
            checked_in: status.checked_in,
            already_checked_in: false,
        });
    }
    let fallback = if code.is_empty() {
        "未知错误".to_string()
    } else {
        code
    };
    Err(CheckinError::generic(format!(
        "收听签到失败: {}",
        result_message(&raw, &fallback)
    )))
}

pub async fn fetch_radio_rewards<T: Transport>(
    transport: &T,
    job: &CheckinJob,
) -> Result<Vec<RadioReward>, CheckinError> {
    let raw = radio_request(
        transport,
        job,
        &format!("/c/task_cn/home?module_id={RADIO_MODULE_ID}&event={RADIO_EVENT}"),
        "GET",
        None,
        None,
    )
    .await?;
    Ok(parse_radio_rewards(&raw))
}

pub async fn claim_radio_reward<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    reward: &RadioReward,
) -> Result<(), CheckinError> {
    let body = json!({
        "task_id": reward.task_id,
        "event": RADIO_EVENT,
        "check_day": reward.check_day,
    })
    .to_string();
    let raw = radio_request(
        transport,
        job,
        "/c/task_cn/award/receive",
        "POST",
        Some(&body),
        Some("application/json"),
    )
    .await?;
    let code = result_code(&raw);
    if code != "success" && code != "0000" && raw.get("data").and_then(Value::as_bool) != Some(true)
    {
        let fallback = if code.is_empty() {
            "未知错误".to_string()
        } else {
            code
        };
        return Err(CheckinError::generic(format!(
            "领取 {} 失败: {}",
            reward.award_name,
            result_message(&raw, &fallback)
        )));
    }
    Ok(())
}

/// Mirrors `runRadioCheckin`: check in when not yet checked in, then claim finished,
/// unclaimed calendar rewards (physical `mall` prizes stay in the App).
pub async fn run_radio_checkin_with<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    claim: bool,
) -> Result<RadioRunResult, CheckinError> {
    let status = fetch_radio_checkin_status(transport, job).await?;
    let mut result = RadioRunResult {
        checked_in: status.checked_in,
        already_checked_in: status.checked_in,
        continuous_days: status.continuous_days,
        claimed: Vec::new(),
        errors: Vec::new(),
    };
    if !status.checked_in {
        let submitted = submit_radio_checkin(transport, job).await?;
        result.checked_in = submitted.checked_in;
        result.already_checked_in = submitted.already_checked_in;
        let after = fetch_radio_checkin_status(transport, job).await?;
        result.continuous_days = after.continuous_days;
    }
    if !claim || !result.checked_in {
        return Ok(result);
    }
    for reward in fetch_radio_rewards(transport, job).await? {
        if !reward.claimable {
            continue;
        }
        match claim_radio_reward(transport, job, &reward).await {
            Ok(()) => result.claimed.push(reward.award_name),
            Err(err) => result.errors.push(err.message),
        }
    }
    Ok(result)
}
