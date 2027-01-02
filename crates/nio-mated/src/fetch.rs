use crate::accounts::{AtWork, Logins, Switches};
use crate::workspace::{set_schedule, triggers, SlotSchedule};
use crate::{persist, DaemonConfig};
use nio_api::{AppState, Phase};
use nio_auth::{SavedLogin, SessionMachine, WebLogin};
use nio_fetch::client::{Renewer, SessionClient, Transport};
use nio_fetch::poll::{vehicle_poll_info, VehiclePollInfo};
use nio_fetch::{vehicle_url, widget_url};
use nio_store::Store;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How long to leave the live status alone after NIO refused it.
const STATUS_RETRY_MS: i64 = 60 * 60 * 1000;

/// Whether nothing says which car to read: several cars and none chosen yet.
fn no_car_chosen(config: &DaemonConfig, selected: Option<&str>) -> bool {
    selected.unwrap_or(&config.vehicle_id) == nio_core::DEFAULT_VEHICLE
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// NIO offers no way to exchange a login for a new one, so a rejected login stays rejected.
pub struct NoRenewer;

impl Renewer for NoRenewer {
    async fn renew(&mut self, _prior: &SavedLogin) -> Option<WebLogin> {
        None
    }
}

/// The login that reads this car; `None` is the car read first.
fn login_to_poll(state: &AppState, vehicle_id: Option<&str>) -> Option<SavedLogin> {
    let core = state.core.lock().unwrap();
    match vehicle_id {
        Some(id) => core.session.login_of_car(id),
        None => core.session.first_working(),
    }
}

/// The profile that has the records of the car this login has selected.
fn keeper_of(state: &AppState, login: &SavedLogin) -> String {
    let core = state.core.lock().unwrap();
    let car = login.vehicle_id.as_deref();
    let keeper = car.map(|car| core.session.keeper(&login.profile, car));
    keeper.unwrap_or(&login.profile).to_string()
}

/// Saves the login NIO gave out in exchange for `prior`.
fn keep_renewed(state: &AppState, prior: &SavedLogin, renewed: SavedLogin) {
    let mut core = state.core.lock().unwrap();
    let kept = core.session.update(&prior.account_key(), |account| {
        // Unbound or signed in again meanwhile.
        if account.login.token != prior.token {
            return;
        }
        account.login = SavedLogin {
            cars: std::mem::take(&mut account.login.cars),
            vehicle_id: account.login.vehicle_id.take(),
            ..renewed
        };
    });
    if kept {
        core.session.notice.clear();
    }
}

/// The settings of one account with its own switches.
fn account_env(config: &DaemonConfig, first: &str, profile: &str) -> BTreeMap<String, String> {
    let profiles = config.data_dir.join("profiles");
    Switches::new(env_file_path(config), &profiles, first, profile).env()
}

pub(crate) fn env_file_path(config: &DaemonConfig) -> std::path::PathBuf {
    crate::accounts::settings_file(&config.data_dir)
}

pub struct MockRenewer(pub Option<WebLogin>);
impl Renewer for MockRenewer {
    async fn renew(&mut self, _prior: &SavedLogin) -> Option<WebLogin> {
        self.0.clone()
    }
}

#[derive(Debug, Clone)]
pub struct PollOutcome {
    pub snapshot: nio_fetch::VehicleSnapshot,
    pub renewed: bool,
    pub source: &'static str,
    /// NIO does not let this login read the live status, only the widget. With an ONVO car: the
    /// status came only without the tyres and windows.
    pub status_refused: bool,
}

/// Which car to poll, and how.
#[derive(Debug, Clone)]
pub struct CarPoll {
    /// `None` polls the selected car.
    pub vehicle_id: Option<String>,
    /// `false` keeps frequent drive-tracking samples from flooding the fetch log. Failures are
    /// always logged.
    pub log_success: bool,
    /// `false` goes straight to the widget, or leaves out the tyres and windows of an ONVO car.
    pub try_status: bool,
}

/// Where the alerts about one car go.
fn alerts_about<F: Fn(&str) -> Option<String>>(
    state: &AppState,
    db_dir: &Path,
    lookup: F,
    profile: &str,
    vehicle_id: &str,
) -> crate::vehicle_alerts::DispatchOptions {
    let mut options = crate::vehicle_alerts::DispatchOptions::from_lookup(lookup);
    // Without a desktop shell the alerts wait here for a connected Mac app.
    options
        .desktop_notify_file
        .get_or_insert_with(|| db_dir.join(nio_api::NOTICES_FILE));
    options.key = Some(nio_auth::vehicle_key(profile, vehicle_id));
    let garage = state.core.lock().unwrap().session.garage();
    if garage.len() > 1 {
        let named = garage.into_iter().find(|(_, car)| car.id == vehicle_id);
        options.car = named.map(|(_, car)| car.name);
    }
    options
}

/// Polls the selected car and records the outcome in its fetch log.
pub async fn poll_vehicle<T: Transport, R: Renewer>(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    transport: &T,
    renewer: &mut R,
) -> Result<PollOutcome, String> {
    let car = CarPoll {
        vehicle_id: None,
        log_success: true,
        try_status: true,
    };
    poll_car(config, state, transport, renewer, &car).await
}

pub async fn poll_car<T: Transport, R: Renewer>(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    transport: &T,
    renewer: &mut R,
    car: &CarPoll,
) -> Result<PollOutcome, String> {
    let log_success = car.log_success;
    let phase = state.core.lock().unwrap().session.phase;
    let login = login_to_poll(state, car.vehicle_id.as_deref())
        .filter(|_| matches!(phase, Phase::Idle | Phase::Verifying));
    let log_dir = login.map(|login| {
        crate::vehicle_extra::resolve_extra_data_dir(
            &config.data_dir.join("data"),
            &keeper_of(state, &login),
            login.vehicle_id.as_deref(),
        )
    });
    if let Some(dir) = log_dir.as_deref().filter(|_| log_success) {
        crate::vehicle_log::started(dir);
    }
    let result = poll_vehicle_inner(config, state, transport, renewer, car).await;
    if let Some(dir) = log_dir.as_deref() {
        match &result {
            Ok((outcome, payload, url)) if log_success => {
                crate::vehicle_log::succeeded(dir, &outcome.snapshot, payload, url);
            }
            Ok(_) => {}
            Err(message) => crate::vehicle_log::failed(dir, message),
        }
    }
    result.map(|(outcome, _, _)| outcome)
}

/// One vehicle poll: REST status with widget fallback, renewal on auth errors, persistence
/// and session update. `transport` and `renewer` are injected for tests.
async fn poll_vehicle_inner<T: Transport, R: Renewer>(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    transport: &T,
    renewer: &mut R,
    car: &CarPoll,
) -> Result<(PollOutcome, Value, String), String> {
    let now = now_ms();
    let phase = state.core.lock().unwrap().session.phase;
    if !matches!(phase, Phase::Idle | Phase::Verifying) {
        return Err("正在更新车辆，请稍后重试".to_string());
    }
    let Some(login) = login_to_poll(state, car.vehicle_id.as_deref()) else {
        return Err("请先登录蔚来账号".to_string());
    };
    let keeper = keeper_of(state, &login);
    let vehicle_id = login
        .vehicle_id
        .clone()
        .unwrap_or_else(|| config.vehicle_id.clone());
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: now,
    };
    let headers = BTreeMap::new();
    let status_url = |id: &str| match login.brand {
        nio_auth::Brand::Nio => vehicle_url(id),
        nio_auth::Brand::Onvo => nio_fetch::onvo_vehicle_url(id, car.try_status),
        nio_auth::Brand::Firefly => nio_fetch::firefly_vehicle_url(id),
    };
    // The widget is NIO's own; the other brands have the live status only.
    let nio = login.brand == nio_auth::Brand::Nio;
    let (mut source, url) = if car.try_status || !nio {
        ("status", status_url(&vehicle_id))
    } else {
        ("widget", widget_url(&vehicle_id))
    };
    let mut url = url.map_err(|e| e.to_string())?.to_string();
    let mut status_refused = false;
    let mut fetched = client.fetch(&url, "GET", &headers, None, renewer).await;
    if let Err(err) = &fetched {
        if source == "status" && nio && !err.message.contains("请先登录") {
            status_refused = err.message.contains("未获授权");
            source = "widget";
            url = widget_url(&vehicle_id)
                .map_err(|e| e.to_string())?
                .to_string();
            fetched = client.fetch(&url, "GET", &headers, None, renewer).await;
        }
    }
    // Nobody has seen ONVO answer for the tyres and windows yet. When it turns the whole request
    // down, ask the way that is known to work; when the network is down, there is no point.
    if login.brand == nio_auth::Brand::Onvo && car.try_status {
        let turned_down = match &fetched {
            Ok((response, payload)) => {
                let payload = payload.as_ref().map(nio_fetch::normalize_rvs_payload);
                let readable =
                    payload.is_some_and(|p| nio_fetch::snapshot_from_payload(&p).is_ok());
                response.status < 500 && !readable
            }
            Err(err) => err.message.contains("未获授权"),
        };
        if turned_down {
            let plain = nio_fetch::onvo_vehicle_url(&vehicle_id, false);
            let plain = plain.map_err(|e| e.to_string())?.to_string();
            let again = client.fetch(&plain, "GET", &headers, None, renewer).await;
            status_refused = matches!(&again, Ok((response, _)) if response.status < 400);
            (url, fetched) = (plain, again);
        }
    }
    let (response, payload) = fetched.map_err(|e| e.message)?;
    if response.status >= 400 {
        return Err(format!("车辆 API 失败: HTTP {}", response.status));
    }
    let mut payload = payload.ok_or_else(|| "蔚来 API 不是合法 JSON".to_string())?;
    let failed = |value: &Value| {
        value
            .get("result_code")
            .or_else(|| value.get("resultCode"))
            .and_then(Value::as_str)
            .is_some_and(|code| !code.is_empty() && code != "success" && code != "0000")
    };
    if source == "status" && failed(&payload) && nio {
        source = "widget";
        url = widget_url(&vehicle_id)
            .map_err(|e| e.to_string())?
            .to_string();
        let (widget_response, widget_payload) = client
            .fetch(&url, "GET", &headers, None, renewer)
            .await
            .map_err(|e| e.message)?;
        if widget_response.status >= 400 {
            return Err(format!("车辆 API 失败: HTTP {}", widget_response.status));
        }
        payload = widget_payload.ok_or_else(|| "蔚来 API 不是合法 JSON".to_string())?;
    }

    // The widget brings the warnings along; the live status leaves them out. The app of every brand
    // asks for them separately, and a refusal there is simply left out.
    if source == "status" {
        let current = client.machine.current().cloned();
        let warnings = read_warnings(transport, renewer, current, &vehicle_id, now).await;
        let data = payload.get_mut("data").and_then(Value::as_object_mut);
        if let (Some(warnings), Some(data)) = (warnings, data) {
            data.insert("alarm".to_string(), warnings);
        }
    }

    let db_dir = config.data_dir.join("data");
    let store = Store::open_data_dir(&db_dir).map_err(|e| e.to_string())?;
    let env_file = env_file_path(config);
    let file_env = crate::vehicle_alerts::read_env_file(&env_file);
    let lookup = |key: &str| {
        file_env
            .get(key)
            .cloned()
            .or_else(|| std::env::var(key).ok())
    };
    let extra_urls = crate::vehicle_extra::extra_urls(lookup, login.vehicle_id.as_deref());
    let extra_dir =
        crate::vehicle_extra::resolve_extra_data_dir(&db_dir, &keeper, login.vehicle_id.as_deref());
    let extra_ctx = crate::vehicle_extra::ExtraContext {
        data_dir: &extra_dir,
        vehicle_id: &vehicle_id,
        now,
        offset_ms: nio_core::SHANGHAI_OFFSET_MS,
    };
    // Serialise with the 10-minute timer refresh: both write the same scoped files.
    let extra_guard = crate::vehicle_extra::lock_extra().await;
    let mut payload = nio_fetch::normalize_rvs_payload(&payload);
    crate::vehicle_extra::enrich_status(
        &mut client,
        renewer,
        &extra_ctx,
        extra_urls.status.as_deref(),
        &mut payload,
    )
    .await;
    let persisted = persist::persist_vehicle(
        &store,
        &extra_dir,
        &keeper,
        &vehicle_id,
        &payload,
        source,
        now,
    )?;
    crate::vehicle_extra::enrich_journey_daily(
        &mut client,
        renewer,
        &extra_ctx,
        extra_urls.journey.as_deref(),
        extra_urls.daily.as_deref(),
    )
    .await;
    drop(extra_guard);
    let alert_payload = nio_fetch::normalize_rvs_payload(&payload);
    let alert_dir = extra_dir;
    let alert_options = alerts_about(state, &db_dir, lookup, &keeper, &vehicle_id);
    crate::vehicle_alerts::evaluate_and_dispatch(
        &alert_dir,
        &alert_payload,
        now,
        &crate::vehicle_alerts::AlertConfig::from_lookup(lookup),
        &alert_options,
    );
    if let Ok(fences) = store.list_geofences(&keeper, &vehicle_id) {
        crate::place_alerts::evaluate_and_dispatch(
            &alert_dir,
            &fences,
            &persisted.snapshot,
            now,
            &alert_options,
        );
    }
    let car = (keeper.as_str(), vehicle_id.as_str());
    let (_, orders_dir) = account_dirs(&db_dir, &login.profile, login.vehicle_id.as_deref());
    let account = (login.profile.as_str(), orders_dir.as_path());
    let sample = &persisted.snapshot;
    if crate::free_swaps::remind(
        &store,
        car,
        account,
        &alert_dir,
        sample,
        &alert_options,
        now,
    ) {
        triggers().want_change(0, Some(login.account_key()));
    }

    {
        let reading = serde_json::json!({
            "status": "ok",
            "at": now,
            "source": source,
            "stale": false,
            "cars": login.cars.len(),
            "reading": persisted.reading,
        });
        let mut core = state.core.lock().unwrap();
        core.session.set_reading(&keeper, &vehicle_id, reading);
    }
    let renewed = machine.current().filter(|now| now.token != login.token);
    let renewed = renewed.cloned();
    if let Some(next) = renewed.clone() {
        keep_renewed(state, &login, next);
    }
    let outcome = PollOutcome {
        snapshot: persisted.snapshot,
        renewed: renewed.is_some(),
        source,
        status_refused,
    };
    Ok((outcome, alert_payload, url))
}

