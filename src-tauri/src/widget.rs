//! Desktop widgets: small windows that stay on the desktop, above the icons and below every other
//! window. One shows the cars, one controls NIO Radio; each has its own switch and place. They
//! belong to this app instead of WidgetKit, because macOS 27 registered an ad-hoc signed widget
//! extension but never loaded it, and this app has no Apple signature.
//!
//! `<data_dir>/widget.json` and `radio-widget.json` keep whether it is on, where the user put it,
//! which car it shows and how large. The pages (`src/DesktopWidget.tsx`, `src/RadioWidget.tsx`)
//! cannot keep that themselves: their storage belongs to the port, which changes when 17659 is
//! taken.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen, NSWindow, NSWindowCollectionBehavior};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::menu::{CheckMenuItem, CheckMenuItemBuilder, ContextMenu, MenuBuilder, MenuItemKind};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

use crate::state::AppState;
use crate::tray::{ns_window_ptr, run_on_main_sync, VIBRANCY_RADIUS};

/// Distance from the top left corner of the screen until the user moves the widget.
const MARGIN: f64 = 20.0;
const SMALL: f64 = 170.0;
const DESKTOP_ICON_LEVEL_KEY: i32 = 18;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowLevelForKey(key: i32) -> i32;
}

/// Points in AppKit's coordinates, where y grows upwards: the left and the top edge.
type Corner = (f64, f64);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    on: bool,
    corner: Option<Corner>,
    /// `current`, `all` or the id of a car; for the radio `player` without the list of programmes.
    shows: Option<String>,
    /// One car in the medium size instead of the small one. All cars always take the medium size.
    medium: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Cars,
    Radio,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Cars, Kind::Radio];

    /// The label of the window, and what the ids of its menu items start with.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Cars => "widget",
            Kind::Radio => "radio-widget",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Cars => "桌面小组件",
            Kind::Radio => "NIO Radio 小组件",
        }
    }

    /// The top edge until the user moves it: the radio starts below the cars.
    fn first_top(self) -> f64 {
        match self {
            Kind::Cars => MARGIN,
            Kind::Radio => MARGIN + SMALL + MARGIN,
        }
    }

    pub fn of(label: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.label() == label)
    }

    fn toggle_id(self) -> String {
        format!("{}:toggle", self.label())
    }

    fn controller(self, state: &AppState) -> &WidgetController {
        match self {
            Kind::Cars => &state.widget,
            Kind::Radio => &state.radio_widget,
        }
    }
}

#[derive(Default)]
pub struct WidgetController {
    window: Mutex<Option<WebviewWindow>>,
    /// The same switch in the menu-bar menu and in the 显示 menu.
    checks: Mutex<Vec<CheckMenuItem<tauri::Wry>>>,
}

impl WidgetController {
    pub fn add_check(&self, item: CheckMenuItem<tauri::Wry>) {
        self.checks.lock().unwrap().push(item);
    }

    pub fn refresh(&self) {
        self.eval("window.nioTrayRefresh && window.nioTrayRefresh()");
    }

    pub fn eval(&self, script: &str) {
        if let Some(window) = self.window.lock().unwrap().as_ref() {
            let _ = window.eval(script);
        }
    }
}

pub fn menu_item(app: &AppHandle, kind: Kind) -> tauri::Result<CheckMenuItem<tauri::Wry>> {
    CheckMenuItemBuilder::with_id(kind.toggle_id(), crate::words::say(kind.name())).build(app)
}

fn file(state: &AppState, kind: Kind) -> PathBuf {
    state.data_dir().join(format!("{}.json", kind.label()))
}

