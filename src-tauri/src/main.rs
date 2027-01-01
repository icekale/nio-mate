//! NIO Mate desktop shell (Tauri v2).
//!
//! The shell supervises a local `nio-mated` HTTP server (`127.0.0.1:<port>`) and then
//! loads the Vite-built React UI from that local origin. Electron-compatible
//! `window.nioAccount` / `window.nioTray` bridges are injected per window and backed by Tauri
//! commands; the login window and tray panel never receive business IPC.

mod autostart;
mod bridge;
mod commands;
mod fingerprint;
mod menu;
mod migration;
mod notifications;
mod single_instance;
mod state;
mod supervisor;
mod system_widget;
mod tray;
mod util;
mod widget;
mod window_state;
mod words;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use tauri::ipc::CapabilityBuilder;
use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::state::AppState;
use crate::supervisor::Supervisor;

const DEFAULT_CONFIG: &str = "# 蔚来看板 Mac 版配置\n\
NIO_VEHICLE_API_URL=\n\
NIO_VEHICLE_POLL_DRIVING_SEC=900\n\
NIO_VEHICLE_POLL_DAY_SEC=1800\n\
NIO_VEHICLE_POLL_NIGHT_SEC=3600\n\
NIO_CHANGE_POLL_INTERVAL=86400\n\
NIO_CHECKIN_AUTO=1\n\
NIO_CHECKIN_RANDOM=0\n\
NIO_RADIO_CHECKIN_AUTO=0\n\
NIO_WELFARE_AUTO_COMPENSATE=0\n\
NIO_WELFARE_AUTO_CLAIM=0\n\
NIO_WELFARE_AUTO_CLAIM_CENTER=0\n\
NIO_WELFARE_AUTO_BROWSE=0\n\
NIO_WELFARE_AUTO_DAILY=0\n\
NIO_MYSTERY_BOX_AUTO_OPEN=0\n\
NIO_LANDING_BOX_AUTO_OPEN=0\n\
NIO_GROUP_BOX_AUTO_RECEIVE=0\n\
NIO_ACTIVITY_AUTO_CHECKIN=0\n\
NIO_TRAY_DISPLAY=soc,range\n\
NIO_VEHICLE_ACCESS_TOKEN=\n\
NIO_CHANGE_ACCESS_TOKEN=\n";

fn ensure_config_file(data_dir: &Path) {
    let env_file = data_dir.join("config.env");
    if env_file.exists() {
        return;
    }
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(&env_file, DEFAULT_CONFIG);
}

fn fmt_number(value: Option<f64>) -> Option<String> {
    let value = value?;
    if !value.is_finite() {
        return None;
    }
    if value.fract() == 0.0 {
        Some(format!("{}", value as i64))
    } else {
        Some(format!("{value:.1}"))
    }
}

/// Port of `src/lib/tray-display.ts::buildTrayTitle` for the menu-bar title, from `/api/tray`.
/// Empty without data, which leaves only the icon.
fn build_tray_title(tray: &serde_json::Value) -> String {
    let num = |key: &str| tray["vehicle"][key].as_f64();
    let soc = num("soc");
    let range = num("range");
    let actual = num("actualRange");
    let state = num("vehicleState");
    let mileage = num("mileage");
    let orders = tray["orders"].as_u64();
    let display = tray["display"].as_str().filter(|text| !text.is_empty());
    let display = display.unwrap_or("soc,range");
    let mut parts = Vec::new();
    for field in display.split(',').map(str::trim) {
        match field {
            "soc" => {
                if let Some(v) = fmt_number(soc) {
                    parts.push(format!("{v}%"));
                }
            }
            "range" => {
                if let Some(v) = fmt_number(range) {
                    parts.push(format!("{v}km"));
                }
            }
            "actual_range" => {
                if let Some(v) = fmt_number(actual) {
                    parts.push(format!("{v}km"));
                }
            }
            "vehicle_state" => {
                if let Some(v) = state {
                    // NIO may keep reporting 3 for a parked car that does not charge.
                    let idle = v == 3.0 && num("chargeState").is_some_and(|charge| charge != 1.0);
                    let label = match if idle { 2 } else { v as i64 } {
                        0 => "未知",
                        1 => "行驶中",
                        2 => "已驻车",
                        3 => "充电中",
                        4 => "换电中",
                        _ => "状态",
                    };
                    parts.push(words::say(label));
                }
            }
            "mileage" => {
                if let Some(v) = fmt_number(mileage) {
                    parts.push(format!("{v}km"));
                }
            }
            "orders" => {
                if let Some(v) = orders {
                    parts.push(match words::in_english() {
                        true => format!("{v} orders"),
                        false => format!("{v}单"),
                    });
                }
            }
            _ => {}
        }
    }
    parts.join(" · ")
}

