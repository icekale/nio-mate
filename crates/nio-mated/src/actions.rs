use crate::fetch::{poll_car, CarPoll, NoRenewer};
use crate::login::{DeviceIdentity, LoginClient};
use crate::DaemonConfig;
use nio_api::{AppState, Phase, SessionAction, SessionActions};
use nio_auth::{
    checked, signed_in, AccountResult, Brand, NioCar, SavedLogin, SessionMachine, SiteLogin,
    WebLogin,
};
use nio_core::DAY_MS;
use nio_fetch::client::SessionClient;
use nio_fetch::errors::{NioError, NioErrorKind};
use nio_fetch::{
    discover_vehicles_from_payload, firefly_car_list_url, onvo_car_list_url,
    ordered_vehicles_from_payload, ReqwestTransport, CAR_LIST_URL,
};
use nio_store::companions::ListedCar;
use nio_store::{CarSettingsPatch, Store};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const HOUR_MS: i64 = 60 * 60_000;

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
        let client = login_client(&self.config, &input);
        Box::pin(async move { client?.send_code(&input).await })
    }

    fn brand(&self) -> Brand {
        self.config.brand
    }

    fn data_mounted(&self) -> bool {
        crate::updates::data_mounted(&self.config.data_dir)
    }

    fn app_update(
        &self,
        check: bool,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        let data_dir = self.config.data_dir.clone();
        Box::pin(async move {
            if check {
                crate::updates::check(&data_dir, crate::updates::SOURCES, true).await?;
            }
            Ok(crate::updates::status(&data_dir))
        })
    }

    fn auto_backup(
        &self,
        state: Arc<AppState>,
        input: Option<Value>,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> {
        let config = self.config.clone();
        Box::pin(async move { crate::auto_backup::answer(&config, &state, input).await })
    }
}

/// The brand chosen on the login page, or the one this installation starts with.
fn brand_of(config: &DaemonConfig, input: &Value) -> Brand {
    let chosen = input["brand"].as_str().and_then(Brand::from_name);
    chosen.unwrap_or(config.brand)
}

fn login_client(config: &DaemonConfig, input: &Value) -> Result<LoginClient, String> {
    let brand = brand_of(config, input);
    let gateway = match brand == config.brand {
        true => config.login_gateway.as_str(),
        false => crate::login::gateway_of(brand),
    };
    Ok(LoginClient::new(gateway)?.with_brand(brand))
}

fn finish(state: &Arc<AppState>, notice: &str) {
    let mut core = state.core.lock().unwrap();
    if !notice.is_empty() {
        core.session.notice = notice.to_string();
    }
    core.session.finish_visit();
}

/// Says what could not be read until that works again, also when it is read in the background.
fn refresh_failed(state: &Arc<AppState>, what: &str, message: &str, login: Option<&SavedLogin>) {
    let mut core = state.core.lock().unwrap();
    // Any answer shows that the network is back. Another problem is about this car; without a car
    // it stays until the next refresh.
    let car = (!nio_fetch::is_unreached(message)).then(|| {
        let car = login.and_then(|login| Some((login, login.vehicle_id.as_deref()?)));
        car.map_or(String::new(), |(login, car)| {
            core.session.car_key(login, car)
        })
    });
    core.session
        .refresh_failed(format!("{what}失败：{message}"), car);
    core.session.finish_visit();
}

/// ONVO cars have a 60 kWh standard pack or an 85 kWh long-range pack. Until the owner
/// enters a capacity, drives and charges need a sensible starting point: L80/L90 are 85 kWh,
/// L60 defaults to 60 kWh. Firefly launched with 42.1 kWh; its later 60 kWh pack cannot be told
/// apart here. A setting the owner has saved is never overwritten.
fn ensure_default_capacity(db_dir: &std::path::Path, login: &SavedLogin) {
    if login.brand == nio_auth::Brand::Nio {
        return;
    }
    let Ok(store) = Store::open_data_dir(db_dir) else {
        return;
    };
    for car in &login.cars {
        ensure_capacity_of(&store, login, car);
    }
}

