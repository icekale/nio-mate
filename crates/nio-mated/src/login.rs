//! Signing in the way the official website's login form does: an SMS code or a password goes to
//! NIO's gateway, which answers with the credential.

use rsa::pkcs8::DecodePublicKey;
use serde_json::{json, Map, Value};
use sha3::{Digest, Sha3_256};
use std::path::Path;
use std::time::Duration;

pub const GATEWAY: &str = "https://gateway-front-external.nio.com/moat/1100518";
pub const ONVO_GATEWAY: &str = "https://gateway-front-external.nio.com/moat/1100173";
pub const FIREFLY_GATEWAY: &str = "https://gateway-front-external.nio.com/moat/1100512";
const ORIGIN: &str = "https://www.nio.cn";
const ONVO_ORIGIN: &str = "https://auth.onvo.cn";
const ONVO_APP_ID: &str = "1100173";
const FIREFLY_ORIGIN: &str = "https://auth.firefly.com.cn";
const FIREFLY_APP_ID: &str = "1100512";
pub const LOGIN_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// The app the credential is issued for, so that it can read the vehicle as well.
const APP_ID: &str = "10002";
const MISSING_TOKEN: &str = "登录响应中未找到会话凭据";

/// The website appends one of these, chosen by the first character, before hashing.
const PEPPERS: [&str; 10] = [
    "2976ae25f6b04f719f351e2fd890fa50",
    "ed8abe8d1fc3456a8a1e366151c2a6b7",
    "6b10b3f89d1c4bfa8199ff3f74aa2887",
    "a76d51834a4f4609a38d1a0f5e3d6465",
    "e6be849e07c64511a17b777743021af3",
    "3edb5e23e8b34f848af4888feb169e9b",
    "c527b8e5816346c6a586e7ea9db27fa5",
    "bb719cd4f60d4567a19103187e855b30",
    "85c9ff17d6cf46bbbea8e8671d25a944",
    "9341dc8b84bb422598a890273a28fe09",
];

pub fn gateway_of(brand: nio_auth::Brand) -> &'static str {
    match brand {
        nio_auth::Brand::Nio => GATEWAY,
        nio_auth::Brand::Onvo => ONVO_GATEWAY,
        nio_auth::Brand::Firefly => FIREFLY_GATEWAY,
    }
}

