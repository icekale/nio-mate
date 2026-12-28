//! Shared desktop state: local server port, bridge event queues, the tray panel and the widgets.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::Value;

pub struct Inner {
    pub port: u16,
    pub web_dir: PathBuf,
    pub data_dir: PathBuf,
    pub main_events: VecDeque<Value>,
    pub tray_events: VecDeque<Value>,
    pub quitting: AtomicBool,
}

pub struct AppState {
    pub panel: crate::tray::PanelController,
    pub widget: crate::widget::WidgetController,
    pub radio_widget: crate::widget::WidgetController,
    /// What the player in the panel reported last, for a widget opened later.
    pub radio: Mutex<Value>,
    pub inner: Mutex<Inner>,
    pub supervisor: Mutex<Option<std::sync::Arc<crate::supervisor::Supervisor>>>,
}

impl AppState {
    pub fn new(port: u16, web_dir: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            panel: crate::tray::PanelController::new(),
            widget: Default::default(),
            radio_widget: Default::default(),
            radio: Mutex::new(Value::Null),
            supervisor: Mutex::new(None),
            inner: Mutex::new(Inner {
                port,
                web_dir,
                data_dir,
                main_events: VecDeque::new(),
                tray_events: VecDeque::new(),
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

    pub fn push_main_event(&self, event: Value) {
        let mut inner = self.inner.lock().unwrap();
        inner.main_events.push_back(event);
        while inner.main_events.len() > 200 {
            inner.main_events.pop_front();
        }
    }

    /// For the menu-bar panel, which asks for its events; the widget is told right away.
    pub fn push_tray_event(&self, event: Value) {
        self.widget.refresh();
        let mut inner = self.inner.lock().unwrap();
        inner.tray_events.push_back(event);
        while inner.tray_events.len() > 50 {
            inner.tray_events.pop_front();
        }
    }

    pub fn take_events(&self, scope: &str) -> Vec<Value> {
        let mut inner = self.inner.lock().unwrap();
        let queue = if scope == "tray" {
            &mut inner.tray_events
        } else {
            &mut inner.main_events
        };
        queue.drain(..).collect()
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
