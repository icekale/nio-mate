pub mod actions;
pub mod alert_rules;
mod announcements;
pub mod blackbox;
pub mod car_images;
pub mod change;
pub mod checkin;
pub mod client;
pub mod device_profile;
pub mod fetch;
pub mod fetch_log;
mod fuel_prices;
pub mod login;
pub mod monthly_report;
pub mod mqtt;
mod nio_trips;
pub mod persist;
pub mod place_alerts;
pub mod push;
pub mod quick_auth;
pub mod radio;
mod releases;
mod rent_bills;
mod repair_bills;
mod stations;
pub mod stock_watch;
mod terrain;
pub mod updates;
pub mod vehicle_alerts;
pub mod vehicle_extra;
pub mod vehicle_log;
pub mod vehicle_photos;
pub mod welfare;
pub mod workspace;

use actions::DaemonActions;
use nio_api::{build_state_with_actions, router, AppState, SessionCore, StoreWorkspace};
use nio_store::Store;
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
    /// Where logins are sent; tests use a local server.
    pub login_gateway: String,
    /// NIO, ONVO (乐道) or Firefly (萤火虫).
    pub brand: nio_auth::Brand,
}

/// The brand `NIO_BRAND` names; anything unknown is NIO.
fn brand_from_name(name: &str) -> nio_auth::Brand {
    match name.to_lowercase().as_str() {
        "onvo" | "alps" | "乐道" => nio_auth::Brand::Onvo,
        "firefly" | "fy" | "萤火虫" => nio_auth::Brand::Firefly,
        _ => nio_auth::Brand::Nio,
    }
}

impl DaemonConfig {
    pub fn from_env() -> Self {
        let env = |key: &str, fallback: &str| {
            std::env::var(key)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };
        let brand = brand_from_name(&env("NIO_BRAND", "nio"));
        Self {
            port: env("NIO_PORT", "17861").parse().unwrap_or(17861),
            data_dir: PathBuf::from(env("NIO_DATA_DIR", "/data")),
            keys_dir: PathBuf::from(env("NIO_KEYS_DIR", "/keys")),
            web_dir: PathBuf::from(env("NIO_WEB_DIR", "/app/web")),
            web_password: std::env::var("NIO_WEB_PASSWORD").unwrap_or_default(),
            profile: env("NIO_PROFILE", "default"),
            vehicle_id: env("NIO_VEHICLE_ID", "default"),
            brand,
            login_gateway: login::gateway_of(brand).to_string(),
        }
    }
}

/// The last reading of the selected car, from its files.
pub(crate) fn cached_verification(
    data_dir: &Path,
    session: &SessionCore,
) -> Option<serde_json::Value> {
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
    read_car_pictures_soon(&mut session);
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
    if let Err(err) = store.separate_upgrades_from_swaps() {
        eprintln!("[nio-mated] 误记为换电的升级改正失败: {err}");
    }
    if let Err(err) = store.rebuild_all_derived() {
        eprintln!("[nio-mated] 行程重算失败，保留已有行程: {err}");
    }
    if let Err(err) = store.keep_low_voltage_readings() {
        eprintln!("[nio-mated] 低压电瓶读数补录失败: {err}");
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
    let workspace = Arc::new(
        workspace::DaemonWorkspace::new_with_data_dir(
            inner,
            env_file,
            config.data_dir.join("card-layout.json"),
            db_dir.clone(),
        )
        .with_profiles_dir(fixed_env_file.is_none().then_some(profiles_dir)),
    );
    let actions = Arc::new(DaemonActions::new(config));
    let state = build_state_with_actions(
        session,
        config.web_password.clone(),
        workspace,
        actions,
        &config.web_dir,
        &db_dir,
    );
    Ok(state)
}

pub fn build_router(config: &DaemonConfig) -> Result<axum::Router, String> {
    Ok(router(build_daemon_state(config)?))
}

/// Files written by older versions can be read by every user of the machine, although they hold
/// orders and places.
fn keep_files_private(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.metadata() {
            Ok(meta) if meta.is_dir() => keep_files_private(&entry.path()),
            Ok(meta) if meta.is_file() && meta.permissions().mode() & 0o077 != 0 => {
                let _ =
                    std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(0o600));
            }
            _ => {}
        }
    }
}

