use crate::sidecar::SidecarRunner;
use crate::workspace::{set_schedule, triggers, SlotSchedule};
use crate::{persist, DaemonConfig};
use nio_api::{AppState, Phase};
use nio_auth::{SavedLogin, SessionMachine, WebLogin};
use nio_fetch::client::{Renewer, SessionClient, Transport};
use nio_fetch::poll::vehicle_poll_info;
use nio_fetch::{vehicle_url, widget_url};
use nio_store::Store;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct SidecarRenewer {
    pub runner: Arc<SidecarRunner>,
    pub state: Option<Value>,
    pub cancel: Arc<AtomicBool>,
}

impl Renewer for SidecarRenewer {
    async fn renew(&mut self, prior: &SavedLogin) -> Option<WebLogin> {
        let _ = prior;
        // Desktop shell runs renewal in-process with a hidden WKWebView provider.
        if std::env::var("NIO_DESKTOP_RENEW").ok().as_deref() == Some("1") {
            return None;
        }
        let runner = self.runner.clone();
        let state = self.state.clone();
        let cancel = self.cancel.clone();
        cancel.store(false, Ordering::SeqCst);
        tokio::task::spawn_blocking(move || {
            runner
                .run_visit(state.as_ref(), true, cancel)
                .ok()
                .flatten()
        })
        .await
        .ok()
        .flatten()
        .map(|site| site.login)
    }
}

fn env_file_path(config: &DaemonConfig, profile: &str) -> std::path::PathBuf {
    std::env::var("NIO_ENV_FILE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            config
                .data_dir
                .join("profiles")
                .join(profile)
                .join("config.env")
        })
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
}

/// Runs one vehicle poll and records its outcome in the vehicle's fetch log.
pub async fn poll_vehicle<T: Transport, R: Renewer>(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    transport: &T,
    renewer: &mut R,
) -> Result<PollOutcome, String> {
    poll_vehicle_logged(config, state, transport, renewer, true).await
}