fn load(state: &AppState, kind: Kind) -> Saved {
    std::fs::read(file(state, kind))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn is_on(state: &AppState, kind: Kind) -> bool {
    load(state, kind).on
}

fn save(state: &AppState, kind: Kind, saved: Saved) {
    let bytes = serde_json::to_vec(&saved).unwrap_or_default();
    if nio_auth::write_private_atomic(&file(state, kind), &bytes).is_err() {
        eprintln!("[desktop] 小组件设置保存失败");
    }
}

fn state(app: &AppHandle) -> std::sync::Arc<AppState> {
    app.state::<std::sync::Arc<AppState>>().inner().clone()
}

/// Called once at startup, after the menus exist.
pub fn setup(app: &AppHandle) {
    let state = state(app);
    for item in app
        .menu()
        .and_then(|menu| menu.items().ok())
        .iter()
        .flatten()
    {
        if let MenuItemKind::Submenu(menu) = item {
            for kind in Kind::ALL {
                if let Some(MenuItemKind::Check(check)) = menu.get(&kind.toggle_id()) {
                    kind.controller(&state).add_check(check);
                }
            }
        }
    }
    for kind in Kind::ALL {
        apply(app, kind, is_on(&state, kind));
    }
}

fn change(state: &AppState, kind: Kind, edit: impl FnOnce(&mut Saved)) -> Saved {
    let mut saved = load(state, kind);
    edit(&mut saved);
    save(state, kind, saved.clone());
    saved
}

/// Keeps another choice of what the widget shows, or how large, and tells its page.
fn show(app: &AppHandle, kind: Kind, edit: impl FnOnce(&mut Saved)) {
    let state = state(app);
    let Saved { shows, medium, .. } = change(&state, kind, edit);
    let script = format!("window.nioWidgetShow({}, {medium})", json!(shows));
    kind.controller(&state).eval(&script);
}

pub fn set_on(app: &AppHandle, kind: Kind, on: bool) {
    let state = state(app);
    let saved = Saved {
        on,
        ..load(&state, kind)
    };
    save(&state, kind, saved);
    apply(app, kind, on);
    if kind == Kind::Radio {
        // The panel plays the sound, and stops once nothing is left to control it with.
        state.panel.tell_radio(&state);
    }
}

fn apply(app: &AppHandle, kind: Kind, on: bool) {
    let state = state(app);
    let controller = kind.controller(&state);
    let open = controller.window.lock().unwrap().take();
    let next = match (on, open) {
        (true, None) => create(app, kind, &state)
            .map_err(|err| eprintln!("[desktop] 桌面小组件打不开: {err}"))
            .ok(),
        (false, Some(window)) => {
            let _ = window.destroy();
            None
        }
        (_, same) => same,
    };
    let shown = next.is_some();
    *controller.window.lock().unwrap() = next;
    for check in controller.checks.lock().unwrap().iter() {
        let _ = check.set_checked(shown);
    }
}

/// Stays hidden until the page knows its size.
fn create(app: &AppHandle, kind: Kind, state: &AppState) -> Result<WebviewWindow, String> {
    let label = kind.label();
    let port = state.port();
    let Saved { shows, medium, .. } = load(state, kind);
    let shows = json!(shows);
    let mut start = format!("window.nioWidgetShows = {shows}; window.nioWidgetMedium = {medium};");
    if kind == Kind::Radio {
        // Kept until the page takes over.
        let now = state.radio.lock().unwrap();
        start += &format!("window.nioRadioNow = {now}; window.nioRadioTell = now => {{ window.nioRadioNow = now; }};");
    }
    let url: tauri::Url = format!("http://127.0.0.1:{port}/tray.html?{label}")
        .parse()
        .map_err(|e| format!("invalid widget url: {e}"))?;
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .title(format!("NIO Mate {}", kind.name()))
        .initialization_script(include_str!("shim_tray.js"))
        .initialization_script(start)
        .inner_size(SMALL, SMALL)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .focusable(false)
        .accept_first_mouse(true)
        .background_throttling(BackgroundThrottlingPolicy::Throttle)
        .on_navigation(move |u| {
            u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && u.port() == Some(port)
        })
        .on_new_window(|_url, _feature| NewWindowResponse::Deny)
        .build()
        .map_err(|e| e.to_string())?;
    let handle = window.clone();
    run_on_main_sync(app, move || -> Result<(), String> {
        let ns_window: &NSWindow = unsafe { &*ns_window_ptr(&handle)? };
        ns_window.setLevel(unsafe { CGWindowLevelForKey(DESKTOP_ICON_LEVEL_KEY) } as isize + 1);
        ns_window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // Hiding the app (⌘H) leaves the widget on the desktop.
        ns_window.setCanHide(false);
        ns_window.setHasShadow(true);
        apply_vibrancy(
            &handle,
            NSVisualEffectMaterial::Popover,
            // The widget never becomes the key window, which would leave it greyed out.
            Some(NSVisualEffectState::Active),
            Some(VIBRANCY_RADIUS),
        )
        .map_err(|e| e.to_string())
    })??;
    Ok(window)
}

fn overlap(a: NSRect, b: NSRect) -> f64 {
    let width =
        (a.origin.x + a.size.width).min(b.origin.x + b.size.width) - a.origin.x.max(b.origin.x);
    let height =
        (a.origin.y + a.size.height).min(b.origin.y + b.size.height) - a.origin.y.max(b.origin.y);
    width.max(0.0) * height.max(0.0)
}

/// Where the widget goes: at its corner, moved fully onto the screen it covers most. At the left
/// edge of the first screen, `top` from its upper edge, when it has no corner yet or its screen is
/// gone.
fn fit(corner: Option<Corner>, size: NSSize, screens: &[NSRect], top: f64) -> NSRect {
    let at = |(left, top): Corner| NSRect::new(NSPoint::new(left, top - size.height), size);
    let wanted = corner.map(at).and_then(|rect| {
        let screen = screens
            .iter()
            .max_by(|a, b| overlap(rect, **a).total_cmp(&overlap(rect, **b)))
            .filter(|screen| overlap(rect, **screen) > 0.0)?;
        Some((rect, *screen))
    });
    match (wanted, screens.first()) {
        (Some((rect, screen)), _) => {
            let inside = |value: f64, start: f64, room: f64| value.min(start + room).max(start);
            NSRect::new(
                NSPoint::new(
                    inside(
                        rect.origin.x,
                        screen.origin.x,
                        screen.size.width - size.width,
                    ),
                    inside(
                        rect.origin.y,
                        screen.origin.y,
                        screen.size.height - size.height,
                    ),
                ),
                size,
            )
        }
        (None, Some(first)) => at((
            first.origin.x + MARGIN,
            first.origin.y + first.size.height - top,
        )),
        (None, None) => at(corner.unwrap_or_default()),
    }
}

/// Puts the widget where it belongs, in its new size if it has one, and shows it.
fn place(app: &AppHandle, kind: Kind, size: Option<NSSize>) -> Result<(), String> {
    let state = state(app);
    let Some(window) = kind.controller(&state).window.lock().unwrap().clone() else {
        return Ok(());
    };
    let corner = load(&state, kind).corner;
    run_on_main_sync(app, move || -> Result<(), String> {
        let main = MainThreadMarker::new().ok_or("not on the main thread")?;
        let ns_window: &NSWindow = unsafe { &*ns_window_ptr(&window)? };
        if size.is_none() && !ns_window.isVisible() {
            return Ok(());
        }
        let screens: Vec<NSRect> = NSScreen::screens(main)
            .iter()
            .map(|screen| screen.visibleFrame())
            .collect();
        let frame = ns_window.frame();
        let size = size.unwrap_or(frame.size);
        let next = fit(corner, size, &screens, kind.first_top());
        if next != frame {
            ns_window.setFrame_display(next, true);
        }
        if !ns_window.isVisible() {
            ns_window.orderFrontRegardless();
        }
        Ok(())
    })?
}

fn dragging() -> bool {
    NSEvent::pressedMouseButtons() & 1 == 1
}

/// Back onto a screen after displays were connected, removed or changed.
pub fn keep_on_screen(app: &AppHandle) {
    if !dragging() {
        for kind in Kind::ALL {
            let _ = place(app, kind, None);
        }
    }
}

/// macOS moves the window while the button is down and does not tell the page when it is
/// released, so that is watched here.
fn drag(app: &AppHandle, kind: Kind, window: &WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())?;
    let app = app.clone();
    let window = window.clone();
    std::thread::spawn(move || {
        while dragging() {
            std::thread::sleep(Duration::from_millis(30));
        }
        let corner = run_on_main_sync(&app, move || -> Result<Corner, String> {
            let ns_window: &NSWindow = unsafe { &*ns_window_ptr(&window)? };
            let frame = ns_window.frame();
            Ok((frame.origin.x, frame.origin.y + frame.size.height))
        });
        if let Ok(Ok(corner)) = corner {
            let state = state(&app);
            let corner = Some(corner);
            save(
                &state,
                kind,
                Saved {
                    corner,
                    ..load(&state, kind)
                },
            );
            let _ = place(&app, kind, None);
        }
    });
    Ok(())
}

