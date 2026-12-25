use crate::sidecar::SidecarRunner;
use crate::{persist, DaemonConfig};
use nio_api::{AppState, Phase};
use nio_auth::{SavedLogin, SessionMachine, WebLogin};
use nio_fetch::client::{Renewer, SessionClient, Transport};
use nio_fetch::poll::{change_poll_interval_sec, remaining_poll_sec, vehicle_poll_info};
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

/// One vehicle poll: REST status with widget fallback, renewal on auth errors, persistence
/// and session update. `transport` and `renewer` are injected for tests.
pub async fn poll_vehicle<T: Transport, R: Renewer>(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    transport: &T,
    renewer: &mut R,
) -> Result<PollOutcome, String> {
    let now = now_ms();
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
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: now,
    };
    let headers = BTreeMap::new();
    let mut source = "status";
    let url = vehicle_url(&vehicle_id)
        .map_err(|e| e.to_string())?
        .to_string();
    let mut fetched = client.fetch(&url, "GET", &headers, None, renewer).await;
    if let Err(err) = &fetched {
        if !err.message.contains("请先登录") {
            source = "widget";
            let widget = widget_url(&vehicle_id)
                .map_err(|e| e.to_string())?
                .to_string();
            fetched = client.fetch(&widget, "GET", &headers, None, renewer).await;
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
        let widget = widget_url(&vehicle_id)
            .map_err(|e| e.to_string())?
            .to_string();
        let (widget_response, widget_payload) = client
            .fetch(&widget, "GET", &headers, None, renewer)
            .await
            .map_err(|e| e.message)?;
        if widget_response.status >= 400 {
            return Err(format!("车辆 API 失败: HTTP {}", widget_response.status));
        }
        payload = widget_payload.ok_or_else(|| "蔚来 API 不是合法 JSON".to_string())?;
    }

    let db_dir = config.data_dir.join("data");
    let store = Store::open_data_dir(&db_dir).map_err(|e| e.to_string())?;
    let persisted = persist::persist_vehicle(
        &store,
        &db_dir,
        &login.profile,
        &vehicle_id,
        &payload,
        source,
        now,
    )?;
    let alert_payload = nio_fetch::normalize_rvs_payload(&payload);
    let alert_scope = nio_api::WorkspaceScope {
        profile: login.profile.clone(),
        vehicle_id: Some(vehicle_id.clone()),
        cars: Vec::new(),
    };
    let alert_dir = crate::vehicle_photos::resolve_photo_data_dir(&db_dir, Some(&alert_scope));
    let env_file = std::env::var("NIO_ENV_FILE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            config
                .data_dir
                .join("profiles")
                .join(&login.profile)
                .join("config.env")
        });
    let file_env = crate::vehicle_alerts::read_env_file(&env_file);
    let lookup = |key: &str| {
        file_env
            .get(key)
            .cloned()
            .or_else(|| std::env::var(key).ok())
    };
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
    Ok(PollOutcome {
        snapshot: persisted.snapshot,
        renewed,
        source,
    })
}

fn read_vehicle_state(data_dir: &std::path::Path) -> Option<i64> {
    let text = std::fs::read_to_string(data_dir.join("vehicle.json")).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    json.pointer("/data/status/exterior_status/vehicle_state")
        .and_then(Value::as_i64)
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

/// Background polling loop for the daemon. Polls the vehicle on the configured cadence
/// (driving/day/night/FOTA) and respects the last successful fetch on restart.
pub async fn run_scheduler(config: DaemonConfig, state: Arc<AppState>, cancel: Arc<AtomicBool>) {
    let runner = Arc::new(config.sidecar.clone());
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let _ = change_poll_interval_sec(&env);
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
        let _ = crate::workspace::triggers()
            .change
            .swap(false, Ordering::SeqCst);
        let has_account = {
            let core = state.core.lock().unwrap();
            core.session.phase == Phase::Idle && core.session.has_active_account()
        };
        if !has_account {
            continue;
        }
        let now = now_ms();
        let data_dir = config.data_dir.join("data");
        if !triggered {
            let info = vehicle_poll_info(
                &env,
                read_vehicle_state(&data_dir),
                read_fota(&data_dir),
                now,
                nio_fetch::poll::shanghai_offset(),
            );
            if remaining_poll_sec(
                last_success(&data_dir, "last-fetch.json"),
                info.interval_sec,
                now,
            )
            .is_some()
            {
                continue;
            }
        }
        let config_clone = config.clone();
        let state_clone = state.clone();
        let runner_clone = runner.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok();
            let Some(rt) = rt else {
                return;
            };
            rt.block_on(async move {
                let Ok(transport) = nio_fetch::ReqwestTransport::new() else {
                    return;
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
                if let Err(err) =
                    poll_vehicle(&config_clone, &state_clone, &transport, &mut renewer).await
                {
                    let _ = persist::write_fetch_error(
                        &config_clone.data_dir.join("data"),
                        &err,
                        "generic",
                        now_ms(),
                    );
                }
            });
        })
        .await;
    }
}