/// The warnings the car shows right now; `None` when they cannot be read, which does not fail the poll.
/// It has a session of its own, so a refusal here does not end the login for the rest of the poll.
async fn read_warnings<T: Transport, R: Renewer>(
    transport: &T,
    renewer: &mut R,
    login: Option<SavedLogin>,
    vehicle_id: &str,
    now: i64,
) -> Option<Value> {
    let login = login?;
    let brand = login.brand;
    let mut machine = SessionMachine::new();
    machine.restore(Some(login), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: now,
    };
    let url = nio_fetch::vehicle_warnings_url(brand, vehicle_id).ok()?;
    let headers = BTreeMap::new();
    let fetched = client.fetch(url.as_str(), "GET", &headers, None, renewer);
    let (response, payload) = fetched.await.ok()?;
    let mut payload = payload.filter(|_| response.status < 400)?;
    let warnings = payload.pointer_mut("/data/wti_alarm")?.take();
    warnings.is_array().then_some(warnings)
}

/// The last sampled vehicle state. A car that lost its signal, typically in a garage, keeps
/// reporting its last drive, so a "driving" sample older than half an hour does not count.
fn read_vehicle_state(data_dir: &std::path::Path, now: i64) -> Option<i64> {
    let text = std::fs::read_to_string(data_dir.join("vehicle.json")).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    let state = json
        .pointer("/data/status/exterior_status/vehicle_state")
        .and_then(Value::as_f64)? as i64; // NIO sends 1.0
    let sampled_at = persist::reading_from_payload(&json)["sampledAt"].as_i64();
    let stale = sampled_at.is_some_and(|at| now - at > 30 * 60_000);
    (!stale || !nio_fetch::poll::is_driving_vehicle_state(Some(state))).then_some(state)
}

fn read_fota(data_dir: &std::path::Path) -> Option<i64> {
    let text = std::fs::read_to_string(data_dir.join("vehicle.json")).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    json.pointer("/data/status/fota_status/fota_status")
        .and_then(Value::as_f64)
        .map(|status| status as i64)
}

pub(crate) fn last_success(data_dir: &std::path::Path, name: &str) -> Option<i64> {
    let text = std::fs::read_to_string(data_dir.join(name)).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    (json.get("ok") == Some(&Value::Bool(true)))
        .then(|| json.get("at").and_then(Value::as_i64))
        .flatten()
}

/// When the orders of the account were last read. The first also covers the other cars of the
/// account, the second an account without orders.
pub(crate) fn orders_read_at(store: &Store, profile: &str, orders_dir: &Path) -> Option<i64> {
    let read_at = store.orders_read_at(profile).ok().flatten();
    read_at.max(last_success(orders_dir, "last-fetch-change.json"))
}

/// Orders are read once a day, but a car that drove on since then may come from a swap. Nothing else
/// tells for sure: a small gain looks like a charge, a large one is too fast for a charger, and with
/// a benefit to use up a nearly full battery is swapped as well. Before the first reading there is
/// nothing to add to. `asked` is when the orders were last asked for because of this.
fn swap_order_missing(
    store: &Store,
    (profile, car): (&str, &str),
    (account, orders_dir): (&str, &Path),
    asked: Option<i64>,
    now: i64,
) -> bool {
    /// Refused or offline, the orders are not asked for with every round.
    const AGAIN_MS: i64 = 60 * 60_000;
    let Some(read_at) = orders_read_at(store, account, orders_dir) else {
        return false;
    };
    if asked.is_some_and(|at| at > read_at && now - at < AGAIN_MS) {
        return false;
    }
    let set_off = store.last_set_off(profile, car).ok().flatten();
    set_off.is_some_and(|at| at > read_at && now - at < nio_core::DAY_MS)
}

/// What the polls of one car remember between runs.
#[derive(Default)]
struct CarPace {
    last_attempt_at: Option<i64>,
    last_logged_at: Option<i64>,
    status_refused_at: Option<i64>,
    failures: u32,
}

struct PollPlan {
    info: VehiclePollInfo,
    next_at: i64,
    log_success: bool,
    try_status: bool,
}

impl CarPace {
    fn plan(&self, mut env: BTreeMap<String, String>, data_dir: &Path, now: i64) -> PollPlan {
        let poll_info = |env: &BTreeMap<String, String>| {
            vehicle_poll_info(
                env,
                read_vehicle_state(data_dir, now),
                read_fota(data_dir),
                now,
                nio_fetch::poll::shanghai_offset(),
            )
        };
        let mut info = poll_info(&env);
        env.insert("NIO_DRIVE_TRACKING".to_string(), "0".to_string());
        let untracked = poll_info(&env);
        // Tracking steps back to the configured pace while NIO keeps failing.
        if self.failures >= 3 {
            info = untracked;
        }
        let due = |last: Option<i64>, pause: i64| last.is_none_or(|at| now - at >= pause);
        // Wait a full interval after failures too: a failed poll leaves no success timestamp,
        // so going by the last success alone would retry every second.
        let last = last_success(data_dir, "last-fetch.json").max(self.last_attempt_at);
        PollPlan {
            info,
            next_at: last.map_or(now, |at| at + info.interval_sec as i64 * 1000),
            log_success: due(
                self.last_logged_at,
                untracked.interval_sec.min(1800) as i64 * 1000,
            ),
            try_status: due(self.status_refused_at, STATUS_RETRY_MS),
        }
    }

    /// Polls the car on a thread of its own and remembers how that went.
    async fn poll(
        &mut self,
        config: &DaemonConfig,
        state: &Arc<AppState>,
        car: CarPoll,
        data_dir: PathBuf,
        now: i64,
    ) -> Result<PollOutcome, String> {
        self.last_attempt_at = Some(now);
        if car.log_success {
            self.last_logged_at = Some(now);
        }
        let (config, state) = (config.clone(), state.clone());
        let outcome = tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "车辆拉取任务启动失败".to_string())?;
            rt.block_on(async move {
                let transport = nio_fetch::ReqwestTransport::new()
                    .map_err(|_| "HTTP 客户端初始化失败".to_string())?;
                let polled = poll_car(&config, &state, &transport, &mut NoRenewer, &car).await;
                if let Err(err) = &polled {
                    let _ = persist::write_fetch_error(&data_dir, err, "generic", now_ms());
                }
                polled
            })
        })
        .await
        .unwrap_or_else(|_| Err("车辆拉取任务异常".to_string()));
        match &outcome {
            Ok(polled) => {
                self.failures = 0;
                if polled.status_refused {
                    self.status_refused_at = Some(now);
                }
            }
            Err(_) => self.failures += 1,
        }
        outcome
    }
}

/// Records the cars of all accounts except the one shown first, at the same pace as that one.
/// Runs only while drive tracking is on.
async fn run_other_cars_scheduler(
    config: DaemonConfig,
    state: Arc<AppState>,
    cancel: Arc<AtomicBool>,
) {
    let mut paces: BTreeMap<(String, String), CarPace> = BTreeMap::new();
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let Some(logins) = Logins::idle(&state) else {
            continue;
        };
        let env = crate::change::job_env(&env_file_path(&config));
        if !nio_fetch::poll::drive_tracking_enabled(&env) {
            continue;
        }
        let shown = logins.shown.vehicle_id.as_ref();
        let cars = state.core.lock().unwrap().session.cars_read();
        for (profile, id) in cars.into_iter().map(|(keeper, car)| (keeper, car.id)) {
            if shown == Some(&id) || nio_fetch::poll::car_paused(&env, &id) {
                continue;
            }
            let data_dir = crate::vehicle_extra::resolve_extra_data_dir(
                &config.data_dir.join("data"),
                &profile,
                Some(&id),
            );
            let pace = paces.entry((profile, id.clone())).or_default();
            let now = now_ms();
            let plan = pace.plan(env.clone(), &data_dir, now);
            if now < plan.next_at {
                continue;
            }
            let poll = CarPoll {
                vehicle_id: Some(id),
                log_success: plan.log_success,
                try_status: plan.try_status,
            };
            let _ = pace.poll(&config, &state, poll, data_dir, now).await;
            // The login may have changed meanwhile, so the next car starts from a fresh look.
            break;
        }
    }
}

async fn refresh_extras<T: Transport, R: Renewer>(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    transport: &T,
    renewer: &mut R,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let Some(logins) = Logins::idle(state) else {
        return Err("没有登录，或正在更新车辆".to_string());
    };
    let keeper = logins.keeper(&logins.shown).to_string();
    let login = logins.shown;
    let vehicle_id = login
        .vehicle_id
        .clone()
        .unwrap_or_else(|| config.vehicle_id.clone());
    let now = now_ms();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: now,
    };
    let env_file = env_file_path(config);
    let file_env = crate::vehicle_alerts::read_env_file(&env_file);
    let lookup = |key: &str| {
        file_env
            .get(key)
            .cloned()
            .or_else(|| std::env::var(key).ok())
    };
    let urls = crate::vehicle_extra::extra_urls(lookup, login.vehicle_id.as_deref());
    if !urls.any() {
        return Ok(());
    }
    let db_dir = config.data_dir.join("data");
    let data_dir =
        crate::vehicle_extra::resolve_extra_data_dir(&db_dir, &keeper, login.vehicle_id.as_deref());
    let ctx = crate::vehicle_extra::ExtraContext {
        data_dir: &data_dir,
        vehicle_id: &vehicle_id,
        now,
        offset_ms: nio_core::SHANGHAI_OFFSET_MS,
    };
    let extra_guard = crate::vehicle_extra::lock_extra().await;
    let mut scratch = Value::Object(serde_json::Map::new());
    if !cancel.load(Ordering::Relaxed) {
        crate::vehicle_extra::enrich_status(
            &mut client,
            renewer,
            &ctx,
            urls.status.as_deref(),
            &mut scratch,
        )
        .await;
    }
    if !cancel.load(Ordering::Relaxed) {
        crate::vehicle_extra::enrich_journey_daily(
            &mut client,
            renewer,
            &ctx,
            urls.journey.as_deref(),
            urls.daily.as_deref(),
        )
        .await;
    }
    drop(extra_guard);
    let renewed = machine.current().filter(|now| now.token != login.token);
    if let Some(next) = renewed.cloned() {
        keep_renewed(state, &login, next);
    }
    Ok(())
}