fn hash_password(password: &str) -> String {
    let first = password.encode_utf16().next().unwrap_or(0);
    let pepper = PEPPERS[usize::from(first) % PEPPERS.len()];
    let digest = Sha3_256::digest(format!("{password}{pepper}"));
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// RSA-OAEP with SHA3-256 for the label and SHA-256 for the mask, like the website's script.
fn encrypt_password(public_key: &str, password: &str) -> Result<String, String> {
    use base64::engine::{general_purpose::*, DecodePaddingMode, GeneralPurpose};
    use base64::{alphabet, Engine};
    const BAD_KEY: &str = "登录公钥格式无效";
    let lenient = GeneralPurpose::new(
        &alphabet::URL_SAFE,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let der = lenient
        .decode(public_key.trim().replace('+', "-").replace('/', "_"))
        .map_err(|_| BAD_KEY)?;
    let key = rsa::RsaPublicKey::from_public_key_der(&der).map_err(|_| BAD_KEY)?;
    let padding = rsa::Oaep::new_with_mgf_hash::<Sha3_256, sha2::Sha256>();
    key.encrypt(
        &mut rand::rngs::OsRng,
        padding,
        hash_password(password).as_bytes(),
    )
    .map(|bytes| URL_SAFE.encode(bytes))
    .map_err(|_| BAD_KEY.to_string())
}

fn plain_mobile(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

fn valid_mobile(mobile: &str, country: &str) -> bool {
    let digits = mobile.bytes().all(|byte| byte.is_ascii_digit());
    match country {
        "86" => digits && mobile.len() == 11 && mobile.starts_with('1'),
        _ => digits && (5..=15).contains(&mobile.len()),
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The first of `keys` that is present and not empty.
fn first<'a>(sources: &[&'a Value], keys: &[&str]) -> Option<&'a Value> {
    sources
        .iter()
        .flat_map(|source| keys.iter().map(move |key| &source[*key]))
        .find(|value| !value.is_null() && *value != "")
}

fn error_message(code: &str, body: &Value, otherwise: &str) -> String {
    let given = [&body["display_msg"], &body["message"]]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|message| !message.is_empty())
        .unwrap_or(otherwise);
    let known = match code {
        "vc_sending_upper_limit_reached" => "短信获取次数已达当日上限",
        "vc_expired" => "验证码已过期，请重新获取",
        "vc_validation_failed" => "验证码错误，请重试",
        "vc_validation_failed_times" => "验证码错误次数过多，请稍后再试",
        "no_registration" => "该手机号尚未注册，请先注册蔚来账号",
        "require_captcha" => "需要完成安全验证",
        "password_error" | "password_incorrect" | "mobile_password_error" => "手机号或密码不正确",
        _ if !given.is_empty() => given,
        "frequent_operation" => "操作频繁，请稍后再试",
        "" => "登录失败（未知错误）",
        other => return format!("登录失败（{other}）"),
    };
    known.to_string()
}

fn looks_like_token(token: &str) -> bool {
    let body = token
        .strip_suffix("==")
        .or_else(|| token.strip_suffix('='))
        .unwrap_or(token);
    (16..=8192).contains(&body.len())
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.~+/-".contains(&byte))
}

fn jwt_expiry(token: &str) -> Option<f64> {
    use base64::Engine;
    let parts: Vec<_> = token.split('.').collect();
    let [_, payload, _] = parts[..] else {
        return None;
    };
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let payload: Value = serde_json::from_slice(&bytes).ok()?;
    payload["exp"].as_f64()
}

/// Finds the credential and the account in an answer whose layout differs between the endpoints.
fn read_credential(body: &Value, now_ms: i64) -> Option<Value> {
    let data = if body["data"].is_null() {
        body
    } else {
        &body["data"]
    };
    let mut candidates: Vec<&Value> = [
        "login_info",
        "account_login_info",
        "account_info",
        "user_info",
    ]
    .iter()
    .map(|key| &data[*key])
    .filter(|value| value.is_object())
    .collect();
    candidates.push(data);
    for item in &candidates {
        let token = ["token", "access_token", "accessToken"]
            .iter()
            .map(|key| &item[*key])
            .find(|value| !value.is_null());
        let Some(token) = token
            .and_then(Value::as_str)
            .filter(|token| looks_like_token(token))
        else {
            continue;
        };
        let mut sources = vec![*item];
        sources.extend(&candidates);
        let number = |keys: &[&str]| {
            first(&sources, keys)
                .and_then(Value::as_f64)
                .filter(|number| *number > 0.0)
        };
        let expires = number(&["expires_at", "expire_time", "expiresAt", "expires"])
            .map(|at| if at < 1e11 { at * 1000.0 } else { at })
            .or_else(|| number(&["expires_in"]).map(|secs| now_ms as f64 + secs * 1000.0))
            .or_else(|| jwt_expiry(token).map(|at| at * 1000.0));
        let user = first(&sources, &["account_id", "userId", "user_id", "accountId"]);
        let mut result = json!({
            "token": token,
            "expiresAt": expires.map(|at| at as i64),
            "userId": user.map(text).unwrap_or_default(),
        });
        if let Some(kind) = item["token_type"].as_str() {
            result["tokenType"] = json!(kind);
        }
        return Some(result);
    }
    None
}

/// What NIO sees as the device; kept so that every login comes from the same one.
#[derive(Clone)]
pub struct DeviceIdentity {
    pub id: String,
    pub terminal: String,
}

impl DeviceIdentity {
    pub fn load(data_dir: &Path) -> Self {
        let file = data_dir.join("login-device.json");
        let saved: Value = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let saved_text = |key: &str| {
            let value = saved[key].as_str().filter(|value| !value.is_empty());
            value.map(str::to_string)
        };
        if let (Some(id), Some(terminal)) = (saved_text("deviceId"), saved_text("terminal")) {
            return Self { id, terminal };
        }
        let segment = |length: usize| -> String {
            use rand::Rng;
            const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
            let mut random = rand::thread_rng();
            (0..length)
                .map(|_| char::from(LETTERS[random.gen_range(0..LETTERS.len())]))
                .collect()
        };
        let identity = Self {
            id: format!("{}-{}", segment(4), segment(23)),
            terminal: r#"{"name":"otherH5","model":"other"}"#.to_string(),
        };
        // If it cannot be saved, it serves this login only.
        let _ = identity.save(&file);
        identity
    }

    fn save(&self, file: &Path) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let content = json!({"deviceId": self.id, "terminal": self.terminal});
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(file)?
            .write_all(content.to_string().as_bytes())
    }
}

