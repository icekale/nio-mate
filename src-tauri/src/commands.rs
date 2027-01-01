//! Tauri commands exposed to the local-origin main window and tray panel shims.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, State, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::bridge::{self, AccountStatus};
use crate::state::AppState;
use crate::tray::PanelChoices;
use crate::widget::Kind;

fn check_window(window: &WebviewWindow, state: &AppState, allowed: &[&str]) -> Result<(), String> {
    if !allowed.contains(&window.label()) {
        return Err("请从看板操作".into());
    }
    let origin = bridge::origin(state);
    let url = window.url().map_err(|e| e.to_string())?;
    let actual = format!("{}://{}", url.scheme(), url.host_str().unwrap_or(""));
    let port = url.port_or_known_default();
    let expected_port = origin
        .rsplit(':')
        .next()
        .and_then(|p| p.parse::<u16>().ok());
    if url.scheme() != "http" || url.host_str() != Some("127.0.0.1") || port != expected_port {
        return Err("请从看板操作".into());
    }
    let _ = actual;
    Ok(())
}

#[tauri::command]
pub async fn app_info(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let state = state.inner().clone();
    check_window(&window, &state, &["main", "panel"])?;
    let inner = state.inner.lock().unwrap();
    Ok(json!({
        "identifier": "local.niomate.app",
        "productName": "NIO Mate",
        "version": env!("CARGO_PKG_VERSION"),
        "port": inner.port,
        "dataDir": inner.data_dir.to_string_lossy(),
        "webDir": inner.web_dir.to_string_lossy(),
        "platform": std::env::consts::OS,
    }))
}

async fn service_state(state: &State<'_, Arc<AppState>>) -> Arc<AppState> {
    state.inner().clone()
}

#[tauri::command]
pub async fn account_status(state: State<'_, Arc<AppState>>) -> Result<AccountStatus, String> {
    let state = service_state(&state).await;
    Ok(bridge::status(&state).await?.status)
}

#[tauri::command]
pub async fn account_send_code(
    state: State<'_, Arc<AppState>>,
    input: Value,
) -> Result<Value, String> {
    let state = service_state(&state).await;
    bridge::post_json(&state, "/api/login/code", Some(input), &[]).await
}

/// The account a command is about; without one it is the account of the shown car.
fn named(account: &Option<String>) -> Vec<(&str, &str)> {
    let account = account.as_deref().map(|key| ("x-account", key));
    account.into_iter().collect()
}

async fn wait_for_idle_note(state: &AppState) -> Result<(AccountStatus, String), String> {
    let body = bridge::wait_idle(state, Duration::from_secs(150)).await?;
    let translated = bridge::translate_session(&body);
    let notice = body
        .get("notice")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok((translated.status, notice))
}

#[tauri::command]
pub async fn account_native_login(
    state: State<'_, Arc<AppState>>,
    input: Value,
) -> Result<AccountStatus, String> {
    let state = service_state(&state).await;
    bridge::post_json(&state, "/api/login/native", Some(input), &[]).await?;
    let (status, notice) = wait_for_idle_note(&state).await?;
    if !notice.is_empty() {
        return Err(notice);
    }
    Ok(status)
}

#[tauri::command]
pub async fn account_refresh(
    state: State<'_, Arc<AppState>>,
    account: Option<String>,
) -> Result<AccountStatus, String> {
    let state = service_state(&state).await;
    bridge::post_json(&state, "/api/renew", None, &named(&account)).await?;
    let (status, notice) = wait_for_idle_note(&state).await?;
    if !notice.is_empty() {
        return Err(notice);
    }
    Ok(status)
}

#[tauri::command]
pub async fn account_vehicles(state: State<'_, Arc<AppState>>) -> Result<AccountStatus, String> {
    let state = service_state(&state).await;
    bridge::post_json(&state, "/api/verify", None, &[]).await?;
    let (status, notice) = wait_for_idle_note(&state).await?;
    if !notice.is_empty() {
        return Err(notice);
    }
    Ok(status)
}