/// When the login, the settings and every car's latest results were last written.
fn watched_files(data_dir: &Path) -> Vec<(PathBuf, std::time::SystemTime)> {
    let children = |dir: PathBuf| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
    };
    let profiles = data_dir.join("profiles");
    let switches = children(profiles.clone()).map(|profile| profile.join("account.env"));
    let cars = children(profiles).flat_map(children);
    let mut files: Vec<_> = cars
        .flat_map(|car| {
            ["last-fetch.json", "vehicle.json", "last-fetch-change.json"].map(|name| car.join(name))
        })
        .chain(["session.enc", "config.env"].map(|name| data_dir.join(name)))
        .chain(switches)
        .filter_map(|path| {
            let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
            Some((path, modified))
        })
        .collect();
    files.sort();
    files
}

/// Tells the windows to load again when a car was read or something changed, here or on the
/// server this app is connected to, and keeps the menu-bar title current.
fn spawn_watchers(app: tauri::AppHandle, state: Arc<AppState>, data_dir: PathBuf) {
    std::thread::spawn(move || {
        let mut last = watched_files(&data_dir);
        let mut last_title = String::new();
        let mut last_read = serde_json::Value::Null;
        let mut last_refresh = Instant::now() - Duration::from_secs(60);
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let now = watched_files(&data_dir);
            let changed = now != last;
            last = now;
            if !changed && last_refresh.elapsed() < Duration::from_secs(30) {
                continue;
            }
            last_refresh = Instant::now();
            widget::keep_on_screen(&app);
            let tray = tauri::async_runtime::block_on(bridge::get_json(&state, "/api/tray"));
            let tray = tray.unwrap_or_default();
            let read = json!([tray["account"], tray["vehicle"]["at"]]);
            if changed || read != last_read {
                state.data_updated();
            }
            last_read = read;
            let title = build_tray_title(&tray);
            if title != last_title {
                if let Some(tray) = state.panel.tray() {
                    let _ = tray.set_title(Some(&title));
                }
                last_title = title;
            }
        }
    });
}

fn monitor_work_areas(app: &tauri::AppHandle) -> Vec<window_state::WorkArea> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let area = m.work_area();
            window_state::WorkArea {
                x: area.position.x,
                y: area.position.y,
                width: area.size.width as i32,
                height: area.size.height as i32,
            }
        })
        .collect()
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        tray::end_unseen(app, &window);
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Lets the pages save files they generate (backup, CSV) to the Downloads folder and shows the
/// result in Finder. WKWebView drops downloads that nobody handles, and does not report the path
/// when one finishes, so it is remembered here.
fn save_export(event: DownloadEvent<'_>, saved: &Mutex<Option<PathBuf>>) -> bool {
    match event {
        DownloadEvent::Requested { url, destination } => {
            let own = url.scheme() == "blob";
            if own {
                *saved.lock().unwrap() = Some(destination.clone());
            }
            own
        }
        DownloadEvent::Finished { success, .. } => {
            let path = saved.lock().unwrap().take();
            match path.filter(|_| success) {
                Some(path) => {
                    let _ = std::process::Command::new("open")
                        .arg("-R")
                        .arg(path)
                        .spawn();
                }
                None => eprintln!("[desktop] 导出文件保存失败"),
            }
            true
        }
        _ => false,
    }
}

