mod accounts;
pub mod actions;
pub mod alert_rules;
mod announcements;
mod assisted_driving;
pub mod auto_backup;
pub mod blackbox;
pub mod car_images;
mod care_alerts;
pub mod change;
pub mod checkin;
pub mod client;
pub mod device_profile;
mod env_file;
mod expiring_swaps;
pub mod fetch;
pub mod fetch_log;
mod firefly_welfare;
mod free_swaps;
mod fuel_prices;
pub mod home_assistant;
pub mod login;
pub mod monthly_report;
pub mod mqtt;
mod nio_trips;
mod onvo_welfare;
pub mod persist;
pub mod place_alerts;
pub mod push;
pub mod quick_auth;
pub mod radio;
mod releases;
mod rent_bills;
mod repair_bills;
pub mod sign_card;
mod station_map;
mod stations;
pub mod stock_watch;
mod swap_payments;
mod terrain;
pub mod updates;
pub mod vehicle_alerts;
pub mod vehicle_extra;
pub mod vehicle_log;
mod weather;
pub mod welfare;
pub mod workspace;

use actions::DaemonActions;
use nio_api::{
    build_state_with_actions, router, AppState, SessionCore, SettleKeepers, StoreWorkspace,
};
use nio_auth::{Brand, Owner, SavedLogin, OWNER_FILE};
use nio_store::Store;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub port: u16,
    pub data_dir: PathBuf,
    pub keys_dir: PathBuf,
    pub web_dir: PathBuf,
    /// `NIO_WEB_PASSWORD`, see [`Owner::open`].
    pub web_password: String,
    pub profile: String,
    pub vehicle_id: String,
    /// Where logins are sent; tests use a local server.
    pub login_gateway: String,
    /// NIO, ONVO (乐道) or Firefly (萤火虫).
    pub brand: Brand,
}