/// Background polling loop for the daemon. Polls the vehicle on the configured cadence
/// (driving/day/night/FOTA) and respects the last successful fetch on restart.
struct SchedulerActiveGuard;

impl Drop for SchedulerActiveGuard {
    fn drop(&mut self) {
        crate::workspace::triggers()
            .scheduler_active
            .store(false, Ordering::SeqCst);
    }
}

const CHANGE_RETRY_SEC: i64 = 6 * 60 * 60;

/// Change-order polling loop: runs concurrently with the vehicle loop, one account after another,
/// and honours `triggers().change` wake-ups. Cadence mirrors `getChangePollIntervalSec`, and a
/// restart waits out the remaining interval from `last-fetch-change.json`.
async fn run_change_scheduler(config: DaemonConfig, state: Arc<AppState>, cancel: Arc<AtomicBool>) {
    // When the orders of each account and car were last asked for.
    let mut started: BTreeMap<String, i64> = BTreeMap::new();
    let mut pause = triggers().pause();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        pause.rest().await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let flags = crate::workspace::triggers();
        // Do not consume a pending trigger while a run is in flight: a trigger arriving near
        // the end of a run would otherwise be dropped and its waiter left hanging.
        if flags.change_running.load(Ordering::SeqCst) {
            continue;
        }
        let mut triggered = flags.change.swap(false, Ordering::SeqCst);
        let pending = flags.change_pending.lock().unwrap().pop_front();
        if !flags.change_pending.lock().unwrap().is_empty() {
            flags.change.store(true, Ordering::SeqCst);
        }
        triggered |= pending.is_some();
        let seq = pending.as_ref().map_or(0, |pending| pending.seq);
        let wanted = pending.and_then(|pending| pending.account);
        let logins = Logins::idle(&state);
        let missing = match &logins {
            None => "请先登录蔚来账号",
            Some(_) => "请先选择车辆",
        };
        let shown = logins.as_ref().map(|logins| logins.shown.account_key());
        let env = logins
            .as_ref()
            .map(|_| crate::change::job_env(&env_file_path(&config)));
        let at_work = logins.as_ref().map(|logins| logins.job.clone());
        let mut logins = logins.map(|logins| logins.all).unwrap_or_default();
        logins.retain(|login| !no_car_chosen(&config, login.vehicle_id.as_deref()));
        // One person can have several brands under one profile: the shown one comes first.
        logins.sort_by_key(|login| Some(login.account_key()) != shown);
        let wanted = wanted.or_else(|| Some(logins.first()?.account_key()));
        let wanted = wanted.filter(|_| triggered);
        if !logins
            .iter()
            .any(|login| Some(login.account_key()) == shown)
        {
            set_schedule(&flags.change_schedule, SlotSchedule::default());
        }
        if triggered
            && !logins
                .iter()
                .any(|login| Some(login.account_key()) == wanted)
        {
            if let Ok(mut error) = flags.change_error.lock() {
                *error = Some(missing.to_string());
            }
            flags.change_done_seq.fetch_max(seq, Ordering::SeqCst);
        }
        let Some(env) = env else {
            started.clear();
            continue;
        };
        let interval = nio_fetch::poll::change_poll_interval_sec(&env) as i64;
        let configured = crate::change::change_configured(&env, true);
        let db_dir = config.data_dir.join("data");
        let now = now_ms();
        let mut due: Option<(bool, String, SavedLogin, String, PathBuf)> = None;
        for login in logins {
            let vehicle_id = login.vehicle_id.clone();
            let vehicle_id = vehicle_id.unwrap_or_else(|| config.vehicle_id.clone());
            let id = format!("{}\u{0}{vehicle_id}", login.account_key());
            let files_dir = crate::vehicle_extra::resolve_extra_data_dir(
                &db_dir,
                &login.profile,
                Some(&vehicle_id),
            );
            // After a failure it does not take a whole day until the next try.
            let retry = interval.min(CHANGE_RETRY_SEC);
            let done = last_success(&files_dir, "last-fetch-change.json");
            let next_at = done.map(|at| at + interval * 1000);
            let tried = started.get(&id).map(|at| at + retry * 1000);
            let next_at = next_at.max(tried).unwrap_or(now);
            let asked = Some(login.account_key()) == wanted;
            let start = asked || (configured && now >= next_at);
            if configured && !start {
                pause.look_at(next_at);
            }
            if Some(login.account_key()) == shown {
                let next_at = if start {
                    now + interval * 1000
                } else {
                    next_at
                };
                let schedule = SlotSchedule {
                    next_at: Some(next_at),
                    interval_sec: Some(interval),
                    detail: None,
                };
                let schedule = match configured || start {
                    true => schedule,
                    false => SlotSchedule::default(),
                };
                set_schedule(&flags.change_schedule, schedule);
            }
            // What someone waits for goes first, the rest at the next look.
            if start && (due.is_none() || asked) {
                let first = !matches!(&due, Some((true, ..)));
                if first {
                    due = Some((asked, id, login, vehicle_id, files_dir));
                }
            }
        }
        let Some((asked, id, login, vehicle_id, files_dir)) = due else {
            continue;
        };
        started.insert(id, now);
        let job_car = vehicle_id.clone();
        flags.change_running.store(true, Ordering::SeqCst);
        let mut job = crate::change::ChangeJob::new(
            db_dir,
            files_dir,
            env,
            Some(crate::change::ChangeAccount {
                profile: login.profile.clone(),
                vehicle_id,
            }),
            now,
        );
        job.log_dir = account_dirs(&job.db_dir, &keeper_of(&state, &login), Some(&job_car)).1;
        job.login = Some(login.clone());
        let (db_dir, cancel) = (job.db_dir.clone(), cancel.clone());
        tokio::spawn(async move {
            let _at_work = at_work;
            crate::change::post_fetch_log(&job.log_dir, "info", "换电 · 开始拉取…");
            let result = crate::change::run_change_once(job).await;
            if result.is_ok() {
                // Whoever waits for the orders is not shown the full price of a free swap.
                crate::swap_payments::read_new_details(db_dir, login, cancel).await;
            }
            let flags = crate::workspace::triggers();
            if asked {
                if let Ok(mut error) = flags.change_error.lock() {
                    *error = result.as_ref().err().map(|err| err.message.clone());
                }
                flags.change_done_seq.fetch_max(seq, Ordering::SeqCst);
            }
            flags.change_running.store(false, Ordering::SeqCst);
            flags.wake();
        });
    }
}

/// Daily checkin loop: runs concurrently with the vehicle/change loops, honours
/// `triggers().checkin` wake-ups and the daily slot/wake timing from
/// `scripts/checkin-schedule.ts` (09:00 fixed or a stable per-day random time).
async fn run_checkin_scheduler(
    config: DaemonConfig,
    state: Arc<AppState>,
    cancel: Arc<AtomicBool>,
) {
    let mut last_runs = LastRuns::new();
    let mut pause = triggers().pause();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        pause.rest().await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        checkin_scheduler_tick(&config, &state, &mut last_runs).await;
        let next = triggers().checkin_schedule.lock().unwrap().next_at;
        pause.look_at(next.unwrap_or(i64::MAX));
    }
}

/// When each account last ran, by profile; `ENV_ACCOUNT` is the one from the environment.
type LastRuns = BTreeMap<String, i64>;
const ENV_ACCOUNT: &str = "env";

/// The account a job runs for: a NIO login, or the token from the environment.
struct JobAccount {
    id: String,
    /// Its name among several.
    title: Option<String>,
    login: Option<SavedLogin>,
    /// Where the records of the car are that this login has selected, and with them the log.
    keeper: String,
    env: BTreeMap<String, String>,
    at_work: Option<AtWork>,
}

/// Every account that can check in and collect benefits, the shown one first. Without any login the
/// token from the environment counts as one. Empty while someone signs in, and without a NIO login.
fn job_accounts(config: &DaemonConfig, state: &AppState) -> Vec<JobAccount> {
    let Some(logins) = Logins::idle(state) else {
        let signed_in = state.core.lock().unwrap().session.has_active_account();
        let env = || crate::change::job_env(&env_file_path(config));
        let account = (!signed_in).then(|| JobAccount {
            id: ENV_ACCOUNT.to_string(),
            title: None,
            login: None,
            keeper: String::new(),
            env: env(),
            at_work: None,
        });
        return account.into_iter().collect();
    };
    let titles = state.core.lock().unwrap().session.nio_accounts(None);
    let title = |login: &SavedLogin| {
        let mut titles = titles.iter().filter(|_| titles.len() > 1);
        let own = titles.find(|(profile, _, _)| *profile == login.profile);
        own.map(|(_, _, title)| title.clone())
    };
    let account = |login: SavedLogin| JobAccount {
        id: login.profile.clone(),
        title: title(&login),
        env: account_env(config, &logins.first, &login.profile),
        keeper: logins.keeper(&login).to_string(),
        login: Some(login),
        at_work: Some(logins.job.clone()),
    };
    logins.nio().into_iter().map(account).collect()
}

/// The accounts of ONVO and Firefly, for the benefits alone.
fn other_accounts(config: &DaemonConfig, state: &AppState) -> Vec<JobAccount> {
    let Some(logins) = Logins::idle(state) else {
        return Vec::new();
    };
    let account = |login: SavedLogin| JobAccount {
        id: crate::welfare::run_id(login.brand, &login.profile),
        title: None,
        env: account_env(config, &logins.first, &login.profile),
        keeper: logins.keeper(&login).to_string(),
        login: Some(login),
        at_work: Some(logins.job.clone()),
    };
    let brands = [nio_auth::Brand::Onvo, nio_auth::Brand::Firefly];
    let own = brands.into_iter().flat_map(|brand| logins.of_brand(brand));
    own.map(account).collect()
}

impl JobAccount {
    fn dirs(&self, db_dir: &Path) -> (PathBuf, PathBuf) {
        match &self.login {
            Some(login) => {
                let car = login.vehicle_id.as_deref();
                let (account_dir, _) = account_dirs(db_dir, &login.profile, car);
                (account_dir, account_dirs(db_dir, &self.keeper, car).1)
            }
            None => (db_dir.to_path_buf(), db_dir.to_path_buf()),
        }
    }
}

/// `getDataDir` / `getAccountDir` as (account, car): an unset `vehicle_id` resolves
/// to the canonical `default` vehicle dir (or legacy `account`), never `config.vehicle_id`.
pub(crate) fn account_dirs(
    db_dir: &std::path::Path,
    profile: &str,
    vehicle_id: Option<&str>,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let data_dir = crate::vehicle_extra::resolve_extra_data_dir(db_dir, profile, vehicle_id);
    let account_dir = data_dir
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| data_dir.clone());
    (account_dir, data_dir)
}

