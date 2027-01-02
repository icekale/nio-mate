//! What a refused request means for the owner: paste a new address, sign in again, or wait.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NioErrorKind {
    /// NIO does not accept the signature of the address.
    Sign,
    /// The login or the token no longer counts.
    Auth,
    /// Anything else; the next attempt may well work.
    Generic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NioError {
    pub kind: NioErrorKind,
    pub message: String,
}

impl NioError {
    pub fn new(message: impl Into<String>, kind: NioErrorKind) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
    pub fn sign(message: impl Into<String>) -> Self {
        Self::new(message, NioErrorKind::Sign)
    }
    pub fn auth(message: impl Into<String>) -> Self {
        Self::new(message, NioErrorKind::Auth)
    }
    pub fn generic(message: impl Into<String>) -> Self {
        Self::new(message, NioErrorKind::Generic)
    }
}

impl std::fmt::Display for NioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NioError {}

/// The first of these fields that says something. Codes come as text or as numbers.
fn said(answer: Option<&Value>, fields: &[&str]) -> String {
    let text = |field: &&str| match answer?.get(field)? {
        Value::String(text) => Some(text.clone()),
        value @ (Value::Number(_) | Value::Bool(_)) => Some(value.to_string()),
        _ => None,
    };
    let mut texts = fields.iter().filter_map(text);
    texts.find(|text| !text.is_empty()).unwrap_or_default()
}

/// NIO has many codes for a login that no longer counts, and some answers only say so in words.
fn login_refused(http_status: u16, words: [&str; 2]) -> bool {
    let named = |text: &str| {
        let text = text.to_lowercase();
        ["auth", "token", "login"]
            .iter()
            .any(|word| text.contains(word))
    };
    matches!(http_status, 401 | 403) || words.into_iter().any(named)
}

/// The most telling of these, or the HTTP status when NIO gave no reason.
fn reason(words: [String; 2], http_status: u16) -> String {
    let mut words = words.into_iter().filter(|word| !word.is_empty());
    words.next().unwrap_or_else(|| http_status.to_string())
}

/// For the vehicle status, trips and the list of cars.
pub fn classify_vehicle_api_failure(answer: Option<&Value>, http_status: u16) -> NioError {
    let code = said(answer, &["result_code", "resultCode"]);
    let words = said(
        answer,
        &["display_msg", "message", "debug_msg", "result_desc"],
    );
    if code.to_lowercase().contains("sign") {
        return NioError::sign(format!(
            "蔚来不接受这个地址的签名（{code}）。手动填写的地址过期了，请在「设置 → 同步与设置 → 高级」里换成新的。"
        ));
    }
    if login_refused(http_status, [&code, &words]) {
        let code = match code.as_str() {
            "" => code,
            _ => format!(" · {code}"),
        };
        return NioError::auth(format!(
            "登录已失效（HTTP {http_status}{code}）。请重新登录；手动填写 Token 的，请在「设置 → 同步与设置 → 高级」里换成新的。"
        ));
    }
    NioError::generic(format!(
        "没有读到车况：{}",
        reason([words, code], http_status)
    ))
}

/// For swaps and service orders, which name their fields differently.
pub fn classify_change_api_failure(answer: Option<&Value>, http_status: u16) -> NioError {
    let code = said(answer, &["resultCode", "result_code"]);
    let words = said(answer, &["resultMsg", "result_desc", "debug_msg"]);
    // Without a valid login this API complains about a missing user name.
    let refused = login_refused(http_status, [&code, &words]) || words.contains("用户名不能为空");
    let reason = reason([words, code], http_status);
    if refused {
        NioError::auth(format!(
            "读取订单的登录已失效（{reason}）。请重新登录；手动填写 Token 的，请在「设置 → 同步与设置 → 高级」里换成新的。"
        ))
    } else {
        NioError::generic(format!("没有读到订单：{reason}"))
    }
}

/// Whether an answer to a request of the signed-in account means that it was refused.
/// `rvs` = path starts with `/api/2/rvs/vehicle/`; `widget` = path ends with `/widget/info`.
pub fn classify_session_response(
    rvs: bool,
    widget: bool,
    http_status: u16,
    payload: Option<&Value>,
) -> Option<NioError> {
    let code = said(payload, &["result_code", "resultCode"]);
    let result = {
        let valid = !code.is_empty()
            && code.len() <= 50
            && (code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || code.bytes().all(|b| b.is_ascii_digit()));
        if valid {
            format!(" · {code}")
        } else {
            String::new()
        }
    };
    let reason = format!("HTTP {http_status}{result}");
    if code.to_lowercase().contains("sign") {
        return Some(NioError::sign(format!("蔚来拒绝了请求签名（{reason}）")));
    }
    let expired = matches!(
        code.to_lowercase().as_str(),
        "token_expired" | "expired_token" | "access_token_expired"
    );
    let denied = http_status == 401
        || matches!(
            code.to_lowercase().as_str(),
            "invalid_token"
                | "token_invalid"
                | "unauthorized"
                | "not_login"
                | "auth_failed"
                | "invalid_access_token"
                | "0002"
        );
    if (rvs || widget) && !expired && (denied || http_status == 403) {
        return Some(NioError::generic(format!(
            "{}未获授权（{reason}）",
            if rvs {
                "实时车况"
            } else {
                "小组件车况"
            }
        )));
    }
    let empty_user =
        payload.and_then(|answer| answer["resultMsg"].as_str()) == Some("用户名不能为空");
    if expired || denied || empty_user {
        return Some(NioError::auth(format!("蔚来会话失效（{reason}）")));
    }
    None
}