fn ensure_capacity_of(store: &Store, login: &SavedLogin, car: &nio_auth::NioCar) {
    let kwh = match car.model.as_deref() {
        _ if login.brand == Brand::Firefly => 42.1,
        Some("L80") | Some("L90") => 85.0,
        _ => 60.0,
    };
    let Ok(keeper) = store.keeper(&login.profile, &car.id) else {
        return;
    };
    let Ok(settings) = store.read_car_settings(&keeper, &car.id) else {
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
    let _ = store.save_car_settings(&keeper, &car.id, &patch, now_ms());
}

/// Keeps what the cars of this login are called and look like, for when they are sold. `complete`
/// says that NIO just gave the list.
pub(crate) fn remember_cars(store: &Store, login: &SavedLogin, complete: bool, now: i64) {
    let listed = |car: &NioCar| ListedCar {
        id: car.id.clone(),
        name: car.name.clone(),
        model: car.model.clone(),
        image: car.image.clone(),
    };
    let cars: Vec<_> = login.cars.iter().map(listed).collect();
    let brand = login.brand.as_str();
    if let Err(err) = store.remember_cars(&login.profile, brand, &cars, complete, now) {
        eprintln!("[nio-mated] 车辆名称保存失败: {err}");
    }
}

/// NIO can leave cars out of the list by mistake. Dropping one at once would forget which car was
/// chosen and stop its records, so it stays until it has been missing for a day. One that another
/// login lists goes there when it is still missing at the next check.
fn settle_cars(
    known: &[NioCar],
    mut listed: Vec<NioCar>,
    missing: &BTreeMap<String, i64>,
    elsewhere: impl Fn(&str) -> bool,
    now: i64,
) -> (Vec<NioCar>, BTreeMap<String, i64>) {
    let mut still = BTreeMap::new();
    for car in known {
        let since = missing.get(&car.id).copied().unwrap_or(now);
        let stay = if elsewhere(&car.id) { HOUR_MS } else { DAY_MS };
        if now - since < stay && !listed.iter().any(|other| other.id == car.id) {
            still.insert(car.id.clone(), since);
            listed.push(car.clone());
        }
    }
    (listed, still)
}

/// Reads the car list of one login and keeps the car that was selected in it.
async fn read_cars(
    state: &Arc<AppState>,
    config: &DaemonConfig,
    key: &str,
) -> Result<(), NioError> {
    let account = {
        let core = state.core.lock().unwrap();
        core.session.account_by_key(key).cloned()
    };
    let Some(account) = account else {
        return Err(NioError::auth("请先登录蔚来账号"));
    };
    let login = account.login;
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
        Brand::Nio => CAR_LIST_URL.to_string(),
        Brand::Onvo => onvo_car_list_url(&login.user_id)
            .map_err(|e| NioError::generic(e.to_string()))?
            .to_string(),
        Brand::Firefly => firefly_car_list_url(&login.user_id)
            .map_err(|e| NioError::generic(e.to_string()))?
            .to_string(),
    };
    let (response, payload) = client
        .fetch(&car_list_url, "GET", &BTreeMap::new(), None, &mut renewer)
        .await?;
    let payload = payload.ok_or_else(|| NioError::generic("未能识别车辆列表"))?;
    let cars = discover_vehicles_from_payload(&payload, response.status < 400, response.status)?;
    let ordered = ordered_vehicles_from_payload(&payload);
    let elsewhere = |car: &str| {
        let core = state.core.lock().unwrap();
        let mut others = core
            .session
            .accounts()
            .iter()
            .filter(|other| other.login.account_key() != key && !other.expired());
        others.any(|other| {
            let has = other.login.cars.iter().any(|own| own.id == car);
            has && !other.missing_cars.contains_key(car)
        })
    };
    let (cars, missing) = settle_cars(&login.cars, cars, &account.missing_cars, elsewhere, now);
    let known = |id: &String| cars.iter().any(|car| car.id == *id);
    let selected = login.vehicle_id.clone().filter(known);
    let only = (cars.len() == 1).then(|| cars[0].id.clone());
    let vehicle_id = selected.or(only);
    let mut next = login.clone();
    next.cars = cars;
    let db_dir = config.data_dir.join("data");
    ensure_default_capacity(&db_dir, &next);
    if let Ok(store) = Store::open_data_dir(&db_dir) {
        remember_cars(&store, &next, true, now);
    }
    let mut core = state.core.lock().unwrap();
    // The owner may have signed in again or out meanwhile.
    core.session.update(key, |account| {
        if account.login.token == login.token {
            account.login.cars = next.cars;
            account.login.vehicle_id = vehicle_id;
            account.ordered = ordered;
            account.missing_cars = missing;
        }
    });
    core.session.settle_notice(None);
    Ok(())
}

