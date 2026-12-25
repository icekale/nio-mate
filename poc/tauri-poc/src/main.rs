//! NIO Mate Phase 2 Tauri v2 POC core.
//!
//! Interactive mode (no POC_AUTOTEST): starts the loopback HTTP server (17659 or fallback) and
//! opens the main window at http://127.0.0.1:<port>/ — the control UI / login harness.
//! Autotest mode (POC_AUTOTEST=<mode>): runs a synthetic test without NIO credentials, prints a
//! single JSON result line to stdout, optionally writes evidence, and exits 0/1.

mod account;
mod autotest;
mod capability;
mod commands;
mod cookie;
mod login;
mod parse_web_login;
mod server;
mod state;
mod tray;
mod util;
mod webview_util;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::{Manager, RunEvent};

use crate::state::{AppState, LoginEvent};

/// While an autotest is running, closing the last window must not exit the app (Tauri exits by
/// default on ExitRequested with code None); the harness exits explicitly after emitting JSON.
static AUTOTEST_ACTIVE: AtomicBool = AtomicBool::new(false);

fn main() {
    let autotest_mode = std::env::var("POC_AUTOTEST")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let is_autotest = autotest_mode.is_some();
    if is_autotest {
        AUTOTEST_ACTIVE.store(true, Ordering::SeqCst);
    }

    let app = tauri::Builder::default()
        .manage(Arc::new(AppState::new()))
        .invoke_handler(tauri::generate_handler![
            commands::ping,
            commands::report_origin_test,
            commands::get_status,
            commands::login_start,
            commands::login_cancel,
            commands::inject_token,
            commands::clear_store,
        ])
        .on_window_event(|window, event| {
            let label = window.label();
            if label == tray::PANEL_LABEL {
                // Electron `win.on("blur", hide)` parity: losing focus hides the panel and sets
                // lastHiddenAt, which arms the 350 ms tray-click debounce.
                if let tauri::WindowEvent::Focused(false) = event {
                    let state = window.state::<Arc<AppState>>();
                    let hidden = state.panel.hide("window_focused_false");
                    eprintln!("[tray] panel WindowEvent::Focused(false) -> hide={hidden}");
                }
                return;
            }
            if let tauri::WindowEvent::Destroyed = event {
                let label = label.to_string();
                if label == "login-a" || label == "login-b" {
                    let state = window.state::<Arc<AppState>>();
                    if let Some(tx) = state.route_for(&label) {
                        let _ = tx.send(LoginEvent::WindowDestroyed { label });
                    }
                }
            }
        })
        .setup(move |app| {
            let state = app.state::<Arc<AppState>>().inner().clone();
            let handle = app.handle().clone();
            if let Some(mode) = autotest_mode.clone() {
                autotest::start(handle, state, mode);
            } else if let Err(e) = commands::start_interactive(&handle, &state) {
                eprintln!("[poc] failed to start interactive app: {e}");
                return Err(Box::new(std::io::Error::new(std::io::ErrorKind::Other, e)));
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(move |_handle, event| {
        if let RunEvent::ExitRequested { code, api, .. } = event {
            if code.is_none() && AUTOTEST_ACTIVE.load(Ordering::SeqCst) {
                api.prevent_exit();
            }
        }
    });
}
