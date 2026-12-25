# Phase 2 Tauri POC — Tray Icon & Panel Build Report (`notes/build-tray.md`)

Date: 2026-12-24. Machine: macOS 27.0 (build 26A428), arm64, Aqua GUI session. Rust 1.95.0 (Homebrew) for the original build; **round-3 rebuild (2026-12-25 01:29 local) used Rust 1.100.1** (`Cargo.toml` `rust-version = "1.95"`). Round-3 values are in §8 (current; round 4 did not modify `src/tray.rs` or re-run `tray`, so the round-3 tray evidence is retained).
available, single display 3440×1440 @ scale 1.0 (`Monitor #13363`, work area `(0,30) 3440×1320`).
Worktree: `/Users/kale/NIO-Mate-poc` (branch `feat/tauri-poc`). App root: `/Users/kale/NIO-Mate-poc/poc/tauri-poc`.
`/Users/kale/NIO-Mate` was not touched (`git status` clean).

Toolchain/crates: `tauri 2.13.1` (features `tray-icon`, `macos-private-api`), `tray-icon 0.27.0`,
`window-vibrancy 0.9.0` (direct; tauri still pulls 0.8.1), `objc2 0.6.5`, `objc2-app-kit 0.3.2`
(features `NSWindow`, `NSApplication`, `NSScreen`, `NSView`, `NSResponder`, `NSVisualEffectView`),
`wry 0.58.2`, `tao 0.38.0`. No Tauri CLI.

---

## 1. What was built

| File | Change |
|---|---|
| `src/tray.rs` (new) | Tray icon (18×18 raw-RGBA template "N" monogram generated in code), tooltip `NIO Mate`, menu-bar title `蔚来` (Electron `buildTrayTitle` no-data default), right-click menu (`Show Panel`/`Hide Panel` + separator + `Quit`), left-click handler using `TrayIconEvent::Click.rect`; `panel` window builder (`/panel.html`); native AppKit glue (`NSPopUpMenuWindowLevel`, collection behavior, no shadow, non-movable, vibrancy via `window-vibrancy`); monitor selection + Electron placement formula; `PanelController` state machine (350 ms debounce); `POC_TRAY_DEMO` show helper; 11 unit tests. |
| `src/panel.html` (new) | Panel UI served at `/panel.html`: title `NIO Mate`, status pill (`已连接`/`连接失败`), 4 rows (`账号`, `车辆`, `续航`, `轮询`) fed by `GET /api/panel`, footer with origin + IPC status (`IPC pong` via `ping` command). Transparent html/body, 12 px rounded card, light/dark colors, vibrancy shows through. |
| `src/server.rs` | Routes `/panel.html` (`include_str!("panel.html")`) and `/api/panel` (synthetic POC rows, origin, port, `server_time_ms`). |
| `src/state.rs` | `AppState.panel: PanelController`. |
| `src/main.rs` | `mod tray`; `on_window_event`: for label `panel`, `WindowEvent::Focused(false)` → `state.panel.hide("window_focused_false")`. Login `Destroyed` routing unchanged. |
| `src/commands.rs` | `start_interactive` now creates tray + hidden panel after the server binds (alongside the main window). `POC_TRAY_DEMO=1` skips the main window and shows the panel at the real tray rect after layout. |
| `src/autotest.rs` | `POC_AUTOTEST=tray` mode (`mode_tray`) + `PANEL_PROBE_BODY` + `capture_screenshot`; dispatch/known-modes list updated. |
| `Cargo.toml` / `Cargo.lock` | `tauri` features `tray-icon`, `macos-private-api`; `window-vibrancy = "0.9.0"`; `objc2-app-kit` dependency. |
| `tauri.conf.json` | `app.macOSPrivateApi: true` (runtime no-op since Tauri 2.12.1; required for `macos-private-api` feature parity / vibrancy). |
| `capabilities/app.json` | **Unchanged** — it already listed `windows: ["main", "panel"]`, `local: false`, `remote.urls: ["http://127.0.0.1:*"]`, permissions `core:default` + app `default`. The `tray` autotest proves the panel at the actual bound port can invoke `ping` (`pong`). |
| `scripts/run-autotests.sh` | Runs `tray` after `ui-commands` with `POC_TRAY_SCREENSHOT=$EVID/tray-panel-autotest.png`; `POC_SKIP_TRAY=1` skips it. |
| `README.md` | Intro/layout/modes table updated; §11 "Tray icon and panel" added. |
| `notes/build-tray.md` | This report. |

New evidence (all under `evidence/`): `tray.json`, `tray-panel.png`, `tray-panel-autotest.png`,
`tray-menu.png`, `tray-panel-crop.png`, `tray-menu-crop.png`, `tray-build.log`, `tray-test.log`,
`logs/tray.stdout.json`, `logs/tray.stderr.log`, `logs/tray-demo.stderr.log`,
`logs/tray-clicks.stderr.log`, `logs/tray-menu-clicks.stderr.log`.

### Tray icon
- 18×18 template image built in code: `Image::new_owned(template_icon_rgba(18), 18, 18)`; white RGB,
  alpha = "N" monogram glyph coverage (transparent background). Registered with
  `TrayIconBuilder::icon_templated`; `tray.icon_is_template()` read back `true`.