pub struct LoginClient {
    http: reqwest::Client,
    gateway: String,
    brand: nio_auth::Brand,
    /// 随最终登录请求发送的 `Black-Box`；`None` 或不设置时不发送该头（保留旧测试/无指纹路径）。
    blackbox: Option<String>,
}

enum Body {
    None,
    Json(Value),
    Form(String),
}

impl LoginClient {
    pub fn new(gateway: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(LOGIN_USER_AGENT)
            .build()
            .map_err(|err| err.to_string())?;
        Ok(Self {
            http,
            gateway: gateway.to_string(),
            brand: nio_auth::Brand::Nio,
            blackbox: None,
        })
    }

    pub fn with_brand(mut self, brand: nio_auth::Brand) -> Self {
        self.brand = brand;
        self
    }

    fn origin(&self) -> &'static str {
        match self.brand {
            nio_auth::Brand::Nio => ORIGIN,
            nio_auth::Brand::Onvo => ONVO_ORIGIN,
            nio_auth::Brand::Firefly => FIREFLY_ORIGIN,
        }
    }

    fn app_id(&self) -> &'static str {
        match self.brand {
            nio_auth::Brand::Nio => APP_ID,
            nio_auth::Brand::Onvo => ONVO_APP_ID,
            nio_auth::Brand::Firefly => FIREFLY_APP_ID,
        }
    }

    /// 给最终登录请求附上 `Black-Box`。空字符串等同不附（与 Node 版空结果容忍一致）。
    pub fn with_blackbox(mut self, blackbox: impl Into<String>) -> Self {
        let blackbox = blackbox.into();
        let trimmed = blackbox.trim();
        self.blackbox = (!trimmed.is_empty()).then(|| trimmed.to_string());
        self
    }

    /// 纯 Rust 取一枚新的登录用同盾 Black-Box（一次轻量 GET，不启动浏览器）。
    /// 设备画像来自 `data_dir` 下的每安装随机种子，不在仓库里共享。
    pub async fn fresh_login_blackbox(&self, data_dir: &std::path::Path) -> Result<String, String> {
        crate::blackbox::fetch_login_blackbox(&self.http, data_dir).await
    }

    /// Returns the status and the JSON answer; an answer that is not JSON counts as empty.
    async fn send(
        &self,
        path: &str,
        body: Body,
        blackbox: Option<&str>,
    ) -> Result<(u16, Value), String> {
        let url = format!("{}/n/a/user/access/{path}?hash_type=sha256", self.gateway);
        let origin = self.origin();
        let request = match body {
            Body::None => self.http.get(url),
            Body::Json(value) => self
                .http
                .post(url)
                .header("Content-Type", "application/json")
                .body(value.to_string()),
            Body::Form(form) => self
                .http
                .post(url)
                .header(
                    "Content-Type",
                    "application/x-www-form-urlencoded;charset=UTF-8",
                )
                .body(form),
        };
        let mut request = request
            .header("Accept", "application/json, text/plain, */*")
            .header("Accept-Language", "zh-CN,zh;q=0.9")
            .header("Origin", origin)
            .header("Referer", format!("{origin}/"));
        if let Some(blackbox) = blackbox.map(str::trim).filter(|value| !value.is_empty()) {
            request = request.header("Black-Box", blackbox);
        }
        let response = request.send().await.map_err(|err| {
            eprintln!("[nio-mated] 登录请求失败: {}", err.without_url());
            "无法连接蔚来登录服务，请稍后重试".to_string()
        })?;
        let status = response.status().as_u16();
        let bytes = response.bytes().await.unwrap_or_default();
        Ok((status, serde_json::from_slice(&bytes).unwrap_or(json!({}))))
    }

    /// Asks for an SMS code. A refusal is a normal answer here: it may ask for a captcha.
    pub async fn send_code(&self, input: &Value) -> Result<Value, String> {
        let (mobile, country) = account(input);
        let answer = |ok: bool, code: &str, message: String| json!({"ok": ok, "requireCaptcha": false, "code": code, "message": message});
        if !valid_mobile(&mobile, &country) {
            let message = "请输入正确的手机号".to_string();
            return Ok(answer(false, "invalid_mobile", message));
        }
        let mut payload = Map::new();
        let mut set = |key: &str, value: String| payload.insert(key.into(), json!(value));
        set("mobile", mobile);
        set("country_code", country);
        set("classifier", "login".into());
        let captcha = &input["captcha"];
        if captcha.is_object() {
            set("captcha_id", text(&captcha["id"]));
            set("captcha_ticket", text(&captcha["ticket"]));
            let kind = Some(text(&captcha["type"])).filter(|kind| !kind.is_empty());
            set("captcha_type", kind.unwrap_or("netease".into()));
        }
        let body = Body::Json(Value::Object(payload));
        let (status, body) = self.send("verification_code", body, None).await?;
        Ok(match text(&body["result_code"]).as_str() {
            "success" => answer(true, "success", "验证码已发送".into()),
            code @ "require_captcha" => {
                let mut result = answer(false, code, error_message(code, &body, ""));
                result["requireCaptcha"] = json!(true);
                if let Some(id) = body["data"]["captcha_id"].as_str() {
                    result["captchaId"] = json!(id);
                }
                result
            }
            code => {
                let message = error_message(code, &body, "获取验证码失败");
                let code = Some(code.to_string()).filter(|code| !code.is_empty());
                answer(
                    false,
                    &code.unwrap_or_else(|| format!("http_{status}")),
                    message,
                )
            }
        })
    }

    pub async fn login(&self, input: &Value, device: &DeviceIdentity) -> Result<Value, String> {
        let (mobile, country) = account(input);
        let (path, body) = if input["mode"] == "password" {
            let (_, answer) = self.send("encrypt_key", Body::None, None).await?;
            let data = &answer["data"];
            let (Some(key), Some(key_id)) = (data["key"].as_str(), data["key_id"].as_str()) else {
                return Err(error_message("", &answer, "无法获取登录加密公钥"));
            };
            let encrypted = encrypt_password(key, &text(&input["password"]))?;
            let form = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("origin_app_id", self.app_id())
                .append_pair("country_code", &country)
                .append_pair("mobile", &mobile)
                .append_pair("device_id", &device.id)
                .append_pair("terminal", &device.terminal)
                .append_pair("password_e", &encrypted)
                .append_pair("key_id", key_id)
                .append_pair("authentication_type", "password")
                .finish();
            ("mobile/login", Body::Form(form))
        } else {
            let payload = json!({
                "origin_app_id": self.app_id(),
                "country_code": country,
                "mobile": mobile,
                "device_id": device.id,
                "terminal": device.terminal,
                "verification_code": text(&input["code"]).trim(),
                "authentication_type": "mobile_verification_code",
                "classifier": "login",
            });
            let path = match self.brand {
                nio_auth::Brand::Nio => "app/login",
                nio_auth::Brand::Onvo | nio_auth::Brand::Firefly => "h5/login",
            };
            (path, Body::Json(payload))
        };
        let (_, answer) = self.send(path, body, self.blackbox.as_deref()).await?;
        if answer["result_code"] != "success" {
            let code = text(&answer["result_code"]);
            return Err(error_message(&code, &answer, "登录失败"));
        }
        read_credential(&answer, crate::change::now_ms()).ok_or_else(|| MISSING_TOKEN.to_string())
    }
}

