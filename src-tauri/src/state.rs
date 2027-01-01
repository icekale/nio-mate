//! Shared desktop state: local server port, the windows, the tray panel and the widgets.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

pub struct Inner {
    pub port: u16,
    pub web_dir: PathBuf,
    pub data_dir: PathBuf,
    pub quitting: AtomicBool,
}

pub struct AppState {
    pub app: OnceLock<AppHandle>,
    pub panel: crate::tray::PanelController,
    pub widget: crate::widget::WidgetController,
    pub radio_widget: crate::widget::WidgetController,
    /// What the widgets of the system show.
    pub system_widget: tokio::sync::Mutex<Option<Value>>,
    /// What the player in the panel reported last, for a widget opened later.
    pub radio: Mutex<Value>,
    pub inner: Mutex<Inner>,
    pub supervisor: Mutex<Option<std::sync::Arc<crate::supervisor::Supervisor>>>,
}

impl AppState {
    pub fn new(port: u16, web_dir: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            app: OnceLock::new(),
            panel: crate::tray::PanelController::new(),
            widget: Default::default(),
            radio_widget: Default::default(),
            system_widget: Default::default(),
            radio: Mutex::new(Value::Null),
            supervisor: Mutex::new(None),
            inner: Mutex::new(Inner {
                port,
                web_dir,
                data_dir,
                quitting: AtomicBool::new(false),
            }),
        }
    }

    pub fn port(&self) -> u16 {
        self.inner.lock().unwrap().port
    }

    pub fn data_dir(&self) -> PathBuf {
        self.inner.lock().unwrap().data_dir.clone()
    }

    fn tell_main(&self, script: &str) {
        if let Some(main) = self
            .app
            .get()
            .and_then(|app| app.get_webview_window("main"))
        {
            let _ = main.eval(script);
        }
    }

    /// Every window reads its data again. They are told instead of asking, so that nothing runs
    /// while nothing happens.
    pub fn data_updated(&self) {
        self.widget.refresh();
        self.panel
            .eval("window.nioTrayRefresh && window.nioTrayRefresh()");
        self.tell_main("window.nioDataUpdated && window.nioDataUpdated()");
    }

    /// The main window goes to a page, or does what a menu item says.
    pub fn send_command(&self, command: &str) {
        let command = json!(command);
        self.tell_main(&format!(
            "window.nioCommand && window.nioCommand({command})"
        ));
    }

    pub fn is_quitting(&self) -> bool {
        self.inner.lock().unwrap().quitting.load(Ordering::SeqCst)
    }

    pub fn set_quitting(&self, value: bool) {
        self.inner
            .lock()
            .unwrap()
            .quitting
            .store(value, Ordering::SeqCst);
    }
}