#[derive(Deserialize)]
struct Choice {
    id: String,
    label: String,
    checked: bool,
    #[serde(default)]
    disabled: bool,
}

fn popup(
    app: &AppHandle,
    kind: Kind,
    window: &WebviewWindow,
    (shows, sizes): (Vec<Choice>, Vec<Choice>),
) -> tauri::Result<()> {
    let mut menu = MenuBuilder::new(app);
    if kind == Kind::Radio {
        menu = menu
            .text("radio-widget:open", crate::words::say("打开完整版‖播放器"))
            .separator();
    }
    for (command, choices) in [("show", shows), ("size", sizes)] {
        for choice in &choices {
            let item = CheckMenuItemBuilder::with_id(
                format!("{}:{command}:{}", kind.label(), choice.id),
                &choice.label,
            )
            .checked(choice.checked)
            .enabled(!choice.disabled)
            .build(app)?;
            menu = menu.item(&item);
        }
        if !choices.is_empty() {
            menu = menu.separator();
        }
    }
    menu.text(
        format!("{}:off", kind.label()),
        crate::words::say("移除小组件"),
    )
    .build()?
    .popup(window.as_ref().window())
}

/// Actions only the widget pages have; `None` for the ones they share with the menu-bar panel.
pub fn invoke(
    app: &AppHandle,
    kind: Kind,
    window: &WebviewWindow,
    action: &str,
    payload: &Option<Value>,
) -> Option<Result<Value, String>> {
    let payload = payload.clone().unwrap_or_default();
    let done = match action {
        "widget-size" => serde_json::from_value::<(f64, f64)>(payload)
            .map_err(|e| e.to_string())
            .and_then(|(width, height)| place(app, kind, Some(NSSize::new(width, height)))),
        "widget-drag" => drag(app, kind, window),
        "widget-show" => serde_json::from_value::<String>(payload)
            .map(|id| show(app, kind, |saved| saved.shows = Some(id)))
            .map_err(|e| e.to_string()),
        "widget-menu" => serde_json::from_value(payload)
            .map_err(|e| e.to_string())
            .and_then(|choices| popup(app, kind, window, choices).map_err(|e| e.to_string())),
        _ => return None,
    };
    Some(done.map(|()| json!({"ok": true})))
}