/// Logins saved by older versions have no car pictures. The login check reads the vehicle list, so
/// make it due now instead of up to six hours later.
fn read_car_pictures_soon(session: &mut SessionCore) {
    let Some(mut account) = session.account().cloned() else {
        return;
    };
    let cars = &account.login.cars;
    if !cars.is_empty() && cars.iter().all(|car| car.image.is_none()) {
        account.next_at = 0;
        let _ = session.persist(Some(account));
    }
}

pub async fn run(config: DaemonConfig) -> Result<(), String> {
    keep_files_private(&config.data_dir);
    let state = build_daemon_state(&config)?;
    let port = config.port;
    // Only the Mac app can be a client; the Docker version is what it connects to.
    let desktop = std::env::var("NIO_APP_MODE").ok().as_deref() == Some("desktop");
    let client = desktop
        .then(|| client::Client::open(&config.data_dir, port))
        .transpose()?;
    let work = tokio::spawn(run_work(config.clone(), state.clone(), client.clone()));
    let fetching = std::env::var("NIO_FETCH_ENABLED").ok().as_deref() != Some("0");
    let updates =
        fetching.then(|| tokio::spawn(updates::run(config, state.clone(), client.clone())));
    // `docker stop` sends SIGTERM, which PID 1 ignores unless it is handled.
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| e.to_string())?;
    let app = router(state.clone());
    let app = client.map_or(app.clone(), |client| client.wrap(app));
    let server = nio_api::serve(app, state, port);
    let result = tokio::select! {
        result = server => result.map_err(|e| e.to_string()),
        _ = tokio::signal::ctrl_c() => Ok(()),
        _ = terminate.recv() => Ok(()),
    };
    work.abort();
    if let Some(updates) = updates {
        updates.abort();
    }
    result
}

/// Polls NIO, or repeats the alerts of the server this app is connected to. Never both.
async fn run_work(config: DaemonConfig, state: Arc<AppState>, client: Option<Arc<client::Client>>) {
    let fetching = std::env::var("NIO_FETCH_ENABLED").ok().as_deref() != Some("0");
    let queue = std::env::var("NIO_DESKTOP_NOTIFY_FILE").map(PathBuf::from);
    loop {
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let remote = client.clone().filter(|client| client.active());
        let task = match (remote, &queue) {
            (Some(client), Ok(queue)) => Some(tokio::spawn(client.relay_notices(queue.clone()))),
            (Some(_), Err(_)) => None,
            (None, _) => fetching.then(|| {
                let scheduler = fetch::run_scheduler(config.clone(), state.clone(), cancel.clone());
                let publisher = mqtt::run(state.clone(), config.data_dir.clone());
                tokio::spawn(async move { tokio::join!(scheduler, publisher).0 })
            }),
        };
        match &client {
            Some(client) => client.changed().await,
            None => std::future::pending().await,
        }
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        workspace::triggers().wake();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use nio_auth::Brand;

    #[test]
    fn brand_names_choose_the_login_gateway() {
        for (name, brand, gateway) in [
            ("nio", Brand::Nio, "1100518"),
            ("unknown", Brand::Nio, "1100518"),
            ("乐道", Brand::Onvo, "1100173"),
            ("Firefly", Brand::Firefly, "1100512"),
            ("fy", Brand::Firefly, "1100512"),
            ("萤火虫", Brand::Firefly, "1100512"),
        ] {
            assert_eq!(brand_from_name(name), brand, "{name}");
            assert!(login::gateway_of(brand).ends_with(gateway), "{name}");
        }
    }
}