- `tooltip("NIO Mate")`, `title("蔚来")`, `show_menu_on_left_click(false)`,
  `show_menu_on_right_click(true)`.
- Left click (`MouseButton::Left` + `MouseButtonState::Up`) → `rect_to_physical(rect, scale)` from
  the event → `state.panel.toggle(phys, "tray_click")`.
- Right click → tray-icon crate shows the attached `NSMenu` (`Show Panel` / `Hide Panel`, separator,
  `Quit`). Menu toggle uses `current_tray_rect()` (`tray.rect()`, since menu events carry no rect)
  with a synthetic fallback; `Quit` → `app.exit(0)`. The toggle item label is updated on every
  show/hide (`Show Panel` ↔ `Hide Panel`).

### Panel window (`label = "panel"`)
`WebviewWindowBuilder` options: `title("NIO Mate")`, `inner_size(342, 470)`, `resizable(false)`,
`maximizable(false)`, `minimizable(false)`, `closable(false)`, `decorations(false)`,
`transparent(true)`, `shadow(false)`, `always_on_top(true)`, `skip_taskbar(true)`, `visible(false)`,
`focused(false)`, `visible_on_all_workspaces(true)`,
`background_throttling(BackgroundThrottlingPolicy::Throttle)`, `on_navigation` restricted to
`http://127.0.0.1:<bound port>`, `on_new_window → Deny`. URL:
`http://127.0.0.1:<bound port>/panel.html` (`WebviewUrl::External`).
`skip_taskbar` is a no-op on macOS (documented by the scout); the unbundled binary has a Dock icon.

### Native macOS behavior (`src/tray.rs`)
Applied on the main thread via `panel.ns_window()` (`objc2-app-kit`), then read back:
- `setLevel(NSPopUpMenuWindowLevel)` → read back **101** (`NSPopUpMenuWindowLevel`).
- `setCollectionBehavior(CanJoinAllSpaces | FullScreenAuxiliary | IgnoresCycle)` → read back raw
  **321** (`0x141` = 1 | 64 | 256), flags `["CanJoinAllSpaces (1<<0)", "IgnoresCycle (1<<6)",
  "FullScreenAuxiliary (1<<8)"]`.
- `setHasShadow(false)`, `setHidesOnDeactivate(false)`, `setMovable(false)` → read back
  `has_shadow=false`, `hides_on_deactivate=false`, `movable=false`.
- `styleMask` read back `32768` (`FullSizeContentView` only; no `Titled`/`Resizable`/`Closable`).
- **Vibrancy**: `window_vibrancy::apply_vibrancy(&panel, NSVisualEffectMaterial::Popover,
  Some(NSVisualEffectState::FollowsWindowActiveState), Some(12.0))` compiled and ran with
  `macOSPrivateApi: true` + `macos-private-api` feature. Verified by inspecting the content view
  subviews: `NSVisualEffectView` present, tag `91376254` (window-vibrancy's
  `NS_VIEW_TAG_BLUR_VIEW`), material raw `6` (`Popover`), state raw `0`
  (`FollowsWindowActiveState`), radius `12.0`, `vibrancy_applied=true`, `error=null`. Screenshots
  show the desktop blurred through the panel with 12 px rounded corners.

---

## 2. State machine (`PanelController`)

Electron source: `electron/tray-panel.ts` (`hide()` lines 121–126, `toggle()` 128–136,
`show()` 112–119, blur handler 75–79, `place()` 95–110). `scripts/tray-panel.test.ts` covers the
dashboard data and time helpers, not the debounce; debounce parity is against `electron/tray-panel.ts`.

Fields: `last_hidden_at_ms` (initial `0`), window visible state, `last_tray_rect`, event log.
The window is created once at startup in `HIDDEN` (`visible(false)`, `focused(false)`).

```
                 toggle(rect) while visible                     hide(reason) [visible]
   ┌───────┐ ────────────────────────────────────────► ┌───────┐ ───────────────────────┐
   │ SHOWN │                                           │ SHOWN │ ◄── no-op if already  │
   └───────┘ ◄──────────────────────────────────────── └───────┘     hidden (guard)   │
       ▲        toggle(rect), hidden, now-lastHiddenAt >= 350        │                  │
       │                                                             │ WindowEvent::Focused(false)
       │                                                             ▼
   ┌────────┐   toggle(rect), hidden, now-lastHiddenAt < 350   ┌────────┐
   │ HIDDEN │ ◄────────── suppressed (no-op, lastHiddenAt kept)│ HIDDEN │ lastHiddenAt = now
   └────────┘                                                  └────────┘
```

| Event | Condition | Action | `lastHiddenAt` |
|---|---|---|---|
| `toggle(rect)` | window visible | `hide(source)` | set to `now` |
| `toggle(rect)` | hidden, `now - lastHiddenAt < 350` | suppressed (`Debounced`) | unchanged |
| `toggle(rect)` | hidden, `now - lastHiddenAt >= 350` (incl. first click: `lastHiddenAt = 0`) | `show(rect, source)` = place → show → `set_focus` | unchanged |
| `hide(reason)` | window visible | `hide()` | set to `now` |
| `hide(reason)` | window hidden / absent | no-op | unchanged |
| `WindowEvent::Focused(false)` on `panel` | — | `hide("window_focused_false")` | set to `now` if visible |
| tray menu `Show/Hide Panel` | — | `toggle(current_tray_rect(), "tray_menu")` | as above |
| tray menu `Quit` | — | `app.exit(0)` | — |