#[tauri::command]
pub async fn account_select(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<AccountStatus, String> {
    let state = service_state(&state).await;
    let translated = bridge::status(&state).await?;
    let key = translated
        .keys
        .get(&id)
        .cloned()
        .ok_or_else(|| "请登录后选择账号下的车辆".to_string())?;
    bridge::post_json(&state, "/api/select", None, &[("x-vehicle", key.as_str())]).await?;
    let (status, notice) = wait_for_idle_note(&state).await?;
    if !notice.is_empty() && !status.logged_in {
        return Err(notice);
    }
    Ok(status)
}

#[tauri::command]
pub async fn account_logout(
    state: State<'_, Arc<AppState>>,
    account: Option<String>,
    forget: Option<bool>,
) -> Result<AccountStatus, String> {
    let state = service_state(&state).await;
    let (account, body) = (named(&account), json!({ "forget": forget == Some(true) }));
    let body = bridge::post_json(&state, "/api/logout", Some(body), &account).await?;
    Ok(bridge::translate_session(&body).status)
}

#[tauri::command]
pub async fn account_rename(
    state: State<'_, Arc<AppState>>,
    account: String,
    name: String,
) -> Result<AccountStatus, String> {
    let state = service_state(&state).await;
    let (account, body) = (Some(account), json!({ "name": name }));
    let body = bridge::post_json(&state, "/api/account-name", Some(body), &named(&account)).await?;
    Ok(bridge::translate_session(&body).status)
}

#[tauri::command]
pub async fn account_login(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<AccountStatus, String> {
    let state = service_state(&state).await;
    if let Some(existing) = app.get_webview_window("login") {
        let _ = existing.close();
    }
    let url: Url = format!("{}/login.html", bridge::origin(&state))
        .parse()
        .map_err(|e| format!("invalid login url: {e}"))?;
    let origin = bridge::origin(&state);
    let window = WebviewWindowBuilder::new(&app, "login", WebviewUrl::External(url))
        .title(crate::words::say("登录 NIO 账号"))
        .inner_size(560.0, 760.0)
        .min_inner_size(420.0, 560.0)
        .on_navigation(move |u| {
            u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && {
                let expected: Option<u16> = origin.rsplit(':').next().and_then(|p| p.parse().ok());
                u.port() == expected
            }
        })
        .on_new_window(|_url, _feature| NewWindowResponse::Deny)
        .build()
        .map_err(|e| format!("无法打开登录窗口: {e}"))?;

    let started = Instant::now();
    loop {
        if app.get_webview_window("login").is_none() {
            return Err("已取消登录".into());
        }
        let done = window
            .url()
            .map(|url| url.query().unwrap_or("").contains("done=1"))
            .unwrap_or(false);
        if done {
            let body = bridge::get_json(&state, "/api/session").await?;
            let translated = bridge::translate_session(&body);
            if translated.status.logged_in {
                let _ = window.close();
                return Ok(translated.status);
            }
            let notice = body
                .get("notice")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let _ = window.close();
            return Err(if notice.is_empty() {
                "登录未完成，请重试".into()
            } else {
                notice
            });
        }
        if started.elapsed() > Duration::from_secs(300) {
            let _ = window.close();
            return Err("登录超时，请重试".into());
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
}

/// The account a check-in is for; without one the service picks that of the shown car.
fn named_account(payload: &Option<Value>) -> Option<(&str, &str)> {
    let key = payload.as_ref().and_then(Value::as_str);
    key.map(|key| ("x-account", key))
}

async fn select_car(state: &AppState, id: &str) -> Result<(), String> {
    let translated = bridge::status(state).await?;
    let key = translated.keys.get(id).ok_or("车辆不存在")?;
    bridge::post_json(state, "/api/select", None, &[("x-vehicle", key.as_str())]).await?;
    bridge::wait_idle(state, Duration::from_secs(60)).await?;
    Ok(())
}

/// The car whose widget started the app: macOS says so before there is a service to ask.
static CLICKED: Mutex<Option<String>> = Mutex::new(None);

/// Shows the main window with the car that was clicked in a widget of the system.
pub fn open_car(app: &AppHandle, id: String) {
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        *CLICKED.lock().unwrap() = Some(id);
        return;
    };
    let state = state.inner().clone();
    crate::show_main_window(app);
    tauri::async_runtime::spawn(async move {
        let current = bridge::status(&state).await.ok();
        if current.and_then(|now| now.status.vehicle_id).as_ref() == Some(&id) {
            return;
        }
        if let Err(err) = select_car(&state, &id).await {
            eprintln!("[desktop] 切换车辆失败: {err}");
        }
        state.data_updated();
    });
}

/// Called once the app is ready.
pub fn open_clicked_car(app: &AppHandle) {
    let clicked = CLICKED.lock().unwrap().take();
    if let Some(id) = clicked {
        open_car(app, id);
    }
}

#[tauri::command]
pub async fn tray_invoke(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    action: String,
    payload: Option<Value>,
) -> Result<Value, String> {
    let state = service_state(&state).await;
    check_window(&window, &state, &["panel", "widget", "radio-widget"])?;
    let widget = Kind::of(window.label());
    if let Some(kind) = widget {
        if let Some(result) = crate::widget::invoke(&app, kind, &window, &action, &payload) {
            return result;
        }
    }
    match action.as_str() {
        "close" => {
            state.panel.hide("tray_close");
            Ok(json!({"ok": true}))
        }
        "open" => {
            state.panel.hide("tray_open");
            crate::show_main_window(&app);
            if let Some(page) = payload.as_ref().and_then(Value::as_str) {
                state.send_command(page);
            }
            Ok(json!({"ok": true}))
        }
        "quit" => {
            state.set_quitting(true);
            app.exit(0);
            Ok(json!({"ok": true}))
        }
        "resize" => {
            if let (Some(height), Some(panel)) = (
                payload.as_ref().and_then(Value::as_f64),
                state.panel.window(),
            ) {
                crate::tray::resize_panel(&panel, height)?;
            }
            Ok(json!({"ok": true}))
        }
        "show-all" => {
            let all = payload.as_ref().and_then(Value::as_bool) == Some(true);
            let dir = state.data_dir();
            let choices = PanelChoices {
                all,
                ..PanelChoices::load(&dir)
            };
            action_result(choices.save(&dir))
        }
        // The widget has no player of its own: the panel, which is always there, plays.
        "radio" => {
            let command = payload.and_then(|given| serde_json::from_value(given).ok());
            let Some::<RadioCommand>(command) = command else {
                return Ok(json!({"ok": false, "error": "电台操作无效"}));
            };
            let command = serde_json::to_string(&command).unwrap_or_default();
            state.panel.eval(&format!(
                "window.nioRadioDo && window.nioRadioDo({command})"
            ));
            Ok(json!({"ok": true}))
        }
        "radio-state" if widget.is_none() => {
            let now = payload.unwrap_or_default();
            state.radio_widget.eval(&format!(
                "window.nioRadioTell && window.nioRadioTell({now})"
            ));
            *state.radio.lock().unwrap() = now;
            Ok(json!({"ok": true}))
        }
        "system-widget" if widget.is_none() => {
            let board = payload.unwrap_or_default();
            action_result(crate::system_widget::update(&state, board).await)
        }
        "radio-open" => {
            state.panel.hide("radio_open");
            open_radio();
            Ok(json!({"ok": true}))
        }
        "refresh" => {
            let result = bridge::post_json(&state, "/api/fetch-now", None, &[]).await;
            state.data_updated();
            action_result(result.map(|_| ()))
        }
        "checkin" => {
            let mut headers = vec![("x-nio-checkin", "submit")];
            headers.extend(named_account(&payload));
            let result = bridge::post_json(&state, "/api/fetch-checkin", None, &headers).await;
            state.data_updated();
            action_result(result.map(|_| ()))
        }
        "welfare" => {
            let headers: Vec<_> = named_account(&payload).into_iter().collect();
            let result = bridge::post_json(&state, "/api/welfare/refresh", None, &headers).await;
            state.data_updated();
            action_result(result.map(|_| ()))
        }
        "select" => {
            let Some(id) = payload.as_ref().and_then(Value::as_str) else {
                return Ok(json!({"ok": false, "error": "车辆参数无效"}));
            };
            let result = select_car(&state, id).await;
            state.data_updated();
            action_result(result)
        }
        other => Ok(json!({"ok": false, "error": format!("未知操作: {other}")})),
    }
}

/// What the radio widget may ask of the player (`RadioCommand` in `src/lib/radio.ts`).
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum RadioCommand {
    Toggle,
    Next,
    Play { id: String },
    Seek { to: f64 },
    Skip { by: f64 },
}

/// The full player in the browser.
pub fn open_radio() {
    let _ = std::process::Command::new("open")
        .arg("https://nio.k4le.top/")
        .spawn();
}

/// Where NIO Radio is shown; with `place` and `on` that is changed first.
#[tauri::command]
pub async fn radio_shown(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    place: Option<String>,
    on: Option<bool>,
) -> Result<Value, String> {
    let state = service_state(&state).await;
    check_window(&window, &state, &["main"])?;
    match (place.as_deref(), on) {
        (Some("panel"), Some(radio)) => {
            let dir = state.data_dir();
            let choices = PanelChoices {
                radio,
                ..PanelChoices::load(&dir)
            };
            choices.save(&dir)?;
            state.panel.tell_radio(&state);
        }
        (Some("widget"), Some(on)) => {
            // On the main thread, so that the window is known before its page asks for a place.
            let handle = app.clone();
            crate::tray::run_on_main_sync(&app, move || {
                crate::widget::set_on(&handle, Kind::Radio, on)
            })?;
        }
        _ => {}
    }
    Ok(crate::tray::radio_shown(&state))
}

fn action_result(result: Result<(), String>) -> Result<Value, String> {
    Ok(match result {
        Ok(()) => json!({"ok": true}),
        Err(error) => json!({"ok": false, "error": error}),
    })
}

/// Desktop smoke-test reporter (used only when NIO_DESKTOP_SMOKE=1).
#[tauri::command]
pub async fn smoke_report(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    value: Value,
) -> Result<(), String> {
    let state = state.inner().clone();
    check_window(
        &window,
        &state,
        &["main", "panel", "widget", "radio-widget"],
    )?;
    eprintln!("[desktop-smoke] {} {}", window.label(), value);
    Ok(())
}