/// `log_success = false` keeps frequent drive-tracking samples from flooding the fetch log.
/// Failures are always logged.
async fn poll_vehicle_logged<T: Transport, R: Renewer>(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    transport: &T,
    renewer: &mut R,
    log_success: bool,
) -> Result<PollOutcome, String> {
    let log_dir = {
        let core = state.core.lock().unwrap();
        (matches!(core.session.phase, Phase::Idle | Phase::Verifying)
            && core.session.has_active_account())
        .then(|| core.session.account())
        .flatten()
        .map(|account| {
            crate::vehicle_extra::resolve_extra_data_dir(
                &config.data_dir.join("data"),
                &account.login.profile,
                account.login.vehicle_id.as_deref(),
            )
        })
    };
    if let Some(dir) = log_dir.as_deref().filter(|_| log_success) {
        crate::vehicle_log::started(dir);
    }
    let result = poll_vehicle_inner(config, state, transport, renewer).await;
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
) -> Result<(PollOutcome, Value, String), String> {
    let now = now_ms();
    let account = {
        let core = state.core.lock().unwrap();
        if !matches!(core.session.phase, Phase::Idle | Phase::Verifying) {
            return Err("正在更新车辆，请稍后重试".to_string());
        }
        core.session.account().cloned()
    };
    let Some(account) = account else {
        return Err("请先登录蔚来账号".to_string());
    };
    if matches!(account.result, nio_auth::AccountResult::Reauth) {
        return Err("请先登录蔚来账号".to_string());
    }
    let login = account.login.clone();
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
    let mut source = "status";
    let mut url = vehicle_url(&vehicle_id)
        .map_err(|e| e.to_string())?
        .to_string();
    let mut fetched = client.fetch(&url, "GET", &headers, None, renewer).await;
    if let Err(err) = &fetched {
        if !err.message.contains("请先登录") {
            source = "widget";
            url = widget_url(&vehicle_id)
                .map_err(|e| e.to_string())?
                .to_string();
            fetched = client.fetch(&url, "GET", &headers, None, renewer).await;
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
    if source == "status" && failed(&payload) {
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

    let db_dir = config.data_dir.join("data");
    let store = Store::open_data_dir(&db_dir).map_err(|e| e.to_string())?;
    let env_file = env_file_path(config, &login.profile);
    let file_env = crate::vehicle_alerts::read_env_file(&env_file);
    let lookup = |key: &str| {
        file_env
            .get(key)
            .cloned()
            .or_else(|| std::env::var(key).ok())
    };
    let extra_urls = crate::vehicle_extra::extra_urls(lookup, login.vehicle_id.as_deref());
    let extra_dir = crate::vehicle_extra::resolve_extra_data_dir(
        &db_dir,
        &login.profile,
        login.vehicle_id.as_deref(),
    );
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
        &login.profile,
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
    crate::vehicle_alerts::evaluate_and_dispatch(
        &alert_dir,
        &alert_payload,
        now,
        &crate::vehicle_alerts::AlertConfig::from_lookup(lookup),
        &crate::vehicle_alerts::DispatchOptions::from_lookup(lookup),
    );

    {
        let mut core = state.core.lock().unwrap();
        core.session.verification = Some(serde_json::json!({
            "status": "ok",
            "at": now,
            "source": source,
            "stale": false,
            "cars": login.cars.len(),
            "reading": persisted.reading,
        }));
    }
    let renewed = machine
        .current()
        .is_some_and(|current| current.token != login.token);
    if renewed {
        let next_login = machine.current().cloned().expect("checked above");
        let mut core = state.core.lock().unwrap();
        if let Some(mut next_account) = core.session.account().cloned() {
            if next_account.login.profile == next_login.profile {
                next_account.login = next_login;
                let _ = core.session.persist(Some(next_account));
                core.session.notice.clear();
            }
        }
    }
    let outcome = PollOutcome {
        snapshot: persisted.snapshot,
        renewed,
        source,
    };
    Ok((outcome, alert_payload, url))
}

/// The last sampled vehicle state. A car that lost its signal, typically in a garage, keeps
/// reporting its last drive, so a "driving" sample older than half an hour does not count.
fn read_vehicle_state(data_dir: &std::path::Path, now: i64) -> Option<i64> {
    let text = std::fs::read_to_string(data_dir.join("vehicle.json")).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    let state = json
        .pointer("/data/status/exterior_status/vehicle_state")
        .and_then(Value::as_i64)?;
    let sampled_at = persist::reading_from_payload(&json)["sampledAt"].as_i64();
    let stale = sampled_at.is_some_and(|at| now - at > 30 * 60_000);
    (!stale || !nio_fetch::poll::is_driving_vehicle_state(Some(state))).then_some(state)
}

fn read_fota(data_dir: &std::path::Path) -> Option<i64> {
    let text = std::fs::read_to_string(data_dir.join("vehicle.json")).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    json.pointer("/data/status/fota_status/fota_status")
        .and_then(Value::as_i64)
}

fn last_success(data_dir: &std::path::Path, name: &str) -> Option<i64> {
    let text = std::fs::read_to_string(data_dir.join(name)).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    (json.get("ok") == Some(&Value::Bool(true)))
        .then(|| json.get("at").and_then(Value::as_i64))
        .flatten()
}

async fn refresh_extras<T: Transport, R: Renewer>(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    transport: &T,
    renewer: &mut R,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let account = {
        let core = state.core.lock().unwrap();
        if core.session.phase != Phase::Idle {
            return Err("正在更新车辆，请稍后重试".to_string());
        }
        core.session.account().cloned()
    };
    let Some(account) = account else {
        return Err("请先登录蔚来账号".to_string());
    };
    if matches!(account.result, nio_auth::AccountResult::Reauth) {
        return Err("请先登录蔚来账号".to_string());
    }
    let login = account.login.clone();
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
    let env_file = env_file_path(config, &login.profile);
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
    let data_dir = crate::vehicle_extra::resolve_extra_data_dir(
        &db_dir,
        &login.profile,
        login.vehicle_id.as_deref(),
    );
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
    if machine
        .current()
        .is_some_and(|current| current.token != login.token)
    {
        let next_login = machine.current().cloned().expect("checked above");
        let mut core = state.core.lock().unwrap();
        if let Some(mut next_account) = core.session.account().cloned() {
            if next_account.login.profile == next_login.profile {
                next_account.login = next_login;
                let _ = core.session.persist(Some(next_account));
                core.session.notice.clear();
            }
        }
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

/// Persists a rotated active-session login back into the daemon session when the profile
/// and prior token still match the stored account.
fn persist_rotated_login(state: &AppState, profile: &str, prior_token: &str, next: SavedLogin) {
    let mut core = state.core.lock().unwrap();
    if let Some(mut account) = core.session.account().cloned() {
        if account.login.profile == profile && account.login.token == prior_token {
            account.login = next;
            let _ = core.session.persist(Some(account));
        }
    }
}

/// Renewal provider for active-session gateway requests (change / checkin). Reuses the same
/// sidecar/desktop renewal path as vehicle polling and persists a rotated login back into the
/// daemon session.
pub(crate) fn session_renew_hook(
    state: Arc<AppState>,
    profile: String,
    account_state: Option<Value>,
    runner: Arc<SidecarRunner>,
) -> crate::change::RenewHook {
    crate::change::RenewHook::new(move |prior| {
        let state = state.clone();
        let profile = profile.clone();
        let account_state = account_state.clone();
        let runner = runner.clone();
        Box::pin(async move {
            let mut renewer = SidecarRenewer {
                runner,
                state: account_state,
                cancel: Arc::new(AtomicBool::new(false)),
            };
            let web = renewer.renew(&prior).await?;
            let now = now_ms();
            let mut machine = SessionMachine::new();
            machine.restore(Some(prior.clone()), now);
            let next = machine.complete_refresh(&prior, Some(web.clone()), now)?;
            persist_rotated_login(&state, &profile, &prior.token, next);
            Some(web)
        })
    })
}

/// Change-order polling loop: runs concurrently with the vehicle loop and honours
/// `triggers().change` wake-ups. Cadence mirrors `getChangePollIntervalSec`, and a restart
/// waits out the remaining interval from `last-fetch-change.json`.
async fn run_change_scheduler(config: DaemonConfig, state: Arc<AppState>, cancel: Arc<AtomicBool>) {
    let sidecar_url = crate::change::sidecar_url_from_env();
    let runner = Arc::new(config.sidecar.clone());
    let mut identity: Option<String> = None;
    let mut last_started_at: Option<i64> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let flags = crate::workspace::triggers();
        // Do not consume a pending trigger while a run is in flight: a trigger arriving near
        // the end of a run would otherwise be dropped and its waiter left hanging.
        if flags.change_running.load(Ordering::SeqCst) {
            continue;
        }
        let triggered = flags.change.swap(false, Ordering::SeqCst);
        let account = {
            let core = state.core.lock().unwrap();
            if core.session.phase == Phase::Idle && core.session.has_active_account() {
                core.session.account().map(|a| {
                    (
                        a.login.profile.clone(),
                        a.login.vehicle_id.clone(),
                        a.login.clone(),
                        Some(a.state.clone()),
                    )
                })
            } else {
                None
            }
        };
        let Some((profile, login_vehicle, login, account_state)) = account else {
            identity = None;
            last_started_at = None;
            set_schedule(&flags.change_schedule, SlotSchedule::default());
            if triggered {
                if let Ok(mut error) = flags.change_error.lock() {
                    *error = Some("请先登录蔚来账号".to_string());
                }
                let seq = flags.change_request_seq.load(Ordering::SeqCst);
                flags.change_done_seq.fetch_max(seq, Ordering::SeqCst);
            }
            continue;
        };
        let vehicle_id = login_vehicle.unwrap_or_else(|| config.vehicle_id.clone());
        let id = format!("{profile}\u{0}{vehicle_id}");
        if identity.as_deref() != Some(id.as_str()) {
            identity = Some(id);
            last_started_at = None;
        }
        let db_dir = config.data_dir.join("data");
        let files_dir =
            crate::vehicle_extra::resolve_extra_data_dir(&db_dir, &profile, Some(&vehicle_id));
        let env = crate::change::job_env(&env_file_path(&config, &profile));
        let now = now_ms();
        let interval = nio_fetch::poll::change_poll_interval_sec(&env) as i64;
        let schedule_at = |next_at: i64| SlotSchedule {
            next_at: Some(next_at),
            interval_sec: Some(interval),
            detail: None,
        };
        let configured = crate::change::change_configured(&env, true);
        let next_at = last_success(&files_dir, "last-fetch-change.json")
            .max(last_started_at)
            .map_or(now, |at| at + interval * 1000);
        if !triggered && (!configured || now < next_at) {
            let schedule = if configured {
                schedule_at(next_at)
            } else {
                SlotSchedule::default()
            };
            set_schedule(&flags.change_schedule, schedule);
            continue;
        }
        set_schedule(&flags.change_schedule, schedule_at(now + interval * 1000));
        last_started_at = Some(now);
        flags.change_running.store(true, Ordering::SeqCst);
        let hook_profile = profile.clone();
        let mut job = crate::change::ChangeJob::new(
            db_dir,
            files_dir,
            env,
            Some(crate::change::ChangeAccount {
                profile,
                vehicle_id,
            }),
            sidecar_url.clone(),
            now,
        );
        job.login = Some(login);
        job.renew = Some(session_renew_hook(
            state.clone(),
            hook_profile,
            account_state,
            runner.clone(),
        ));
        tokio::spawn(async move {
            crate::change::post_fetch_log(&job.files_dir, "info", "换电 · 开始拉取…");
            let result = crate::change::run_change_once(job).await;
            let flags = crate::workspace::triggers();
            if let Ok(mut error) = flags.change_error.lock() {
                *error = result.as_ref().err().map(|err| err.message.clone());
            }
            let seq = flags.change_request_seq.load(Ordering::SeqCst);
            flags.change_done_seq.fetch_max(seq, Ordering::SeqCst);
            flags.change_running.store(false, Ordering::SeqCst);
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
    let mut identity: Option<String> = None;
    let mut last_run_at: Option<i64> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        checkin_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
    }
}

/// `getDataDir` / `getAccountDir` for the checkin scheduler: an unset `vehicle_id` resolves
/// to the canonical `default` vehicle dir (or legacy `account`), never `config.vehicle_id`.
fn checkin_account_dirs(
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
/// checkin when due) and spawns the run. Extracted so tests can drive it deterministically.
async fn checkin_scheduler_tick(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    identity: &mut Option<String>,
    last_run_at: &mut Option<i64>,
) {
    let sidecar_url = crate::change::sidecar_url_from_env();
    let runner = Arc::new(config.sidecar.clone());
    let db_dir = config.data_dir.join("data");
    {
        let flags = crate::workspace::triggers();
        if flags.checkin_running.load(Ordering::SeqCst) {
            return;
        }
        let pending = flags
            .checkin_pending
            .lock()
            .ok()
            .and_then(|mut queue| queue.pop_front());
        let triggered = pending.is_some();
        if triggered {
            flags.checkin.store(false, Ordering::SeqCst);
        }
        let account = {
            let core = state.core.lock().unwrap();
            if core.session.phase == Phase::Idle && core.session.has_active_account() {
                core.session.account().map(|a| {
                    (
                        a.login.profile.clone(),
                        a.login.vehicle_id.clone(),
                        a.login.clone(),
                        Some(a.state.clone()),
                    )
                })
            } else {
                None
            }
        };
        let env_profile = account
            .as_ref()
            .map(|(profile, _, _, _)| profile.clone())
            .unwrap_or_else(|| config.profile.clone());
        let env = crate::change::job_env(&env_file_path(config, &env_profile));
        let (account_dir, data_dir) = match account.as_ref() {
            Some((profile, vehicle_id, _, _)) => {
                checkin_account_dirs(&db_dir, profile, vehicle_id.as_deref())
            }
            None => (db_dir.clone(), db_dir.clone()),
        };
        let active_session = account.is_some();
        let id = match account.as_ref() {
            Some((profile, vehicle_id, _, _)) => {
                format!("{profile}\u{0}{}", vehicle_id.as_deref().unwrap_or(""))
            }
            None => "env".to_string(),
        };
        if identity.as_deref() != Some(id.as_str()) {
            *identity = Some(id);
            *last_run_at = None;
        }
        let now = now_ms();
        let has_login = crate::checkin::has_checkin_login(&env, active_session);
        let due = if triggered {
            true
        } else if !has_login {
            false
        } else {
            let retry_floor =
                last_run_at.is_none_or(|at| now - at >= crate::checkin::CHECKIN_RETRY_COOLDOWN_MS);
            retry_floor && crate::checkin::should_run_checkin_now(&account_dir, now, &env)
        };
        let schedule = if has_login {
            crate::checkin::checkin_schedule(&account_dir, now, *last_run_at, &env)
        } else {
            SlotSchedule::default()
        };
        set_schedule(&flags.checkin_schedule, schedule);
        if !due {
            return;
        }
        if triggered && !has_login {
            if let Ok(mut error) = flags.checkin_error.lock() {
                *error = Some("请先登录蔚来账号或配置签到 Token".to_string());
            }
            if let Some(pending) = pending {
                flags
                    .checkin_done_seq
                    .fetch_max(pending.seq, Ordering::SeqCst);
            }
            return;
        }
        *last_run_at = Some(now);
        let submit = if let Some(pending) = pending {
            pending.submit
        } else {
            crate::checkin::checkin_auto_enabled(&env)
        };
        let run_seq = pending.map(|pending| pending.seq);
        flags.checkin_running.store(true, Ordering::SeqCst);
        let (profile, login, account_state) = match account {
            Some((profile, _, login, account_state)) => (Some(profile), Some(login), account_state),
            None => (None, None, None),
        };
        let hook_profile = profile.clone().unwrap_or_else(|| config.profile.clone());
        let mut job = crate::checkin::CheckinJob::new(
            account_dir,
            data_dir,
            db_dir.clone(),
            env,
            profile,
            sidecar_url.clone(),
            now,
        );
        job.login = login;
        job.submit = submit;
        if job.login.is_some() {
            job.renew = Some(session_renew_hook(
                state.clone(),
                hook_profile,
                account_state,
                runner.clone(),
            ));
        }
        tokio::spawn(async move {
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
            if let Some(seq) = run_seq {
                flags.checkin_done_seq.fetch_max(seq, Ordering::SeqCst);
            }
        });
    }
}

/// Welfare loop: runs concurrently with the vehicle/change/checkin loops, honours
/// `triggers().welfare` wake-ups and checks every `WELFARE_INTERVAL_MS` (mirrors
/// `startWelfareScheduler` in `scripts/fetch-welfare.ts`).
async fn run_welfare_scheduler(
    config: DaemonConfig,
    state: Arc<AppState>,
    cancel: Arc<AtomicBool>,
) {
    let mut identity: Option<String> = None;
    let mut last_run_at: Option<i64> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
    }
}

/// One welfare scheduler tick: consumes at most one queued trigger (or runs the scheduled
/// snapshot when the interval elapsed) and spawns the run.
async fn welfare_scheduler_tick(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    identity: &mut Option<String>,
    last_run_at: &mut Option<i64>,
) {
    let sidecar_url = crate::change::sidecar_url_from_env();
    let runner = Arc::new(config.sidecar.clone());
    let db_dir = config.data_dir.join("data");
    {
        let flags = crate::workspace::triggers();
        if flags.welfare_running.load(Ordering::SeqCst) {
            return;
        }
        let pending = flags
            .welfare_pending
            .lock()
            .ok()
            .and_then(|mut queue| queue.pop_front());
        let triggered = pending.is_some();
        if triggered {
            flags.welfare.store(false, Ordering::SeqCst);
        }
        let account = {
            let core = state.core.lock().unwrap();
            if core.session.phase == Phase::Idle && core.session.has_active_account() {
                core.session.account().map(|a| {
                    (
                        a.login.profile.clone(),
                        a.login.vehicle_id.clone(),
                        a.login.clone(),
                        Some(a.state.clone()),
                    )
                })
            } else {
                None
            }
        };
        let env_profile = account
            .as_ref()
            .map(|(profile, _, _, _)| profile.clone())
            .unwrap_or_else(|| config.profile.clone());
        let env = crate::change::job_env(&env_file_path(config, &env_profile));
        let (account_dir, data_dir) = match account.as_ref() {
            Some((profile, vehicle_id, _, _)) => {
                checkin_account_dirs(&db_dir, profile, vehicle_id.as_deref())
            }
            None => (db_dir.clone(), db_dir.clone()),
        };
        let active_session = account.is_some();
        // welfare.json is account-scoped: switching vehicles must not reset the schedule.
        let id = match account.as_ref() {
            Some((profile, _, _, _)) => profile.clone(),
            None => "env".to_string(),
        };
        if identity.as_deref() != Some(id.as_str()) {
            *identity = Some(id);
            *last_run_at = None;
        }
        let now = now_ms();
        let has_login = crate::welfare::has_welfare_login(&env, active_session);
        if let Ok(mut detail) = flags.welfare_schedule_detail.lock() {
            *detail = Some(if has_login {
                crate::welfare::welfare_schedule_detail(&env)
            } else {
                "登录后自动检查签到与福利任务".to_string()
            });
        }
        let next_at = (*last_run_at).unwrap_or(now) + crate::welfare::WELFARE_INTERVAL_MS;
        flags.welfare_next_at.store(next_at, Ordering::SeqCst);
        let due = if triggered {
            true
        } else if !has_login {
            false
        } else {
            last_run_at.is_none_or(|at| now - at >= crate::welfare::WELFARE_INTERVAL_MS)
        };
        if !due {
            return;
        }
        if triggered && !has_login {
            if let Ok(mut error) = flags.welfare_error.lock() {
                *error = Some("请先登录蔚来账号或配置签到 Token".to_string());
            }
            if let Some(pending) = pending {
                flags
                    .welfare_done_seq
                    .fetch_max(pending.seq, Ordering::SeqCst);
            }
            return;
        }
        *last_run_at = Some(now);
        let run_seq = pending.map(|pending| pending.seq);
        flags.welfare_running.store(true, Ordering::SeqCst);
        let (profile, login, account_state) = match account {
            Some((profile, _, login, account_state)) => (Some(profile), Some(login), account_state),
            None => (None, None, None),
        };
        let hook_profile = profile.clone().unwrap_or_else(|| config.profile.clone());
        let mut job = crate::welfare::WelfareJob::new(
            account_dir,
            data_dir,
            db_dir.clone(),
            env,
            profile,
            sidecar_url.clone(),
            now,
        );
        job.login = login;
        if job.login.is_some() {
            job.renew = Some(session_renew_hook(
                state.clone(),
                hook_profile,
                account_state,
                runner.clone(),
            ));
        }
        tokio::spawn(async move {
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
            if let Some(seq) = run_seq {
                flags.welfare_done_seq.fetch_max(seq, Ordering::SeqCst);
            }
        });
    }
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
        tokio::time::sleep(Duration::from_millis(200)).await;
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
    let account = {
        let core = state.core.lock().unwrap();
        if core.session.phase == Phase::Idle && core.session.has_active_account() {
            core.session
                .account()
                .map(|a| (a.login.profile.clone(), a.login.vehicle_id.clone()))
        } else {
            None
        }
    };
    let env_profile = account
        .as_ref()
        .map(|(profile, _)| profile.clone())
        .unwrap_or_else(|| config.profile.clone());
    let env_file = env_file_path(config, &env_profile);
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
    let sidecar_url = crate::change::sidecar_url_from_env();
    let job = crate::stock_watch::StockWatchJob::new(data_dir, env_file, env, sidecar_url);
    tokio::spawn(async move {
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
        if let Some(seq) = run_seq {
            flags.stock_watch_done_seq.fetch_max(seq, Ordering::SeqCst);
        }
    });
}

pub async fn run_scheduler(config: DaemonConfig, state: Arc<AppState>, cancel: Arc<AtomicBool>) {
    let runner = Arc::new(config.sidecar.clone());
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
    let _renewal_scheduler = tokio::spawn(crate::actions::run_renewal_scheduler(
        state.clone(),
        config.sidecar.clone(),
        cancel.clone(),
    ));
    let _stock_watch_scheduler = tokio::spawn(run_stock_watch_scheduler(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));
    let extra_running = Arc::new(AtomicBool::new(false));
    let mut extra_identity: Option<String> = None;
    let mut last_extra_at: Option<i64> = None;
    let mut last_attempt_at: Option<i64> = None;
    let mut last_logged_at: Option<i64> = None;
    let mut last_pruned_at: Option<i64> = None;
    let mut failures = 0u32;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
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
            last_attempt_at = None;
            set_schedule(&triggers().vehicle_schedule, SlotSchedule::default());
            continue;
        }
        let now = now_ms();
        let (profile, vehicle_id, identity) = {
            let core = state.core.lock().unwrap();
            core.session
                .account()
                .map(|account| {
                    let profile = account.login.profile.clone();
                    let vehicle = account.login.vehicle_id.clone();
                    let identity = format!("{profile}\u{0}{}", vehicle.as_deref().unwrap_or(""));
                    (profile, vehicle, Some(identity))
                })
                .unwrap_or_default()
        };
        if extra_identity != identity {
            extra_identity = identity;
            last_extra_at = None;
            last_attempt_at = None;
        }
        let extra_due =
            last_extra_at.is_none_or(|at| now - at >= crate::vehicle_extra::EXTRA_INTERVAL_MS);
        if extra_due && !extra_running.swap(true, Ordering::SeqCst) {
            last_extra_at = Some(now);
            let config_extra = config.clone();
            let state_extra = state.clone();
            let runner_extra = runner.clone();
            let cancel_extra = cancel.clone();
            let running = extra_running.clone();
            tokio::spawn(async move {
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
                        let state_value = {
                            let core = state_extra.core.lock().unwrap();
                            core.session.account().map(|account| account.state.clone())
                        };
                        let mut renewer = SidecarRenewer {
                            runner: runner_extra,
                            state: state_value,
                            cancel: Arc::new(AtomicBool::new(false)),
                        };
                        let _ = refresh_extras(
                            &config_extra,
                            &state_extra,
                            &transport,
                            &mut renewer,
                            &cancel_extra,
                        )
                        .await;
                    });
                })
                .await;
                running.store(false, Ordering::SeqCst);
            });
        }
        let data_dir = crate::vehicle_extra::resolve_extra_data_dir(
            &config.data_dir.join("data"),
            &profile,
            vehicle_id.as_deref(),
        );
        // Re-read config.env each time so interval changes apply without a restart.
        let mut poll_env = crate::change::job_env(&env_file_path(&config, &profile));
        let poll_info = |env: &BTreeMap<String, String>| {
            vehicle_poll_info(
                env,
                read_vehicle_state(&data_dir, now),
                read_fota(&data_dir),
                now,
                nio_fetch::poll::shanghai_offset(),
            )
        };
        let mut info = poll_info(&poll_env);
        poll_env.insert("NIO_DRIVE_TRACKING".to_string(), "0".to_string());
        let untracked = poll_info(&poll_env);
        // Tracking steps back to the configured pace while NIO keeps failing.
        if failures >= 3 {
            info = untracked;
        }
        let log_success = triggered
            || last_logged_at
                .is_none_or(|at| now - at >= untracked.interval_sec.min(1800) as i64 * 1000);
        let interval_ms = info.interval_sec as i64 * 1000;
        let schedule_at = |next_at: i64| SlotSchedule {
            next_at: Some(next_at),
            interval_sec: Some(info.interval_sec as i64),
            detail: Some(format!(
                "策略 {} · 间隔 {}s",
                crate::workspace::poll_label(info.reason),
                info.interval_sec
            )),
        };
        // Wait a full interval after failures too: a failed poll leaves no success timestamp,
        // so going by the last success alone would retry every second.
        let next_at = last_success(&data_dir, "last-fetch.json")
            .max(last_attempt_at)
            .map_or(now, |at| at + interval_ms);
        if !triggered && now < next_at {
            set_schedule(&triggers().vehicle_schedule, schedule_at(next_at));
            continue;
        }
        last_attempt_at = Some(now);
        if log_success {
            last_logged_at = Some(now);
        }
        set_schedule(&triggers().vehicle_schedule, schedule_at(now + interval_ms));
        triggers().vehicle_running.store(true, Ordering::SeqCst);
        let prune = last_pruned_at.is_none_or(|at| now - at >= nio_core::DAY_MS);
        if prune {
            last_pruned_at = Some(now);
        }
        let config_clone = config.clone();
        let state_clone = state.clone();
        let runner_clone = runner.clone();
        let outcome = tokio::task::spawn_blocking(move || -> Option<String> {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok();
            let Some(rt) = rt else {
                return Some("车辆拉取任务启动失败".to_string());
            };
            if prune {
                // Raw snapshots thin out with age; positions and trips are kept.
                if let Ok(store) = Store::open_data_dir(&config_clone.data_dir.join("data")) {
                    let _ = store.prune_vehicle_snapshots(now);
                }
            }
            rt.block_on(async move {
                let Ok(transport) = nio_fetch::ReqwestTransport::new() else {
                    return Some("HTTP 客户端初始化失败".to_string());
                };
                let state_value = {
                    let core = state_clone.core.lock().unwrap();
                    core.session.account().map(|a| a.state.clone())
                };
                let mut renewer = SidecarRenewer {
                    runner: runner_clone,
                    state: state_value,
                    cancel: Arc::new(AtomicBool::new(false)),
                };
                match poll_vehicle_logged(
                    &config_clone,
                    &state_clone,
                    &transport,
                    &mut renewer,
                    log_success,
                )
                .await
                {
                    Ok(_) => None,
                    Err(err) => {
                        let _ = persist::write_fetch_error(&data_dir, &err, "generic", now_ms());
                        Some(err)
                    }
                }
            })
        })
        .await;
        triggers().vehicle_running.store(false, Ordering::SeqCst);
        failures = match outcome {
            Ok(None) => 0,
            _ => failures + 1,
        };
        if triggered {
            let flags = crate::workspace::triggers();
            let outcome = match outcome {
                Ok(value) => value,
                Err(_) => Some("车辆拉取任务异常".to_string()),
            };
            if let Ok(mut error) = flags.vehicle_error.lock() {
                *error = outcome;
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
        let write = |state: i64, age_min: i64| {
            let sample = (now - age_min * 60_000) / 1000;
            let payload = serde_json::json!({"data": {"status": {
                "soc_status": {"sample_time": sample},
                "exterior_status": {"vehicle_state": state},
            }}});
            std::fs::write(root.join("vehicle.json"), payload.to_string()).unwrap();
        };
        write(1, 2);
        assert_eq!(read_vehicle_state(&root, now), Some(1));
        write(1, 45);
        assert_eq!(read_vehicle_state(&root, now), None);
        write(2, 600);
        assert_eq!(read_vehicle_state(&root, now), Some(2));
        std::fs::remove_dir_all(root).unwrap();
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
            sidecar: SidecarRunner::from_env(),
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
        let (account, data) = checkin_account_dirs(&db_dir, "p", None);
        assert_eq!(account, root.join("data/profiles/p"));
        assert_eq!(data, root.join("data/profiles/p/default"));
        std::fs::create_dir_all(root.join("data/profiles/q/account")).unwrap();
        let (account, data) = checkin_account_dirs(&db_dir, "q", None);
        assert_eq!(account, root.join("data/profiles/q"));
        assert_eq!(data, root.join("data/profiles/q/account"));
        let (account, data) = checkin_account_dirs(&db_dir, "p", Some("vehicle-9"));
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
            });
        flags.checkin.store(true, Ordering::SeqCst);
        let mut identity = None;
        let mut last_run_at = None;
        checkin_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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
            });
        flags.checkin.store(true, Ordering::SeqCst);
        checkin_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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
        checkin_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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
            .push_back(PendingCheckin { seq, submit: false });
        flags.checkin.store(true, Ordering::SeqCst);
        let mut identity = None;
        let mut last_run_at = None;
        checkin_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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
            None,
            now_ms(),
        );
        let trigger = tokio::spawn(crate::checkin::trigger_checkin(job));
        wait_until(|| !flags.checkin_pending.lock().unwrap().is_empty()).await;
        let mut identity = None;
        let mut last_run_at = None;
        checkin_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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

    #[test]
    fn persist_rotated_login_updates_matching_account_only() {
        let account: nio_auth::SavedAccount = serde_json::from_value(serde_json::json!({
            "login": {"token": "tok_old_1234567890", "expiresAt": null, "userId": "u",
                "deviceId": "d", "profile": "profile-1", "vehicleId": "vehicle-1", "cars": []},
            "state": {}, "nextAt": 0, "result": "initial"
        }))
        .unwrap();
        let root = test_root("rotate-login");
        let state = nio_api::build_state(
            nio_api::SessionCore::memory(Some(account)),
            "",
            Arc::new(nio_api::NoWorkspace),
            root.join("web"),
            root.join("data/data"),
        );
        let mut next = SavedLogin {
            token: "tok_new_1234567890".into(),
            expires_at: None,
            user_id: "u".into(),
            partition: None,
            device_id: "d".into(),
            profile: "profile-1".into(),
            cars: Vec::new(),
            vehicle_id: Some("vehicle-1".into()),
            last_renewed_at: None,
        };
        next.token = "tok_new_1234567890".into();

        // Mismatched profile or token must not overwrite the stored login.
        persist_rotated_login(&state, "other-profile", "tok_old_1234567890", next.clone());
        assert_eq!(
            state
                .core
                .lock()
                .unwrap()
                .session
                .account()
                .unwrap()
                .login
                .token,
            "tok_old_1234567890"
        );
        persist_rotated_login(&state, "profile-1", "tok_stale", next.clone());
        assert_eq!(
            state
                .core
                .lock()
                .unwrap()
                .session
                .account()
                .unwrap()
                .login
                .token,
            "tok_old_1234567890"
        );

        persist_rotated_login(&state, "profile-1", "tok_old_1234567890", next);
        assert_eq!(
            state
                .core
                .lock()
                .unwrap()
                .session
                .account()
                .unwrap()
                .login
                .token,
            "tok_new_1234567890"
        );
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
            .push_back(PendingWelfare { seq: seq1 });
        flags.welfare.store(true, Ordering::SeqCst);
        let mut identity = None;
        let mut last_run_at = None;
        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
        tokio::time::timeout(Duration::from_secs(5), first_seen.notified())
            .await
            .unwrap();

        // A second refresh arrives while the first run is still in flight.
        let seq2 = flags.welfare_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        flags
            .welfare_pending
            .lock()
            .unwrap()
            .push_back(PendingWelfare { seq: seq2 });
        flags.welfare.store(true, Ordering::SeqCst);
        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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

        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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
            .push_back(PendingWelfare { seq });
        flags.welfare.store(true, Ordering::SeqCst);
        let mut identity = None;
        let mut last_run_at = None;
        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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
            None,
            now,
        );
        let trigger = tokio::spawn(crate::welfare::trigger_welfare(job));
        wait_until(|| !flags.welfare_pending.lock().unwrap().is_empty()).await;
        let mut identity = None;
        let mut last_run_at = None;
        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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
        let mut identity = Some("env".to_string());
        let mut last_run_at = Some(now);
        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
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
        last_run_at = Some(now - crate::welfare::WELFARE_INTERVAL_MS - 1_000);
        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
        wait_until(|| requests.lock().unwrap().len() >= 7).await;
        wait_until(|| !flags.welfare_running.load(Ordering::SeqCst)).await;

        // Profile identity change resets the schedule even when it just ran.
        identity = Some("profile-other".to_string());
        last_run_at = Some(now_ms());
        welfare_scheduler_tick(&config, &state, &mut identity, &mut last_run_at).await;
        wait_until(|| requests.lock().unwrap().len() >= 14).await;
        wait_until(|| !flags.welfare_running.load(Ordering::SeqCst)).await;
        server.await.unwrap();
        assert_eq!(requests.lock().unwrap().len(), 14);
        assert_eq!(identity.as_deref(), Some("env"));

        // Scheduled ticks without a login neither run nor record an error.
        let nologin_root = test_root("welfare-interval-nologin");
        write_env_file(
            &nologin_root,
            "default",
            "NIO_CHECKIN_ACCESS_TOKEN=\nNIO_VEHICLE_ACCESS_TOKEN=\nNIO_ACCESS_TOKEN=\n",
        );
        let nologin_config = test_config(&nologin_root, "default", "default");
        let nologin_state = crate::build_daemon_state(&nologin_config).unwrap();
        let mut identity = None;
        let mut last_run_at = None;
        welfare_scheduler_tick(
            &nologin_config,
            &nologin_state,
            &mut identity,
            &mut last_run_at,
        )
        .await;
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
            Some("换电订单 + 驾享订单")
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
        let env_file = root.join("data/profiles/default/config.env");
        let job = crate::stock_watch::StockWatchJob::new(
            root.join("data/data"),
            env_file.clone(),
            crate::change::job_env(&env_file),
            None,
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