- Debounce constant `DEBOUNCE_MS = 350.0`; comparison is strict `< 350` (exactly 350 ms shows),
  matching `Date.now() - lastHiddenAt < 350` in Electron. `toggle_action()` is a pure function and
  unit-tested at 0/1/100/349/349.9/350/400 ms.
- `show()` order: compute placement → `set_size` only if the height must shrink → `set_position` →
  `window.show()` → `window.set_focus()` → update menu label (`Hide Panel`) → log. `show()` never
  changes `lastHiddenAt`.
- `hide()` updates the menu label to `Show Panel` and sets `lastHiddenAt` only on a real hide.
- Why the debounce exists: clicking the tray icon while the panel is open blurs the panel (hide sets
  `lastHiddenAt`) and then delivers the tray click; suppressing clicks within 350 ms prevents the
  same click from re-opening the panel. Both event orders are safe: if the tray click arrives first,
  `toggle` hides directly and the following blur `hide()` is a no-op (observed in the real-click run
  below); if blur arrives first, the click is suppressed (exercised in the autotest via a helper
  window).
- Deviation from Electron: the panel is created eagerly at startup (Electron creates it lazily in
  `ensureWindow` and waits up to 60×100 ms for the port). The POC binds the server before building
  the panel, so the port is always known and no port wait/retry/load-failure destroy path exists.
  Blur-hide has no DevTools-open exception (Electron skips blur-hide when DevTools are open); note
  that debug builds are inspectable (`WKWebView.isInspectable=true`; `POC_OPEN_DEVTOOLS=1` opens the
  Inspector for a visible interactive login window) and release builds are not (`is_inspectable=false`),
  but the panel still hides on focus loss with DevTools open (T5 FAIL). `resize` IPC (min 220 / max floor 240 clamp) is not implemented
  (not requested); `PANEL_MIN_HEIGHT = 220` is reserved and `compute_placement` preserves a
  previously shrunk height and never grows it back (Electron parity).

---

## 3. Positioning and monitor selection

Electron `place(bounds)` parity in **physical pixels**, scaled by the selected monitor's
`scale_factor` `s` (logical constants 6 / 8 / 240 become `6s` / `8s` / `240s`):

```
x_raw   = round(tray.x + tray.width/2 - width/2)
x       = max(workArea.x + 8s, min(x_raw, workArea.x + workArea.width - width - 8s))
y       = round(tray.y + tray.height + 6s)
maxH    = max(240s, workArea.y + workArea.height - y - 8s)
height  = min(currentHeight, maxH)          // shrink only; width stays current width
```

- `max`/`min` order preserved verbatim: if the work area is narrower than `width + 16s`, the left
  margin wins (Electron behavior).
- The panel size used is the current `outer_size()` (so a shrunk height is preserved; no resize IPC
  in the POC so it is 342×470 logical = 342×470 physical at scale 1).
- **Monitor selection**: `collect_monitors()` reads `available_monitors()` →
  `position()/size()` (bounds, physical) and `work_area()` (physical top-left, from
  `NSScreen.visibleFrame`, excludes menu bar/Dock). `pick_monitor(tray_rect, monitors)` picks the
  monitor with the largest intersection area with the tray rect (Electron `getDisplayMatching`),
  then the monitor containing the tray centre, then nearest centre; `None` only if no monitors.
- Tray rect source: `TrayIconEvent::Click.rect` for clicks (physical on macOS; `to_physical(scale)`
  is a no-op for physical and converts logical on other platforms using the primary monitor's
  scale); `tray.rect()` for the menu toggle and the `POC_TRAY_DEMO` launch. Immediately after
  creation `tray.rect()` is a placeholder (`(0,1440) 66×0`); `wait_for_tray_rect()` polls until
  non-zero (round-3 real rect `(2679,0) 66×30`; the earlier §7 run observed `(2595,0)` and
  pre-remediation runs `(2590,0)`). Fallback if never valid: synthetic 24×24 rect at the top-right of the
  primary display's bounds (`source = "fallback_synthetic"`, not used here).
- Observed (round-3 autotest run, 17:31Z): tray rect `(2679,0) 66×30`; monitor bounds `(0,0) 3440×1440`,
  work area `(0,30) 3440×1320`, scale 1.0; expected placement `x=2541` (`2679+33-171`), `y=36`
  (`0+30+6`), `342×470`, `max_height=1306`, `clamped_x=false`, `shrunk=false`; actual
  `outer_position=(2541,36)`, `outer_size=342×470`, `inner_size=342×470` — exact match. (The §7 run
  observed tray rect `(2595,0)` / panel `(2457,36)`; pre-remediation runs `(2590,0)` / `(2452,36)`;
  the formula result tracks the menu-bar item position.)
- Multi-monitor selection logic is unit-tested with side-by-side, stacked, negative-origin and
  non-overlapping monitor layouts. Only a single display was physically attached, so a real
  multi-monitor run was not performed. Mixed-DPI caveat: Tauri/tao compute monitor positions from
  `CGDisplayBounds` scaled per-display, which is not consistent across displays with different
  scale factors; the POC uses Tauri's values as-is and applies the selected monitor's scale factor
  to the logical constants.

