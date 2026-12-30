use crate::fetch::{poll_vehicle, NoRenewer};
use crate::login::{DeviceIdentity, LoginClient};
use crate::DaemonConfig;
use nio_api::{AppState, Phase, SessionAction, SessionActions};
use nio_auth::{
    checked, signed_in, AccountResult, SavedAccount, SessionMachine, SiteLogin, WebLogin,
};
use nio_fetch::client::SessionClient;
use nio_fetch::errors::{NioError, NioErrorKind};
use nio_fetch::{
    discover_vehicles_from_payload, firefly_car_list_url, onvo_car_list_url, ReqwestTransport,
    CAR_LIST_URL,
};
use nio_store::{CarSettingsPatch, Store};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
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
    config: DaemonConfig,
}

impl DaemonActions {
    pub fn new(config: &DaemonConfig) -> Self {
        Self {
            config: config.clone(),
        }
    }
}

impl SessionActions for DaemonActions {
    fn dispatch(
        &self,
        state: Arc<AppState>,
        action: SessionAction,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let config = self.config.clone();
        Box::pin(async move {
            execute_action(&state, action, &config).await;
            // Another account or car: the schedulers look at once.
            crate::workspace::triggers().wake();
        })
    }

    fn send_code(
        &self,
        input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        let gateway = self.config.login_gateway.clone();
        let brand = self.config.brand;
        Box::pin(async move {
            LoginClient::new(&gateway)?
                .with_brand(brand)
                .send_code(&input)
                .await
        })
    }

