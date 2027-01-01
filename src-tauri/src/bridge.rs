//! HTTP client + translation between the desktop React `AccountStatus` contract and
//! the Rust `nio-mated` session API.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderValue, ORIGIN};
use serde::Serialize;
use serde_json::{json, Value};

use crate::state::AppState;

pub const HEADER_X_DASH: &str = "x-dash";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub logged_in: bool,
    /// The owner has unbound the account of the shown car.
    pub unbound: bool,
    pub expires_at: Option<i64>,
    pub last_renewed_at: Option<i64>,
    pub message: String,
    pub cars: Vec<CarStatus>,
    /// Cars that have left the account, as `/api/session` lists them.
    pub companions: Value,
    pub vehicle_id: Option<String>,
    pub vehicle_error: String,
    pub brand: String,
    /// Every signed-in account as `/api/session` lists it; a server of an older version has none.
    pub accounts: Value,
    /// Check-ins and benefits belong to a NIO account, whatever car is shown.
    pub nio: bool,
    /// What this Mac may do on a server it is connected to; an older version does not say.
    pub access: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct CarStatus {
    pub id: String,
    /// The main window names its car with this in every request.
    pub key: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub paused: bool,
    /// Its login has ended: only its records can be looked at.
    pub expired: bool,
    /// The owner has unbound its account; `expired` is set then too.
    pub unbound: bool,
    /// The key of the account that reads it.
    pub account: Option<String>,
}

pub struct Translated {
    pub status: AccountStatus,
    pub keys: HashMap<String, String>,
}

pub fn origin(state: &AppState) -> String {
    format!("http://127.0.0.1:{}", state.port())
}

pub fn translate_session(body: &Value) -> Translated {
    let phase = body.get("phase").and_then(Value::as_str).unwrap_or("idle");
    let notice = body
        .get("notice")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let access = body.get("access").cloned().unwrap_or(Value::Null);
    let Some(session) = body.get("session").filter(|value| value.is_object()) else {
        return Translated {
            status: AccountStatus {
                logged_in: false,
                unbound: false,
                expires_at: None,
                last_renewed_at: None,
                message: notice,
                cars: Vec::new(),
                companions: json!([]),
                vehicle_id: None,
                vehicle_error: String::new(),
                brand: "nio".into(),
                accounts: json!([]),
                nio: true,
                access,
            },
            keys: HashMap::new(),
        };
    };
    let result = session.get("result").and_then(Value::as_str).unwrap_or("");
    let mut cars = Vec::new();
    let mut keys = HashMap::new();
    let mut selected = None;
    if let Some(list) = session.get("vehicles").and_then(Value::as_array) {
        for item in list {
            let Some(id) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            let key = item
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("我的车辆")
                .to_string();
            let model = item
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_string);
            let image = item
                .get("image")
                .and_then(Value::as_str)
                .map(str::to_string);
            if item.get("selected").and_then(Value::as_bool) == Some(true) {
                selected = Some(id.to_string());
            }
            keys.insert(id.to_string(), key.clone());
            cars.push(CarStatus {
                id: id.to_string(),
                key: key.clone(),
                name,
                model,
                image,
                paused: item.get("paused").and_then(Value::as_bool) == Some(true),
                expired: item.get("expired").and_then(Value::as_bool) == Some(true),
                unbound: item.get("unbound").and_then(Value::as_bool) == Some(true),
                account: item
                    .get("account")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            });
        }
    }
    let unbound = session.get("unbound").and_then(Value::as_bool) == Some(true);
    let message = if notice.is_empty() && unbound {
        "这个账号已解除绑定，已停止更新，以前的记录照常查看".to_string()
    } else if notice.is_empty() && result == "reauth" {
        "登录已失效，已停止更新，请重新登录".to_string()
    } else if notice.is_empty() && phase == "renewing" {
        "正在更新会话…".to_string()
    } else {
        notice
    };
    let last_renewed_at = session
        .get("extendedAt")
        .and_then(Value::as_i64)
        .or_else(|| session.get("rotatedAt").and_then(Value::as_i64))
        .or_else(|| session.get("checkedAt").and_then(Value::as_i64));
    Translated {
        status: AccountStatus {
            // A login that NIO refused has to be replaced, so the pages offer the login form.
            logged_in: result != "reauth",
            unbound,
            expires_at: session.get("expiresAt").and_then(Value::as_i64),
            last_renewed_at,
            message,
            cars,
            companions: session.get("companions").cloned().unwrap_or(json!([])),
            vehicle_id: selected,
            vehicle_error: String::new(),
            brand: session
                .get("brand")
                .and_then(Value::as_str)
                .unwrap_or("nio")
                .to_string(),
            accounts: body.get("accounts").cloned().unwrap_or(json!([])),
            access,
            nio: match session.get("nioAccount") {
                Some(account) => !account.is_null(),
                None => {
                    session
                        .get("brand")
                        .and_then(Value::as_str)
                        .unwrap_or("nio")
                        == "nio"
                }
            },
        },
        keys,
    }
}