---

## 4. Commands and results

```bash
cd /Users/kale/NIO-Mate-poc/poc/tauri-poc

cargo build                                   # OK, 0 warnings (evidence/tray-build.log)
cargo test                                    # round 3: 34 passed; 0 failed (evidence/cargo-test.log; original tray build: 30 passed, evidence/tray-test.log)
# 19 existing + 11 tray tests (icon, placement x5, monitor pick, debounce, rect helpers, constants) + 3 remediation tests (§5/§7)

# Tray autotest + screenshot (final evidence run)
POC_AUTOTEST=tray POC_EVIDENCE_DIR="$PWD/evidence" \
  POC_TRAY_SCREENSHOT="$PWD/evidence/tray-panel-autotest.png" \
  ./target/debug/nio-mate-tauri-poc \
  > evidence/logs/tray.stdout.json 2> evidence/logs/tray.stderr.log   # exit 0

# Real launch (no main window) + full-screen screenshot
POC_TRAY_DEMO=1 ./target/debug/nio-mate-tauri-poc \
  > evidence/logs/tray-demo.stdout.log 2> evidence/logs/tray-demo.stderr.log &
/usr/sbin/screencapture -x evidence/tray-panel.png                    # exit 0, 7,773,479 bytes, 3440×1440
```

In the original and §7 runs 17659 was occupied by NIO-Dash, so the server bound fallback ports
(original run example `53718`; §7 run `55749`). In round 3, 17659 was free and the tray run bound
the **preferred port 17659**; `ping` returned `pong` from `http://127.0.0.1:17659/panel.html`.

### 4.1 `POC_AUTOTEST=tray` — PASS (28 checks, 0 failed, 3.2 s; §8 round-3 values are current)

`evidence/tray.json` (pretty) / `evidence/logs/tray.stdout.json` (single stdout line) /
`evidence/logs/tray.stderr.log`. Flat summary from the JSON:

| Field | Value |
|---|---|
| `panel_bounds` | `{x: 2541, y: 36, width: 342, height: 470}` (logical 342×470; round-3 run; §7: x=2457) |
| `scale_factor` | `1.0` |
| `ns_window_level` | `101` (`NSPopUpMenuWindowLevel`) |
| `collection_behavior_raw` | `321` (`0x141`) |
| `vibrancy_applied` | `true` (`Popover` raw 6, state raw 0, tag 91376254, radius 12) |
| `monitor_work_area` | `{x: 0, y: 30, width: 3440, height: 1320}` |
| `focused_false_triggers_hide_within_500ms` | `true` (latency **15.5 ms** in the round-3 run; §7 run 16.3 ms; blur-hide event logged with reason `window_focused_false`) |
| `screenshot_captured` | `true` (`evidence/tray-panel-autotest.png`, 7,438,172 bytes in the round-3 run; 7,780,018 bytes in the §7 run) |
| `window_options_runtime_introspected` | `true` (§7: NSWindow is_opaque=false, background color alpha 0.0, styleMask 32768 only FullSizeContentView, frame 342×470 pt, WKWebView drawsBackground=false KVC, WKPreferences.inactiveSchedulingPolicy=1/Throttle) |

Checks (all OK): `panel_hidden_initially`, `panel_page_loaded` (server saw `/panel.html` and
`/api/panel`; page `readyState=complete`, title `NIO Mate`), `panel_origin_is_local_http`
(`http://127.0.0.1:17659/panel.html` in round 3; `55749` in §7), `panel_capability_ipc_ping` (`ping` → `pong` from the panel
page), `panel_ui_rendered` (`已连接`, 4 rows `账号未登录 / 车辆未选择 / 续航— km / 轮询day · 30 分钟`,
`IPC pong`), `panel_has_no_business_shim` (`nioAccount`/`nioTray`/`__TAURI__` undefined),
`tray_icon_is_template`, `tray_tooltip_and_title`, `tray_menu_has_show_hide_and_quit`,
`tray_rect_valid_after_layout`, `first_toggle_shows_panel` (`lastHiddenAt` initially 0),
`panel_visible_after_show`, `panel_bounds_match_placement_formula`, `panel_default_size_342x470_logical`,
`panel_focused_after_show`, `window_level_is_popup_menu`,
`collection_behavior_all_spaces_fullscreen_ignores_cycle`, `vibrancy_applied`,
`panel_window_native_flags`, `window_options_runtime_introspected` (§7), `toggle_while_visible_hides`, `menu_label_tracks_visibility`
(`Hide Panel` when shown / `Show Panel` when hidden),
`hide_when_hidden_does_not_update_last_hidden_at`, `toggle_within_350ms_suppressed` (94 ms after
hide → `Debounced` in §7), `toggle_after_350ms_shows` (430 ms → `Shown` in §7),
`focused_false_event_triggers_hide_within_500ms`, `blur_then_toggle_within_350ms_stays_hidden`
(71 ms after blur-hide → `Debounced` in §7), `toggle_after_350ms_from_blur_shows` (440 ms → `Shown` in §7).