/// One scheduler tick: consumes at most one queued trigger (or runs the scheduled daily
/// checkin of one account when due) and spawns the run. Extracted so tests can drive it
/// deterministically.
async fn checkin_scheduler_tick(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    last_runs: &mut LastRuns,
) {
    let db_dir = config.data_dir.join("data");
    let flags = crate::workspace::triggers();
    if flags.checkin_running.load(Ordering::SeqCst) {
        return;
    }
    let pending = flags
        .checkin_pending
        .lock()
        .ok()
        .and_then(|mut queue| queue.pop_front());
    if pending.is_some() {
        flags.checkin.store(false, Ordering::SeqCst);
    }
    let accounts = job_accounts(config, state);
    let now = now_ms();
    let mut next_at: Option<i64> = None;
    let mut schedule = SlotSchedule::default();
    let mut due = None;
    for (place, account) in accounts.into_iter().enumerate() {
        if !crate::checkin::has_checkin_login(&account.env, account.login.is_some()) {
            continue;
        }
        let last = last_runs.get(&account.id).copied();
        let (account_dir, _) = account.dirs(&db_dir);
        let own = crate::checkin::checkin_schedule(&account_dir, now, last, &account.env);
        next_at = next_at.into_iter().chain(own.next_at).min();
        if place == 0 {
            schedule = own;
        }
        let rested = last.is_none_or(|at| now - at >= crate::checkin::CHECKIN_RETRY_COOLDOWN_MS);
        let wanted = match &pending {
            Some(pending) => pending.account.as_ref().is_none_or(|id| *id == account.id),
            None => {
                rested && crate::checkin::should_run_checkin_now(&account_dir, now, &account.env)
            }
        };
        if wanted && due.is_none() {
            due = Some(account);
        }
    }
    // The page shows the plan of the first account; the scheduler looks when any is due.
    schedule.next_at = next_at;
    set_schedule(&flags.checkin_schedule, schedule);
    let Some(account) = due else {
        if let Some(pending) = pending {
            if let Ok(mut error) = flags.checkin_error.lock() {
                *error = Some("请先登录蔚来账号或配置签到 Token".to_string());
            }
            let done = &flags.checkin_done_seq;
            done.fetch_max(pending.seq, Ordering::SeqCst);
        }
        return;
    };
    last_runs.insert(account.id.clone(), now);
    let triggered = pending.is_some();
    let submit = match &pending {
        Some(pending) => pending.submit,
        None => crate::checkin::checkin_auto_enabled(&account.env),
    };
    let run_seq = pending.map(|pending| pending.seq);
    flags.checkin_running.store(true, Ordering::SeqCst);
    let (account_dir, data_dir) = account.dirs(&db_dir);
    let profile = account.login.as_ref().map(|login| login.profile.clone());
    let env = account.env;
    let mut job = crate::checkin::CheckinJob::new(account_dir, data_dir, db_dir, env, profile, now);
    job.login = account.login;
    job.account = account.title;
    job.submit = submit;
    let at_work = account.at_work;
    tokio::spawn(async move {
        let _at_work = at_work;
        let result = if triggered {
            crate::checkin::run_checkin_force(job, submit).await
        } else {
            let _ = crate::checkin::run_checkin_if_due(job).await;
            Ok(crate::checkin::CheckinOutcome::default())
        };
        let flags = crate::workspace::triggers();
        if let Ok(mut error) = flags.checkin_error.lock() {
            *error = result.as_ref().err().map(|err| err.message.clone());
        }
        flags.checkin_running.store(false, Ordering::SeqCst);
        flags.wake();
        if let Some(seq) = run_seq {
            flags.checkin_done_seq.fetch_max(seq, Ordering::SeqCst);
        }
    });
}

/// Welfare loop: runs concurrently with the vehicle/change/checkin loops, honours
/// `triggers().welfare` wake-ups and checks every `WELFARE_INTERVAL_MS` (mirrors
/// `startWelfareScheduler` in `scripts/fetch-welfare.ts`).
async fn run_welfare_scheduler(
    config: DaemonConfig,
    state: Arc<AppState>,
    cancel: Arc<AtomicBool>,
) {
    let mut last_runs = LastRuns::new();
    let mut pause = triggers().pause();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        pause.rest().await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        pause.look_at(triggers().welfare_next_at.load(Ordering::SeqCst));
    }
}

/// One welfare scheduler tick: consumes at most one queued trigger (or runs the scheduled
/// snapshot of one account when its interval elapsed) and spawns the run.
async fn welfare_scheduler_tick(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    last_runs: &mut LastRuns,
) {
    const INTERVAL_MS: i64 = crate::welfare::WELFARE_INTERVAL_MS;
    let db_dir = config.data_dir.join("data");
    let flags = crate::workspace::triggers();
    if flags.welfare_running.load(Ordering::SeqCst) {
        return;
    }
    let pending = flags
        .welfare_pending
        .lock()
        .ok()
        .and_then(|mut queue| queue.pop_front());
    if pending.is_some() {
        flags.welfare.store(false, Ordering::SeqCst);
    }
    let mut accounts = job_accounts(config, state);
    accounts
        .retain(|account| crate::welfare::has_welfare_login(&account.env, account.login.is_some()));
    let detail = accounts.first();
    let detail = detail.map(|account| crate::welfare::welfare_schedule_detail(&account.env));
    accounts.extend(other_accounts(config, state));
    let now = now_ms();
    if let Ok(mut shown) = flags.welfare_schedule_detail.lock() {
        *shown = Some(match (detail, accounts.is_empty()) {
            (Some(detail), _) => detail,
            (None, false) => "每 30 分钟读取一次".to_string(),
            (None, true) => "登录后自动检查签到与福利任务".to_string(),
        });
    }
    let last = |account: &JobAccount| last_runs.get(&account.id).copied();
    let next_at = accounts
        .iter()
        .map(|account| last(account).unwrap_or(now))
        .min();
    let next_at = next_at.unwrap_or(now) + INTERVAL_MS;
    flags.welfare_next_at.store(next_at, Ordering::SeqCst);
    let due = accounts.into_iter().find(|account| match &pending {
        Some(pending) => pending.account.as_ref().is_none_or(|id| *id == account.id),
        None => last(account).is_none_or(|at| now - at >= INTERVAL_MS),
    });
    let Some(account) = due else {
        if let Some(pending) = pending {
            if let Ok(mut error) = flags.welfare_error.lock() {
                *error = Some("请先登录蔚来账号或配置签到 Token".to_string());
            }
            let done = &flags.welfare_done_seq;
            done.fetch_max(pending.seq, Ordering::SeqCst);
        }
        return;
    };
    last_runs.insert(account.id.clone(), now);
    let run_seq = pending.map(|pending| pending.seq);
    flags.welfare_running.store(true, Ordering::SeqCst);
    let (account_dir, data_dir) = account.dirs(&db_dir);
    let profile = account.login.as_ref().map(|login| login.profile.clone());
    let env = account.env;
    let mut job = crate::welfare::WelfareJob::new(account_dir, data_dir, db_dir, env, profile, now);
    job.login = account.login;
    job.account = account.title;
    let at_work = account.at_work;
    tokio::spawn(async move {
        let _at_work = at_work;
        let log_dir = job.data_dir.clone();
        let result = crate::welfare::run_welfare_once(job).await;
        if let Err(err) = &result {
            crate::welfare::post_welfare_fetch_log(
                &log_dir,
                "error",
                &format!("福利检查失败：{err}"),
                Some(&serde_json::json!({
                    "kind": "welfare",
                    "result": "error",
                    "reason": err,
                })),
            );
        }
        let flags = crate::workspace::triggers();
        if let Ok(mut error) = flags.welfare_error.lock() {
            *error = result.as_ref().err().cloned();
        }
        flags.welfare_running.store(false, Ordering::SeqCst);
        flags.wake();
        if let Some(seq) = run_seq {
            flags.welfare_done_seq.fetch_max(seq, Ordering::SeqCst);
        }
    });
}

struct StockWatchStopGuard;

impl Drop for StockWatchStopGuard {
    fn drop(&mut self) {
        crate::stock_watch::stop_schedule();
    }
}

/// Stock-watch loop: runs concurrently with the other loops, honours queued manual check
/// triggers and polls every `NIO_STOCK_WATCH_POLL_SEC` seconds (mirrors `startStockWatchScheduler`
/// in `scripts/stock-watch.ts`, including the immediate first tick).
async fn run_stock_watch_scheduler(
    config: DaemonConfig,
    state: Arc<AppState>,
    cancel: Arc<AtomicBool>,
) {
    let _guard = StockWatchStopGuard;
    let mut pause = triggers().pause();
    crate::workspace::triggers()
        .stock_watch_next_at
        .store(0, Ordering::SeqCst);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        stock_watch_scheduler_tick(&config, &state).await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        pause.look_at(triggers().stock_watch_next_at.load(Ordering::SeqCst));
        pause.rest().await;
    }
}

/// One stock-watch scheduler tick: consumes one queued trigger or runs the scheduled check
/// when due, and publishes the nextAt / intervalSec / detail snapshot for `/api/fetch-log`.
async fn stock_watch_scheduler_tick(config: &DaemonConfig, state: &Arc<AppState>) {
    let flags = crate::workspace::triggers();
    if flags.stock_watch_running.load(Ordering::SeqCst) {
        return;
    }
    let now = now_ms();
    let next_at = flags.stock_watch_next_at.load(Ordering::SeqCst);
    let has_pending = flags
        .stock_watch_pending
        .lock()
        .ok()
        .is_some_and(|pending| !pending.is_empty());
    if !has_pending && now < next_at {
        return;
    }
    let db_dir = config.data_dir.join("data");
    // The same data that the page about stock asks for.
    let logins = Logins::idle(state);
    let at_work = logins.as_ref().map(|logins| logins.job.clone());
    let account = logins.map(|logins| {
        let core = state.core.lock().unwrap();
        let login = core.session.nio_login(&logins.shown);
        let login = login.unwrap_or(logins.shown);
        let car = login.vehicle_id.as_deref();
        let keeper = car.map(|car| core.session.keeper(&login.profile, car));
        let keeper = keeper.unwrap_or(&login.profile).to_string();
        (keeper, login.vehicle_id)
    });
    let env_file = env_file_path(config);
    let env = crate::change::job_env(&env_file);
    let data_dir = match account.as_ref() {
        Some((profile, vehicle_id)) => {
            crate::vehicle_extra::resolve_extra_data_dir(&db_dir, profile, vehicle_id.as_deref())
        }
        None => db_dir.clone(),
    };
    let poll_sec = crate::stock_watch::get_poll_sec(&env);
    flags
        .stock_watch_interval_sec
        .store(poll_sec, Ordering::SeqCst);
    if let Ok(mut detail) = flags.stock_watch_schedule_detail.lock() {
        *detail = Some(crate::stock_watch::schedule_detail().to_string());
    }
    // Node sidecar only created services (and its stock-watch scheduler) after a managed
    // login existed, and it set NIO_APP_MODE=docker whenever that login existed. Mirror
    // both: skip unattended polling when no stock auth is configured and either we are in
    // managed/docker mode or no account/login is active yet. Manual triggers still run.
    let managed = std::env::var("NIO_APP_MODE").ok().as_deref() == Some("docker")
        || env.get("NIO_APP_MODE").map(String::as_str) == Some("docker")
        || config.data_dir.join("session.enc").exists();
    if !has_pending
        && !crate::stock_watch::has_stock_watch_auth(&env)
        && (managed || account.is_none())
    {
        flags
            .stock_watch_next_at
            .store(now + poll_sec * 1000, Ordering::SeqCst);
        return;
    }
    if flags.stock_watch_running.swap(true, Ordering::SeqCst) {
        return;
    }
    let pending = flags
        .stock_watch_pending
        .lock()
        .ok()
        .and_then(|mut queue| queue.pop_front());
    if pending.is_some() {
        flags.stock_watch.store(false, Ordering::SeqCst);
    }
    let target_id = pending.as_ref().and_then(|p| p.target_id.clone());
    let run_seq = pending.map(|p| p.seq);
    let notices = db_dir.join(nio_api::NOTICES_FILE);
    let job = crate::stock_watch::StockWatchJob::new(data_dir, notices, env_file, env);
    tokio::spawn(async move {
        let _at_work = at_work;
        let result =
            crate::stock_watch::run_stock_watch_check(&job, target_id.as_deref(), true).await;
        let flags = crate::workspace::triggers();
        if let Ok(mut error) = flags.stock_watch_error.lock() {
            *error = result.as_ref().err().cloned();
        }
        let env_after = crate::change::job_env(&job.env_file);
        let poll_after = crate::stock_watch::get_poll_sec(&env_after);
        flags
            .stock_watch_interval_sec
            .store(poll_after, Ordering::SeqCst);
        flags
            .stock_watch_next_at
            .store(now_ms() + poll_after * 1000, Ordering::SeqCst);
        flags.stock_watch_running.store(false, Ordering::SeqCst);
        flags.wake();
        if let Some(seq) = run_seq {
            flags.stock_watch_done_seq.fetch_max(seq, Ordering::SeqCst);
        }
    });
}