/// Reads this car once. The session must not be idle, so no scheduler polls alongside.
async fn poll_shown(
    state: &Arc<AppState>,
    config: &DaemonConfig,
    vehicle_id: Option<String>,
) -> Result<(), String> {
    if vehicle_id.is_none() {
        return Ok(());
    }
    state.core.lock().unwrap().session.phase = Phase::Verifying;
    let transport = ReqwestTransport::new()?;
    let car = CarPoll {
        vehicle_id,
        log_success: true,
        try_status: true,
    };
    poll_car(config, state, &transport, &mut NoRenewer, &car)
        .await
        .map(|_| ())
}

/// Applies NIO's answer to the check of one login. Only a refusal ends it.
pub fn finish_check(
    state: &Arc<AppState>,
    config: &DaemonConfig,
    key: &str,
    answer: Result<(), NioError>,
    now: i64,
) {
    let Err(err) = answer else {
        return;
    };
    let denied = err.kind == NioErrorKind::Auth;
    let ended = {
        let mut core = state.core.lock().unwrap();
        core.session.update(key, |account| {
            account.checked_at = Some(now);
            if denied {
                account.result = AccountResult::Reauth;
                account.next_at = 0;
            } else {
                account.result = AccountResult::Retry;
                account.next_at = now + 300_000;
            }
        });
        if denied {
            // The pages say so next to the records; what led here explains nothing more.
            core.session.notice.clear();
        }
        let account = core.session.account_by_key(key).cloned();
        account.filter(|_| denied).map(|account| {
            let name = (core.session.accounts().len() > 1).then(|| core.session.title_of(&account));
            let car = account.login.vehicle_id.as_deref();
            let keeper = car.map(|car| core.session.keeper(&account.login.profile, car));
            let keeper = keeper.unwrap_or(&account.login.profile).to_string();
            (account.login, name, keeper)
        })
    };
    if let Some((login, name, keeper)) = ended {
        tell_login_expired(config, &login, &keeper, name.as_deref(), now);
    }
}

fn tell_login_expired(
    config: &DaemonConfig,
    login: &SavedLogin,
    keeper: &str,
    name: Option<&str>,
    now: i64,
) {
    const TITLE: &str = "蔚来登录需要重新验证";
    let title = match name {
        Some(name) => format!("「{name}」的登录需要重新验证"),
        None => TITLE.to_string(),
    };
    const BODY: &str = "登录已失效，请打开看板重新登录。";
    let env = crate::change::job_env(&crate::fetch::env_file_path(config));
    let rules = crate::alert_rules::AlertRules::from_lookup(|key| env.get(key).cloned());
    let (title, body) = (rules.say(&title), rules.say(BODY));
    let db_dir = config.data_dir.join("data");
    let queue = env.get("NIO_DESKTOP_NOTIFY_FILE").map(PathBuf::from);
    let queue = queue.unwrap_or_else(|| db_dir.join(nio_api::NOTICES_FILE));
    crate::vehicle_alerts::enqueue_desktop_notification(
        &queue, &title, &body, "session", None, now,
    );
    let car = login.vehicle_id.as_deref();
    let (_, log_dir) = crate::fetch::account_dirs(&db_dir, keeper, car);
    crate::checkin::notify_webhook(&env, &db_dir, &log_dir, &title, &body, "session", now);
}

/// Checks every login when its `nextAt` is due. It happens in the background: a brand whose servers
/// do not answer must not hold up the others.
pub async fn run_login_check_scheduler(
    state: Arc<AppState>,
    config: DaemonConfig,
    cancel: Arc<AtomicBool>,
) {
    let mut pause = crate::workspace::triggers().pause();
    while !cancel.load(Ordering::Relaxed) {
        pause.rest().await;
        let mut due = Vec::new();
        {
            let core = state.core.lock().unwrap();
            let idle = core.session.phase == Phase::Idle && !core.busy;
            for account in core.session.accounts() {
                if account.expired() {
                    continue;
                }
                if idle && account.next_at <= now_ms() {
                    due.push(account.login.account_key());
                } else {
                    pause.look_at(account.next_at);
                }
            }
        }
        for key in due {
            check_login(&state, &config, &key).await;
            crate::workspace::triggers().wake();
        }
    }
}

