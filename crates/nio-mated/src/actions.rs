use crate::fetch::{poll_vehicle, SidecarRenewer};
use crate::sidecar::SidecarRunner;
use nio_api::{AppState, Phase, SessionAction, SessionActions};
use nio_auth::{
    checked, signed_in, AccountResult, SavedAccount, SavedLogin, SessionMachine, SiteLogin,
    WebLogin,
};
use nio_fetch::client::{Renewer, SessionClient};
use nio_fetch::errors::{NioError, NioErrorKind};
use nio_fetch::{discover_vehicles_from_payload, ReqwestTransport, CAR_LIST_URL};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct DaemonActions {
    pub runner: SidecarRunner,
    pub cancel: Arc<AtomicBool>,
}

impl DaemonActions {
    pub fn new(runner: SidecarRunner) -> Self {
        Self {
            runner,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct NoRenewer;
impl Renewer for NoRenewer {
    async fn renew(&mut self, _prior: &SavedLogin) -> Option<nio_auth::WebLogin> {
        None
    }
}

impl SessionActions for DaemonActions {
    fn dispatch(
        &self,
        state: Arc<AppState>,
        action: SessionAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let runner = self.runner.clone();
        let cancel = self.cancel.clone();
        cancel.store(false, Ordering::SeqCst);
        Box::pin(async move {
            execute_action(&state, action, &runner, cancel).await;
        })
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn send_code(
        &self,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        let runner = self.runner.clone();
        let mut payload = serde_json::Map::new();
        payload.insert("action".into(), json!("send-code"));
        for key in ["mobile", "countryCode"] {
            if let Some(value) = input.get(key).and_then(Value::as_str) {
                payload.insert(key.into(), Value::String(value.to_string()));
            }
        }
        if let Some(captcha) = input.get("captcha").filter(|v| v.is_object()) {
            payload.insert("captcha".into(), captcha.clone());
        }
        let payload = Value::Object(payload);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || runner.protocol_login(&payload))
                .await
                .map_err(|e| e.to_string())?
        })
    }
}

fn finish(state: &Arc<AppState>, notice: &str) {
    let mut core = state.core.lock().unwrap();
    if !notice.is_empty() {
        core.session.notice = notice.to_string();
    }
    core.session.finish_visit();
}

async fn run_visit_blocking(
    runner: &SidecarRunner,
    prior_state: Option<serde_json::Value>,
    renew: bool,
    cancel: Arc<AtomicBool>,
) -> Result<Option<nio_auth::SiteLogin>, String> {
    let runner = runner.clone();
    tokio::task::spawn_blocking(move || runner.run_visit(prior_state.as_ref(), renew, cancel))
        .await
        .map_err(|e| e.to_string())?
}

async fn run_login_visit_blocking(
    state: &Arc<AppState>,
    runner: &SidecarRunner,
    cancel: Arc<AtomicBool>,
) -> Result<Option<nio_auth::SiteLogin>, String> {
    let runner = runner.clone();
    let callback_state = state.clone();
    tokio::task::spawn_blocking(move || {
        runner.run_visit_with_ready(
            None,
            false,
            cancel,
            Some(move || {
                callback_state.core.lock().unwrap().session.enter_login();
            }),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Fetches the vehicle list with the current token, selects a vehicle and persists the login.
async fn verify_and_select(state: &Arc<AppState>, selection: Option<&str>) -> Result<(), NioError> {
    let login = {
        let core = state.core.lock().unwrap();
        core.session.account().map(|a| a.login.clone())
    };
    let Some(login) = login else {
        return Err(NioError::auth("请先登录蔚来账号"));
    };
    let now = now_ms();
    let transport = ReqwestTransport::new().map_err(NioError::generic)?;
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport: &transport,
        now_ms: now,
    };
    let mut renewer = NoRenewer;
    let (response, payload) = client
        .fetch(CAR_LIST_URL, "GET", &BTreeMap::new(), None, &mut renewer)
        .await?;
    let payload = payload.ok_or_else(|| NioError::generic("未能识别车辆列表"))?;
    let cars = discover_vehicles_from_payload(&payload, response.status < 400, response.status)?;
    let wanted = selection
        .map(str::to_string)
        .or_else(|| login.vehicle_id.clone());
    let vehicle_id = cars
        .iter()
        .find(|car| Some(&car.id) == wanted.as_ref())
        .map(|car| car.id.clone())
        .or_else(|| {
            if cars.len() == 1 {
                Some(cars[0].id.clone())
            } else {
                None
            }
        });
    {
        let mut core = state.core.lock().unwrap();
        let Some(mut account) = core.session.account().cloned() else {
            return Err(NioError::auth("请先登录蔚来账号"));
        };
        account.login.cars = cars;
        account.login.vehicle_id = vehicle_id;
        core.session
            .persist(Some(account))
            .map_err(NioError::generic)?;
    }
    Ok(())
}

/// Reads the selected vehicle once. The session must not be idle, so no scheduler polls alongside.
async fn poll_selected(state: &Arc<AppState>, runner: &SidecarRunner) -> Result<(), String> {
    let account = {
        let mut core = state.core.lock().unwrap();
        core.session.phase = Phase::Verifying;
        core.session.account().cloned()
    };
    let Some(vehicle_id) = account.as_ref().and_then(|a| a.login.vehicle_id.clone()) else {
        return Ok(());
    };
    let transport = ReqwestTransport::new()?;
    let mut renewer = SidecarRenewer {
        runner: Arc::new(runner.clone()),
        state: account.map(|a| a.state),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let cfg = crate::DaemonConfig {
        port: 0,
        // state.data_dir is <root>/data; poll_vehicle appends "data" itself.
        data_dir: state
            .data_dir
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| state.data_dir.clone()),
        keys_dir: state.data_dir.clone(),
        web_dir: state.web_dir.clone(),
        web_password: String::new(),
        profile: String::new(),
        vehicle_id,
        sidecar: runner.clone(),
    };
    poll_vehicle(&cfg, state, &transport, &mut renewer)
        .await
        .map(|_| ())
}

/// Ends a failed website check: a rejected login waits for the user, anything else retries.
fn finish_failed_check(state: &Arc<AppState>, denied: bool, notice: &str, now: i64) {
    let mut core = state.core.lock().unwrap();
    if let Some(mut account) = core.session.account().cloned() {
        account.checked_at = Some(now);
        if denied {
            account.result = AccountResult::Reauth;
            account.next_at = 0;
            core.session.verification = None;
        } else {
            account.result = AccountResult::Retry;
            account.next_at = now + 300_000;
        }
        let _ = core.session.persist(Some(account));
    }
    core.session.notice = notice.to_string();
    core.session.finish_visit();
}

/// Renews the website session when its `nextAt` is due. The desktop shell runs its own scheduler
/// because it renews inside a WebView.
pub async fn run_renewal_scheduler(
    state: Arc<AppState>,
    runner: SidecarRunner,
    cancel: Arc<AtomicBool>,
) {
    if std::env::var("NIO_DESKTOP_RENEW").ok().as_deref() == Some("1") {
        return;
    }
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let due = {
            let mut core = state.core.lock().unwrap();
            let due = core.session.phase == Phase::Idle
                && !core.busy
                && core.session.has_active_account()
                && core
                    .session
                    .account()
                    .is_some_and(|account| account.next_at <= now_ms());
            if due {
                core.session.phase = Phase::Renewing;
            }
            due
        };
        if due {
            let visit = Arc::new(AtomicBool::new(false));
            execute_action(&state, SessionAction::Renew, &runner, visit).await;
        }
    }
}

fn encode_uri_component(input: &str) -> String {
    let mut out = String::new();
    for byte in input.bytes() {
        let ch = byte as char;
        if ch.is_ascii_alphanumeric()
            || matches!(ch, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
        {
            out.push(ch);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Builds the Playwright storage state that carries a protocol-login token into later renewals.
fn seed_site_state(
    token: &str,
    token_type: &str,
    user_id: &str,
    expires_at: Option<i64>,
    now: i64,
) -> Value {
    let cookie = json!({
        "token": token,
        "token_type": token_type,
        "type": "login",
        "brand": "nio",
        "avatar": "",
        "nike_name": "",
        "account_id": user_id,
    })
    .to_string();
    let expires = expires_at
        .map(|value| value / 1000)
        .unwrap_or(now / 1000 + 604_800);
    json!({
        "cookies": [{
            "name": "nio-account-info",
            "value": encode_uri_component(&cookie),
            "domain": ".nio.cn",
            "path": "/",
            "expires": expires,
            "httpOnly": false,
            "secure": true,
            "sameSite": "Lax",
        }],
        "origins": [],
    })
}

fn protocol_payload(input: &Value) -> Value {
    let mut payload = serde_json::Map::new();
    payload.insert("action".into(), json!("login"));
    for key in ["mode", "mobile", "countryCode", "code", "password"] {
        if let Some(value) = input.get(key).and_then(Value::as_str) {
            payload.insert(key.into(), Value::String(value.to_string()));
        }
    }
    Value::Object(payload)
}

async fn complete_login(
    state: &Arc<AppState>,
    runner: &SidecarRunner,
    site: SiteLogin,
    prior: Option<SavedAccount>,
    now: i64,
) {
    let mut next = signed_in(&site, now);
    if let Some(prior) = prior.as_ref() {
        if !prior.login.user_id.is_empty() && prior.login.user_id == next.login.user_id {
            next.login.vehicle_id = prior.login.vehicle_id.clone();
        }
    }
    {
        let mut core = state.core.lock().unwrap();
        if let Err(err) = core.session.persist(Some(next)) {
            core.session.notice = format!("无法保存会话：{err}");
            core.session.finish_visit();
            return;
        }
        core.session.restored = false;
        core.session.notice.clear();
    }
    match verify_and_select(state, None).await {
        Ok(()) => {
            let _ = poll_selected(state, runner).await;
            finish(state, "");
        }
        Err(err) => finish(state, &err.message),
    }
}

pub async fn execute_action(
    state: &Arc<AppState>,
    action: SessionAction,
    runner: &SidecarRunner,
    cancel: Arc<AtomicBool>,
) {
    let now = now_ms();
    match action {
        SessionAction::Select(vehicle_id) => {
            {
                let mut core = state.core.lock().unwrap();
                let Some(mut account) = core.session.account().cloned() else {
                    core.session.finish_visit();
                    return;
                };
                account.login.vehicle_id = Some(vehicle_id);
                let _ = core.session.persist(Some(account));
            }
            let _ = verify_and_select(state, None).await;
            let mut core = state.core.lock().unwrap();
            core.session.finish_visit();
        }
        SessionAction::Login => {
            let prior = state.core.lock().unwrap().session.account().cloned();
            match run_login_visit_blocking(state, runner, cancel).await {
                Ok(Some(site)) => complete_login(state, runner, site, prior, now).await,
                Ok(None) => finish(state, ""),
                Err(message) => finish(state, &message),
            }
        }
        SessionAction::NativeLogin(input) => {
            let prior = state.core.lock().unwrap().session.account().cloned();
            let payload = protocol_payload(&input);
            let runner_for_login = runner.clone();
            let result =
                tokio::task::spawn_blocking(move || runner_for_login.protocol_login(&payload))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|outcome| outcome);
            match result {
                Ok(value) => {
                    let Some(token) = value
                        .get("token")
                        .and_then(Value::as_str)
                        .filter(|token| !token.is_empty())
                    else {
                        finish(state, "登录响应中未找到会话凭据");
                        return;
                    };
                    let token_type = value
                        .get("tokenType")
                        .and_then(Value::as_str)
                        .filter(|v| !v.is_empty())
                        .unwrap_or("Bearer");
                    let user_id = value
                        .get("userId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let expires_at = value.get("expiresAt").and_then(Value::as_i64);
                    let site = SiteLogin {
                        login: WebLogin {
                            token: token.to_string(),
                            expires_at,
                            user_id: user_id.clone(),
                            partition: None,
                        },
                        state: seed_site_state(token, token_type, &user_id, expires_at, now),
                    };
                    complete_login(state, runner, site, prior, now).await;
                }
                Err(message) => finish(state, &message),
            }
        }
        SessionAction::ApplyRenewal(login) => {
            let prior = state.core.lock().unwrap().session.account().cloned();
            let Some(prior) = prior else {
                finish(state, "");
                return;
            };
            let site = SiteLogin {
                login,
                state: prior.state.clone(),
            };
            let next = checked(&prior, Some(&site), now);
            {
                let mut core = state.core.lock().unwrap();
                if matches!(next.result, AccountResult::Reauth) {
                    core.session.verification = None;
                }
                if let Err(err) = core.session.persist(Some(next)) {
                    core.session.notice = format!("无法保存会话：{err}");
                    core.session.finish_visit();
                    return;
                }
                core.session.notice.clear();
            }
            if !matches!(
                state
                    .core
                    .lock()
                    .unwrap()
                    .session
                    .account()
                    .map(|a| a.result),
                Some(AccountResult::Reauth)
            ) {
                if let Err(err) = verify_and_select(state, None).await {
                    finish(state, &err.message);
                    return;
                }
            }
            finish(state, "");
        }
        SessionAction::Verify => {
            if let Err(err) = verify_and_select(state, None).await {
                if err.kind == NioErrorKind::Auth {
                    // Check the website session next; it may still issue a new credential.
                    let mut core = state.core.lock().unwrap();
                    if let Some(mut account) = core.session.account().cloned() {
                        if account.result != AccountResult::Reauth {
                            account.next_at = now;
                            let _ = core.session.persist(Some(account));
                        }
                    }
                }
                finish(state, &err.message);
                return;
            }
            let notice = match poll_selected(state, runner).await {
                Ok(()) => String::new(),
                Err(message) => format!("车况更新失败：{message}"),
            };
            let mut core = state.core.lock().unwrap();
            core.session.notice = notice;
            core.session.finish_visit();
        }
        SessionAction::Renew => {
            let prior = {
                let mut core = state.core.lock().unwrap();
                core.session.phase = Phase::Renewing;
                core.session.account().cloned()
            };
            let Some(prior) = prior else {
                finish(state, "");
                return;
            };
            let visit = run_visit_blocking(runner, Some(prior.state.clone()), true, cancel).await;
            let mut site = match visit {
                Ok(Some(site)) => site,
                // The website has no session of its own, which is normal after a phone login.
                // The saved credential may still be valid, so let the vehicle list decide.
                Ok(None) => SiteLogin {
                    login: WebLogin {
                        token: prior.login.token.clone(),
                        expires_at: prior.login.expires_at,
                        user_id: prior.login.user_id.clone(),
                        partition: None,
                    },
                    state: prior.state.clone(),
                },
                Err(message) => {
                    let notice = if message.is_empty() {
                        "本次检查失败，请检查网络或存储后重试"
                    } else {
                        &message
                    };
                    finish_failed_check(state, false, notice, now);
                    return;
                }
            };
            if site.login.token == prior.login.token && prior.login.expires_at.is_none() {
                // This expiry is the one we put on the cookie at login, not one NIO reported.
                site.login.expires_at = None;
            }
            let next = checked(&prior, Some(&site), now);
            let reauth = next.result == AccountResult::Reauth;
            {
                let mut core = state.core.lock().unwrap();
                if let Err(err) = core.session.persist(Some(next)) {
                    core.session.notice = format!("无法保存会话：{err}");
                    core.session.finish_visit();
                    return;
                }
                core.session.notice.clear();
                core.session.phase = Phase::Verifying;
            }
            let failure = if reauth {
                Some(NioError::auth(""))
            } else {
                verify_and_select(state, None).await.err()
            };
            match failure {
                None => finish(state, ""),
                Some(err) if err.kind == NioErrorKind::Auth => {
                    finish_failed_check(state, true, "官网会话需要重新登录", now);
                    let env_file = state
                        .data_dir
                        .parent()
                        .unwrap_or(&state.data_dir)
                        .join("profiles")
                        .join(&prior.login.profile)
                        .join("config.env");
                    crate::checkin::notify_webhook(
                        &crate::change::job_env(&env_file),
                        &state.data_dir,
                        "蔚来登录需要重新验证",
                        "官网会话已失效，请打开看板重新登录。",
                        "session",
                        now,
                    );
                }
                Some(err) => finish_failed_check(state, false, &err.message, now),
            }
        }
    }
}
