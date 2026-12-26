pub mod actions;
pub mod change;
pub mod checkin;
pub mod fetch;
pub mod fetch_log;
pub mod helper;
pub mod login;
pub mod persist;
pub mod quick_auth;
pub mod radio;
pub mod sidecar;
pub mod stock_watch;
pub mod vehicle_alerts;
pub mod vehicle_extra;
pub mod vehicle_log;
pub mod vehicle_photos;
pub mod welfare;
pub mod workspace;

use actions::DaemonActions;
use nio_api::{build_state_with_actions, router, AppState, SessionCore, StoreWorkspace};
use nio_store::Store;
use sidecar::SidecarRunner;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub port: u16,
    pub data_dir: PathBuf,
    pub keys_dir: PathBuf,
    pub web_dir: PathBuf,
    pub web_password: String,
    pub profile: String,
    pub vehicle_id: String,
    pub sidecar: SidecarRunner,
}

impl DaemonConfig {
    pub fn from_env() -> Self {
        let env = |key: &str, fallback: &str| {
            std::env::var(key)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };
        Self {
            port: env("NIO_PORT", "17861").parse().unwrap_or(17861),
            data_dir: PathBuf::from(env("NIO_DATA_DIR", "/data")),
            keys_dir: PathBuf::from(env("NIO_KEYS_DIR", "/keys")),
            web_dir: PathBuf::from(env("NIO_WEB_DIR", "/app/web")),
            web_password: std::env::var("NIO_WEB_PASSWORD").unwrap_or_default(),
            profile: env("NIO_PROFILE", "default"),
            vehicle_id: env("NIO_VEHICLE_ID", "default"),
            sidecar: SidecarRunner::from_env(),
        }
    }
}

fn cached_verification(data_dir: &Path, session: &SessionCore) -> Option<serde_json::Value> {
    let account = session.account()?;
    if matches!(account.result, nio_auth::AccountResult::Reauth) {
        return None;
    }
    let data_dir = &vehicle_extra::resolve_extra_data_dir(
        data_dir,
        &account.login.profile,
        account.login.vehicle_id.as_deref(),
    );
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(data_dir.join("last-fetch.json")).ok()?)
            .ok()?;
    let payload: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(data_dir.join("vehicle.json")).ok()?).ok()?;
    let source = meta
        .get("source")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("status");
    let at = meta
        .get("at")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0);
    let stale = meta.get("ok").and_then(serde_json::Value::as_bool) != Some(true);
    Some(serde_json::json!({
        "status": "ok",
        "at": at,
        "source": source,
        "stale": stale,
        "cars": account.login.cars.len(),
        "reading": persist::reading_from_payload(&payload),
    }))
}

/// Builds the daemon state from an existing session (if any) and the SQLite store.
pub fn build_daemon_state(config: &DaemonConfig) -> Result<Arc<AppState>, String> {
    let session_file = config.data_dir.join("session.enc");
    let key_file = config.keys_dir.join("session.key");
    let mut session = SessionCore::open(&session_file, &key_file)?;
    let (profile, vehicle_id) = match session.account() {
        Some(account) if !matches!(account.result, nio_auth::AccountResult::Reauth) => (
            account.login.profile.clone(),
            account
                .login
                .vehicle_id
                .clone()
                .unwrap_or_else(|| config.vehicle_id.clone()),
        ),
        _ => (config.profile.clone(), config.vehicle_id.clone()),
    };
    let db_dir = config.data_dir.join("data");
    let store = Store::open_data_dir(&db_dir).map_err(|e| e.to_string())?;
    if let Err(err) = persist::split_shared_vehicle_files(&store, &db_dir) {
        eprintln!("[nio-mated] 旧车况文件归位失败，原文件保留: {err}");
    }
    session.verification = cached_verification(&db_dir, &session);
    let inner = Arc::new(StoreWorkspace::new(store, profile.clone(), vehicle_id));
    let fixed_env_file = std::env::var("NIO_ENV_FILE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from);
    let profiles_dir = config.data_dir.join("profiles");
    let env_file = fixed_env_file
        .clone()
        .unwrap_or_else(|| profiles_dir.join(&profile).join("config.env"));
    let renew_slot: Arc<std::sync::Mutex<Option<workspace::RenewProvider>>> =
        Arc::new(std::sync::Mutex::new(None));
    let workspace = Arc::new(
        workspace::DaemonWorkspace::new_with_data_dir(
            inner,
            env_file,
            config.data_dir.join("card-layout.json"),
            db_dir.clone(),
        )
        .with_renew_slot(renew_slot.clone())
        .with_profiles_dir(fixed_env_file.is_none().then_some(profiles_dir)),
    );
    let actions = Arc::new(DaemonActions::new(config.sidecar.clone()));
    let state = build_state_with_actions(
        session,
        config.web_password.clone(),
        workspace,
        actions,
        &config.web_dir,
        &db_dir,
    );
    // Route-triggered active-session jobs run inline when the scheduler is disabled
    // (`NIO_FETCH_ENABLED=0`); give them the same renewal hook the schedulers use.
    let weak = Arc::downgrade(&state);
    let runner = Arc::new(config.sidecar.clone());
    if let Ok(mut slot) = renew_slot.lock() {
        *slot = Some(workspace::RenewProvider::new(move |profile| {
            let weak = weak.clone();
            let runner = runner.clone();
            let profile = profile.to_string();
            crate::change::RenewHook::new(move |prior| {
                let weak = weak.clone();
                let runner = runner.clone();
                let profile = profile.clone();
                Box::pin(async move {
                    let state = weak.upgrade()?;
                    let account_state = {
                        let core = state.core.lock().unwrap();
                        core.session.account().map(|account| account.state.clone())
                    };
                    let hook =
                        crate::fetch::session_renew_hook(state, profile, account_state, runner);
                    (hook.0)(prior).await
                })
            })
        }));
    }
    Ok(state)
}

pub fn build_router(config: &DaemonConfig) -> Result<axum::Router, String> {
    Ok(router(build_daemon_state(config)?))
}

pub async fn run(config: DaemonConfig) -> Result<(), String> {
    let state = build_daemon_state(&config)?;
    let port = config.port;
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let scheduler = if std::env::var("NIO_FETCH_ENABLED").ok().as_deref() == Some("0") {
        None
    } else {
        let cfg = config.clone();
        let st = state.clone();
        let c = cancel.clone();
        Some(tokio::spawn(async move {
            fetch::run_scheduler(cfg, st, c).await;
        }))
    };
    // `docker stop` sends SIGTERM, which PID 1 ignores unless it is handled.
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| e.to_string())?;
    let server = nio_api::serve(state, port);
    let result = tokio::select! {
        result = server => result.map_err(|e| e.to_string()),
        _ = tokio::signal::ctrl_c() => Ok(()),
        _ = terminate.recv() => Ok(()),
    };
    cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(handle) = scheduler {
        handle.abort();
    }
    result
}

pub fn existing_session_path(config: &DaemonConfig) -> PathBuf {
    config.data_dir.join("session.enc")
}

pub fn existing_key_path(config: &DaemonConfig) -> PathBuf {
    config.keys_dir.join("session.key")
}

pub fn data_dir_exists(dir: &Path) -> bool {
    dir.is_dir()
}