impl DaemonConfig {
    pub fn from_env() -> Self {
        let env = |key: &str, fallback: &str| {
            std::env::var(key)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };
        let brand = Brand::from_name(&env("NIO_BRAND", "nio")).unwrap_or_default();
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

/// The last reading of a car, from its files.
fn cached_reading(
    db_dir: &Path,
    keeper: &str,
    login: &SavedLogin,
    vehicle_id: &str,
) -> Option<serde_json::Value> {
    let dir = vehicle_extra::resolve_extra_data_dir(db_dir, keeper, Some(vehicle_id));
    let read = |name: &str| -> Option<serde_json::Value> {
        serde_json::from_str(&std::fs::read_to_string(dir.join(name)).ok()?).ok()
    };
    let (meta, payload) = (read("last-fetch.json")?, read("vehicle.json")?);
    Some(serde_json::json!({
        "status": "ok",
        "at": meta["at"].as_i64().unwrap_or(0),
        "source": meta["source"].as_str().unwrap_or("status"),
        "stale": meta["ok"].as_bool() != Some(true),
        "cars": login.cars.len(),
        "reading": persist::reading_from_payload(&payload),
    }))
}

fn read_cached(db_dir: &Path, session: &mut SessionCore) {
    for login in session.logins() {
        let cars = login.cars.iter().map(|car| &car.id);
        for id in cars.chain(&login.vehicle_id).cloned().collect::<Vec<_>>() {
            let keeper = session.keeper(&login.profile, &id).to_string();
            if let Some(reading) = cached_reading(db_dir, &keeper, &login, &id) {
                session.set_reading(&keeper, &id, reading);
            }
        }
    }
}

/// Where the records of a car are is kept in the database next to them. With a connection of its own:
/// the session must not wait until a page has its answer.
fn keepers_in(db_dir: &Path) -> Result<SettleKeepers, String> {
    let store = Store::open_data_dir(db_dir).map_err(|err| err.to_string())?;
    let store = Mutex::new(store);
    Ok(Arc::new(move |profiles, listed, readers| {
        let store = store.lock().unwrap_or_else(|err| err.into_inner());
        let settled = store.settle_keepers(profiles, listed, readers, change::now_ms());
        settled.map_err(|err| err.to_string())
    }))
}

/// Builds the daemon state from an existing session (if any) and the SQLite store.
pub fn build_daemon_state(config: &DaemonConfig) -> Result<Arc<AppState>, String> {
    let session_file = config.data_dir.join("session.enc");
    let key_file = config.keys_dir.join("session.key");
    let mut session = SessionCore::open(&session_file, &key_file)?;
    read_car_pictures_soon(&mut session);
    // Recording goes on without them; the next start tries again.
    if let Err(err) = accounts::adopt_settings(config, session.settings_profile()) {
        eprintln!("[nio-mated] {err}");
    }
    let db_dir = config.data_dir.join("data");
    let store = Store::open_data_dir(&db_dir).map_err(|e| e.to_string())?;
    session.keep_records_with(keepers_in(&db_dir)?);
    let (profile, vehicle_id) = match session.shown(None) {
        Some(login) => {
            let car = login
                .vehicle_id
                .unwrap_or_else(|| config.vehicle_id.clone());
            (session.keeper(&login.profile, &car).to_string(), car)
        }
        None => (config.profile.clone(), config.vehicle_id.clone()),
    };
    if let Err(err) = persist::split_shared_vehicle_files(&store, &db_dir) {
        eprintln!("[nio-mated] 旧车况文件归位失败，原文件保留: {err}");
    }
    if let Err(err) = store.separate_upgrades_from_swaps() {
        eprintln!("[nio-mated] 误记为换电的升级改正失败: {err}");
    }
    if let Err(err) = store.correct_install_times() {
        eprintln!("[nio-mated] 车机升级时间改正失败: {err}");
    }
    if let Err(err) = store.rebuild_all_derived() {
        eprintln!("[nio-mated] 行程重算失败，保留已有行程: {err}");
    }
    if let Err(err) = store.keep_low_voltage_readings() {
        eprintln!("[nio-mated] 低压电瓶读数补录失败: {err}");
    }
    if let Err(err) = store.keep_discharge_readings() {
        eprintln!("[nio-mated] 对外放电读数补录失败: {err}");
    }
    // Also before the first check of the login, so that a car sold today keeps its name.
    for account in session.accounts() {
        actions::remember_cars(&store, &account.login, false, change::now_ms());
    }
    read_cached(&db_dir, &mut session);
    let inner = Arc::new(StoreWorkspace::new(store, profile.clone(), vehicle_id));
    let workspace = Arc::new(workspace::DaemonWorkspace::new_with_data_dir(
        inner,
        accounts::settings_file(&config.data_dir),
        config.data_dir.join("card-layout.json"),
        db_dir.clone(),
    ));
    let actions = Arc::new(DaemonActions::new(config));
    // The Mac app answers only its own Mac, so there is nobody to sign in.
    let owner = match updates::on_mac() {
        true => Owner::default(),
        false => Owner::open(config.data_dir.join(OWNER_FILE), &config.web_password),
    };
    let state =
        build_state_with_actions(session, owner, workspace, actions, &config.web_dir, &db_dir);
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
    for account in session.accounts().to_vec() {
        let cars = &account.login.cars;
        if !cars.is_empty() && cars.iter().all(|car| car.image.is_none()) {
            session.update(&account.login.account_key(), |account| account.next_at = 0);
        }
    }
}

/// Resolves when `app`, which started this process, is gone, also when it was killed and could not
/// stop it. Otherwise this one would go on reading and keep the port.
async fn app_gone(app: u32) {
    // 1 takes over when the app was gone before this process looked.
    while app != 1 && std::os::unix::process::parent_id() == app {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
}

/// The whole program. The Docker image runs it as `nio-mated`; the Mac app starts itself a second
/// time for it, so that both share one file.
#[tokio::main]
pub async fn serve() {
    if let Err(err) = run(DaemonConfig::from_env()).await {
        eprintln!("[nio-mated] {err}");
        std::process::exit(1);
    }
}

pub async fn run(config: DaemonConfig) -> Result<(), String> {
    let started_by = std::os::unix::process::parent_id();
    // Before anything of the old data is opened.
    auto_backup::finish_restore(&config)?;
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
    let updates = fetching.then(|| tokio::spawn(updates::run(config, client.clone())));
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
        // At once, as when the app stops it: returning would wait for the reading in progress.
        _ = app_gone(started_by), if desktop => std::process::exit(0),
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
                let backups = auto_backup::run(config.clone(), state.clone());
                tokio::spawn(async move { tokio::join!(scheduler, publisher, backups).0 })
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
            assert_eq!(Brand::from_name(name).unwrap_or_default(), brand, "{name}");
            assert!(login::gateway_of(brand).ends_with(gateway), "{name}");
        }
    }
}