fn account(input: &Value) -> (String, String) {
    let country = Some(text(&input["countryCode"])).filter(|code| !code.is_empty());
    (
        plain_mobile(&text(&input["mobile"])),
        country.unwrap_or("86".into()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::pkcs8::DecodePrivateKey;
    use std::sync::{Arc, Mutex};

    /// What the former TypeScript helper sent and understood.
    fn reference() -> Value {
        serde_json::from_str(include_str!("../../../fixtures/login/vectors.json")).unwrap()
    }

    fn items<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
        value[key].as_array().unwrap()
    }

    fn decrypt(reference: &Value, encrypted: &str) -> String {
        use base64::{engine::general_purpose::*, Engine};
        let der = |key: &str| {
            let text = reference[key].as_str().unwrap();
            let text = text.replace('-', "+").replace('_', "/");
            STANDARD.decode(text).unwrap()
        };
        let key = rsa::RsaPrivateKey::from_pkcs8_der(&der("privateKeyPkcs8")).unwrap();
        let padding = rsa::Oaep::new_with_mgf_hash::<Sha3_256, sha2::Sha256>();
        let bytes = URL_SAFE.decode(encrypted).unwrap();
        String::from_utf8(key.decrypt(padding, &bytes).unwrap()).unwrap()
    }

    #[test]
    fn passwords_are_encrypted_like_the_website_does() {
        let reference = reference();
        for item in items(&reference, "passwords") {
            let hash = item["hash"].as_str().unwrap();
            let password = item["value"].as_str().unwrap();
            assert_eq!(hash_password(password), hash);
            // Both directions: the reference opens with these parameters, and so does ours.
            assert_eq!(
                decrypt(&reference, item["encrypted"].as_str().unwrap()),
                hash
            );
            let ours = encrypt_password(reference["publicKey"].as_str().unwrap(), password);
            assert_eq!(decrypt(&reference, &ours.unwrap()), hash);
        }
    }

    #[test]
    fn answers_are_understood_like_before() {
        let reference = reference();
        for item in items(&reference, "logins") {
            let read = read_credential(&item["body"], item["now"].as_i64().unwrap());
            assert_eq!(read.unwrap_or(Value::Null), item["result"], "{item}");
        }
        for item in items(&reference, "messages") {
            let body = json!({"message": item["message"]});
            let message = error_message(item["code"].as_str().unwrap(), &body, "");
            assert_eq!(item["text"], message);
        }
        for item in items(&reference, "mobiles") {
            let mobile = plain_mobile(item["mobile"].as_str().unwrap());
            let valid = valid_mobile(&mobile, item["country"].as_str().unwrap());
            assert_eq!(item["valid"], valid, "{item}");
        }
    }

    type Seen = Arc<Mutex<Vec<(String, axum::http::HeaderMap, String)>>>;

    /// A gateway that records what it is sent and gives the prepared answers in turn.
    async fn gateway(answers: Vec<Value>) -> (LoginClient, Seen) {
        let seen = Seen::default();
        let (log, answers) = (seen.clone(), Arc::new(Mutex::new(answers.into_iter())));
        let app = axum::Router::new().fallback(
            move |uri: axum::http::Uri, headers: axum::http::HeaderMap, body: String| async move {
                log.lock().unwrap().push((uri.to_string(), headers, body));
                axum::Json(answers.lock().unwrap().next().unwrap())
            },
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = LoginClient::new(&format!("http://{address}/1100518")).unwrap();
        (client, seen)
    }

    fn assert_same_request(seen: &(String, axum::http::HeaderMap, String), expected: &Value) {
        assert_eq!(seen.0.trim_start_matches('/'), expected["url"]);
        for (name, value) in expected["headers"].as_object().unwrap() {
            assert_eq!(seen.1[name.as_str()], *value.as_str().unwrap(), "{name}");
        }
    }

    #[tokio::test]
    async fn sms_codes_are_requested_like_before() {
        let reference = reference();
        let plain = json!({"mobile": "138 0000 0000"});
        let solved = json!({"mobile": "13800000000", "captcha": {"id": "cid", "ticket": "tk"}});
        for item in items(&reference, "codes") {
            for (input, request) in [(&plain, "code"), (&solved, "codeWithCaptcha")] {
                let (client, seen) = gateway(vec![item["body"].clone()]).await;
                assert_eq!(client.send_code(input).await.unwrap(), item["result"]);
                let expected = &reference["requests"][request][0];
                let seen = seen.lock().unwrap();
                assert_same_request(&seen[0], expected);
                let body: Value = serde_json::from_str(&seen[0].2).unwrap();
                let before = expected["body"].as_str().unwrap();
                assert_eq!(body, serde_json::from_str::<Value>(before).unwrap());
            }
        }
    }

    #[tokio::test]
    async fn both_logins_send_what_nio_expects() {
        let reference = reference();
        let device = DeviceIdentity {
            id: "abcd-x y".into(),
            terminal: r#"{"name":"otherH5","model":"other"}"#.into(),
        };
        let signed_in = items(&reference, "logins")[0]["body"].clone();
        let key = json!({"result_code": "success", "data": {"key": reference["publicKey"], "key_id": "kid"}});

        let (client, seen) = gateway(vec![key, signed_in.clone()]).await;
        let password = items(&reference, "passwords")[0].clone();
        let input =
            json!({"mode": "password", "mobile": "13800000000", "password": password["value"]});
        let expected = items(&reference["requests"], "password");
        let login = client.login(&input, &device).await.unwrap();
        assert_eq!(login["userId"], "7");
        let seen = seen.lock().unwrap().clone();
        assert_same_request(&seen[0], &expected[0]);
        assert_same_request(&seen[1], &expected[1]);
        let form = |body: &str| -> Vec<(String, String)> {
            url::form_urlencoded::parse(body.as_bytes())
                .into_owned()
                .collect()
        };
        for (ours, before) in form(&seen[1].2)
            .iter()
            .zip(form(expected[1]["body"].as_str().unwrap()))
        {
            assert_eq!(ours.0, before.0);
            match ours.0.as_str() {
                "password_e" => assert_eq!(decrypt(&reference, &ours.1), password["hash"]),
                "key_id" => assert_eq!(ours.1, "kid"),
                _ => assert_eq!(ours.1, before.1),
            }
        }

        let (client, seen) = gateway(vec![
            signed_in,
            json!({"result_code": "vc_validation_failed"}),
        ])
        .await;
        let input = json!({"mode": "sms", "mobile": "13800000000", "code": " 123456 "});
        assert!(client.login(&input, &device).await.is_ok());
        let refused = client.login(&input, &device).await;
        assert_eq!(refused.unwrap_err(), "验证码错误，请重试");
        let seen = seen.lock().unwrap();
        assert!(seen[0]
            .0
            .ends_with("/n/a/user/access/app/login?hash_type=sha256"));
        let body: Value = serde_json::from_str(&seen[0].2).unwrap();
        assert_eq!(body["origin_app_id"], "10002");
        assert_eq!(body["verification_code"], "123456");
        assert_eq!(body["device_id"], "abcd-x y");
    }

    #[tokio::test]
    async fn firefly_logs_in_like_its_own_login_page() {
        let signed_in = items(&reference(), "logins")[0]["body"].clone();
        let device = DeviceIdentity {
            id: "abcd-x".into(),
            terminal: "{}".into(),
        };
        let (client, seen) = gateway(vec![signed_in]).await;
        let input = json!({"mode": "sms", "mobile": "13800000000", "code": "123456"});
        let client = client.with_brand(nio_auth::Brand::Firefly);
        assert!(client.login(&input, &device).await.is_ok());
        let seen = seen.lock().unwrap();
        assert!(seen[0].0.contains("/n/a/user/access/h5/login?"));
        assert_eq!(seen[0].1["Origin"], "https://auth.firefly.com.cn");
        let body: Value = serde_json::from_str(&seen[0].2).unwrap();
        assert_eq!(body["origin_app_id"], "1100512");
    }

    /// 手动验收：实际打一次 palm.nio.com，离线单测不跑它。
    #[tokio::test]
    #[ignore = "hits palm.nio.com/profile.json"]
    async fn live_login_blackbox_is_a_fresh_26_char_value() {
        let dir = std::env::temp_dir().join(format!("nio-live-bb-{}", nio_auth::random_uuid()));
        let client = LoginClient::new(GATEWAY).unwrap();
        let first = client.fresh_login_blackbox(&dir).await.unwrap();
        let second = client.fresh_login_blackbox(&dir).await.unwrap();
        assert_eq!(first.len(), 26, "{first}");
        assert!(first.bytes().all(|b| b.is_ascii_alphanumeric()), "{first}");
        assert_eq!(second.len(), 26, "{second}");
        assert!(
            second.bytes().all(|b| b.is_ascii_alphanumeric()),
            "{second}"
        );
        assert_ne!(first, second);
        // Same install reuses the same seed file.
        assert!(dir.join("login-device-profile.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn blackbox_header_only_goes_on_the_final_login_request() {
        let reference = reference();
        let device = DeviceIdentity {
            id: "abcd-x y".into(),
            terminal: r#"{"name":"otherH5","model":"other"}"#.into(),
        };
        let signed_in = items(&reference, "logins")[0]["body"].clone();

        // SMS login: the only request is the final login and it carries Black-Box.
        let (client, seen) = gateway(vec![signed_in.clone()]).await;
        let input = json!({"mode": "sms", "mobile": "13800000000", "code": " 123456 "});
        assert!(client
            .with_blackbox("bb-from-rust")
            .login(&input, &device)
            .await
            .is_ok());
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].1.get("Black-Box").unwrap(), "bb-from-rust");

        // Password login: encrypt_key stays clean, the final form request carries Black-Box.
        let key = json!({"result_code": "success", "data": {"key": reference["publicKey"], "key_id": "kid"}});
        let (client, seen) = gateway(vec![key, signed_in.clone()]).await;
        let password = items(&reference, "passwords")[0].clone();
        let input =
            json!({"mode": "password", "mobile": "13800000000", "password": password["value"]});
        assert!(client
            .with_blackbox("bb-rust-pass")
            .login(&input, &device)
            .await
            .is_ok());
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert!(
            seen[0].1.get("Black-Box").is_none(),
            "encrypt_key must not carry Black-Box"
        );
        assert_eq!(seen[1].1.get("Black-Box").unwrap(), "bb-rust-pass");

        // An empty/blank fingerprint is omitted exactly like the Node helper's empty-string tolerance.
        let (client, seen) = gateway(vec![signed_in]).await;
        let input = json!({"mode": "sms", "mobile": "13800000000", "code": " 123456 "});
        assert!(client
            .with_blackbox("   ")
            .login(&input, &device)
            .await
            .is_ok());
        let seen = seen.lock().unwrap().clone();
        assert!(seen[0].1.get("Black-Box").is_none());
    }

    #[test]
    fn the_device_stays_the_same_between_logins() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nio-device-{}", nio_auth::random_uuid()));
        let first = DeviceIdentity::load(&dir);
        assert_eq!(first.id.len(), 28);
        assert_eq!(DeviceIdentity::load(&dir).id, first.id);
        let mode = std::fs::metadata(dir.join("login-device.json")).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