`Focused(false)` was triggered for real: a helper window `focus-stealer` was built hidden, then
`show()` + `set_focus()`. The panel was visible + focused beforehand (`panel_focused_before=true`),
the main-thread `WindowEvent::Focused(false)` handler called `PanelController::hide(
"window_focused_false")` (recorded in the controller event log with timestamp), the panel became
hidden in **16.3 ms** in the §7 run (16.8 ms in the original run), and `lastHiddenAt` advanced. The two extra `Focused(false) -> hide=false`
lines in stderr are the expected resign-key notifications caused by our own `window.hide()` calls
(guard: already hidden → no-op, `lastHiddenAt` untouched).

Repeatability: the autotest was run 3 additional times (temp evidence dirs) plus the final run — all
PASS, 27/27 at the original build and 28/28 after §7. Panel size was always 342×470; the tray rect x
shifted between runs because menu-bar items appeared/disappeared (2552→2590, panel x 2414→2452;
the §7 run had tray rect `(2595,0) 66×30`, panel `(2457,36) 342×470`), blur-hide latency 16.8–21.7 ms
(§7 run 16.3 ms).

### 4.2 Real launch + screenshots (GUI session available — not BLOCKED)

> **Historical — superseded by §8 (current round-3 values; round 4 did not change `src/tray.rs` or re-run `tray`).**

- `evidence/tray-panel.png` — full-screen `screencapture -x` during a real `POC_TRAY_DEMO=1` launch
  (`evidence/logs/tray-demo.stderr.log`: fallback port 53742, tray rect `(2590,0) 66×30`, placement
  `x=2452 y=36 w=342 h=470`, `visible=true focused=true`, level 101, behavior 321, vibrancy
  `Popover`). 3440×1440, 7,773,479 bytes. `evidence/tray-panel-crop.png` is a 520×540 crop around
  the panel: rounded translucent card over the desktop, `NIO Mate` header, `已连接` pill, 4 rows,
  footer `http://127.0.0.1:53742` / `IPC pong`, and the tray `N` + `蔚来` item visible in the menu
  bar with the panel centred underneath.
- `evidence/tray-panel-autotest.png` — full-screen capture taken *inside* the autotest while the
  panel was visible (panel visible before and after capture; round-3 capture **7,438,172 bytes**,
  §7 capture 7,780,018 bytes, earlier pre-remediation capture 7,773,288 bytes). Same visual result.
- `evidence/tray-menu.png` / `tray-menu-crop.png` — right-click menu open over the panel: tray item
  highlighted, menu showing `Hide Panel`, separator, `Quit`.

### 4.3 Real mouse/keyboard interaction (extra, `cliclick` + System Events)

> **Historical — superseded by §8 (current round-3 values; round 4 did not change `src/tray.rs` or re-run `tray`).**

Because the Aqua session and Accessibility permission were available, the actual tray event path was
also exercised (logs under `evidence/logs/`):

1. `POC_TRAY_DEMO=1` launch; tray rect parsed from stderr; `cliclick c:2623,15` (tray centre).
   Log (`tray-clicks.stderr.log`): `click button=Left state=Down/Up ... rect=(2590,0) 66×30` →
   `left click toggle rect=PhysRect { x: 2590, y: 0, width: 66, height: 30 } -> Hidden { source:
   "tray_click" }` → `panel WindowEvent::Focused(false) -> hide=false` (blur after programmatic
   hide). Second `cliclick c:2623,15` ~700 ms later → `-> Shown { placement ... actual_position
   Some((2452, 36)) ... }`. (Note: in this run the tray click arrived before the resign-key event,
   so toggle hid directly; the blur-first debounce path is covered by the autotest.)
2. `POC_TRAY_DEMO=1` launch; `cliclick rc:2623,15` opened the menu (screenshot above). With the
   menu open, System Events key codes drove the items (`tray-menu-clicks.stderr.log`):
   Down+Return (`Hide Panel`) → `menu toggle rect=(2590,0,66,30) -> Hidden { source: "tray_menu" }`;
   after >350 ms right-click, Down+Return (`Show Panel`) → `-> Shown { ... actual_position
   Some((2452, 36)) ... }`; right-click, Down+Down+Return (`Quit`) → `menu quit -> app.exit(0)`,
   process exit code **0**. The menu item labels were `Hide Panel` while visible and `Show Panel`
   while hidden.
3. Interactive mode without `POC_TRAY_DEMO`: server on fallback port, main window + tray + hidden
   panel created, `GET /` 200, `GET /panel.html` 200, `GET /api/panel` 200; process alive; stopped
   cleanly.

### 4.4 Regression check of core modes

`origin-http`, `origin-custom`, `ui-commands`, `cookie-js-http`, `login-capture` were re-run against
the new binary (temp evidence dir `/tmp/core-regression`): all PASS with empty `failed`. Existing
`evidence/` files from the core run were not overwritten.

---

## 5. Deviations and open items (honest record)

1. **Panel lifecycle**: eager creation at startup instead of Electron's lazy `ensureWindow` +
   port-wait loop; no load-failure destroy/retry path (server binds before the panel is built).