/// Reads what NIO recorded about the cars, round after round until nothing is left, then every ten
/// minutes. It has a loop of its own: the first time takes hours.
async fn run_trip_scheduler(config: DaemonConfig, state: Arc<AppState>, cancel: Arc<AtomicBool>) {
    const A_MINUTE_MS: i64 = 60_000;
    let mut pause = triggers().pause();
    // When the orders of each account were last asked for because one seemed to be missing.
    let mut orders_asked: BTreeMap<String, i64> = BTreeMap::new();
    let slow = Arc::new(AtomicUsize::new(0));
    // Saved by an earlier version; also of the cars and accounts that are not read any more.
    let db_dir = config.data_dir.join("data");
    let split = tokio::task::spawn_blocking(move || {
        Store::open_data_dir(&db_dir).and_then(|store| store.split_joined_trips())
    });
    if let Ok(Err(err)) = split.await {
        eprintln!("[nio-mated] 合并过的行程没有拆开: {err}");
    }
    // The cars of each account and when to read them again.
    let mut rounds: BTreeMap<String, (Vec<String>, i64)> = BTreeMap::new();
    loop {
        pause.rest().await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let Some(logins) = Logins::idle(&state) else {
            continue;
        };
        let env_file = env_file_path(&config);
        for login in logins.all {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let key = login.account_key();
            let mut cars: Vec<_> = login.cars.iter().map(|car| car.id.clone()).collect();
            let now = now_ms();
            if let Some((_, at)) = rounds.get(&key).filter(|(known, _)| *known == cars) {
                if now < *at {
                    pause.look_at(*at);
                    continue;
                }
            }
            let known = cars.clone();
            let env = crate::change::job_env(&env_file);
            cars.retain(|car| !nio_fetch::poll::car_paused(&env, car));
            let lookups = crate::workspace::place_lookups_on(&env_file);
            let terrain = lookups.then(|| config.data_dir.join("terrain"));
            let (data_dir, cancel) = (config.data_dir.join("data"), cancel.clone());
            let slow = slow.clone();
            let (profile, read) = (login.profile.clone(), cars.clone());
            let car_chosen = !no_car_chosen(&config, login.vehicle_id.as_deref());
            let round = tokio::task::spawn_blocking(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .ok()?;
                rt.block_on(async {
                    let transport = nio_fetch::ReqwestTransport::new().ok()?;
                    let store = Store::open_data_dir(&data_dir).ok()?;
                    let profile = login.profile.clone();
                    let round = crate::nio_trips::read_trips(
                        &transport, &store, login, &cars, terrain, &slow, &cancel, now,
                    );
                    let next = round.await;
                    if lookups {
                        let cars = crate::weather::cars_to_ask_for(&store, &profile, &cars, next);
                        crate::weather::read_weather(
                            &transport, &store, &profile, &cars, &cancel, now,
                        )
                        .await;
                    }
                    Some(next)
                })
            });
            let round = round.await.ok().flatten();
            let db_dir = config.data_dir.join("data");
            if let Ok(store) = Store::open_data_dir(&db_dir) {
                let asked = orders_asked.get(&key).copied();
                let mut may_ask = car_chosen;
                for car in &read {
                    let lookup = |key: &str| env.get(key).cloned();
                    let Ok(keeper) = store.keeper(&profile, car) else {
                        continue;
                    };
                    let options = alerts_about(&state, &db_dir, lookup, &keeper, car);
                    let (_, dir) = account_dirs(&db_dir, &keeper, Some(car));
                    let (_, orders_dir) = account_dirs(&db_dir, &profile, Some(car));
                    let account = (profile.as_str(), orders_dir.as_path());
                    let missing =
                        || swap_order_missing(&store, (&keeper, car), account, asked, now_ms());
                    if may_ask && missing() {
                        may_ask = false;
                        orders_asked.insert(key.clone(), now_ms());
                        triggers().want_change(0, Some(key.clone()));
                    }
                    crate::assisted_driving::remind(&store, &keeper, car, &dir, &options, now);
                    crate::care_alerts::remind(&store, &keeper, car, &dir, &options, now);
                    crate::expiring_swaps::remind(&store, &keeper, car, &dir, &options, now);
                }
            }
            let next_at = now_ms()
                + match round {
                    Some(crate::nio_trips::Next::Now) => 0,
                    Some(crate::nio_trips::Next::Soon | crate::nio_trips::Next::Slowly) => {
                        A_MINUTE_MS
                    }
                    _ => crate::vehicle_extra::EXTRA_INTERVAL_MS,
                };
            pause.look_at(next_at);
            rounds.insert(key, (known, next_at));
        }
    }
}