/// NIO has no way to extend a login; the vehicle list tells whether it is still accepted.
async fn check_login(state: &Arc<AppState>, config: &DaemonConfig, key: &str) {
    let now = now_ms();
    let token = {
        let mut core = state.core.lock().unwrap();
        let prior = core.session.account_by_key(key).cloned();
        // Unbound since it was due: there is no login left to check.
        let Some(prior) = prior.filter(|prior| !prior.unbound()) else {
            return;
        };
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
        if let Err(err) = core.session.persist(Some(next)) {
            core.session.notice = format!("无法保存会话：{err}");
            return;
        }
        prior.login.token
    };
    let answer = read_cars(state, config, key).await;
    let same = {
        let core = state.core.lock().unwrap();
        let account = core.session.account_by_key(key);
        account.is_some_and(|account| account.login.token == token)
    };
    // Signed in again or out meanwhile: this answer is about the login before.
    if same {
        finish_check(state, config, key, answer, now);
    }
}

async fn complete_login(
    state: &Arc<AppState>,
    config: &DaemonConfig,
    site: SiteLogin,
    brand: Brand,
    wanted: Option<&str>,
    now: i64,
) {
    let mut next = signed_in(&site, now);
    next.login.brand = brand;
    let key = next.login.account_key();
    {
        let mut core = state.core.lock().unwrap();
        // A mistyped number would add an account nobody asked for.
        if let Some(wanted) = wanted.filter(|wanted| *wanted != key) {
            let account = core.session.account_by_key(wanted);
            let title = account.map_or("原来的账号".into(), |account| {
                core.session.title_of(account)
            });
            core.session.notice = format!(
                "这个手机号登录的不是「{title}」，没有改动。请检查手机号；要加的是另一个账号，请用「添加账号」。"
            );
            core.session.finish_visit();
            return;
        }
        if let Some(prior) = core.session.account_by_key(&key).cloned() {
            next.login.vehicle_id = prior.login.vehicle_id;
            next.login.cars = prior.login.cars;
            next.name = prior.name;
        }
        // Someone who signs in with another account wants to see that one, not records that stopped.
        let stopped = core.session.shown(None);
        let stopped = stopped.filter(|login| login.account_key() != key);
        let instead = stopped.is_some_and(|login| core.session.ended(&login));
        let login = next.login.clone();
        let mut saved = core.session.persist(Some(next));
        if instead && saved.is_ok() {
            saved = core.session.show_first(&login);
        }
        if let Err(err) = saved {
            core.session.notice = format!("无法保存会话：{err}");
            core.session.finish_visit();
            return;
        }
        core.session.restored = false;
        core.session.notice.clear();
    }
    match read_cars(state, config, &key).await {
        Ok(()) => {
            let login = state.core.lock().unwrap().session.login_of_account(&key);
            let _ = poll_shown(state, config, login.and_then(|login| login.vehicle_id)).await;
            finish(state, "");
        }
        Err(err) => {
            let login = state.core.lock().unwrap().session.login_of_account(&key);
            refresh_failed(state, "读取车辆列表", &err.message, login.as_ref());
        }
    }
}