    fn app_update(
        &self,
        check: bool,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        let data_dir = self.config.data_dir.clone();
        Box::pin(async move {
            if check {
                crate::updates::check(&data_dir, crate::updates::LATEST, true).await?;
            }
            Ok(crate::updates::status(&data_dir))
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

/// ONVO cars have a 60 kWh standard pack or an 85 kWh long-range pack. Until the owner
/// enters a capacity, drives and charges need a sensible starting point: L80/L90 are 85 kWh,
/// L60 defaults to 60 kWh. Firefly launched with 42.1 kWh; its later 60 kWh pack cannot be told
/// apart here. A setting the owner has saved is never overwritten.
fn ensure_default_capacity(data_dir: &std::path::Path, account: &SavedAccount) {
    if account.login.brand == nio_auth::Brand::Nio {
        return;
    }
    let Some(vehicle_id) = account.login.vehicle_id.as_deref() else {
        return;
    };
    let Some(car) = account.login.cars.iter().find(|car| car.id == vehicle_id) else {
        return;
    };
    let kwh = match car.model.as_deref() {
        _ if account.login.brand == nio_auth::Brand::Firefly => 42.1,
        Some("L80") | Some("L90") => 85.0,
        _ => 60.0,
    };
    let db_dir = data_dir.join("data");
    let Ok(store) = Store::open_data_dir(&db_dir) else {
        return;
    };
    let Ok(settings) = store.read_car_settings(&account.login.profile, vehicle_id) else {
        return;
    };
    if settings.updated_at.is_some()
        || settings.usable_kwh.is_some()
        || !settings.capacity_changes.is_empty()
    {
        return;
    }
    let patch = CarSettingsPatch {
        usable_kwh: Some(Some(kwh)),
        ..Default::default()
    };
    let _ = store.save_car_settings(&account.login.profile, vehicle_id, &patch, now_ms());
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
    let car_list_url = match login.brand {
        nio_auth::Brand::Nio => CAR_LIST_URL.to_string(),
        nio_auth::Brand::Onvo => onvo_car_list_url(&login.user_id)
            .map_err(|e| NioError::generic(e.to_string()))?
            .to_string(),
        nio_auth::Brand::Firefly => firefly_car_list_url(&login.user_id)
            .map_err(|e| NioError::generic(e.to_string()))?
            .to_string(),
    };
    let (response, payload) = client
        .fetch(&car_list_url, "GET", &BTreeMap::new(), None, &mut renewer)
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
            .persist(Some(account.clone()))
            .map_err(NioError::generic)?;
        drop(core);
        ensure_default_capacity(&state.data_dir, &account);
    }
    Ok(())
}

/// Reads the selected vehicle once. The session must not be idle, so no scheduler polls alongside.
async fn poll_selected(state: &Arc<AppState>, config: &DaemonConfig) -> Result<(), String> {
    let account = {
        let mut core = state.core.lock().unwrap();
        core.session.phase = Phase::Verifying;
        core.session.account().cloned()
    };
    let Some(vehicle_id) = account.as_ref().and_then(|a| a.login.vehicle_id.clone()) else {
        return Ok(());
    };
    let transport = ReqwestTransport::new()?;
    let config = DaemonConfig {
        vehicle_id,
        ..config.clone()
    };
    poll_vehicle(&config, state, &transport, &mut NoRenewer)
        .await
        .map(|_| ())
}

/// Ends a failed login check: a rejected login waits for the user, anything else retries.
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

/// Applies NIO's answer to a login check. Only a refusal ends the login.
pub fn finish_check(
    state: &Arc<AppState>,
    config: &DaemonConfig,
    profile: &str,
    answer: Result<(), NioError>,
    now: i64,
) {
    match answer {
        Ok(()) => finish(state, ""),
        Err(err) if err.kind == NioErrorKind::Auth => {
            finish_failed_check(state, true, "登录已失效，请重新登录", now);
            let account = state.core.lock().unwrap().session.account().cloned();
            let car = account.and_then(|account| account.login.vehicle_id);
            tell_login_expired(config, profile, car.as_deref(), now);
        }
        Err(err) => finish_failed_check(state, false, &err.message, now),
    }
}

fn tell_login_expired(config: &DaemonConfig, profile: &str, car: Option<&str>, now: i64) {
    const TITLE: &str = "蔚来登录需要重新验证";
    const BODY: &str = "登录已失效，请打开看板重新登录。";
    let env = crate::change::job_env(&crate::fetch::env_file_path(config, profile));
    let db_dir = config.data_dir.join("data");
    let queue = env.get("NIO_DESKTOP_NOTIFY_FILE").map(PathBuf::from);
    let queue = queue.unwrap_or_else(|| db_dir.join(nio_api::NOTICES_FILE));
    crate::vehicle_alerts::enqueue_desktop_notification(&queue, TITLE, BODY, "session", now);
    let (_, log_dir) = crate::fetch::account_dirs(&db_dir, profile, car);
    crate::checkin::notify_webhook(&env, &db_dir, &log_dir, TITLE, BODY, "session", now);
}

/// Checks whether the login still works when its `nextAt` is due.
pub async fn run_login_check_scheduler(
    state: Arc<AppState>,
    config: DaemonConfig,
    cancel: Arc<AtomicBool>,
) {
    let mut pause = crate::workspace::triggers().pause();
    while !cancel.load(Ordering::Relaxed) {
        pause.rest().await;
        let due = {
            let mut core = state.core.lock().unwrap();
            if core.session.has_active_account() {
                pause.look_at(core.session.account().map_or(i64::MAX, |a| a.next_at));
            }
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
            execute_action(&state, SessionAction::Renew, &config).await;
            crate::workspace::triggers().wake();
        }
    }
}

async fn complete_login(
    state: &Arc<AppState>,
    config: &DaemonConfig,
    site: SiteLogin,
    prior: Option<SavedAccount>,
    now: i64,
) {
    let mut next = signed_in(&site, now);
    next.login.brand = config.brand;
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
            let _ = poll_selected(state, config).await;
            finish(state, "");
        }
        Err(err) => finish(state, &err.message),
    }
}

async fn log_in(config: &DaemonConfig, input: &Value) -> Result<WebLogin, String> {
    let device = DeviceIdentity::load(&config.data_dir);
    let client = LoginClient::new(&config.login_gateway)?.with_brand(config.brand);
    let blackbox = match config.brand {
        nio_auth::Brand::Onvo => "alpshb001".to_string(),
        nio_auth::Brand::Firefly => "fyhb001".to_string(),
        // 每次登录现取一枚纯算指纹；取不到不阻断登录（与 Web 端空指纹容错一致）。
        nio_auth::Brand::Nio => match client.fresh_login_blackbox(&config.data_dir).await {
            Ok(value) => value,
            Err(err) => {
                eprintln!("[nio-mated] 登录设备指纹生成失败，改为无指纹登录: {err}");
                String::new()
            }
        },
    };
    let answer = client.with_blackbox(blackbox).login(input, &device).await?;
    serde_json::from_value(answer).map_err(|err| err.to_string())
}

pub async fn execute_action(state: &Arc<AppState>, action: SessionAction, config: &DaemonConfig) {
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
            // Until the next sample the pages would show the other car's reading, and a paused
            // car gets no next sample.
            let reading = crate::cached_verification(&config.data_dir.join("data"), &core.session);
            core.session.verification = reading;
            core.session.finish_visit();
        }
        SessionAction::Login(input) => {
            let prior = state.core.lock().unwrap().session.account().cloned();
            match log_in(config, &input).await {
                Ok(login) => {
                    let site = SiteLogin {
                        login,
                        state: json!({"cookies": [], "origins": []}),
                    };
                    complete_login(state, config, site, prior, now).await;
                }
                Err(message) => finish(state, &message),
            }
        }
        SessionAction::Verify => {
            if let Err(err) = verify_and_select(state, None).await {
                if err.kind == NioErrorKind::Auth {
                    // The next check settles whether the login is really gone.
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
            let notice = match poll_selected(state, config).await {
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
            // NIO has no way to extend a login; the vehicle list tells whether it is still accepted.
            let site = SiteLogin {
                login: WebLogin {
                    token: prior.login.token.clone(),
                    expires_at: prior.login.expires_at,
                    user_id: prior.login.user_id.clone(),
                    partition: None,
                },
                state: prior.state.clone(),
            };
            let next = checked(&prior, Some(&site), now);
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
            let answer = verify_and_select(state, None).await;
            finish_check(state, config, &prior.login.profile, answer, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_auth::{Brand, NioCar, SavedAccount, SavedLogin};

    fn account(brand: Brand, model: &str) -> SavedAccount {
        let id = "v1";
        SavedAccount {
            login: SavedLogin {
                brand,
                token: "tok-1234567890".into(),
                expires_at: None,
                user_id: "u1".into(),
                partition: None,
                device_id: "d1".into(),
                profile: "p1".into(),
                cars: vec![NioCar {
                    id: id.into(),
                    name: model.into(),
                    model: Some(model.into()),
                    image: None,
                }],
                vehicle_id: Some(id.into()),
                last_renewed_at: None,
            },
            state: json!({}),
            checked_at: None,
            rotated_at: None,
            extended_at: None,
            next_at: 0,
            result: AccountResult::Initial,
        }
    }

    fn read_usable(root: &std::path::Path) -> Option<f64> {
        Store::open_data_dir(&root.join("data"))
            .unwrap()
            .read_car_settings("p1", "v1")
            .unwrap()
            .usable_kwh
    }

    #[test]
    fn capacity_defaults_by_model_without_overwriting_saved_values() {
        let root = std::env::temp_dir().join(format!("nio-onvo-cap-{}", nio_auth::random_uuid()));
        ensure_default_capacity(&root, &account(Brand::Onvo, "L90"));
        assert_eq!(read_usable(&root), Some(85.0));
        ensure_default_capacity(&root, &account(Brand::Onvo, "L60"));
        assert_eq!(read_usable(&root), Some(85.0), "已有设置不能被覆盖");

        let root2 = std::env::temp_dir().join(format!("nio-onvo-cap-{}", nio_auth::random_uuid()));
        ensure_default_capacity(&root2, &account(Brand::Onvo, "L60"));
        assert_eq!(read_usable(&root2), Some(60.0));

        let root3 = std::env::temp_dir().join(format!("nio-onvo-cap-{}", nio_auth::random_uuid()));
        ensure_default_capacity(&root3, &account(Brand::Nio, "ES6"));
        assert_eq!(read_usable(&root3), None);
        ensure_default_capacity(&root3, &account(Brand::Firefly, "Firefly"));
        assert_eq!(read_usable(&root3), Some(42.1));
    }
}