fn create_main_window(app: &tauri::AppHandle, state: &AppState, show: bool) -> Result<(), String> {
    let port = state.port();
    let data_dir = state.data_dir();
    let saved = window_state::load_window_state(&data_dir.join("window-state.json"));
    let placement = window_state::clamp_window_bounds(saved, &monitor_work_areas(app));
    let url: tauri::Url = format!("http://127.0.0.1:{port}/")
        .parse()
        .map_err(|e| format!("invalid main url: {e}"))?;
    let export = Mutex::new(None);
    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url.clone()))
        .title("NIO Mate")
        .inner_size(placement.width as f64, placement.height as f64)
        .min_inner_size(960.0, 640.0)
        .initialization_script(include_str!("shim_account.js"))
        .on_navigation(move |target| {
            target.scheme() == "http"
                && target.host_str() == Some("127.0.0.1")
                && target.port() == Some(port)
        })
        .on_new_window(|url, _feature| {
            if matches!(url.scheme(), "http" | "https") {
                let _ = std::process::Command::new("open").arg(url.as_str()).spawn();
            }
            NewWindowResponse::Deny
        })
        .on_download(move |_webview, event| save_export(event, &export))
        .visible(false);
    if let (Some(x), Some(y)) = (placement.x, placement.y) {
        builder = builder.position(x as f64, y as f64);
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }
    let window = builder
        .build()
        .map_err(|e| format!("build main window: {e}"))?;
    if show {
        window.show().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some(supervisor::SERVE) {
        return nio_mated::serve();
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::account_status,
            commands::account_login,
            commands::account_refresh,
            commands::account_vehicles,
            commands::account_select,
            commands::account_logout,
            commands::account_rename,
            commands::account_send_code,
            commands::account_native_login,
            commands::tray_invoke,
            commands::radio_shown,
            commands::smoke_report,
        ])
        .menu(menu::build_menu)
        .on_menu_event(menu::handle_menu_event)
        .on_window_event(|window, event| {
            let label = window.label().to_string();
            if label == "panel" {
                if let WindowEvent::Focused(false) = event {
                    let state = window.state::<Arc<AppState>>();
                    state.panel.hide("window_focused_false");
                }
                return;
            }
            if label != "main" {
                return;
            }
            let state = window.state::<Arc<AppState>>();
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    if !state.is_quitting() {
                        api.prevent_close();
                        let _ = window.hide();
                        crate::notify_hidden(window.app_handle());
                    }
                }
                WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                    let Ok(position) = window.outer_position() else {
                        return;
                    };
                    let Ok(size) = window.outer_size() else {
                        return;
                    };
                    if size.width == 0 || size.height == 0 {
                        return;
                    }
                    let bounds = window_state::WindowBounds {
                        x: position.x,
                        y: position.y,
                        width: size.width as i32,
                        height: size.height as i32,
                    };
                    let _ = window_state::save_window_state(
                        &state.data_dir().join("window-state.json"),
                        bounds,
                    );
                }
                _ => {}
            }
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = std::env::var("NIO_DESKTOP_DATA_DIR")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .map(PathBuf::from)
                .map(Ok)
                .unwrap_or_else(|| app.path().app_data_dir())
                .map_err(|e| format!("resolve app data dir: {e}"))?;
            std::fs::create_dir_all(&data_dir)?;
            let skip = std::env::var("NIO_SKIP_LEGACY_MIGRATION").ok().as_deref() == Some("1");
            let report = migration::migrate_legacy(&data_dir, skip);
            if let Some(source) = &report.source {
                eprintln!(
                    "[desktop] migrated from {source}: {} items, session_converted={} error={:?}",
                    report.imported.len(),
                    report.session_converted,
                    report.error
                );
            }
            ensure_config_file(&data_dir);

            let listener = match single_instance::try_acquire(&data_dir)? {
                Some(listener) => listener,
                None => {
                    app.handle().exit(0);
                    return Ok(());
                }
            };

            // Ready before `nio-mated` starts, which may ask right away.
            let fingerprints = fingerprint::bind(&data_dir);
            let supervisor = Supervisor::start(&data_dir)?;
            let port = supervisor.port;
            let web_dir = supervisor.web_dir.clone();
            let watched = handle.clone();
            supervisor.watch(Duration::from_secs(2), move || notify_stopped(&watched));
            let state = Arc::new(AppState::new(port, web_dir, data_dir.clone()));
            let _ = state.app.set(handle.clone());
            *state.supervisor.lock().unwrap() = Some(supervisor);
            app.manage(state.clone());

            let capability = CapabilityBuilder::new("local-origin")
                .local(false)
                .remote(format!("http://127.0.0.1:{port}"))
                .window("main")
                .window("panel")
                .window(widget::Kind::Cars.label())
                .window(widget::Kind::Radio.label())
                .permission("core:default")
                .permission("default");
            app.add_capability(capability)
                .map_err(|e| format!("add runtime capability: {e}"))?;

            let (tray_info, native_info) = tray::setup_tray_and_panel(&handle, &state, port)
                .map_err(|e| format!("setup tray/panel: {e}"))?;
            eprintln!(
                "[desktop] tray/panel ready: icon_template={} vibrancy={} level={}",
                tray_info.icon_template, native_info.vibrancy_applied, native_info.level
            );

            let start_hidden = std::env::args().any(|arg| arg == "--hidden");
            create_main_window(&handle, &state, !start_hidden)?;
            for label in ["panel", "main"] {
                if let Some(window) = handle.get_webview_window(label) {
                    tray::show_once_unseen(&handle, &window);
                }
            }

            let show_handle = handle.clone();
            single_instance::listen(listener, move || show_main_window(&show_handle));
            widget::setup(&handle);
            commands::open_clicked_car(&handle);
            spawn_watchers(handle.clone(), state.clone(), data_dir.clone());
            match fingerprints {
                Ok(listener) => fingerprint::listen(handle.clone(), listener),
                Err(err) => eprintln!("[desktop] 盲盒指纹不可用: {err}"),
            }
            notifications::spawn_poller(handle.clone(), state.clone());
            if std::env::var("NIO_DESKTOP_SMOKE").ok().as_deref() == Some("1") {
                spawn_smoke(&handle);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building NIO Mate desktop");

    app.run(|app_handle, event| match event {
        RunEvent::ExitRequested { .. } => {
            if let Some(state) = app_handle.try_state::<Arc<AppState>>() {
                state.set_quitting(true);
                if let Some(supervisor) = state.supervisor.lock().unwrap().take() {
                    supervisor.stop();
                }
            }
        }
        RunEvent::Exit => {
            if let Some(state) = app_handle.try_state::<Arc<AppState>>() {
                if let Some(supervisor) = state.supervisor.lock().unwrap().take() {
                    supervisor.stop();
                }
            }
        }
        RunEvent::Reopen { .. } => show_main_window(app_handle),
        RunEvent::Opened { urls } => {
            if let Some(id) = urls.iter().find_map(system_widget::clicked_car) {
                commands::open_car(app_handle, id);
            }
        }
        _ => {}
    });
}