async fn log_in(config: &DaemonConfig, input: &Value) -> Result<WebLogin, String> {
    let device = DeviceIdentity::load(&config.data_dir);
    let client = login_client(config, input)?;
    let blackbox = match brand_of(config, input) {
        Brand::Onvo => "alpshb001".to_string(),
        Brand::Firefly => "fyhb001".to_string(),
        // 每次登录现取一枚纯算指纹；取不到不阻断登录（与 Web 端空指纹容错一致）。
        Brand::Nio => match client.fresh_login_blackbox(&config.data_dir).await {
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
        // The pages have the last reading of every car; the schedulers look at once.
        SessionAction::Changed => {}
        SessionAction::Login(input) => match log_in(config, &input).await {
            Ok(login) => {
                let site = SiteLogin {
                    login,
                    state: json!({"cookies": [], "origins": []}),
                };
                let brand = brand_of(config, &input);
                let wanted = input["account"].as_str();
                complete_login(state, config, site, brand, wanted, now).await;
            }
            Err(message) => finish(state, &message),
        },
        SessionAction::Verify(login) => {
            let key = login.account_key();
            if let Err(err) = read_cars(state, config, &key).await {
                if err.kind == NioErrorKind::Auth {
                    // The next check settles whether the login is really gone.
                    let mut core = state.core.lock().unwrap();
                    core.session.update(&key, |account| {
                        if !account.expired() {
                            account.next_at = now;
                        }
                    });
                }
                refresh_failed(state, "读取车辆列表", &err.message, Some(&login));
                return;
            }
            let vehicle_id = login.vehicle_id.clone().or_else(|| {
                let core = state.core.lock().unwrap();
                core.session.login_of_account(&key)?.vehicle_id
            });
            let login = SavedLogin {
                vehicle_id: vehicle_id.clone(),
                ..*login
            };
            match poll_shown(state, config, vehicle_id).await {
                Ok(()) => {
                    let mut core = state.core.lock().unwrap();
                    core.session.notice.clear();
                    core.session.finish_visit();
                }
                Err(message) => refresh_failed(state, "车况更新", &message, Some(&login)),
            }
        }
        SessionAction::Renew(key) => {
            state.core.lock().unwrap().session.notice.clear();
            check_login(state, config, &key).await;
            finish(state, "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_auth::SavedAccount;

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
            name: None,
            ordered: Vec::new(),
            missing_cars: Default::default(),
            unbound_at: None,
        }
    }

    #[test]
    fn a_car_missing_from_the_list_is_kept_for_a_day() {
        let car = |id: &str| NioCar {
            id: id.into(),
            name: id.into(),
            model: None,
            image: None,
        };
        let known = [car("a"), car("b")];
        let mut missing = BTreeMap::new();
        let mut settle = |listed: &[&str], other: &str, now| {
            let listed = listed.iter().map(|id| car(id)).collect();
            let (cars, still) = settle_cars(&known, listed, &missing, |id| id == other, now);
            missing = still;
            let ids: Vec<_> = cars.into_iter().map(|car| car.id).collect();
            ids.concat()
        };
        assert_eq!(settle(&["b"], "", 5), "ba");
        assert_eq!(settle(&["b"], "", 5 + DAY_MS - 1), "ba");
        // `a` is gone for a day now, `b` only since this moment.
        assert_eq!(settle(&[], "", 5 + DAY_MS), "b");
        assert_eq!(settle(&["b", "a"], "", 6 + DAY_MS), "ba");
        let later = 6 + 2 * DAY_MS;
        assert_eq!(settle(&["b"], "", later), "ba", "counts anew");
        // Another login lists it: it goes there at the next check, but not after a single slip.
        assert_eq!(settle(&["b"], "a", later + 1), "ba");
        assert_eq!(settle(&["b"], "a", later + HOUR_MS), "b");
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
        ensure_default_capacity(&root.join("data"), &account(Brand::Onvo, "L90").login);
        assert_eq!(read_usable(&root), Some(85.0));
        ensure_default_capacity(&root.join("data"), &account(Brand::Onvo, "L60").login);
        assert_eq!(read_usable(&root), Some(85.0), "已有设置不能被覆盖");

        let root2 = std::env::temp_dir().join(format!("nio-onvo-cap-{}", nio_auth::random_uuid()));
        ensure_default_capacity(&root2.join("data"), &account(Brand::Onvo, "L60").login);
        assert_eq!(read_usable(&root2), Some(60.0));

        let root3 = std::env::temp_dir().join(format!("nio-onvo-cap-{}", nio_auth::random_uuid()));
        ensure_default_capacity(&root3.join("data"), &account(Brand::Nio, "ES6").login);
        assert_eq!(read_usable(&root3), None);
        ensure_default_capacity(
            &root3.join("data"),
            &account(Brand::Firefly, "Firefly").login,
        );
        assert_eq!(read_usable(&root3), Some(42.1));
    }
}