2. **Blur-hide and DevTools**: Electron skips blur-hide while DevTools are open; the POC hides
   unconditionally. Debug builds are inspectable (`is_inspectable=true`; `POC_OPEN_DEVTOOLS=1` opens
   the Inspector for a visible interactive login window) and release builds are not (`is_inspectable=false`),
   but the DevTools-open blur exception is still not implemented (T5 FAIL).
3. **`fullscreenable(false)` / `roundedCorners(false)` / `backgroundColor`**: no Tauri builder
   methods for `fullscreenable`/`movable`/`roundedCorners`; `setMovable(false)` is applied natively,
   the window is borderless/non-resizable (`styleMask=32768`, no full-screen control), and rounded
   corners come from the 12 px CSS radius + vibrancy corner radius instead of a system option.
   `transparent(true)` + transparent html/body gives `#00000000`; §7 adds runtime readback:
   `NSWindow.isOpaque=false`, `backgroundColor.alphaComponent=0.0`, `alphaValue=1.0`,
   `WKWebView.configuration` `drawsBackground=false` KVC. `roundedCorners` itself has no runtime
   probe; `backgroundColor` RGB is not decomposed (alpha only).
4. **`background_throttling(Throttle)`** is used to approximate Electron `backgroundThrottling: true`
   (the scout's probe used `Disabled`); the panel is only visible while open. §7 verifies the policy
   at runtime: `WKPreferences.inactiveSchedulingPolicy` raw **1** (`Throttle`) is set by wry on
   macOS 14+ (`Disabled` maps to raw 2/None, observed on the login windows).
5. **Tray menu scope**: the POC menu is `Show/Hide Panel` + `Quit` (English labels, toggle label
   tracks visibility) as requested for this phase, not the full 7-item Electron menu
   (`立即刷新（车辆 + 换电）`, `打开看板`, poll lines, `退出`) nor the 30 s status-driven title/tooltip
   refresh. The title uses Electron's no-data default `蔚来`; tooltip is `NIO Mate`.
6. **Menu anchor**: menu events carry no rect, so the menu toggle uses `tray.rect()` (or the
   synthetic fallback); left clicks use `TrayIconEvent::Click.rect` as required.
7. **Right-click menu events**: with the menu opened by tray-icon's `performClick`, the menu
   tracking loop consumes right mouse-up; only `Click button=Right state=Down` is emitted. Menu
   actions were verified via keyboard selection (Hide/Show/Quit all logged and Quit exited 0).
8. **Panel actions/`resize` IPC** (refresh/checkin/welfare/selectCar/open/close/quit/resize,
   `window.nioTray` bridge, `/api/tray`) are not implemented — this phase adds tray + panel
   capability and a simple status page; the panel page deliberately has no business shim
   (`nioAccount`/`nioTray` undefined) and only calls `ping` + `GET /api/panel` (synthetic rows).
9. **Multi-Space / full-screen overlay**: `collectionBehavior` is set and read back (321), but
   visually confirming the panel over a full-screen app and on every Space was not performed
   (unchanged by §7; T2 is a classification fix, not touched here).
10. **Multi-monitor**: only one display was attached; selection is unit-tested, and mixed-DPI
    coordinate consistency is a known Tauri/tao caveat (see §3).
11. **Real-click ordering**: on macOS 27 / tray-icon 0.27 the tray click can arrive before the
    panel's resign-key notification (observed), so a click on the tray while visible hides via
    `toggle` and the blur handler is a no-op; the blur-first → suppressed-click path is verified in
    the autotest with a focus-stealing window.
12. **Screenshot scope**: `screencapture -x` captures the whole display (desktop wallpaper + menu
    bar); crops in `evidence/*-crop.png` are derived from those real captures. Screen Recording
    permission was already granted to the session. Nothing was composited or faked.
13. **`POC_TRAY_DEMO=1`** is an extra env flag used only to launch the real app without the main
    window and show the panel for the screenshot; default interactive mode still opens the main
    window with tray + hidden panel.
14. **`scripts/tray-panel.test.ts`** tests dashboard aggregation/time helpers, not the debounce;
    debounce semantics come from `electron/tray-panel.ts` and are covered by `toggle_action` unit
    tests and the autotest timings.

---

## 6. Evidence index

| File | Contents |
|---|---|
| `evidence/tray.json` | Pretty autotest JSON (all checks, raw snapshots, events, summary) |
| `evidence/logs/tray.stdout.json` / `tray.stderr.log` | Final autotest single-line stdout / stderr log |
| `evidence/tray-panel-autotest.png` | Full-screen capture taken by the autotest while the panel was visible |
| `evidence/tray-panel.png` | Full-screen capture of the real `POC_TRAY_DEMO=1` launch |
| `evidence/tray-panel-crop.png` | Crop of `tray-panel.png` around the panel (520×540 at y=0,x=2350; review aid; reproducible via `scripts/crop-tray-screenshots.sh`) |
| `evidence/tray-menu.png`, `evidence/tray-menu-crop.png` | Right-click menu (`Hide Panel` / `Quit`) over the panel (crop 520×420 at y=0,x=2350; same script) |
| `evidence/tray-build.log`, `evidence/tray-test.log` | `cargo build` and `cargo test` output (historical tray build: 30 passed) |
| `scripts/crop-tray-screenshots.sh` | Reproduces the tray/panel crops with built-in `sips` (also regenerates `evidence/verification/tray-panel-autotest-crop.png` from the current autotest screenshot) |
| `evidence/logs/tray-demo.stderr.log` | Real-launch demo diagnostics (port, tray rect, placement, native state) |
| `evidence/logs/tray-clicks.stderr.log` | Real left-click hide/show via `cliclick` |
| `evidence/logs/tray-menu-clicks.stderr.log` | Real menu Hide / Show / Quit via System Events |


---

## 7. Review round 1 code remediation — tray/panel (historical — superseded by §8)

> **Historical — superseded by §8 (round 3, current).** The values in §7 describe the round-1 binary and round-1 run (e.g. 34 tests at the time of the round-3 note, 7,780,018 B screenshot, x=2457 panel). Round 3 re-ran `tray` on the rebuilt binary and its values are in §8; round 4 did not change `src/tray.rs` and retained the round-3 tray evidence. Do not use §7 as current evidence.

Round-1 issues D and E (plus shared native-introspection work for L1) were addressed on
2026-12-24. T2 full-screen visual and T12 Electron comparison remain classification-only items and
were not touched.

### 7.1 What changed

- `src/tray.rs`: added `NativeWindowState`/`WindowFrame`; `inspect_native_inner` now fills it via
  AppKit getters (`title`, `frame` points, `backingScaleFactor`, `level`, `collectionBehavior`,
  `hasShadow`, `isOpaque`, `alphaValue`, `backgroundColor.alphaComponent`, `hidesOnDeactivate`,
  `isMovable`, `styleMask` raw + flag names, `isVisible`, `isKeyWindow`, `isMainWindow`,
  `isMiniaturized`); `NativePanelInfo` keeps its old flat fields and adds the new ones plus
  `window_state`. Added `inspect_window_state(app, window)`, `inspect_focus_state(app, target)`
  (`NSApplication.sharedApplication` `isActive`/`keyWindow`/`mainWindow` pointer identity) and
  `inspect_app_activation(app)` for login-window checks. Unit test covers flag helpers.
- `src/webview_util.rs`: added `webview_config_probe(app, label, read_draws_background, timeout)` —
  runtime `WKWebView.configuration` read of `WKPreferences.inactiveSchedulingPolicy` (Suspend 0 /
  Throttle 1 / None 2), KVC `drawsBackground` (panel only), and `WKUserContentController.userScripts`
  count. `NO_IPC_PROBE_BODY` now also reports Electron preload globals.
- `src/autotest.rs` (`mode_tray`): replaced the hardcoded `panel.window_options` literal with a
  runtime-derived `window_options` (`runtime` + `builder_requested_without_direct_probe` +
  config-derived `capability`) and added check `window_options_runtime_introspected`; summary carries
  the runtime fields. `panel_capability_ipc_ping` also computes wildcard match from
  `capabilities/app.json`.
- `Cargo.toml`: `objc2-app-kit` feature `NSColor`; `objc2-web-kit` features `WKPreferences`,
  `WKUserContentController`, `WKUserScript`.
- `src/autotest.rs` (`mode_login_lifecycle`, `mode_login_capture`): hidden-renewal window
  visibility/key/main/app-activation/timer checks and interactive login-window introspection — see
  `notes/build-core.md` §5.

### 7.2 Commands run and results (final binary)

```bash
cd /Users/kale/NIO-Mate-poc/poc/tauri-poc
cargo build                                                    # exit 0
cargo test                                                     # round 3: exit 0, 34 passed
cargo build --release --features custom-protocol               # round 3: exit 0 (release 13,962,864 B; round 4: 13,977,328 B; §7 release 12,186,688 B)
POC_AUTOTEST=tray POC_EVIDENCE_DIR="$PWD/evidence" \
  POC_TRAY_SCREENSHOT="$PWD/evidence/tray-panel-autotest.png" \
  ./target/debug/nio-mate-tauri-poc \
  > evidence/logs/tray.stdout.json 2> evidence/logs/tray.stderr.log   # round 3: exit 0, 28/28, 3.19 s
```

`evidence/tray.json` / `evidence/logs/tray.stdout.json` / `evidence/tray-panel-autotest.png`
(7,438,172 bytes in round 3; 7,780,018 bytes in §7) / `evidence/logs/tray.stderr.log` were regenerated in round 3; see §8.

Runtime values from `window_options_runtime_introspected` (round 3 started_ms 1798133505781; §7 started_ms 1798108177738 — values below are round 3 except where noted):

| Field | Value |
|---|---|
| `ns_window.title` | `NIO Mate` |
| `ns_window.frame` | `{x: 2541, y: 934, w: 342, h: 470}` points (AppKit bottom-left origin; corresponds to Tauri top-left `(2541, 36)` on 1440-tall display; round 3; §7 was x=2457) |
| `level` / `collectionBehavior` | `101` / raw `321` = `CanJoinAllSpaces (1<<0)` + `IgnoresCycle (1<<6)` + `FullScreenAuxiliary (1<<8)` |
| `has_shadow` / `is_opaque` / `alpha_value` / `background_color_alpha` | `false` / `false` / `1.0` / `0.0` |
| `styleMask` | raw `32768` = only `FullSizeContentView (1<<15)` (no Titled/Resizable/Closable/Miniaturizable) |
| `movable` / `hides_on_deactivate` | `false` / `false` |
| `window_visible` / `window_is_key` / `window_is_main` after show | `true` / `true` / `true` |
| `webview_config.draws_background_kvc` | `false` (read from KVC on `WKWebViewConfiguration`) |
| `webview_config.inactive_scheduling_policy_raw` | `1` (`throttle`; expected from `BackgroundThrottlingPolicy::Throttle`) |
| `webview_config.user_scripts_count` | `9` (Tauri/wry internal bootstrap scripts; POC adds none) |

Other §7 tray values: summary `panel_is_opaque=false`, `panel_has_shadow=false`,
`webview_draws_background_kvc=false`, `webview_inactive_scheduling_policy_raw=1`,
`webview_user_scripts_count=9`, `window_options_runtime_introspected=true`; focus-hide latency
15.5 ms; screenshot captured true. Hidden renewal evidence (login-lifecycle round 3, 10/10):
NSWindow `visible=false`, `is_key=false`, `is_main=false`, `is_miniaturized=false`, app
`isActive=false` before and during; `inactive_scheduling_policy_raw=2` (`none`); 50 ms timer 7
`[51,103,153,205,255,306,723]` ms, 250 ms timer 4 ticks in ~1.21 s (not full-rate); active-app
variant: visible main window + `NSApplication.activate` → `app_is_active=true` before/during, key
window stayed the main window, hidden window never visible/key/main.

### 7.3 Residual caveats / needs-downgrade candidates

- **T1**: `rounded_corners` has no Tauri/NSWindow option in the POC (12 px comes from vibrancy/CSS);
  `maximizable` and `skip_taskbar` have no direct NSWindow readback (described as derived/no-op);
  `no_white_flash_on_show` is not asserted by static introspection (requires capture timing / T12).
  `backgroundColor` RGB is not decomposed (only alpha 0.0) and `#00000000` is supported by
  `isOpaque=false` + `drawsBackground=false` + alpha 0.0 rather than a single literal read.
- **E (hidden renewal)**: the main hidden-renewal assertions run with the app inactive
  (`NSApp.isActive=false`); round 3 adds a separate **active-app** variant
  (`hidden_renewal_active_app_no_focus_steal`: visible main window + `NSApplication.activate`,
  `app_is_active=true` before/during, key window stays main, hidden window never key/main). Hidden
  timer cadence is slowed by WebKit (recorded, not assumed full rate); policy raw 2 is the direct
  `background_throttling(Disabled)` evidence.
- **T2** full-screen/every-Space visual confirmation and **T12** Electron layout/pixel diff are
  untouched (classification fixes per instructions).
- `evidence/verification/commands-autotest.tsv`, `commands-autotest-extra.tsv`,
  `commands-release.tsv` were regenerated in round 3 from the current evidence (tray 28/28,
  origin-http 9/9, cookie-js-http 26/26, persist set exit 137).
- **Crop reproducibility**: `scripts/crop-tray-screenshots.sh` uses the built-in `sips` to reproduce
  `evidence/tray-panel-crop.png` (520×540 at y=0,x=2350 from `tray-panel.png`) and
  `evidence/tray-menu-crop.png` (520×420 at y=0,x=2350 from `tray-menu.png`) with identical pixels;
  it regenerates `evidence/verification/tray-panel-autotest-crop.png` from the current screenshot at
  **y=0,x=2451** (520×540; 292,041 B) because the round-3 panel bounds moved to (2541,36). The
  earlier 18:29 screenshot used x=2350 (265,057 B).


---

## 8. Round-3 rerun (2026-12-24 17:31Z; binary built 2026-12-25 01:29 local)

- Round-3 run: `cargo test` **34 passed; 0 failed**; debug binary 33,290,384 B; release binary 13,962,864 B
  (rustc/cargo 1.100.1). Round-4 current (tray evidence retained; `src/tray.rs` unchanged): `cargo test`
  **35 passed; 0 failed**; debug binary 33,378,512 B; release binary 13,977,328 B. `POC_AUTOTEST=tray` exit 0, **28/28**, 3189 ms, port **17659**
  (`used_preferred=true`), `started_ms=1798133505781`.
- Runtime values: tray rect `(2679,0) 66×30`; panel `(2541,36) 342×470`; native frame
  `{x:2541,y:934,w:342,h:470}` pt; level 101; collectionBehavior 321; has_shadow=false;
  is_opaque=false; background alpha 0.0; styleMask 32768; movable=false; visible/key/main after
  show=true; WKWebView draws_background=false, inactive_scheduling_policy_raw=1 (throttle),
  user_scripts_count=9; focus-hide latency **15.5 ms**; early toggle after blur 71 ms suppressed,
  late toggle 440 ms shows; toggle-within-350ms 99 ms suppressed.
- Screenshot `evidence/tray-panel-autotest.png`: 3440×1440, **7,438,172 B**; crop
  `evidence/verification/tray-panel-autotest-crop.png`: 520×540, **292,041 B** (offset y=0, x=2451
  via `scripts/crop-tray-screenshots.sh`).
- The login window introspection used by `login-capture` (`login_window_visible_introspected` /
  `electron_webpreferences_equivalence`) and the lifecycle active-app check are described in
  `notes/build-core.md` §6.
