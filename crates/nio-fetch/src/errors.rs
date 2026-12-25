use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NioErrorKind {
    Sign,
    Auth,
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

fn field<'a>(payload: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    payload.and_then(|p| p.as_object()).and_then(|o| o.get(key))
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(_) => String::new(),
    }
}

fn coalesce_string(payload: Option<&Value>, keys: &[&str]) -> String {
    for key in keys {
        if let Some(value) = field(payload, key) {
            if !value.is_null() {
                return js_string(Some(value));
            }
        }
    }
    String::new()
}

pub fn classify_vehicle_api_failure(payload: Option<&Value>, http_status: u16) -> NioError {
    let code = coalesce_string(payload, &["result_code", "resultCode"]);
    let desc = {
        let first = coalesce_string(payload, &["display_msg"]);
        if !first.is_empty() {
            first
        } else {
            let second = coalesce_string(payload, &["message"]);
            if !second.is_empty() {
                second
            } else {
                let third = coalesce_string(payload, &["debug_msg"]);
                if !third.is_empty() {
                    third
                } else {
                    let fourth = coalesce_string(payload, &["result_desc"]);
                    if !fourth.is_empty() {
                        fourth
                    } else {
                        code.clone()
                    }
                }
            }
        }
    };

    if code == "sign_failed" || code.to_lowercase().contains("sign") {
        let shown = if code.is_empty() {
            "sign_failed".to_string()
        } else {
            code
        };
        return NioError::sign(format!(
            "签名被拒绝（{shown}）：打开「更新 Token」，选中失效的那条，把完整地址贴在上面。"
        ));
    }
    let blob = format!("{code} {desc}").to_lowercase();
    if http_status == 401
        || http_status == 403
        || blob.contains("auth")
        || blob.contains("token")
        || blob.contains("login")
        || blob.contains("unauthor")
    {
        let suffix = if code.is_empty() {
            String::new()
        } else {
            format!(" · {code}")
        };
        return NioError::auth(format!(
            "Token 被拒绝（HTTP {http_status}{suffix}）：请在「数据同步」重新登录或更新 Token。"
        ));
    }
    let shown = if !desc.is_empty() {
        desc
    } else if !code.is_empty() {
        code
    } else {
        http_status.to_string()
    };
    NioError::generic(format!("车辆 API 失败: {shown}"))
}

pub fn classify_change_api_failure(payload: Option<&Value>, http_status: u16) -> NioError {
    let code = coalesce_string(payload, &["resultCode", "result_code"]);
    let msg = coalesce_string(payload, &["resultMsg", "result_desc", "debug_msg"]);
    if code == "0000" || code == "success" {
        return NioError::generic("换电接口不应在此分类");
    }
    let blob = format!("{code} {msg}").to_lowercase();
    if http_status == 401
        || http_status == 403
        || blob.contains("auth")
        || blob.contains("token")
        || blob.contains("login")
        || blob.contains("unauthor")
        || msg.contains("用户名不能为空")
    {
        let shown = if !msg.is_empty() {
            msg
        } else if !code.is_empty() {
            code
        } else {
            http_status.to_string()
        };
        return NioError::auth(format!(
            "换电 Token 无效（{shown}）。请在「数据同步」重新登录或更新换电 Token。"
        ));
    }
    let shown = if !msg.is_empty() {
        msg
    } else if !code.is_empty() {
        code
    } else {
        http_status.to_string()
    };
    NioError::generic(format!("换电接口失败: {shown}"))
}

pub fn error_kind_label(kind: Option<NioErrorKind>) -> &'static str {
    match kind {
        Some(NioErrorKind::Sign) => "签名错误",
        Some(NioErrorKind::Auth) => "Token 错误",
        _ => "拉取错误",
    }
}

pub fn error_kind_hint(kind: Option<NioErrorKind>) -> Option<&'static str> {
    match kind {
        Some(NioErrorKind::Sign) => Some("打开「更新 Token」，选中失效的那条，完整地址贴在上面。"),
        Some(NioErrorKind::Auth) => Some("请在「数据同步」重新登录或更新 Token。"),
        _ => None,
    }
}

/// Classification inside `fetchWithSession` after receiving a response.
/// `rvs` = path starts with `/api/2/rvs/vehicle/`; `widget` = path ends with `/widget/info`.
pub fn classify_session_response(
    rvs: bool,
    widget: bool,
    http_status: u16,
    payload: Option<&Value>,
) -> Option<NioError> {
    let code = coalesce_string(payload, &["result_code", "resultCode"]);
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
    let empty_user = field(payload, "resultMsg").and_then(|v| v.as_str()) == Some("用户名不能为空");
    if expired || denied || empty_user {
        return Some(NioError::auth(format!("蔚来会话失效（{reason}）")));
    }
    None
}