/// `command` is the id of the menu item without the label of the widget.
pub fn handle_menu(app: &AppHandle, kind: Kind, command: &str) {
    match command {
        "toggle" => set_on(app, kind, !is_on(&state(app), kind)),
        "off" => set_on(app, kind, false),
        "open" => crate::commands::open_radio(),
        _ => {
            if let Some(id) = command.strip_prefix("show:") {
                show(app, kind, |saved| saved.shows = Some(id.into()));
            } else if let Some(size) = command.strip_prefix("size:") {
                show(app, kind, |saved| saved.medium = size == "medium");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
    }

    #[test]
    fn the_chosen_car_and_size_are_kept_next_to_the_place_and_the_switch() {
        let dir = std::env::temp_dir().join(format!("nio-widget-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        // Written before the choice was kept here.
        std::fs::write(
            dir.join("widget.json"),
            r#"{"on":true,"corner":[20.0,900.0]}"#,
        )
        .unwrap();
        let state = AppState::new(0, dir.clone(), dir.clone());
        assert!(!load(&state, Kind::Cars).medium);
        change(&state, Kind::Cars, |saved| saved.shows = Some("all".into()));
        change(&state, Kind::Cars, |saved| saved.medium = true);
        let expected = Saved {
            on: true,
            corner: Some((20.0, 900.0)),
            shows: Some("all".into()),
            medium: true,
        };
        assert_eq!(load(&state, Kind::Cars), expected);
        // The radio has its own switch and place.
        assert_eq!(load(&state, Kind::Radio), Saved::default());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stays_where_it_was_put_and_always_on_a_screen() {
        let screens = [
            rect(0.0, 0.0, 1440.0, 875.0),
            rect(1440.0, 0.0, 1920.0, 1055.0),
        ];
        let small = NSSize::new(170.0, 170.0);
        let wide = NSSize::new(364.0, 170.0);

        // No place yet: top left of the first screen.
        assert_eq!(
            fit(None, small, &screens, 20.0),
            rect(20.0, 685.0, 170.0, 170.0)
        );
        assert_eq!(
            fit(Some((1700.0, 900.0)), small, &screens, 20.0),
            rect(1700.0, 730.0, 170.0, 170.0)
        );
        // Growing keeps the top left corner, unless that would leave the screen.
        assert_eq!(
            fit(Some((1700.0, 900.0)), wide, &screens, 20.0),
            rect(1700.0, 730.0, 364.0, 170.0)
        );
        assert_eq!(
            fit(Some((3200.0, 1100.0)), wide, &screens, 20.0),
            rect(2996.0, 885.0, 364.0, 170.0)
        );
        // The radio starts below the cars.
        assert_eq!(
            fit(None, small, &screens, Kind::Radio.first_top()),
            rect(20.0, 495.0, 170.0, 170.0)
        );
        // The second display is gone.
        assert_eq!(
            fit(Some((1700.0, 900.0)), small, &screens[..1], 20.0),
            rect(20.0, 685.0, 170.0, 170.0)
        );
    }
}