pub async fn run_scheduler(config: DaemonConfig, state: Arc<AppState>, cancel: Arc<AtomicBool>) {
    crate::workspace::triggers()
        .scheduler_active
        .store(true, Ordering::SeqCst);
    let _active_guard = SchedulerActiveGuard;
    let _change_scheduler = tokio::spawn(run_change_scheduler(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));
    let _checkin_scheduler = tokio::spawn(run_checkin_scheduler(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));
    let _welfare_scheduler = tokio::spawn(run_welfare_scheduler(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));
    let _login_check_scheduler = tokio::spawn(crate::actions::run_login_check_scheduler(
        state.clone(),
        config.clone(),
        cancel.clone(),
    ));
    let _stock_watch_scheduler = tokio::spawn(run_stock_watch_scheduler(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));
    let _other_cars_scheduler = tokio::spawn(run_other_cars_scheduler(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));
    let _monthly_report = tokio::spawn(crate::monthly_report::run(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));
    let _trips = tokio::spawn(run_trip_scheduler(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));
    let extra_running = Arc::new(AtomicBool::new(false));
    let mut extra_identity: Option<String> = None;
    let mut last_extra_at: Option<i64> = None;
    let mut pace = CarPace::default();
    let mut last_pruned_at: Option<i64> = None;
    let mut pause = triggers().pause();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        pause.rest().await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let triggered = crate::workspace::triggers()
            .vehicle
            .swap(false, Ordering::SeqCst);
        let vehicle_seq = crate::workspace::triggers()
            .vehicle_request_seq
            .load(Ordering::SeqCst);
        let (has_account, idle) = {
            let core = state.core.lock().unwrap();
            (
                core.session.has_active_account(),
                core.session.phase == Phase::Idle,
            )
        };
        if has_account && !idle {
            // A renewal or refresh is running: keep the schedule and any pending request.
            if triggered {
                triggers().vehicle.store(true, Ordering::SeqCst);
            }
            continue;
        }
        if !has_account {
            if triggered {
                let flags = crate::workspace::triggers();
                if let Ok(mut error) = flags.vehicle_error.lock() {
                    *error = Some("请先登录蔚来账号".to_string());
                }
                flags
                    .vehicle_done_seq
                    .fetch_max(vehicle_seq, Ordering::SeqCst);
            }
            extra_identity = None;
            last_extra_at = None;
            pace = CarPace::default();
            set_schedule(&triggers().vehicle_schedule, SlotSchedule::default());
            continue;
        }
        let now = now_ms();
        let Some(logins) = Logins::of(&state) else {
            continue;
        };
        let (profile, vehicle_id) = (
            logins.keeper(&logins.shown).to_string(),
            logins.shown.vehicle_id.clone(),
        );
        let identity = Some(format!(
            "{profile}\u{0}{}",
            vehicle_id.as_deref().unwrap_or("")
        ));
        if extra_identity != identity {
            extra_identity = identity;
            last_extra_at = None;
            pace = CarPace::default();
        }
        // Someone looks at another car than the one shown first and asks for a new reading.
        let mut triggered = triggered;
        let wanted = std::mem::take(&mut *triggers().vehicle_wanted.lock().unwrap());
        if triggered && !wanted.is_empty() {
            triggered = false;
            let mut failed = None;
            for id in wanted {
                if Some(&id) == vehicle_id.as_ref() {
                    triggered = true;
                    continue;
                }
                let Some(login) = login_to_poll(&state, Some(&id)) else {
                    continue;
                };
                let data_dir = crate::vehicle_extra::resolve_extra_data_dir(
                    &config.data_dir.join("data"),
                    &keeper_of(&state, &login),
                    Some(&id),
                );
                let car = CarPoll {
                    vehicle_id: Some(id),
                    log_success: true,
                    try_status: true,
                };
                triggers().vehicle_running.store(true, Ordering::SeqCst);
                let mut once = CarPace::default();
                let outcome = once.poll(&config, &state, car, data_dir, now).await;
                triggers().vehicle_running.store(false, Ordering::SeqCst);
                failed = outcome.err().or(failed);
            }
            if !triggered {
                let flags = crate::workspace::triggers();
                if let Ok(mut error) = flags.vehicle_error.lock() {
                    *error = failed;
                }
                let done = &flags.vehicle_done_seq;
                done.fetch_max(vehicle_seq, Ordering::SeqCst);
            }
        }
        // Re-read config.env each time so changes apply without a restart.
        let env_file = env_file_path(&config);
        let env = crate::change::job_env(&env_file);
        let paused = vehicle_id
            .as_deref()
            .is_some_and(|id| nio_fetch::poll::car_paused(&env, id));
        let extra_due =
            last_extra_at.is_none_or(|at| now - at >= crate::vehicle_extra::EXTRA_INTERVAL_MS);
        if extra_due && !extra_running.swap(true, Ordering::SeqCst) {
            last_extra_at = Some(now);
            let config_extra = config.clone();
            let state_extra = state.clone();
            let cancel_extra = cancel.clone();
            let running = extra_running.clone();
            let naming = (logins.all.clone(), env_file.clone());
            let at_work = logins.job.clone();
            tokio::spawn(async move {
                let _at_work = at_work;
                let _ = tokio::task::spawn_blocking(move || {
                    let Some(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .ok()
                    else {
                        return;
                    };
                    rt.block_on(async move {
                        let Ok(transport) = nio_fetch::ReqwestTransport::new() else {
                            return;
                        };
                        if !paused {
                            let _ = refresh_extras(
                                &config_extra,
                                &state_extra,
                                &transport,
                                &mut NoRenewer,
                                &cancel_extra,
                            )
                            .await;
                        }
                        let (logins, env_file) = naming;
                        let store = Store::open_data_dir(&config_extra.data_dir.join("data"));
                        let Ok(store) = store else {
                            return;
                        };
                        let cancel = &cancel_extra;
                        crate::fuel_prices::read_fuel_prices(&transport, &store, cancel, now).await;
                        let lookups = crate::workspace::place_lookups_on(&env_file);
                        for login in logins {
                            let profile = login.profile.clone();
                            let cars = login.cars.iter().map(|car| car.id.clone());
                            let cars: Vec<_> = cars.collect();
                            crate::releases::name_releases(
                                &transport, &store, &profile, &cars, cancel, now,
                            )
                            .await;
                            crate::announcements::find_announcements(
                                &transport, &store, login, &cars, cancel, now,
                            )
                            .await;
                            if !lookups {
                                continue;
                            }
                            crate::workspace::name_next_place(
                                &store, &env_file, &profile, &cars, now,
                            )
                            .await;
                            crate::stations::locate_stations(
                                &transport, &store, &profile, &cars, cancel, now,
                            )
                            .await;
                        }
                    });
                })
                .await;
                running.store(false, Ordering::SeqCst);
            });
        }
        if no_car_chosen(&config, vehicle_id.as_deref()) {
            set_schedule(&triggers().vehicle_schedule, SlotSchedule::default());
            if triggered {
                let flags = crate::workspace::triggers();
                if let Ok(mut error) = flags.vehicle_error.lock() {
                    *error = Some("请先选择车辆".to_string());
                }
                flags
                    .vehicle_done_seq
                    .fetch_max(vehicle_seq, Ordering::SeqCst);
            }
            continue;
        }
        let data_dir = crate::vehicle_extra::resolve_extra_data_dir(
            &config.data_dir.join("data"),
            &profile,
            vehicle_id.as_deref(),
        );
        // Asking for a refresh still reads a paused car once.
        if paused && !triggered {
            let detail = Some("已暂停记录".to_string());
            set_schedule(
                &triggers().vehicle_schedule,
                SlotSchedule {
                    detail,
                    ..Default::default()
                },
            );
            continue;
        }
        let plan = pace.plan(env, &data_dir, now);
        let info = plan.info;
        let schedule_at = |next_at: i64| SlotSchedule {
            next_at: Some(next_at),
            interval_sec: Some(info.interval_sec as i64),
            detail: Some(format!(
                "策略 {} · 间隔 {}s",
                crate::workspace::poll_label(info.reason),
                info.interval_sec
            )),
        };
        if !triggered && now < plan.next_at {
            set_schedule(&triggers().vehicle_schedule, schedule_at(plan.next_at));
            pause.look_at(plan.next_at);
            continue;
        }
        let next_at = now + info.interval_sec as i64 * 1000;
        set_schedule(&triggers().vehicle_schedule, schedule_at(next_at));
        triggers().vehicle_running.store(true, Ordering::SeqCst);
        if last_pruned_at.is_none_or(|at| now - at >= nio_core::DAY_MS) {
            last_pruned_at = Some(now);
            let db_dir = config.data_dir.join("data");
            // Raw snapshots move to a compressed archive with age; positions and trips stay.
            let pruned = tokio::task::spawn_blocking(move || {
                Store::open_data_dir(&db_dir).and_then(|store| store.prune_vehicle_snapshots(now))
            })
            .await;
            if let Ok(Err(err)) = pruned {
                eprintln!("[nio-mated] 原始车况归档失败，没有删除: {err}");
            }
        }
        let car = CarPoll {
            vehicle_id: None,
            log_success: triggered || plan.log_success,
            try_status: triggered || plan.try_status,
        };
        let outcome = pace.poll(&config, &state, car, data_dir, now).await;
        triggers().vehicle_running.store(false, Ordering::SeqCst);
        if triggered {
            let flags = crate::workspace::triggers();
            if let Ok(mut error) = flags.vehicle_error.lock() {
                *error = outcome.err();
            }
            flags
                .vehicle_done_seq
                .fetch_max(vehicle_seq, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{PendingCheckin, PendingWelfare};
    use std::path::{Path, PathBuf};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn test_root(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("nio-fetch-{tag}-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(root.join("data/data")).unwrap();
        std::fs::create_dir_all(root.join("keys")).unwrap();
        std::fs::create_dir_all(root.join("web")).unwrap();
        root
    }

    #[test]
    fn a_car_that_lost_its_signal_is_not_polled_as_driving() {
        let root = test_root("stale-driving");
        let now = 1_800_000_000_000_i64;
        let write = |state: f64, age_min: i64| {
            let sample = (now - age_min * 60_000) / 1000;
            let payload = serde_json::json!({"data": {"status": {
                "soc_status": {"sample_time": sample},
                "exterior_status": {"vehicle_state": state},
            }}});
            std::fs::write(root.join("vehicle.json"), payload.to_string()).unwrap();
        };
        write(1.0, 2);
        assert_eq!(read_vehicle_state(&root, now), Some(1));
        write(1.0, 45);
        assert_eq!(read_vehicle_state(&root, now), None);
        write(2.0, 600);
        assert_eq!(read_vehicle_state(&root, now), Some(2));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_car_that_drove_on_may_come_from_a_swap() {
        use nio_core::VehicleLogPosition;
        use nio_store::{swap_readings::Charge, trip_energy::ListedTrip, trip_energy::TripReading};
        const MINUTE_MS: i64 = 60_000;
        // What the battery held on arrival and four minutes later: a gain no charger is fast
        // enough for, one that looks like a charge, and a battery that was nearly full.
        for (from, to, charges) in [(43.0, 93.0, 0), (75.0, 93.0, 1), (92.0, 93.0, 0)] {
            let root = test_root("swap-order");
            let store = Store::open_data_dir(&root).unwrap();
            let start = 1_772_323_200_000_i64;
            let trips = [(0, 60, 95.0, from), (64, 120, to, 70.0)];
            let listed = trips.map(|(begun, done, ..)| ListedTrip {
                id: begun.to_string(),
                start_at: start + begun * MINUTE_MS,
                end_at: start + done * MINUTE_MS,
                distance_km: 30.0,
            });
            let missing = |asked: Option<i64>, minute: i64| {
                let at = |minute: i64| start + minute * MINUTE_MS;
                let account = ("p", root.as_path());
                swap_order_missing(&store, ("p", "a"), account, asked.map(at), at(minute))
            };
            let read = |minute: i64| {
                let order = serde_json::json!({"orderNo": "1", "orderType": "other"});
                let at = start + minute * MINUTE_MS;
                store.record_orders_to_db("p", &[order], at).unwrap();
            };
            store
                .save_trip_list("p", "a", "2026-03", &listed, start)
                .unwrap();
            for (begun, _, from, to) in trips {
                let charge = |soc: f64| Some(Charge { soc, kwh: soc });
                let reading = TripReading {
                    start: charge(from),
                    end: charge(to),
                    ..Default::default()
                };
                let id = begun.to_string();
                store
                    .save_trip_reading("p", "a", &id, Some(&reading), start)
                    .unwrap();
            }
            assert_eq!(store.earlier_charges("p", "a").unwrap().len(), charges);
            assert!(!missing(None, 130), "the first reading is due anyway");
            read(30);
            assert!(missing(None, 130), "{from} -> {to}");
            assert!(
                !missing(Some(125), 130),
                "refused or offline: not again yet"
            );
            assert!(missing(Some(125), 190));
            assert!(!missing(None, 64 + 24 * 60), "the daily reading is due");
            read(126);
            assert!(!missing(Some(125), 130), "read since");
            // Off again: the car says so before NIO lists the trip.
            let position = serde_json::json!({
                "profile": "p", "vehicleId": "a", "ts": start + 140 * MINUTE_MS, "vehicleState": 1.0,
            });
            let position: VehicleLogPosition = serde_json::from_value(position).unwrap();
            store.record_vehicle_log(&position).unwrap();
            assert!(missing(Some(125), 141));
            drop(store);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    fn test_config(root: &Path, profile: &str, vehicle_id: &str) -> DaemonConfig {
        DaemonConfig {
            port: 0,
            data_dir: root.join("data"),
            keys_dir: root.join("keys"),
            web_dir: root.join("web"),
            web_password: String::new(),
            profile: profile.into(),
            vehicle_id: vehicle_id.into(),
            brand: Default::default(),
            login_gateway: crate::login::GATEWAY.to_string(),
        }
    }

    fn reset_welfare_triggers() {
        let flags = triggers();
        flags.welfare.store(false, Ordering::SeqCst);
        flags.welfare_running.store(false, Ordering::SeqCst);
        flags.welfare_request_seq.store(0, Ordering::SeqCst);
        flags.welfare_done_seq.store(0, Ordering::SeqCst);
        flags.welfare_pending.lock().unwrap().clear();
        flags.welfare_error.lock().unwrap().take();
        flags.welfare_next_at.store(0, Ordering::SeqCst);
        flags.welfare_schedule_detail.lock().unwrap().take();
    }

    fn reset_stock_watch_triggers() {
        let flags = triggers();
        flags.stock_watch.store(false, Ordering::SeqCst);
        flags.stock_watch_running.store(false, Ordering::SeqCst);
        flags.stock_watch_request_seq.store(0, Ordering::SeqCst);
        flags.stock_watch_done_seq.store(0, Ordering::SeqCst);
        flags.stock_watch_pending.lock().unwrap().clear();
        flags.stock_watch_error.lock().unwrap().take();
        flags.stock_watch_next_at.store(0, Ordering::SeqCst);
        flags.stock_watch_interval_sec.store(0, Ordering::SeqCst);
        flags.stock_watch_schedule_detail.lock().unwrap().take();
    }

    fn reset_checkin_triggers() {
        let flags = triggers();
        flags.checkin.store(false, Ordering::SeqCst);
        flags.checkin_running.store(false, Ordering::SeqCst);
        flags.checkin_request_seq.store(0, Ordering::SeqCst);
        flags.checkin_done_seq.store(0, Ordering::SeqCst);
        flags.checkin_pending.lock().unwrap().clear();
        flags.checkin_error.lock().unwrap().take();
    }

    fn ok_body(checked_in: bool, days: i64) -> String {
        serde_json::json!({
            "result_code": "success",
            "data": {"checked_in": checked_in, "continuous_days": days}
        })
        .to_string()
    }

    async fn read_http_request(socket: &mut tokio::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let n = socket.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                let length = head
                    .lines()
                    .find_map(|line| {
                        let lower = line.to_ascii_lowercase();
                        lower
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                if buf.len() >= pos + 4 + length {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&buf).to_string()
    }

    async fn write_response(socket: &mut tokio::net::TcpStream, status: u16, body: &str) {
        let response = format!(
            "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.shutdown().await;
    }

    async fn wait_until(mut ready: impl FnMut() -> bool) {
        for _ in 0..300 {
            if ready() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condition not met in time");
    }

    fn write_env_file(root: &Path, profile: &str, content: &str) {
        let dir = root.join("data/profiles").join(profile);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.env"), content).unwrap();
    }

    #[test]
    fn checkin_account_dirs_resolve_canonical_default_and_legacy_account() {
        let root = test_root("dirs");
        let db_dir = root.join("data/data");
        std::fs::create_dir_all(root.join("data/profiles/p/default")).unwrap();
        let (account, data) = account_dirs(&db_dir, "p", None);
        assert_eq!(account, root.join("data/profiles/p"));
        assert_eq!(data, root.join("data/profiles/p/default"));
        std::fs::create_dir_all(root.join("data/profiles/q/account")).unwrap();
        let (account, data) = account_dirs(&db_dir, "q", None);
        assert_eq!(account, root.join("data/profiles/q"));
        assert_eq!(data, root.join("data/profiles/q/account"));
        let (account, data) = account_dirs(&db_dir, "p", Some("vehicle-9"));
        assert_eq!(account, root.join("data/profiles/p"));
        assert_eq!(data, root.join("data/profiles/p/vehicle-9"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn checkin_trigger_during_inflight_run_waits_for_its_own_run() {
        let _guard = LOCK.lock().await;
        let root = test_root("tick-inflight");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let first_seen = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let server_requests = requests.clone();
        let server_seen = first_seen.clone();
        let server_release = release.clone();
        let server = tokio::spawn(async move {
            let mut waited = false;
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let request = read_http_request(&mut socket).await;
                server_requests.lock().unwrap().push(request.clone());
                let line = request.lines().next().unwrap_or("").to_string();
                if line.starts_with("GET /checkin") {
                    if !waited {
                        waited = true;
                        server_seen.notify_one();
                        server_release.notified().await;
                        write_response(&mut socket, 200, &ok_body(false, 3)).await;
                    } else {
                        // The queued submit run sees an already-confirmed day, so it must not
                        // POST (and the test never reaches the real gateway).
                        write_response(&mut socket, 200, &ok_body(true, 5)).await;
                    }
                } else {
                    write_response(&mut socket, 404, "{}").await;
                }
            }
        });
        write_env_file(
            &root,
            "default",
            &format!(
                "NIO_CHECKIN_ACCESS_TOKEN=tok_test_1234567890\nNIO_CHECKIN_API_URL=http://{addr}/checkin?event=checkin\nNIO_RADIO_CHECKIN_AUTO=0\nNIO_NOTIFY_WEBHOOK=\n"
            ),
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_checkin_triggers();
        let flags = triggers();
        flags.scheduler_active.store(true, Ordering::SeqCst);

        let seq1 = flags.checkin_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        flags
            .checkin_pending
            .lock()
            .unwrap()
            .push_back(PendingCheckin {
                seq: seq1,
                submit: false,
                account: None,
            });
        flags.checkin.store(true, Ordering::SeqCst);
        let mut last_runs = LastRuns::new();
        checkin_scheduler_tick(&config, &state, &mut last_runs).await;
        tokio::time::timeout(Duration::from_secs(5), first_seen.notified())
            .await
            .unwrap();

        // A submit trigger arrives while the first run is still in flight.
        let seq2 = flags.checkin_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        flags
            .checkin_pending
            .lock()
            .unwrap()
            .push_back(PendingCheckin {
                seq: seq2,
                submit: true,
                account: None,
            });
        flags.checkin.store(true, Ordering::SeqCst);
        checkin_scheduler_tick(&config, &state, &mut last_runs).await;
        assert!(flags.checkin_running.load(Ordering::SeqCst));
        assert_eq!(flags.checkin_done_seq.load(Ordering::SeqCst), 0);
        assert_eq!(
            flags.checkin_pending.lock().unwrap().front().map(|p| p.seq),
            Some(seq2)
        );

        // Completing the first run acknowledges only seq1, never the queued submit trigger.
        release.notify_one();
        wait_until(|| flags.checkin_done_seq.load(Ordering::SeqCst) >= seq1).await;
        assert_eq!(flags.checkin_done_seq.load(Ordering::SeqCst), seq1);
        assert!(!flags.checkin_running.load(Ordering::SeqCst));
        assert_eq!(
            flags.checkin_pending.lock().unwrap().front().map(|p| p.seq),
            Some(seq2)
        );

        // The queued trigger kept its submit flag while waiting.
        assert!(
            flags
                .checkin_pending
                .lock()
                .unwrap()
                .front()
                .unwrap()
                .submit
        );

        // The next tick runs the queued trigger; its GET confirms the day.
        checkin_scheduler_tick(&config, &state, &mut last_runs).await;
        wait_until(|| flags.checkin_done_seq.load(Ordering::SeqCst) >= seq2).await;
        assert_eq!(flags.checkin_done_seq.load(Ordering::SeqCst), seq2);
        assert!(flags.checkin_pending.lock().unwrap().is_empty());
        assert!(
            flags.checkin_error.lock().unwrap().is_none(),
            "error: {:?}",
            flags.checkin_error.lock().unwrap()
        );
        let captured = requests.lock().unwrap().clone();
        assert_eq!(captured.len(), 2);
        assert!(captured[0].starts_with("GET /checkin"));
        assert!(captured[1].starts_with("GET /checkin"));
        let checkin: Value = serde_json::from_str(
            &std::fs::read_to_string(root.join("data/data/checkin.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(checkin["checked_in"], true);
        assert_eq!(checkin["continuous_days"], 5);

        server.abort();
        flags.scheduler_active.store(false, Ordering::SeqCst);
        reset_checkin_triggers();
        drop(state);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn checkin_trigger_without_login_reports_node_message_and_acknowledges() {
        let _guard = LOCK.lock().await;
        let root = test_root("tick-nologin");
        write_env_file(
            &root,
            "default",
            "NIO_CHECKIN_ACCESS_TOKEN=\nNIO_VEHICLE_ACCESS_TOKEN=\nNIO_ACCESS_TOKEN=\n",
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_checkin_triggers();
        let flags = triggers();
        let seq = flags.checkin_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        flags
            .checkin_pending
            .lock()
            .unwrap()
            .push_back(PendingCheckin {
                seq,
                submit: false,
                account: None,
            });
        flags.checkin.store(true, Ordering::SeqCst);
        let mut last_runs = LastRuns::new();
        checkin_scheduler_tick(&config, &state, &mut last_runs).await;
        assert_eq!(flags.checkin_done_seq.load(Ordering::SeqCst), seq);
        assert_eq!(
            flags.checkin_error.lock().unwrap().as_deref(),
            Some("请先登录蔚来账号或配置签到 Token")
        );
        assert!(!flags.checkin_running.load(Ordering::SeqCst));
        assert!(flags.checkin_pending.lock().unwrap().is_empty());
        reset_checkin_triggers();
        drop(state);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn trigger_checkin_with_scheduler_active_completes_through_tick() {
        let _guard = LOCK.lock().await;
        let root = test_root("tick-trigger");
        write_env_file(
            &root,
            "default",
            "NIO_CHECKIN_ACCESS_TOKEN=\nNIO_VEHICLE_ACCESS_TOKEN=\nNIO_ACCESS_TOKEN=\n",
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_checkin_triggers();
        let flags = triggers();
        flags.scheduler_active.store(true, Ordering::SeqCst);
        let data = root.join("data/data");
        let job = crate::checkin::CheckinJob::new(
            data.clone(),
            data.clone(),
            data,
            BTreeMap::new(),
            None,
            now_ms(),
        );
        let trigger = tokio::spawn(crate::checkin::trigger_checkin(job));
        wait_until(|| !flags.checkin_pending.lock().unwrap().is_empty()).await;
        let mut last_runs = LastRuns::new();
        checkin_scheduler_tick(&config, &state, &mut last_runs).await;
        let result = tokio::time::timeout(Duration::from_secs(5), trigger)
            .await
            .unwrap()
            .unwrap();
        let err = result.unwrap_err();
        assert_eq!(err.message, "请先登录蔚来账号或配置签到 Token");
        assert_eq!(flags.checkin_done_seq.load(Ordering::SeqCst), 1);
        flags.scheduler_active.store(false, Ordering::SeqCst);
        reset_checkin_triggers();
        drop(state);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn welfare_trigger_during_inflight_run_waits_for_its_own_run() {
        let _guard = LOCK.lock().await;
        let root = test_root("welfare-inflight");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let first_seen = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let server_requests = requests.clone();
        let server_seen = first_seen.clone();
        let server_release = release.clone();
        let server = tokio::spawn(async move {
            for idx in 0..14 {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let request = read_http_request(&mut socket).await;
                server_requests.lock().unwrap().push(request);
                if idx == 0 {
                    server_seen.notify_one();
                    server_release.notified().await;
                }
                write_response(&mut socket, 200, r#"{"result_code":"success","data":{}}"#).await;
            }
        });
        write_env_file(
            &root,
            "default",
            &format!(
                "NIO_CHECKIN_ACCESS_TOKEN=tok_test_1234567890\nNIO_WELFARE_GATEWAY_ORIGIN=http://{addr}\nNIO_NOTIFY_WEBHOOK=\n"
            ),
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_welfare_triggers();
        let flags = triggers();
        flags.scheduler_active.store(true, Ordering::SeqCst);

        let seq1 = flags.welfare_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        flags
            .welfare_pending
            .lock()
            .unwrap()
            .push_back(PendingWelfare {
                seq: seq1,
                account: None,
            });
        flags.welfare.store(true, Ordering::SeqCst);
        let mut last_runs = LastRuns::new();
        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        tokio::time::timeout(Duration::from_secs(5), first_seen.notified())
            .await
            .unwrap();

        // A second refresh arrives while the first run is still in flight.
        let seq2 = flags.welfare_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        flags
            .welfare_pending
            .lock()
            .unwrap()
            .push_back(PendingWelfare {
                seq: seq2,
                account: None,
            });
        flags.welfare.store(true, Ordering::SeqCst);
        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        assert!(flags.welfare_running.load(Ordering::SeqCst));
        assert_eq!(flags.welfare_done_seq.load(Ordering::SeqCst), 0);
        assert_eq!(
            flags.welfare_pending.lock().unwrap().front().map(|p| p.seq),
            Some(seq2)
        );

        // Completing the first run acknowledges only seq1, never the queued trigger.
        release.notify_one();
        wait_until(|| flags.welfare_done_seq.load(Ordering::SeqCst) >= seq1).await;
        assert_eq!(flags.welfare_done_seq.load(Ordering::SeqCst), seq1);
        assert!(!flags.welfare_running.load(Ordering::SeqCst));
        assert_eq!(
            flags.welfare_pending.lock().unwrap().front().map(|p| p.seq),
            Some(seq2)
        );

        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        wait_until(|| flags.welfare_done_seq.load(Ordering::SeqCst) >= seq2).await;
        assert_eq!(flags.welfare_done_seq.load(Ordering::SeqCst), seq2);
        assert!(flags.welfare_pending.lock().unwrap().is_empty());
        assert!(
            flags.welfare_error.lock().unwrap().is_none(),
            "error: {:?}",
            flags.welfare_error.lock().unwrap()
        );
        wait_until(|| requests.lock().unwrap().len() >= 14).await;
        server.await.unwrap();
        let captured = requests.lock().unwrap().clone();
        assert_eq!(captured.len(), 14);
        assert!(captured[0].starts_with("GET /moat/10086/n/c/user/checkin/info "));
        assert!(captured[0]
            .to_lowercase()
            .contains("authorization: bearer tok_test_1234567890"));
        let welfare: Value = serde_json::from_str(
            &std::fs::read_to_string(root.join("data/data/welfare.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(welfare["snapshot"]["ok"], true);
        reset_welfare_triggers();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Each brand has a check of its own, also before the car of the account is delivered.
    #[tokio::test]
    async fn the_benefits_of_onvo_and_firefly_are_checked_next_to_those_of_nio() {
        let _guard = LOCK.lock().await;
        let root = test_root("welfare-brands");
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        let vectors = include_str!("../../../fixtures/session/vectors.json");
        let vectors: Value = serde_json::from_str(vectors).unwrap();
        for brand in ["firefly", "onvo", "nio"] {
            let mut saved = vectors["shapes"]["savedAccount"].clone();
            saved["login"]["brand"] = brand.into();
            saved["login"]["cars"] = serde_json::json!([]);
            saved["login"]["vehicleId"] = Value::Null;
            saved["login"]["expiresAt"] = Value::Null;
            let account = serde_json::from_value(saved).unwrap();
            let mut core = state.core.lock().unwrap();
            core.session.persist(Some(account)).unwrap();
        }
        let ids = |found: Vec<JobAccount>| found.into_iter().map(|a| a.id).collect::<Vec<_>>();
        let nio = ids(job_accounts(&config, &state));
        assert_eq!(nio.len(), 1);
        let own = ["onvo", "firefly"].map(|brand| format!("{brand}:{}", nio[0]));
        assert_eq!(ids(other_accounts(&config, &state)), own);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn welfare_trigger_without_login_reports_node_message_and_acknowledges() {
        let _guard = LOCK.lock().await;
        let root = test_root("welfare-no-login");
        write_env_file(&root, "default", "NIO_NOTIFY_WEBHOOK=\n");
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_welfare_triggers();
        let flags = triggers();
        let seq = flags.welfare_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        flags
            .welfare_pending
            .lock()
            .unwrap()
            .push_back(PendingWelfare { seq, account: None });
        flags.welfare.store(true, Ordering::SeqCst);
        let mut last_runs = LastRuns::new();
        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        assert_eq!(flags.welfare_done_seq.load(Ordering::SeqCst), seq);
        assert_eq!(
            flags.welfare_error.lock().unwrap().as_deref(),
            Some("请先登录蔚来账号或配置签到 Token")
        );
        assert!(!flags.welfare_running.load(Ordering::SeqCst));
        assert!(flags.welfare_pending.lock().unwrap().is_empty());
        reset_welfare_triggers();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn trigger_welfare_with_scheduler_active_completes_through_tick() {
        let _guard = LOCK.lock().await;
        let root = test_root("welfare-trigger");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..7 {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let _ = read_http_request(&mut socket).await;
                write_response(&mut socket, 200, r#"{"result_code":"success","data":{}}"#).await;
            }
        });
        write_env_file(
            &root,
            "default",
            &format!("NIO_CHECKIN_ACCESS_TOKEN=tok_test_1234567890\nNIO_WELFARE_GATEWAY_ORIGIN=http://{addr}\n"),
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_welfare_triggers();
        let flags = triggers();
        flags.scheduler_active.store(true, Ordering::SeqCst);
        let now = now_ms();
        let db_dir = config.data_dir.join("data");
        let job = crate::welfare::WelfareJob::new(
            db_dir.clone(),
            db_dir.clone(),
            db_dir,
            BTreeMap::new(),
            None,
            now,
        );
        let trigger = tokio::spawn(crate::welfare::trigger_welfare(job));
        wait_until(|| !flags.welfare_pending.lock().unwrap().is_empty()).await;
        let mut last_runs = LastRuns::new();
        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        let snapshot = tokio::time::timeout(Duration::from_secs(5), trigger)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        server.await.unwrap();
        assert!(snapshot.ok);
        assert_eq!(flags.welfare_done_seq.load(Ordering::SeqCst), 1);
        assert_eq!(flags.welfare_error.lock().unwrap().as_deref(), None);
        reset_welfare_triggers();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn welfare_scheduler_respects_interval_identity_and_no_login() {
        let _guard = LOCK.lock().await;
        let root = test_root("welfare-interval");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let server_requests = requests.clone();
        let server = tokio::spawn(async move {
            for _ in 0..14 {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let request = read_http_request(&mut socket).await;
                server_requests.lock().unwrap().push(request);
                write_response(&mut socket, 200, r#"{"result_code":"success","data":{}}"#).await;
            }
        });
        write_env_file(
            &root,
            "default",
            &format!(
                "NIO_CHECKIN_ACCESS_TOKEN=tok_test_1234567890\nNIO_WELFARE_GATEWAY_ORIGIN=http://{addr}\nNIO_NOTIFY_WEBHOOK=\n"
            ),
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_welfare_triggers();
        let flags = triggers();
        let now = now_ms();
        let mut last_runs = LastRuns::from([(ENV_ACCOUNT.to_string(), now)]);
        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        // Not due yet: no run starts, but the schedule snapshot is published.
        assert!(!flags.welfare_running.load(Ordering::SeqCst));
        assert!(flags.welfare_pending.lock().unwrap().is_empty());
        assert_eq!(
            flags.welfare_next_at.load(Ordering::SeqCst),
            now + crate::welfare::WELFARE_INTERVAL_MS
        );
        assert_eq!(
            flags.welfare_schedule_detail.lock().unwrap().as_deref(),
            Some("每 30 分钟检查签到与福利任务")
        );
        assert!(requests.lock().unwrap().is_empty());

        // Interval elapsed: the scheduled run starts.
        let earlier = now - crate::welfare::WELFARE_INTERVAL_MS - 1_000;
        last_runs.insert(ENV_ACCOUNT.to_string(), earlier);
        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        wait_until(|| requests.lock().unwrap().len() >= 7).await;
        wait_until(|| !flags.welfare_running.load(Ordering::SeqCst)).await;

        // Another account that just ran does not hold this one up.
        last_runs = LastRuns::from([("profile-other".to_string(), now_ms())]);
        welfare_scheduler_tick(&config, &state, &mut last_runs).await;
        wait_until(|| requests.lock().unwrap().len() >= 14).await;
        wait_until(|| !flags.welfare_running.load(Ordering::SeqCst)).await;
        server.await.unwrap();
        assert_eq!(requests.lock().unwrap().len(), 14);
        assert!(last_runs.contains_key(ENV_ACCOUNT));

        // Scheduled ticks without a login neither run nor record an error.
        let nologin_root = test_root("welfare-interval-nologin");
        write_env_file(
            &nologin_root,
            "default",
            "NIO_CHECKIN_ACCESS_TOKEN=\nNIO_VEHICLE_ACCESS_TOKEN=\nNIO_ACCESS_TOKEN=\n",
        );
        let nologin_config = test_config(&nologin_root, "default", "default");
        let nologin_state = crate::build_daemon_state(&nologin_config).unwrap();
        let mut last_runs = LastRuns::new();
        welfare_scheduler_tick(&nologin_config, &nologin_state, &mut last_runs).await;
        assert!(!flags.welfare_running.load(Ordering::SeqCst));
        assert!(flags.welfare_error.lock().unwrap().is_none());
        assert_eq!(
            flags.welfare_schedule_detail.lock().unwrap().as_deref(),
            Some("登录后自动检查签到与福利任务")
        );
        reset_welfare_triggers();
        drop(state);
        drop(nologin_state);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&nologin_root);
    }

    #[tokio::test]
    async fn welfare_scheduler_returns_when_cancelled() {
        let _guard = LOCK.lock().await;
        let root = test_root("welfare-cancel");
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        tokio::time::timeout(
            Duration::from_millis(200),
            run_welfare_scheduler(config, state, cancel),
        )
        .await
        .expect("welfare scheduler should stop immediately when cancelled");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn checkin_scheduler_returns_when_cancelled() {
        let _guard = LOCK.lock().await;
        let root = test_root("tick-cancel");
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        tokio::time::timeout(
            Duration::from_millis(200),
            run_checkin_scheduler(config, state, cancel),
        )
        .await
        .expect("scheduler should stop immediately when cancelled");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn stock_watch_scheduler_skips_managed_desktop_without_auth_and_publishes_schedule() {
        let _guard = LOCK.lock().await;
        let root = test_root("stock-docker");
        write_env_file(
            &root,
            "default",
            "NIO_STOCK_WATCH_COOKIE=\nNIO_STOCK_WATCH_TOKEN=\nNIO_STOCK_WATCH_POLL_SEC=90\n",
        );
        // Desktop supervisor sets NIO_APP_MODE=desktop and stores session.enc in the data root;
        // the Node sidecar used to treat that managed login as docker mode and skip without auth.
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        std::fs::write(root.join("data/session.enc"), b"fake").unwrap();
        reset_stock_watch_triggers();
        let flags = triggers();
        std::env::set_var("NIO_APP_MODE", "desktop");
        flags.scheduler_active.store(true, Ordering::SeqCst);
        stock_watch_scheduler_tick(&config, &state).await;
        assert!(!flags.stock_watch_running.load(Ordering::SeqCst));
        let next_at = flags.stock_watch_next_at.load(Ordering::SeqCst);
        assert!(next_at > now_ms());
        assert!(next_at <= now_ms() + 90_000);
        assert_eq!(flags.stock_watch_interval_sec.load(Ordering::SeqCst), 90);
        assert_eq!(
            flags.stock_watch_schedule_detail.lock().unwrap().as_deref(),
            Some("换电券 + 驾享券")
        );
        assert!(!crate::stock_watch::is_running());
        std::env::remove_var("NIO_APP_MODE");
        reset_stock_watch_triggers();
        flags.scheduler_active.store(false, Ordering::SeqCst);
        drop(state);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn stock_watch_scheduler_skips_before_login_without_auth() {
        let _guard = LOCK.lock().await;
        let root = test_root("stock-nologin");
        write_env_file(
            &root,
            "default",
            "NIO_STOCK_WATCH_COOKIE=\nNIO_STOCK_WATCH_TOKEN=\nNIO_STOCK_WATCH_POLL_SEC=120\n",
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_stock_watch_triggers();
        let flags = triggers();
        std::env::set_var("NIO_APP_MODE", "desktop");
        flags.scheduler_active.store(true, Ordering::SeqCst);
        stock_watch_scheduler_tick(&config, &state).await;
        // Node sidecar never created services (or its scheduler) before a login existed.
        assert!(!flags.stock_watch_running.load(Ordering::SeqCst));
        assert!(flags.stock_watch_next_at.load(Ordering::SeqCst) > now_ms());
        assert_eq!(flags.stock_watch_interval_sec.load(Ordering::SeqCst), 120);
        std::env::remove_var("NIO_APP_MODE");
        reset_stock_watch_triggers();
        flags.scheduler_active.store(false, Ordering::SeqCst);
        drop(state);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn stock_watch_scheduler_runs_when_due_and_reschedules() {
        let _guard = LOCK.lock().await;
        let root = test_root("stock-due");
        write_env_file(
            &root,
            "default",
            "NIO_STOCK_WATCH_COOKIE=test=1\nNIO_STOCK_WATCH_TOKEN=\nNIO_STOCK_WATCH_POLL_SEC=180\nNIO_STOCK_WATCH_API_URL=http://127.0.0.1:1/goodsDetail\n",
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_stock_watch_triggers();
        let flags = triggers();
        let started = now_ms();
        stock_watch_scheduler_tick(&config, &state).await;
        assert!(flags.stock_watch_running.load(Ordering::SeqCst));
        for _ in 0..500 {
            if !flags.stock_watch_running.load(Ordering::SeqCst)
                && flags.stock_watch_next_at.load(Ordering::SeqCst) > 0
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!flags.stock_watch_running.load(Ordering::SeqCst));
        assert_eq!(flags.stock_watch_interval_sec.load(Ordering::SeqCst), 180);
        let next_at = flags.stock_watch_next_at.load(Ordering::SeqCst);
        assert!(next_at >= started + 180_000);
        assert!(flags.stock_watch_error.lock().unwrap().is_none());
        let saved: Value = serde_json::from_str(
            &std::fs::read_to_string(root.join("data/data/stock-watch.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved["items"][0]["status"], "error");
        assert_eq!(saved["pollSec"], 180);
        assert_eq!(saved["cookieConfigured"], true);
        // A tick before the next run is not due and starts nothing.
        let done_before = flags.stock_watch_done_seq.load(Ordering::SeqCst);
        stock_watch_scheduler_tick(&config, &state).await;
        assert_eq!(
            flags.stock_watch_done_seq.load(Ordering::SeqCst),
            done_before
        );
        assert!(!flags.stock_watch_running.load(Ordering::SeqCst));
        reset_stock_watch_triggers();
        drop(state);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn stock_watch_trigger_with_scheduler_active_runs_through_tick() {
        let _guard = LOCK.lock().await;
        let root = test_root("stock-trigger");
        write_env_file(
            &root,
            "default",
            "NIO_STOCK_WATCH_COOKIE=test=1\nNIO_STOCK_WATCH_TOKEN=\nNIO_STOCK_WATCH_POLL_SEC=300\nNIO_STOCK_WATCH_API_URL=http://127.0.0.1:1/goodsDetail\n",
        );
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        reset_stock_watch_triggers();
        let flags = triggers();
        flags.scheduler_active.store(true, Ordering::SeqCst);
        let env_file = root.join("data/settings.env");
        let job = crate::stock_watch::StockWatchJob::new(
            root.join("data/data"),
            root.join("data/data").join(nio_api::NOTICES_FILE),
            env_file.clone(),
            crate::change::job_env(&env_file),
        );
        let trigger = tokio::spawn(crate::stock_watch::trigger_stock_watch(job, None));
        for _ in 0..200 {
            if !flags.stock_watch_pending.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(flags.stock_watch_pending.lock().unwrap().len(), 1);
        stock_watch_scheduler_tick(&config, &state).await;
        let result = tokio::time::timeout(Duration::from_secs(5), trigger)
            .await
            .expect("trigger should complete")
            .unwrap();
        let checked = result.expect("manual check should return state");
        assert_eq!(checked.items.len(), 2);
        assert_eq!(flags.stock_watch_done_seq.load(Ordering::SeqCst), 1);
        assert!(!flags.stock_watch_running.load(Ordering::SeqCst));
        assert!(flags.stock_watch_next_at.load(Ordering::SeqCst) > 0);
        assert!(flags.stock_watch_pending.lock().unwrap().is_empty());
        reset_stock_watch_triggers();
        flags.scheduler_active.store(false, Ordering::SeqCst);
        drop(state);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn stock_watch_scheduler_returns_when_cancelled() {
        let _guard = LOCK.lock().await;
        let root = test_root("stock-cancel");
        let config = test_config(&root, "default", "default");
        let state = crate::build_daemon_state(&config).unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        tokio::time::timeout(
            Duration::from_millis(200),
            run_stock_watch_scheduler(config, state, cancel),
        )
        .await
        .expect("stock-watch scheduler should stop immediately when cancelled");
        let _ = std::fs::remove_dir_all(&root);
    }
}