pub async fn get_json(state: &AppState, path: &str) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(format!("{}{}", origin(state), path))
        .header("Accept", "application/json")
        .header("X-Desktop", "1")
        .send()
        .await
        .map_err(|e| format!("无法连接本地服务: {e}"))?;
    let status = response.status();
    let value: Value = response.json().await.unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        return Err(error_text(status.as_u16(), &value));
    }
    Ok(value)
}

/// A picture from the local service.
pub async fn get_bytes(state: &AppState, path: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(format!("{}{}", origin(state), path))
        .header("X-Desktop", "1")
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .map_err(|e| e.to_string())?;
    let body = response.bytes().await.map_err(|e| e.to_string())?;
    Ok(body.to_vec())
}

pub async fn post_json(
    state: &AppState,
    path: &str,
    body: Option<Value>,
    extra_headers: &[(&str, &str)],
) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let mut headers = HeaderMap::new();
    headers.insert(
        ORIGIN,
        HeaderValue::from_str(&origin(state)).map_err(|e| e.to_string())?,
    );
    for (name, value) in extra_headers {
        if let (Ok(key), Ok(val)) = (
            reqwest::header::HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.insert(key, val);
        }
    }
    let mut request = client
        .post(format!("{}{}", origin(state), path))
        .headers(headers)
        .header(HEADER_X_DASH, "1")
        .header("Accept", "application/json");
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request
        .send()
        .await
        .map_err(|e| format!("无法连接本地服务: {e}"))?;
    let status = response.status();
    let value: Value = response.json().await.unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        return Err(error_text(status.as_u16(), &value));
    }
    Ok(value)
}

fn error_text(code: u16, value: &Value) -> String {
    if let Some(message) = value.get("error").and_then(Value::as_str) {
        if !message.is_empty() {
            return message.to_string();
        }
    }
    match code {
        401 => "登录已失效，请重新登录".into(),
        403 => "请从本机应用操作".into(),
        404 => "未找到对应数据".into(),
        409 => "正在处理其他账号操作，请稍后重试".into(),
        _ => format!("本地服务请求失败（{code}）"),
    }
}

pub async fn status(state: &AppState) -> Result<Translated, String> {
    let body = get_json(state, "/api/session").await?;
    Ok(translate_session(&body))
}

/// Poll `/api/session` until the session state machine returns to `idle`.
pub async fn wait_idle(state: &AppState, timeout: Duration) -> Result<Value, String> {
    let started = Instant::now();
    loop {
        let body = get_json(state, "/api/session").await?;
        let phase = body.get("phase").and_then(Value::as_str).unwrap_or("idle");
        if phase == "idle" {
            return Ok(body);
        }
        if started.elapsed() > timeout {
            return Err("操作超时，请稍后重试".into());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_refused_by_nio_asks_for_a_new_one() {
        let session = |result: &str, notice: &str| {
            translate_session(&json!({
                "phase": "idle", "notice": notice,
                "session": { "result": result, "vehicles": [{ "id": "v1", "key": "k1", "expired": result == "reauth" }] },
            }))
            .status
        };
        let refused = session("reauth", "");
        assert!(!refused.logged_in);
        assert_eq!(refused.message, "登录已失效，已停止更新，请重新登录");
        assert!(refused.cars[0].expired, "the car stays, with its records");
        assert_eq!(
            refused.cars[0].key, "k1",
            "the window asks for its car by this"
        );
        // Who unbound the account does not want to be asked to sign in again.
        let unbound = json!({ "session": { "result": "reauth", "unbound": true, "vehicles": [] } });
        let unbound = translate_session(&unbound).status;
        assert!(unbound.unbound && !unbound.message.contains("登录"));
        // Being offline is not a refusal.
        assert!(session("retry", "").logged_in);
    }
}
