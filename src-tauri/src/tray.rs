//! Tray icon + pop-up panel for the Phase 2 Tauri v2 POC.
//!
//! Parity source: `electron/tray-panel.ts` (panel geometry, placement, blur-hide, 350 ms debounce)
//! and `notes/desktop-spec.md` §4.2–§4.4. Implementation notes and recorded evidence are in
//! `notes/build-tray.md`.
//!
//! # State machine (`PanelController`)
//!
//! The panel window exists from startup in the `HIDDEN` state (`visible(false)`, `focused(false)`).
//! `lastHiddenAt` is `0` initially and is only updated by `hide()` when the panel was actually
//! visible (Electron `hide()` guard).
//!
//! ```text
//!                    toggle(rect) [visible]                      hide(reason)
//!   ┌────────┐ ───────────────────────────────────────► ┌───────┐ ───────────────┐
//!   │ SHOWN  │                                          │ SHOWN │ ◄──────────────┘ (no-op)
//!   └────────┘ ◄─────────────────────────────────────── └───────┘
//!        ▲      toggle(rect) [hidden && now-lastHiddenAt >= 350]      │
//!        │                                                           │ WindowEvent::Focused(false)
//!        │                                                           ▼
//!   ┌────────┐   toggle(rect) [hidden && now-lastHiddenAt < 350]  ┌────────┐
//!   │ HIDDEN │ ◄────────────── suppressed, lastHiddenAt kept ──── │ HIDDEN │ (lastHiddenAt = now)
//!   └────────┘                                                   └────────┘
//! ```
//!
//! - Left-click on the tray icon and the tray menu's Show/Hide item both call `toggle(rect)`.
//! - `WindowEvent::Focused(false)` on the panel calls `hide("window_focused_false")`, which sets
//!   `lastHiddenAt`. A tray click arriving within 350 ms of that blur-hide is suppressed, so the
//!   click that blurred the panel cannot immediately re-open it (Electron `electron/tray-panel.ts`
//!   lines 128–136). A click at `>= 350 ms` shows the panel again.
//! - `show()` = `place()` (position + optional height clamp) → `show()` → `set_focus()`. It never
//!   modifies `lastHiddenAt`.
//! - `hide()` is a no-op (and does not touch `lastHiddenAt`) when the panel is already hidden.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSPopUpMenuWindowLevel, NSVisualEffectView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::image::Image;
use tauri::menu::{MenuBuilder, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::NewWindowResponse;
use tauri::Manager;
use tauri::{
    AppHandle, PhysicalPosition, PhysicalSize, Rect, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

use crate::state::AppState;
use crate::util;

// ---------------------------------------------------------------------------------------------
// Constants (frozen POC values; Electron parity where noted)
// ---------------------------------------------------------------------------------------------

pub const PANEL_LABEL: &str = "panel";
pub const TRAY_ID: &str = "nio-tray";
/// Panel default logical size (`electron/tray-panel.ts`: PANEL_WIDTH / DEFAULT_HEIGHT).
pub const PANEL_WIDTH: f64 = 342.0;
pub const PANEL_DEFAULT_HEIGHT: f64 = 470.0;
/// Gap between the tray icon bottom and the panel top, logical px (`GAP`).
pub const PANEL_GAP: f64 = 6.0;
/// Work-area clamp margin, logical px (`electron/tray-panel.ts`: 8).
pub const PANEL_MARGIN: f64 = 8.0;
/// Minimum resize height, logical px (reserved for the resize IPC parity; not used by placement).
pub const PANEL_MIN_HEIGHT: f64 = 220.0;
/// Placement max-height floor, logical px (`Math.max(240, ...)`).
pub const PANEL_MAX_HEIGHT_FLOOR: f64 = 240.0;
/// Tray-click debounce after a hide, ms (`lastHiddenAt` < 350).
pub const DEBOUNCE_MS: f64 = 350.0;
pub const MENU_TOGGLE_ID: &str = "panel-toggle";
pub const MENU_QUIT_ID: &str = "quit";
pub const MENU_REFRESH_ID: &str = "tray-refresh";
pub const MENU_OPEN_ID: &str = "tray-open";
pub const MENU_LABEL_SHOW: &str = "Show Panel";
pub const MENU_LABEL_HIDE: &str = "Hide Panel";
pub const MENU_LABEL_QUIT: &str = "Quit";
pub const TRAY_TOOLTIP: &str = "NIO Mate";
/// macOS menu-bar title with no data (`buildTrayTitle` default in `electron/status.ts`).
pub const TRAY_TITLE: &str = "蔚来";
pub const TRAY_ICON_SIZE: u32 = 18;
pub const VIBRANCY_RADIUS: f64 = 12.0;
/// `window_vibrancy::NS_VIEW_TAG_BLUR_VIEW` (window-vibrancy 0.9.0, macos/vibrancy.rs).
pub const VIBRANCY_VIEW_TAG: isize = 91_376_254;
/// `NSVisualEffectMaterial::Popover` raw value.
pub const VIBRANCY_MATERIAL_POPOVER: isize = 6;

// ---------------------------------------------------------------------------------------------
// Template icon (raw RGBA generated in code)
// ---------------------------------------------------------------------------------------------

/// 18×18 template icon: an "N" monogram. Template images use only the alpha channel on macOS
/// (the system recolours the glyph for light/dark menu bars), so RGB is white and alpha is the
/// glyph coverage.
pub fn template_icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size as usize) * (size as usize) * 4];
    for y in 0..size {
        for x in 0..size {
            let alpha = glyph_alpha(x as f32 + 0.5, y as f32 + 0.5, size as f32);
            let idx = ((y as usize) * (size as usize) + (x as usize)) * 4;
            rgba[idx] = 255;
            rgba[idx + 1] = 255;
            rgba[idx + 2] = 255;
            rgba[idx + 3] = alpha;
        }
    }
    rgba
}

/// Coverage of the "N" glyph on an 18×18 design grid, scaled to `size`.
fn glyph_alpha(px: f32, py: f32, size: f32) -> u8 {
    let s = size / 18.0;
    let x = px / s;
    let y = py / s;
    // Left and right stems.
    let stems = (x >= 3.0 && x <= 5.6 && y >= 3.0 && y <= 15.0)
        || (x >= 12.4 && x <= 15.0 && y >= 3.0 && y <= 15.0);
    // Diagonal stroke from (5.2, 3.8) to (12.8, 14.2).
    let (ax, ay, bx, by) = (5.2_f32, 3.8_f32, 12.8_f32, 14.2_f32);
    let (vx, vy) = (bx - ax, by - ay);
    let t = (((x - ax) * vx + (y - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    let (qx, qy) = (ax + t * vx, ay + t * vy);
    let diagonal = (x - qx).powi(2) + (y - qy).powi(2) <= 1.3_f32.powi(2);
    if stems || diagonal {
        255
    } else {
        0
    }
}

// ---------------------------------------------------------------------------------------------
// Geometry: physical top-left rectangles, monitor selection, Electron placement formula
// ---------------------------------------------------------------------------------------------

/// Physical top-left rectangle (pixels). Matches `TrayIconEvent::Click.rect` on macOS and
/// `Monitor::work_area()` / `Monitor::position()/size()`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhysRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl PhysRect {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
}

/// Convert a `tauri::Rect` (tray rect; physical on macOS) to physical pixels.
pub fn rect_to_physical(rect: Rect, scale: f64) -> PhysRect {
    let pos = rect.position.to_physical::<f64>(scale);
    let size = rect.size.to_physical::<f64>(scale);
    PhysRect {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub name: Option<String>,
    /// Full display bounds (physical top-left; includes the menu bar).
    pub bounds: PhysRect,
    /// Tauri `Monitor::work_area()` (physical top-left; excludes menu bar and Dock).
    pub work_area: PhysRect,
    pub scale_factor: f64,
}

pub fn intersection_area(a: PhysRect, b: PhysRect) -> f64 {
    let w = (a.right().min(b.right()) - a.x.max(b.x)).max(0.0);
    let h = (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0.0);
    w * h
}

/// Pick the monitor containing the tray rect: largest intersection area (Electron
/// `screen.getDisplayMatching`), then containing the tray centre, then nearest centre.
pub fn pick_monitor(tray: PhysRect, monitors: &[MonitorInfo]) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    for (i, m) in monitors.iter().enumerate() {
        let area = intersection_area(tray, m.bounds);
        if area > 0.0 && best.map(|(_, b)| area > b).unwrap_or(true) {
            best = Some((i, area));
        }
    }
    if let Some((i, _)) = best {
        return Some(i);
    }
    let (cx, cy) = tray.center();
    if let Some(i) = monitors.iter().position(|m| m.bounds.contains(cx, cy)) {
        return Some(i);
    }
    monitors
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let (ax, ay) = a.bounds.center();
            let (bx, by) = b.bounds.center();
            let da = (ax - cx).powi(2) + (ay - cy).powi(2);
            let db = (bx - cx).powi(2) + (by - cy).powi(2);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _)| i)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// `max(240 * scale, workArea.bottom - y - 8 * scale)`.
    pub max_height: f64,
    pub clamped_x: bool,
    pub shrunk: bool,
    pub gap_px: f64,
    pub margin_px: f64,
}