/// The backend keeps ending, so nothing is recorded.
fn notify_stopped(app: &tauri::AppHandle) {
    use tauri_plugin_notification::NotificationExt;
    let _ = app
        .notification()
        .builder()
        .title(words::say("NIO Mate 暂时没有在记录"))
        .body(words::say(
            "后台程序多次启动失败，应用会每分钟再试一次。如果一直不恢复，请退出后重新打开。",
        ))
        .show();
}

/// Hidden-to-tray notification (no click callback; ADR 0013 accepted degradation).
pub fn notify_hidden(app: &tauri::AppHandle) {
    use tauri_plugin_notification::NotificationExt;
    static NOTIFIED: AtomicBool = AtomicBool::new(false);
    if NOTIFIED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = app
        .notification()
        .builder()
        .title("NIO Mate")
        .body(words::say(
            "窗口已隐藏，应用仍在菜单栏运行。点击菜单栏图标可重新打开。",
        ))
        .show();
}

fn spawn_smoke(app: &tauri::AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(6));
        let mut script = r#"(function(){
          var report = function (v) { return window.__TAURI_INTERNALS__.invoke('smoke_report', { value: v }); };
          var info = { href: location.href, hasAccount: !!window.nioAccount, hasTray: !!window.nioTray, title: document.title, text: (document.body && document.body.innerText || '').slice(0, 160) };
          Promise.resolve(window.nioAccount ? window.nioAccount.status() : null)
            .then(function (status) { info.status = status; return report(info); })
            .catch(function (err) { info.error = String(err); return report(info); });
        })();"#.to_string();
        let refresh = std::env::var("NIO_DESKTOP_SMOKE_REFRESH").ok().as_deref() == Some("1");
        if refresh {
            script = r#"(function(){
              var report = function (v) { return window.__TAURI_INTERNALS__.invoke('smoke_report', { value: v }); };
              window.nioAccount.refresh()
                .then(function (status) { return report({ refresh: status }); })
                .catch(function (err) { return report({ refreshError: String(err) }); });
            })();"#.to_string();
        }
        if let Some(main) = app.get_webview_window("main") {
            let _ = main.eval(script);
        }
        if let Some(panel) = app.get_webview_window("panel") {
            let panel_script = r#"(function(){
              return window.__TAURI_INTERNALS__.invoke('smoke_report', { value: { panel: true, hasTray: !!window.nioTray, hasAccount: !!window.nioAccount, href: location.href, text: (document.body && document.body.innerText || '').slice(0, 120) } });
            })();"#;
            let _ = panel.eval(panel_script);
        }
        std::thread::sleep(Duration::from_secs(if refresh { 38 } else { 4 }));
        app.exit(0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_keeps_its_own_icon_and_notification_name() {
        assert!(!tauri::is_dev());
    }

    #[test]
    fn the_menu_bar_shows_only_the_icon_without_data() {
        assert_eq!(build_tray_title(&json!({})), "");
        let tray = json!({ "vehicle": { "soc": 72, "range": 433 } });
        assert_eq!(build_tray_title(&tray), "72% · 433km");
    }

    #[test]
    fn a_new_sample_of_any_car_is_noticed() {
        let root = std::env::temp_dir().join(format!("nio-watch-{}", std::process::id()));
        let car = root.join("profiles/account/car");
        std::fs::create_dir_all(&car).unwrap();
        let before = watched_files(&root);
        std::fs::write(car.join("last-fetch.json"), "{}").unwrap();
        assert_ne!(watched_files(&root), before);
        std::fs::remove_dir_all(root).unwrap();
    }
}