/// Electron `place(bounds)` parity (`electron/tray-panel.ts:95-110`), in physical pixels:
///
/// ```text
/// x = round(tray.x + tray.width/2 - width/2)
/// x = max(workArea.x + 8*s, min(x, workArea.x + workArea.width - width - 8*s))
/// y = round(tray.y + tray.height + 6*s)
/// maxHeight = max(240*s, workArea.y + workArea.height - y - 8*s)
/// height = min(currentHeight, maxHeight)      // shrink only; never grows back
/// ```
///
/// `s` is the scale factor of the monitor containing the tray rect, so the Electron logical-pixel
/// constants (6, 8, 240) become physical pixels on Retina displays. The `Math.max`/`Math.min`
/// order is preserved verbatim: if the work area is narrower than `width + 16*s`, the left margin
/// wins (matching Electron).
pub fn compute_placement(
    tray: PhysRect,
    work_area: PhysRect,
    panel_width: f64,
    panel_height: f64,
    scale: f64,
) -> Placement {
    let gap = PANEL_GAP * scale;
    let margin = PANEL_MARGIN * scale;
    let raw_x = (tray.x + tray.width / 2.0 - panel_width / 2.0).round();
    let left = work_area.x + margin;
    let right = work_area.x + work_area.width - panel_width - margin;
    let x = raw_x.min(right).max(left);
    let clamped_x = (x - raw_x).abs() > f64::EPSILON;
    let y = (tray.y + tray.height + gap).round();
    let max_height =
        (PANEL_MAX_HEIGHT_FLOOR * scale).max(work_area.y + work_area.height - y - margin);
    let shrunk = panel_height > max_height;
    let height = if shrunk { max_height } else { panel_height };
    Placement {
        x: x.round() as i32,
        y: y as i32,
        width: panel_width.round() as u32,
        height: height.round() as u32,
        max_height,
        clamped_x,
        shrunk,
        gap_px: gap,
        margin_px: margin,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacementRecord {
    pub tray_rect: PhysRect,
    pub monitor: MonitorInfo,
    pub monitor_index: usize,
    pub monitor_count: usize,
    pub scale_factor: f64,
    pub panel_size_before: (u32, u32),
    pub placement: Placement,
    pub actual_position: Option<(i32, i32)>,
    pub actual_size: Option<(u32, u32)>,
}

pub fn collect_monitors(window: &WebviewWindow) -> Vec<MonitorInfo> {
    let mut out = Vec::new();
    if let Ok(list) = window.available_monitors() {
        for m in list {
            let wa = m.work_area();
            let pos = m.position();
            let size = m.size();
            out.push(MonitorInfo {
                name: m.name().cloned(),
                bounds: PhysRect {
                    x: pos.x as f64,
                    y: pos.y as f64,
                    width: size.width as f64,
                    height: size.height as f64,
                },
                work_area: PhysRect {
                    x: wa.position.x as f64,
                    y: wa.position.y as f64,
                    width: wa.size.width as f64,
                    height: wa.size.height as f64,
                },
                scale_factor: m.scale_factor(),
            });
        }
    }
    out
}

/// Position the panel for `tray_rect` on the monitor containing it, shrinking the height only when
/// the work area below the tray is too short. Returns the expected and observed bounds.
pub fn place_panel(window: &WebviewWindow, tray_rect: PhysRect) -> Result<PlacementRecord, String> {
    let monitors = collect_monitors(window);
    let monitor_index =
        pick_monitor(tray_rect, &monitors).ok_or_else(|| "no monitors available".to_string())?;
    let monitor = monitors[monitor_index].clone();
    let size = window
        .outer_size()
        .map_err(|e| format!("panel outer_size: {e}"))?;
    let panel_w = size.width as f64;
    let panel_h = size.height as f64;
    let placement = compute_placement(
        tray_rect,
        monitor.work_area,
        panel_w,
        panel_h,
        monitor.scale_factor,
    );
    if placement.shrunk {
        window
            .set_size(PhysicalSize::new(placement.width, placement.height))
            .map_err(|e| format!("panel set_size: {e}"))?;
    }
    window
        .set_position(PhysicalPosition::new(placement.x, placement.y))
        .map_err(|e| format!("panel set_position: {e}"))?;
    let actual_position = window.outer_position().ok().map(|p| (p.x, p.y));
    let actual_size = window.outer_size().ok().map(|s| (s.width, s.height));
    Ok(PlacementRecord {
        tray_rect,
        monitor,
        monitor_index,
        monitor_count: monitors.len(),
        scale_factor: monitors[monitor_index].scale_factor,
        panel_size_before: (size.width, size.height),
        placement,
        actual_position,
        actual_size,
    })
}

/// Synthetic tray rect used only when `tray.rect()` has not produced a real rect yet (e.g. the
/// status item has not been laid out): top-right of the primary display's bounds.
pub fn fallback_tray_rect(app: &AppHandle) -> Option<PhysRect> {
    let monitor = app.primary_monitor().ok().flatten()?;
    let pos = monitor.position();
    let size = monitor.size();
    let s = monitor.scale_factor();
    let bounds = PhysRect {
        x: pos.x as f64,
        y: pos.y as f64,
        width: size.width as f64,
        height: size.height as f64,
    };
    Some(PhysRect {
        x: bounds.right() - 160.0 * s,
        y: bounds.y,
        width: 24.0 * s,
        height: 24.0 * s,
    })
}

/// Poll `tray.rect()` until the status item has a real (non-zero) rect. The rect right after
/// creation is a placeholder (`size.height == 0`); after layout it is the real menu-bar rect.
/// Call from a worker thread (blocking getters dispatch to the main thread).
pub fn wait_for_tray_rect(app: &AppHandle, timeout: Duration) -> Option<PhysRect> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            if let Ok(Some(rect)) = tray.rect() {
                let scale = app
                    .primary_monitor()
                    .ok()
                    .flatten()
                    .map(|m| m.scale_factor())
                    .unwrap_or(1.0);
                let phys = rect_to_physical(rect, scale);
                if phys.width > 0.0 && phys.height > 0.0 {
                    return Some(phys);
                }
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---------------------------------------------------------------------------------------------
// Debounce state machine (pure, unit-tested)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleAction {
    /// Panel is visible -> hide it (sets `lastHiddenAt`).
    Hide,
    /// Panel is hidden and `now - lastHiddenAt < 350` -> ignore this click.
    Suppress,
    /// Panel is hidden and the debounce window has elapsed -> show + focus.
    Show,
}

/// Electron `toggle()` decision (`electron/tray-panel.ts:128-136`):
/// - visible → hide (regardless of `lastHiddenAt`)
/// - hidden and `now - lastHiddenAt < 350` → suppressed
/// - hidden and `now - lastHiddenAt >= 350` → show (initial `lastHiddenAt = 0` always shows)
pub fn toggle_action(is_visible: bool, now_ms: f64, last_hidden_at_ms: f64) -> ToggleAction {
    if is_visible {
        ToggleAction::Hide
    } else if now_ms - last_hidden_at_ms < DEBOUNCE_MS {
        ToggleAction::Suppress
    } else {
        ToggleAction::Show
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ToggleOutcome {
    Hidden {
        source: String,
    },
    HideFailed {
        source: String,
    },
    Debounced {
        since_hide_ms: f64,
        debounce_ms: f64,
    },
    Shown {
        placement: PlacementRecord,
    },
    ShowFailed {
        error: String,
    },
    NoWindow,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelEvent {
    pub at_ms: f64,
    pub kind: String,
    pub detail: Value,
}

// ---------------------------------------------------------------------------------------------
// Native NSWindow behavior + vibrancy
// ---------------------------------------------------------------------------------------------

/// Runtime NSWindow frame in screen points (AppKit coordinates).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Runtime-introspected NSWindow state shared by the panel and the login windows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeWindowState {
    pub level: isize,
    pub collection_behavior_raw: usize,
    pub collection_behavior_flags: Vec<String>,
    pub has_shadow: bool,
    pub is_opaque: bool,
    pub alpha_value: f64,
    pub background_color_alpha: f64,
    pub hides_on_deactivate: bool,
    pub movable: bool,
    pub style_mask_raw: usize,
    pub style_mask_flags: Vec<String>,
    pub title: String,
    pub frame: WindowFrame,
    pub backing_scale_factor: f64,
    pub window_visible: bool,
    pub window_is_key: bool,
    pub window_is_main: bool,
    pub is_miniaturized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativePanelInfo {
    pub level: isize,
    pub expected_level: isize,
    pub collection_behavior_raw: usize,
    pub collection_behavior_flags: Vec<String>,
    pub expected_collection_behavior_raw: usize,
    pub has_shadow: bool,
    pub hides_on_deactivate: bool,
    pub movable: bool,
    pub style_mask_raw: usize,
    pub style_mask_flags: Vec<String>,
    pub is_opaque: bool,
    pub alpha_value: f64,
    pub background_color_alpha: f64,
    pub title: String,
    pub frame: WindowFrame,
    pub backing_scale_factor: f64,
    pub window_visible: bool,
    pub window_is_key: bool,
    pub window_is_main: bool,
    pub is_miniaturized: bool,
    pub window_state: NativeWindowState,
    pub vibrancy_applied: bool,
    pub vibrancy_view_present: bool,
    pub vibrancy_view_tag: isize,
    pub vibrancy_expected_view_tag: isize,
    pub vibrancy_material_raw: Option<isize>,
    pub vibrancy_material_name: Option<String>,
    pub vibrancy_state_raw: Option<isize>,
    pub vibrancy_radius: f64,
    pub vibrancy_error: Option<String>,
}

fn expected_collection_behavior() -> NSWindowCollectionBehavior {
    NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::FullScreenAuxiliary
        | NSWindowCollectionBehavior::IgnoresCycle
}

fn run_on_main_sync<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    if MainThreadMarker::new().is_some() {
        return Ok(f());
    }
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| format!("run_on_main_thread: {e}"))?;
    rx.recv_timeout(Duration::from_secs(10))
        .map_err(|e| format!("main-thread task failed: {e}"))
}

fn ns_window_ptr(panel: &WebviewWindow) -> Result<*mut NSWindow, String> {
    let ptr = panel
        .ns_window()
        .map_err(|e| format!("panel.ns_window: {e}"))? as *mut NSWindow;
    if ptr.is_null() {
        return Err("panel.ns_window returned null".into());
    }
    Ok(ptr)
}

/// Apply the macOS-native panel behavior (must run on the main thread):
/// - `NSWindow.level = NSPopUpMenuWindowLevel` (101; Electron `setAlwaysOnTop(true, "pop-up-menu")`)
/// - `collectionBehavior = CanJoinAllSpaces | FullScreenAuxiliary | IgnoresCycle`
/// - `hasShadow = false`, `hidesOnDeactivate = false`, `movable = false`
/// - vibrancy via `window-vibrancy` 0.9.0: `NSVisualEffectMaterial::Popover`, state
///   `FollowsWindowActiveState`, radius 12 (requires `transparent(true)` + `macOSPrivateApi`).
pub fn apply_native_panel_behavior(
    app: &AppHandle,
    panel: &WebviewWindow,
) -> Result<NativePanelInfo, String> {
    let panel = panel.clone();
    run_on_main_sync(app, move || apply_native_panel_behavior_inner(&panel))?
}

fn apply_native_panel_behavior_inner(panel: &WebviewWindow) -> Result<NativePanelInfo, String> {
    let ptr = ns_window_ptr(panel)?;
    let ns_window: &NSWindow = unsafe { &*ptr };
    ns_window.setLevel(NSPopUpMenuWindowLevel);
    ns_window.setCollectionBehavior(expected_collection_behavior());
    ns_window.setHasShadow(false);
    ns_window.setHidesOnDeactivate(false);
    ns_window.setMovable(false);
    let apply_result = apply_vibrancy(
        panel,
        NSVisualEffectMaterial::Popover,
        Some(NSVisualEffectState::FollowsWindowActiveState),
        Some(VIBRANCY_RADIUS),
    );
    let (apply_ok, apply_err) = match apply_result {
        Ok(()) => (true, None),
        Err(e) => (false, Some(e.to_string())),
    };
    let mut info = inspect_native_inner(ns_window);
    info.vibrancy_applied = apply_ok && info.vibrancy_view_present;
    info.vibrancy_error = apply_err.or_else(|| {
        if !info.vibrancy_view_present {
            Some("NSVisualEffectView not found after apply_vibrancy".into())
        } else {
            None
        }
    });
    Ok(info)
}

/// Read back the current native state (no mutations, no second vibrancy view).
pub fn inspect_native_panel(
    app: &AppHandle,
    panel: &WebviewWindow,
) -> Result<NativePanelInfo, String> {
    let panel = panel.clone();
    run_on_main_sync(app, move || {
        let ptr = ns_window_ptr(&panel)?;
        let ns_window: &NSWindow = unsafe { &*ptr };
        let mut info = inspect_native_inner(ns_window);
        info.vibrancy_applied = info.vibrancy_view_present;
        Ok(info)
    })?
}

fn collection_behavior_flags(behavior: NSWindowCollectionBehavior) -> Vec<String> {
    let mut flags = Vec::new();
    if behavior.contains(NSWindowCollectionBehavior::CanJoinAllSpaces) {
        flags.push("CanJoinAllSpaces (1<<0)".to_string());
    }
    if behavior.contains(NSWindowCollectionBehavior::IgnoresCycle) {
        flags.push("IgnoresCycle (1<<6)".to_string());
    }
    if behavior.contains(NSWindowCollectionBehavior::FullScreenAuxiliary) {
        flags.push("FullScreenAuxiliary (1<<8)".to_string());
    }
    flags
}

fn style_mask_flags(mask: NSWindowStyleMask) -> Vec<String> {
    let mut flags = Vec::new();
    for (name, bit) in [
        ("Titled (1<<0)", NSWindowStyleMask::Titled),
        ("Closable (1<<1)", NSWindowStyleMask::Closable),
        ("Miniaturizable (1<<2)", NSWindowStyleMask::Miniaturizable),
        ("Resizable (1<<3)", NSWindowStyleMask::Resizable),
        ("FullScreen (1<<14)", NSWindowStyleMask::FullScreen),
        (
            "FullSizeContentView (1<<15)",
            NSWindowStyleMask::FullSizeContentView,
        ),
    ] {
        if mask.contains(bit) {
            flags.push(name.to_string());
        }
    }
    flags
}

/// Read the NSWindow state via AppKit getters (no mutations).
fn read_window_state(ns_window: &NSWindow) -> NativeWindowState {
    let behavior = ns_window.collectionBehavior();
    let mask = ns_window.styleMask();
    let frame = ns_window.frame();
    let background_alpha = ns_window.backgroundColor().alphaComponent();
    NativeWindowState {
        level: ns_window.level(),
        collection_behavior_raw: behavior.0,
        collection_behavior_flags: collection_behavior_flags(behavior),
        has_shadow: ns_window.hasShadow(),
        is_opaque: ns_window.isOpaque(),
        alpha_value: ns_window.alphaValue(),
        background_color_alpha: background_alpha,
        hides_on_deactivate: ns_window.hidesOnDeactivate(),
        movable: ns_window.isMovable(),
        style_mask_raw: mask.0,
        style_mask_flags: style_mask_flags(mask),
        title: ns_window.title().to_string(),
        frame: WindowFrame {
            x: frame.origin.x,
            y: frame.origin.y,
            width: frame.size.width,
            height: frame.size.height,
        },
        backing_scale_factor: ns_window.backingScaleFactor(),
        window_visible: ns_window.isVisible(),
        window_is_key: ns_window.isKeyWindow(),
        window_is_main: ns_window.isMainWindow(),
        is_miniaturized: ns_window.isMiniaturized(),
    }
}

fn inspect_native_inner(ns_window: &NSWindow) -> NativePanelInfo {
    let ws = read_window_state(ns_window);
    let mut view_present = false;
    let mut view_tag = 0isize;
    let mut material_raw = None;
    let mut state_raw = None;
    if let Some(content) = ns_window.contentView() {
        for view in content.subviews().iter() {
            let tag = view.tag();
            if let Ok(effect) = view.downcast::<NSVisualEffectView>() {
                view_present = true;
                view_tag = tag;
                material_raw = Some(effect.material().0);
                state_raw = Some(effect.state().0);
                break;
            }
        }
    }
    let material_name = material_raw.map(|m| match m {
        VIBRANCY_MATERIAL_POPOVER => "Popover".to_string(),
        13 => "HudWindow".to_string(),
        other => format!("raw({other})"),
    });
    NativePanelInfo {
        level: ws.level,
        expected_level: NSPopUpMenuWindowLevel,
        collection_behavior_raw: ws.collection_behavior_raw,
        collection_behavior_flags: ws.collection_behavior_flags.clone(),
        expected_collection_behavior_raw: expected_collection_behavior().0,
        has_shadow: ws.has_shadow,
        hides_on_deactivate: ws.hides_on_deactivate,
        movable: ws.movable,
        style_mask_raw: ws.style_mask_raw,
        style_mask_flags: ws.style_mask_flags.clone(),
        is_opaque: ws.is_opaque,
        alpha_value: ws.alpha_value,
        background_color_alpha: ws.background_color_alpha,
        title: ws.title.clone(),
        frame: ws.frame.clone(),
        backing_scale_factor: ws.backing_scale_factor,
        window_visible: ws.window_visible,
        window_is_key: ws.window_is_key,
        window_is_main: ws.window_is_main,
        is_miniaturized: ws.is_miniaturized,
        window_state: ws,
        vibrancy_applied: view_present,
        vibrancy_view_present: view_present,
        vibrancy_view_tag: view_tag,
        vibrancy_expected_view_tag: VIBRANCY_VIEW_TAG,
        vibrancy_material_raw: material_raw,
        vibrancy_material_name: material_name,
        vibrancy_state_raw: state_raw,
        vibrancy_radius: VIBRANCY_RADIUS,
        vibrancy_error: None,
    }
}

/// Read back the NSWindow state of any app window (e.g. `login-a`) without mutating it.
pub fn inspect_window_state(
    app: &AppHandle,
    window: &WebviewWindow,
) -> Result<NativeWindowState, String> {
    let window = window.clone();
    run_on_main_sync(app, move || {
        let ptr = ns_window_ptr(&window)?;
        let ns_window: &NSWindow = unsafe { &*ptr };
        Ok(read_window_state(ns_window))
    })?
}

/// Snapshot NSApplication activation/focus state and whether `target`'s NSWindow is key/main.
/// Used to assert that a hidden renewal window does not steal focus or change app activation.
pub fn inspect_focus_state(app: &AppHandle, target: &WebviewWindow) -> Result<Value, String> {
    let target = target.clone();
    run_on_main_sync(app, move || -> Result<Value, String> {
        let mtm = MainThreadMarker::new()
            .ok_or_else(|| "inspect_focus_state requires main thread".to_string())?;
        let ns_app = NSApplication::sharedApplication(mtm);
        let target_ptr = ns_window_ptr(&target)? as *const NSWindow;
        let key_window = ns_app.keyWindow();
        let main_window = ns_app.mainWindow();
        let key_is_target = key_window
            .as_ref()
            .map(|w| Retained::as_ptr(w) == target_ptr)
            .unwrap_or(false);
        let main_is_target = main_window
            .as_ref()
            .map(|w| Retained::as_ptr(w) == target_ptr)
            .unwrap_or(false);
        Ok(json!({
            "app_is_active": ns_app.isActive(),
            "key_window_present": key_window.is_some(),
            "main_window_present": main_window.is_some(),
            "key_window_is_target": key_is_target,
            "main_window_is_target": main_is_target,
            "key_window_title": key_window.as_ref().map(|w| w.title().to_string()),
            "main_window_title": main_window.as_ref().map(|w| w.title().to_string()),
        }))
    })?
}

/// Snapshot NSApplication activation state (isActive) before/after launching a window.
pub fn inspect_app_activation(app: &AppHandle) -> Result<Value, String> {
    run_on_main_sync(app, || -> Result<Value, String> {
        let mtm = MainThreadMarker::new()
            .ok_or_else(|| "inspect_app_activation requires main thread".to_string())?;
        let ns_app = NSApplication::sharedApplication(mtm);
        Ok(json!({
            "app_is_active": ns_app.isActive(),
            "key_window_present": ns_app.keyWindow().is_some(),
            "main_window_present": ns_app.mainWindow().is_some(),
        }))
    })?
}

/// Make this process the active app (`NSApplication.activate`) and return the activation
/// snapshot. Used only by the login-lifecycle autotest to establish an active-app baseline
/// before launching a hidden renewal window (focus-steal check while the app is active).
pub fn activate_app(app: &AppHandle) -> Result<Value, String> {
    run_on_main_sync(app, || {
        let mtm = MainThreadMarker::new().expect("activate_app runs on the main thread");
        NSApplication::sharedApplication(mtm).activate();
    })?;
    std::thread::sleep(Duration::from_millis(250));
    inspect_app_activation(app)
}

// ---------------------------------------------------------------------------------------------
// Controller
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct PanelInner {
    tray: Option<TrayIcon>,
    window: Option<WebviewWindow>,
    native: Option<NativePanelInfo>,
    menu_toggle_item: Option<MenuItem<tauri::Wry>>,
    last_hidden_at_ms: f64,
    last_tray_rect: Option<PhysRect>,
    last_placement: Option<PlacementRecord>,
    show_count: u64,
    hide_count: u64,
}

/// Owns the tray handle, the `panel` window and the toggle/blur-hide state machine. Stored in
/// `AppState`; every method is safe to call from the main thread (tray/menu/window handlers) or a
/// worker thread (autotest). The mutex is never held across Tauri window/menu calls.
pub struct PanelController {
    inner: Mutex<PanelInner>,
    events: Mutex<Vec<PanelEvent>>,
}

impl Default for PanelController {
    fn default() -> Self {
        Self::new()
    }
}

impl PanelController {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(PanelInner::default()),
            events: Mutex::new(Vec::new()),
        }
    }

    pub fn attach_tray(&self, tray: TrayIcon) {
        self.inner.lock().unwrap().tray = Some(tray);
    }

    pub fn tray(&self) -> Option<TrayIcon> {
        self.inner.lock().unwrap().tray.clone()
    }

    pub fn attach_panel(&self, window: WebviewWindow, native: NativePanelInfo) {
        let mut inner = self.inner.lock().unwrap();
        inner.window = Some(window);
        inner.native = Some(native);
    }

    pub fn set_menu_toggle_item(&self, item: MenuItem<tauri::Wry>) {
        self.inner.lock().unwrap().menu_toggle_item = Some(item);
    }

    /// Current label of the tray menu's Show/Hide item (should track panel visibility).
    pub fn menu_toggle_label(&self) -> Option<String> {
        let item = self.inner.lock().unwrap().menu_toggle_item.clone()?;
        item.text().ok()
    }

    pub fn window(&self) -> Option<WebviewWindow> {
        self.inner.lock().unwrap().window.clone()
    }

    pub fn native_info(&self) -> Option<NativePanelInfo> {
        self.inner.lock().unwrap().native.clone()
    }

    pub fn is_visible(&self) -> bool {
        self.window()
            .map(|w| w.is_visible().unwrap_or(false))
            .unwrap_or(false)
    }

    pub fn last_hidden_at_ms(&self) -> f64 {
        self.inner.lock().unwrap().last_hidden_at_ms
    }

    pub fn last_placement(&self) -> Option<PlacementRecord> {
        self.inner.lock().unwrap().last_placement.clone()
    }

    pub fn show_count(&self) -> u64 {
        self.inner.lock().unwrap().show_count
    }

    pub fn hide_count(&self) -> u64 {
        self.inner.lock().unwrap().hide_count
    }

    pub fn events(&self) -> Vec<PanelEvent> {
        self.events.lock().unwrap().clone()
    }

    pub fn clear_events(&self) {
        self.events.lock().unwrap().clear();
    }

    pub fn record_tray_rect(&self, rect: PhysRect) {
        self.inner.lock().unwrap().last_tray_rect = Some(rect);
    }

    pub fn last_tray_rect(&self) -> Option<PhysRect> {
        self.inner.lock().unwrap().last_tray_rect
    }

    pub fn clear_tray_rect(&self) {
        self.inner.lock().unwrap().last_tray_rect = None;
    }

    /// Live `tray.rect()` (non-zero only after layout), cached as the last tray rect.
    pub fn current_tray_rect(&self) -> Option<PhysRect> {
        let tray = self.tray()?;
        let rect = tray.rect().ok().flatten()?;
        let scale = self
            .window()
            .and_then(|w| w.primary_monitor().ok().flatten())
            .map(|m| m.scale_factor())
            .unwrap_or(1.0);
        let phys = rect_to_physical(rect, scale);
        if phys.width > 0.0 && phys.height > 0.0 {
            self.record_tray_rect(phys);
            Some(phys)
        } else {
            None
        }
    }

    fn log(&self, kind: &str, detail: Value) {
        let mut events = self.events.lock().unwrap();
        events.push(PanelEvent {
            at_ms: util::now_ms(),
            kind: kind.to_string(),
            detail,
        });
        if events.len() > 300 {
            let drain = events.len() - 300;
            events.drain(0..drain);
        }
    }

    fn update_menu_label(&self, visible: bool) {
        let item = self.inner.lock().unwrap().menu_toggle_item.clone();
        if let Some(item) = item {
            let _ = item.set_text(if visible {
                MENU_LABEL_HIDE
            } else {
                MENU_LABEL_SHOW
            });
        }
    }

    /// Electron `hide()`: only hides (and sets `lastHiddenAt`) when the panel is currently visible.
    pub fn hide(&self, reason: &str) -> bool {
        let Some(window) = self.window() else {
            self.log("hide_noop", json!({ "reason": reason, "why": "no_window" }));
            return false;
        };
        if !window.is_visible().unwrap_or(false) {
            self.log(
                "hide_noop",
                json!({ "reason": reason, "why": "not_visible" }),
            );
            return false;
        }
        match window.hide() {
            Ok(()) => {
                let now = util::now_ms();
                {
                    let mut inner = self.inner.lock().unwrap();
                    inner.last_hidden_at_ms = now;
                    inner.hide_count += 1;
                }
                self.update_menu_label(false);
                self.log("hide", json!({ "reason": reason, "at_ms": now }));
                true
            }
            Err(e) => {
                self.log(
                    "hide_failed",
                    json!({ "reason": reason, "error": e.to_string() }),
                );
                false
            }
        }
    }

    /// Electron `show(bounds)`: place -> show -> focus. Does not touch `lastHiddenAt`.
    pub fn show(&self, tray_rect: PhysRect, source: &str) -> Result<PlacementRecord, String> {
        let window = self
            .window()
            .ok_or_else(|| "panel window not attached".to_string())?;
        let record = place_panel(&window, tray_rect)?;
        if let Err(e) = window.show() {
            self.log(
                "show_failed",
                json!({ "source": source, "stage": "show", "error": e.to_string() }),
            );
            return Err(format!("panel.show: {e}"));
        }
        if let Err(e) = window.set_focus() {
            self.log(
                "show_failed",
                json!({ "source": source, "stage": "set_focus", "error": e.to_string() }),
            );
            return Err(format!("panel.set_focus: {e}"));
        }
        {
            let mut inner = self.inner.lock().unwrap();
            inner.last_tray_rect = Some(tray_rect);
            inner.last_placement = Some(record.clone());
            inner.show_count += 1;
        }
        self.update_menu_label(true);
        self.log("show", json!({ "source": source, "placement": record }));
        Ok(record)
    }

    /// Electron `toggle(bounds)`: hide if visible; otherwise suppress within 350 ms of the last
    /// hide, or show + focus.
    pub fn toggle(&self, tray_rect: PhysRect, source: &str) -> ToggleOutcome {
        let Some(window) = self.window() else {
            return ToggleOutcome::NoWindow;
        };
        let visible = window.is_visible().unwrap_or(false);
        let now = util::now_ms();
        let last_hidden = self.last_hidden_at_ms();
        match toggle_action(visible, now, last_hidden) {
            ToggleAction::Hide => {
                if self.hide(source) {
                    ToggleOutcome::Hidden {
                        source: source.to_string(),
                    }
                } else {
                    ToggleOutcome::HideFailed {
                        source: source.to_string(),
                    }
                }
            }
            ToggleAction::Suppress => {
                let since = now - last_hidden;
                self.log(
                    "toggle_suppressed",
                    json!({ "source": source, "since_hide_ms": since, "debounce_ms": DEBOUNCE_MS }),
                );
                ToggleOutcome::Debounced {
                    since_hide_ms: since,
                    debounce_ms: DEBOUNCE_MS,
                }
            }
            ToggleAction::Show => match self.show(tray_rect, source) {
                Ok(placement) => ToggleOutcome::Shown { placement },
                Err(error) => ToggleOutcome::ShowFailed { error },
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Setup: tray icon, menu, panel window
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrayInfo {
    pub id: String,
    pub icon_size: u32,
    pub icon_template: bool,
    pub icon_template_error: Option<String>,
    pub tooltip: String,
    pub title: String,
    pub menu_toggle_id: String,
    pub menu_toggle_label: String,
    pub menu_quit_id: String,
    pub menu_quit_label: String,
    pub menu_item_count: usize,
    pub menu_item_ids: Vec<String>,
    pub initial_rect_placeholder: Option<PhysRect>,
}

fn local_post(port: u16, path: &str) -> Result<(), String> {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nX-Desktop: 1\r\nX-Dash: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut response = [0u8; 64];
    let n = stream.read(&mut response).map_err(|e| e.to_string())?;
    let head = String::from_utf8_lossy(&response[..n]);
    if head.starts_with("HTTP/1.1 2") || head.starts_with("HTTP/1.0 2") {
        Ok(())
    } else {
        Err(head.lines().next().unwrap_or("request failed").to_string())
    }
}

/// Build the menu-bar tray icon: template icon (raw RGBA), tooltip + title, right-click menu
/// (Show/Hide Panel + Quit), left-click toggles the panel using `TrayIconEvent::Click.rect`.
pub fn setup_tray(app: &AppHandle, state: &Arc<AppState>) -> Result<TrayInfo, String> {
    let icon = Image::new_owned(
        template_icon_rgba(TRAY_ICON_SIZE),
        TRAY_ICON_SIZE,
        TRAY_ICON_SIZE,
    );
    let toggle_item = MenuItem::with_id(app, MENU_TOGGLE_ID, MENU_LABEL_SHOW, true, None::<&str>)
        .map_err(|e| format!("menu toggle item: {e}"))?;
    let refresh_item = MenuItem::with_id(
        app,
        MENU_REFRESH_ID,
        "立即刷新（车辆 + 换电）",
        true,
        None::<&str>,
    )
    .map_err(|e| format!("menu refresh item: {e}"))?;
    let open_item = MenuItem::with_id(app, MENU_OPEN_ID, "打开看板", true, None::<&str>)
        .map_err(|e| format!("menu open item: {e}"))?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT_ID, MENU_LABEL_QUIT, true, None::<&str>)
        .map_err(|e| format!("menu quit item: {e}"))?;
    let menu = MenuBuilder::new(app)
        .item(&refresh_item)
        .item(&open_item)
        .separator()
        .item(&toggle_item)
        .separator()
        .item(&quit_item)
        .build()
        .map_err(|e| format!("tray menu: {e}"))?;

    let state_for_menu = state.clone();
    let state_for_click = state.clone();
    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(icon)
        .tooltip(TRAY_TOOLTIP)
        .title(TRAY_TITLE)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .show_menu_on_right_click(true)
        .on_menu_event(move |app, event| {
            let id = event.id().as_ref().to_string();
            match id.as_str() {
                MENU_TOGGLE_ID => {
                    let rect = state_for_menu
                        .panel
                        .current_tray_rect()
                        .or_else(|| fallback_tray_rect(app));
                    match rect {
                        Some(rect) => {
                            let outcome = state_for_menu.panel.toggle(rect, "tray_menu");
                            eprintln!("[tray] menu toggle rect={rect:?} -> {outcome:?}");
                        }
                        None => eprintln!("[tray] menu toggle ignored: no tray rect / monitor"),
                    }
                }
                MENU_OPEN_ID => {
                    if let Some(main) = app.get_webview_window("main") {
                        let _ = main.show();
                        let _ = main.unminimize();
                        let _ = main.set_focus();
                    }
                    state_for_menu.panel.hide("tray_menu_open");
                }
                MENU_REFRESH_ID => {
                    let port = state_for_menu.port();
                    let state_clone = state_for_menu.clone();
                    std::thread::spawn(move || {
                        match local_post(port, "/api/fetch-now") {
                            Ok(()) => eprintln!("[tray] refresh requested"),
                            Err(err) => eprintln!("[tray] refresh failed: {err}"),
                        }
                        state_clone.push_tray_event(json!({"type": "refresh"}));
                        state_clone.push_main_event(json!({"type": "dataUpdated"}));
                    });
                }
                MENU_QUIT_ID => {
                    eprintln!("[tray] menu quit -> app.exit(0)");
                    app.exit(0);
                }
                other => eprintln!("[tray] unhandled menu event id={other}"),
            }
        })
        .on_tray_icon_event(move |tray, event| match event {
            TrayIconEvent::Click {
                button,
                button_state,
                rect,
                position,
                ..
            } => {
                eprintln!(
                    "[tray] click button={button:?} state={button_state:?} position={position:?} rect={rect:?}"
                );
                if button == MouseButton::Left && button_state == MouseButtonState::Up {
                    let app = tray.app_handle();
                    let scale = app
                        .primary_monitor()
                        .ok()
                        .flatten()
                        .map(|m| m.scale_factor())
                        .unwrap_or(1.0);
                    let phys = rect_to_physical(rect, scale);
                    let outcome = state_for_click.panel.toggle(phys, "tray_click");
                    eprintln!("[tray] left click toggle rect={phys:?} -> {outcome:?}");
                }
            }
            TrayIconEvent::Enter { .. }
            | TrayIconEvent::Move { .. }
            | TrayIconEvent::Leave { .. } => {}
            other => eprintln!("[tray] tray event {other:?}"),
        })
        .build(app)
        .map_err(|e| format!("tray build: {e}"))?;

    let (icon_template, icon_template_error) = match tray.icon_is_template() {
        Ok(v) => (v, None),
        Err(e) => (false, Some(e.to_string())),
    };
    let scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| m.scale_factor())
        .unwrap_or(1.0);
    let initial_rect_placeholder = tray
        .rect()
        .ok()
        .flatten()
        .map(|r| rect_to_physical(r, scale));
    let menu_items = menu.items().unwrap_or_default();
    let menu_item_ids: Vec<String> = menu_items
        .iter()
        .map(|i| i.id().as_ref().to_string())
        .collect();
    let menu_toggle_label = toggle_item
        .text()
        .unwrap_or_else(|_| MENU_LABEL_SHOW.to_string());
    let menu_quit_label = quit_item
        .text()
        .unwrap_or_else(|_| MENU_LABEL_QUIT.to_string());

    state.panel.attach_tray(tray);
    state.panel.set_menu_toggle_item(toggle_item);

    Ok(TrayInfo {
        id: TRAY_ID.to_string(),
        icon_size: TRAY_ICON_SIZE,
        icon_template,
        icon_template_error,
        tooltip: TRAY_TOOLTIP.to_string(),
        title: TRAY_TITLE.to_string(),
        menu_toggle_id: MENU_TOGGLE_ID.to_string(),
        menu_toggle_label,
        menu_quit_id: MENU_QUIT_ID.to_string(),
        menu_quit_label,
        menu_item_count: menu_items.len(),
        menu_item_ids,
        initial_rect_placeholder,
    })
}

/// Build the hidden `panel` window (342×470, frameless, transparent, always-on-top, skip-taskbar,
/// non-resizable, not visible/focused initially) loading `http://127.0.0.1:<port>/panel.html`.
/// Navigation is restricted to the exact local origin; popups are denied.
pub fn create_panel_window(app: &AppHandle, port: u16) -> Result<WebviewWindow, String> {
    let url: tauri::Url = format!("http://127.0.0.1:{port}/tray.html")
        .parse()
        .map_err(|e| format!("invalid panel url: {e}"))?;
    WebviewWindowBuilder::new(app, PANEL_LABEL, WebviewUrl::External(url))
        .title("NIO Mate")
        .initialization_script(include_str!("shim_tray.js"))
        .inner_size(PANEL_WIDTH, PANEL_DEFAULT_HEIGHT)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .closable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .visible_on_all_workspaces(true)
        // Electron panel uses backgroundThrottling: true (~= Throttle); the panel is only visible
        // while open, so throttled timers while hidden are acceptable.
        .background_throttling(BackgroundThrottlingPolicy::Throttle)
        .on_navigation(move |u| {
            u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && u.port() == Some(port)
        })
        .on_new_window(|_u, _f| NewWindowResponse::Deny)
        .build()
        .map_err(|e| format!("build panel window: {e}"))
}

/// Create tray + panel, apply native behavior + vibrancy, and attach both to `state.panel`.
pub fn setup_tray_and_panel(
    app: &AppHandle,
    state: &Arc<AppState>,
    port: u16,
) -> Result<(TrayInfo, NativePanelInfo), String> {
    let tray_info = setup_tray(app, state)?;
    let panel = create_panel_window(app, port)?;
    let native = apply_native_panel_behavior(app, &panel)?;
    state.panel.attach_panel(panel, native.clone());
    eprintln!(
        "[tray] tray+panel ready: icon_template={} level={} collection_behavior={} (0x{:x}) flags={:?} vibrancy_applied={} material={:?} state={:?} error={:?}",
        tray_info.icon_template,
        native.level,
        native.collection_behavior_raw,
        native.collection_behavior_raw,
        native.collection_behavior_flags,
        native.vibrancy_applied,
        native.vibrancy_material_name,
        native.vibrancy_state_raw,
        native.vibrancy_error
    );
    Ok((tray_info, native))
}

/// `POC_TRAY_DEMO=1` helper: wait for the real tray rect after the event loop has started, then
/// run the normal show sequence (place → show → focus). Used for a real launch + screenshot.
pub fn spawn_demo_show(app: &AppHandle, state: &Arc<AppState>) {
    let app = app.clone();
    let state = state.clone();
    std::thread::Builder::new()
        .name("tray-demo".into())
        .spawn(move || {
            let live = wait_for_tray_rect(&app, Duration::from_secs(5));
            let (rect, source) = match live {
                Some(r) => (r, "tray.rect()_after_layout"),
                None => match fallback_tray_rect(&app) {
                    Some(r) => (r, "fallback_synthetic"),
                    None => {
                        eprintln!("[tray] demo: no tray rect and no monitor; panel not shown");
                        return;
                    }
                },
            };
            eprintln!("[tray] demo: showing panel for tray rect {rect:?} (source={source})");
            match state.panel.show(rect, "tray_demo") {
                Ok(rec) => eprintln!(
                    "[tray] demo: panel shown placement x={} y={} w={} h={} monitor_work_area={:?} scale={}",
                    rec.placement.x,
                    rec.placement.y,
                    rec.placement.width,
                    rec.placement.height,
                    rec.monitor.work_area,
                    rec.scale_factor
                ),
                Err(e) => eprintln!("[tray] demo: show failed: {e}"),
            }
            // Brief post-show diagnostics (visible/focused/native state).
            std::thread::sleep(Duration::from_millis(600));
            if let Some(panel) = state.panel.window() {
                eprintln!(
                    "[tray] demo: post-show visible={:?} focused={:?} position={:?} size={:?} scale={:?}",
                    panel.is_visible(),
                    panel.is_focused(),
                    panel.outer_position(),
                    panel.outer_size(),
                    panel.scale_factor()
                );
            }
            if let Ok(info) = inspect_native_panel(&app, &state.panel.window().unwrap()) {
                eprintln!(
                    "[tray] demo: native level={} collection_behavior={} vibrancy_applied={} material={:?}",
                    info.level, info.collection_behavior_raw, info.vibrancy_applied, info.vibrancy_material_name
                );
            }
        })
        .ok();
}

/// Resize the panel to an auto-measured content height, clamped to the current monitor work area
/// (Electron `tray-panel.ts` resize handler parity).
pub fn resize_panel(window: &WebviewWindow, requested_height: f64) -> Result<(), String> {
    if !requested_height.is_finite() {
        return Err("面板高度无效".into());
    }
    let position = window.outer_position().map_err(|e| e.to_string())?;
    let size = window.outer_size().map_err(|e| e.to_string())?;
    let monitors = window.available_monitors().map_err(|e| e.to_string())?;
    let mut max_height = 240.0_f64;
    for monitor in monitors {
        let area = monitor.work_area();
        let left = area.position.x as f64;
        let right = left + area.size.width as f64;
        if (position.x as f64) >= left && (position.x as f64) <= right {
            max_height = (area.position.y as f64 + area.size.height as f64
                - position.y as f64
                - 8.0 * monitor.scale_factor())
            .max(240.0);
            break;
        }
    }
    let height = requested_height.ceil().max(220.0).min(max_height);
    window
        .set_size(PhysicalSize::new(size.width, height.round() as u32))
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// Unit tests (pure logic: icon, placement, monitor selection, debounce, constants)
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> PhysRect {
        PhysRect {
            x,
            y,
            width,
            height,
        }
    }

    fn monitor(name: &str, x: f64, y: f64, width: f64, height: f64, scale: f64) -> MonitorInfo {
        MonitorInfo {
            name: Some(name.to_string()),
            bounds: rect(x, y, width, height),
            work_area: rect(x, y + 30.0 * scale, width, height - 30.0 * scale),
            scale_factor: scale,
        }
    }

    #[test]
    fn template_icon_is_rgba_with_glyph_and_transparent_background() {
        let rgba = template_icon_rgba(TRAY_ICON_SIZE);
        assert_eq!(rgba.len(), (TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4) as usize);
        // Corner is transparent; RGB is white.
        assert_eq!(&rgba[0..4], &[255, 255, 255, 0]);
        let opaque = rgba.chunks_exact(4).filter(|p| p[3] == 255).count();
        assert!(opaque > 30, "expected an opaque N glyph, got {opaque} px");
        assert!(opaque < (TRAY_ICON_SIZE * TRAY_ICON_SIZE) as usize);
        // Every pixel is white RGB.
        assert!(rgba
            .chunks_exact(4)
            .all(|p| p[0] == 255 && p[1] == 255 && p[2] == 255));
    }

    #[test]
    fn placement_centers_panel_under_tray_with_6px_gap() {
        let tray = rect(2600.0, 0.0, 68.0, 30.0);
        let work = rect(0.0, 30.0, 3440.0, 1320.0);
        let p = compute_placement(tray, work, 342.0, 470.0, 1.0);
        assert_eq!(p.x, 2463); // round(2600 + 34 - 171)
        assert_eq!(p.y, 36); // 0 + 30 + 6
        assert_eq!(p.width, 342);
        assert_eq!(p.height, 470);
        assert_eq!(p.max_height, 1306.0); // 30 + 1320 - 36 - 8
        assert!(!p.clamped_x);
        assert!(!p.shrunk);
        assert_eq!(p.gap_px, 6.0);
        assert_eq!(p.margin_px, 8.0);
    }

    #[test]
    fn placement_clamps_x_to_work_area_with_8px_margin() {
        let work = rect(0.0, 30.0, 3440.0, 1320.0);
        // Tray at the far right: raw x = 3400 + 20 - 171 = 3249 -> right limit 3440 - 342 - 8 = 3090.
        let right = compute_placement(rect(3400.0, 0.0, 40.0, 30.0), work, 342.0, 470.0, 1.0);
        assert_eq!(right.x, 3090);
        assert!(right.clamped_x);
        // Tray at the far left: raw x = 0 + 10 - 171 = -161 -> left limit 8.
        let left = compute_placement(rect(0.0, 0.0, 20.0, 30.0), work, 342.0, 470.0, 1.0);
        assert_eq!(left.x, 8);
        assert!(left.clamped_x);
        // Tray in the middle: unclamped.
        let mid = compute_placement(rect(1500.0, 0.0, 30.0, 30.0), work, 342.0, 470.0, 1.0);
        assert_eq!(mid.x, 1344); // 1500 + 15 - 171
        assert!(!mid.clamped_x);
    }

    #[test]
    fn placement_narrow_work_area_matches_electron_max_min_order() {
        // Work area narrower than panel + 16: Electron's outer Math.max picks area.x + 8.
        let tray = rect(100.0, 0.0, 30.0, 30.0);
        let work = rect(0.0, 30.0, 300.0, 800.0);
        let p = compute_placement(tray, work, 342.0, 470.0, 1.0);
        assert_eq!(p.x, 8);
        assert!(p.clamped_x);
    }

    #[test]
    fn placement_shrinks_height_and_keeps_240_floor() {
        // Normal shrink: maxHeight = area.bottom (30 + 400) - y (36) - 8 = 386.
        let work = rect(0.0, 30.0, 1440.0, 400.0);
        let p = compute_placement(rect(600.0, 0.0, 30.0, 30.0), work, 342.0, 470.0, 1.0);
        assert_eq!(p.y, 36);
        assert_eq!(p.max_height, 386.0);
        assert!(p.shrunk);
        assert_eq!(p.height, 386);

        // Tiny work area: remaining 156 < 240 floor -> height 240 (may overflow bottom, Electron parity).
        let tiny = rect(0.0, 30.0, 1440.0, 200.0);
        let p2 = compute_placement(rect(600.0, 0.0, 30.0, 30.0), tiny, 342.0, 470.0, 1.0);
        assert_eq!(p2.max_height, 240.0);
        assert!(p2.shrunk);
        assert_eq!(p2.height, 240);
    }

    #[test]
    fn placement_preserves_smaller_current_height() {
        // Height after a previous shrink is preserved; placement never grows it back.
        let work = rect(0.0, 30.0, 3440.0, 1320.0);
        let p = compute_placement(rect(2600.0, 0.0, 68.0, 30.0), work, 342.0, 300.0, 1.0);
        assert_eq!(p.height, 300);
        assert!(!p.shrunk);
    }

    #[test]
    fn placement_scales_gap_margin_and_floors_on_retina() {
        let tray = rect(5200.0, 0.0, 136.0, 60.0);
        let work = rect(0.0, 60.0, 6880.0, 2640.0);
        let p = compute_placement(tray, work, 684.0, 940.0, 2.0);
        assert_eq!(p.x, 4926); // round(5200 + 68 - 342)
        assert_eq!(p.y, 72); // 60 + 6*2
        assert_eq!(p.gap_px, 12.0);
        assert_eq!(p.margin_px, 16.0);
        assert_eq!(p.max_height, 2612.0); // 60 + 2640 - 72 - 16
        assert_eq!(p.height, 940);
        assert!(!p.shrunk);

        // Right clamp at 2x: right limit = 6880 - 684 - 16 = 6180.
        let right = compute_placement(rect(6800.0, 0.0, 80.0, 60.0), work, 684.0, 940.0, 2.0);
        assert_eq!(right.x, 6180);

        // Height floor at 2x is 480: area.bottom (60 + 500) - y (72) - 16 = 472 < 480 -> 480.
        let tiny = rect(0.0, 60.0, 2000.0, 500.0);
        let p2 = compute_placement(tray, tiny, 684.0, 940.0, 2.0);
        assert_eq!(p2.y, 72);
        assert_eq!(p2.max_height, 480.0);
        assert!(p2.shrunk);
        assert_eq!(p2.height, 480);
    }

    #[test]
    fn pick_monitor_selects_the_monitor_containing_the_tray_rect() {
        let side_by_side = vec![
            monitor("left", 0.0, 0.0, 1920.0, 1080.0, 1.0),
            monitor("right", 1920.0, 0.0, 2560.0, 1440.0, 1.0),
        ];
        assert_eq!(
            pick_monitor(rect(4000.0, 0.0, 68.0, 30.0), &side_by_side),
            Some(1)
        );
        assert_eq!(
            pick_monitor(rect(100.0, 0.0, 68.0, 30.0), &side_by_side),
            Some(0)
        );

        // Stacked monitors: second monitor below the first.
        let stacked = vec![
            monitor("top", 0.0, 0.0, 1920.0, 1080.0, 1.0),
            monitor("bottom", 0.0, 1080.0, 1920.0, 1080.0, 1.0),
        ];
        assert_eq!(
            pick_monitor(rect(1000.0, 1080.0, 68.0, 30.0), &stacked),
            Some(1)
        );
        assert_eq!(
            pick_monitor(rect(1000.0, 0.0, 68.0, 30.0), &stacked),
            Some(0)
        );

        // Negative-origin monitor to the left of the primary.
        let negative = vec![
            monitor("left", -1920.0, 0.0, 1920.0, 1080.0, 1.0),
            monitor("primary", 0.0, 0.0, 2560.0, 1440.0, 1.0),
        ];
        assert_eq!(
            pick_monitor(rect(-500.0, 0.0, 68.0, 30.0), &negative),
            Some(0)
        );
        assert_eq!(
            pick_monitor(rect(2000.0, 0.0, 68.0, 30.0), &negative),
            Some(1)
        );

        // No overlap: nearest by centre distance.
        let far = vec![
            monitor("a", 0.0, 0.0, 1000.0, 1000.0, 1.0),
            monitor("b", 0.0, 2000.0, 1000.0, 1000.0, 1.0),
        ];
        assert_eq!(pick_monitor(rect(100.0, -500.0, 68.0, 30.0), &far), Some(0));
        assert_eq!(pick_monitor(rect(100.0, 4000.0, 68.0, 30.0), &far), Some(1));

        // Empty list -> None.
        assert_eq!(pick_monitor(rect(0.0, 0.0, 10.0, 10.0), &[]), None);
    }

    #[test]
    fn toggle_state_machine_matches_electron_debounce() {
        // First ever click: lastHiddenAt = 0 -> show.
        assert_eq!(toggle_action(false, 1_000_000.0, 0.0), ToggleAction::Show);
        // Visible -> hide regardless of timestamps.
        assert_eq!(toggle_action(true, 1_000_000.0, 0.0), ToggleAction::Hide);
        assert_eq!(
            toggle_action(true, 1_000_000.0, 999_999.0),
            ToggleAction::Hide
        );
        // Blur hide at t = 1000: clicks at +0, +100, +349 are suppressed (< 350).
        for delta in [0.0, 1.0, 100.0, 349.0, 349.9] {
            assert_eq!(
                toggle_action(false, 1000.0 + delta, 1000.0),
                ToggleAction::Suppress,
                "delta {delta} must be suppressed"
            );
        }
        // At exactly 350 ms the debounce window has elapsed -> show.
        assert_eq!(toggle_action(false, 1350.0, 1000.0), ToggleAction::Show);
        assert_eq!(toggle_action(false, 1400.0, 1000.0), ToggleAction::Show);
        // Hide never happened (lastHiddenAt = 0) -> any real epoch timestamp shows.
        assert_eq!(
            toggle_action(false, 1_700_000_000_000.0, 0.0),
            ToggleAction::Show
        );
        // With a tiny clock and lastHiddenAt = 0 the 350 ms window is still active.
        assert_eq!(toggle_action(false, 1.0, 0.0), ToggleAction::Suppress);
    }

    #[test]
    fn phys_rect_helpers() {
        let a = rect(0.0, 0.0, 100.0, 100.0);
        let b = rect(50.0, 50.0, 100.0, 100.0);
        assert_eq!(intersection_area(a, b), 2500.0);
        assert_eq!(intersection_area(a, rect(200.0, 200.0, 10.0, 10.0)), 0.0);
        assert_eq!(a.center(), (50.0, 50.0));
        assert!(a.contains(50.0, 50.0));
        assert!(!a.contains(101.0, 50.0));
        assert_eq!(a.right(), 100.0);
        assert_eq!(a.bottom(), 100.0);
    }

    #[test]
    fn frozen_constants_and_native_expectations() {
        assert_eq!(PANEL_WIDTH, 342.0);
        assert_eq!(PANEL_DEFAULT_HEIGHT, 470.0);
        assert_eq!(PANEL_GAP, 6.0);
        assert_eq!(PANEL_MARGIN, 8.0);
        assert_eq!(PANEL_MAX_HEIGHT_FLOOR, 240.0);
        assert_eq!(DEBOUNCE_MS, 350.0);
        assert_eq!(NSPopUpMenuWindowLevel, 101);
        // CanJoinAllSpaces (1) | IgnoresCycle (64) | FullScreenAuxiliary (256) = 321.
        assert_eq!(expected_collection_behavior().0, 321);
        assert_eq!(
            collection_behavior_flags(expected_collection_behavior()).len(),
            3
        );
        let panel_style = style_mask_flags(NSWindowStyleMask::FullSizeContentView);
        assert_eq!(panel_style, vec!["FullSizeContentView (1<<15)".to_string()]);
        assert!(style_mask_flags(NSWindowStyleMask::Titled).contains(&"Titled (1<<0)".to_string()));
        assert_eq!(VIBRANCY_MATERIAL_POPOVER, 6);
        assert_eq!(VIBRANCY_RADIUS, 12.0);
    }
}
